//! The db: tasks, projects and the time tracked on them, in one SQLite file (see DEVELOPMENT.md,
//! *Growing the schema* and *Syncing between machines*).
//!
//! Every change runs in one transaction and returns a [`Change`]: the rows
//! it touched as they were, and the ones it made, so `undo` can put them
//! back, ids included.

use std::path::Path;

use chrono::{DateTime, NaiveDate, SecondsFormat, TimeDelta, Utc};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::color::ProjectColor;
use crate::dailies::{Daily, Rating};
use crate::repeat::Repeat;
use crate::session::{Detour, Session};
use crate::task::{
    Area, Booking, Draft, NO_LENGTH, Note, NoteOn, Project, Section, Slot, Status, Task,
};

/// The schema, one step per entry, each run once. `PRAGMA user_version`
/// records how many have run; a new feature is a new step at the end, and
/// a step never changes once released.
const MIGRATIONS: &[&str] = &[
    // 1: projects, tasks with their subtasks and repeat rules, and the
    // sessions tracked on them.
    // AUTOINCREMENT so an id is never reused, even after a delete: time
    // tracked on a task will point at it by id. series_id ties a repeating task's
    // occurrences together: the first one's id, set when the first next
    // one is made. Not a foreign key, so deleting the first occurrence
    // doesn't break up the series.
    "CREATE TABLE projects (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE,
        notes TEXT,
        created_at TEXT NOT NULL,
        archived_at TEXT,
        activity TEXT
    );
    CREATE TABLE tasks (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        title TEXT NOT NULL,
        project_id INTEGER REFERENCES projects(id) ON DELETE SET NULL,
        parent_id INTEGER REFERENCES tasks(id) ON DELETE CASCADE,
        status TEXT NOT NULL DEFAULT 'todo'
            CHECK (status IN ('todo', 'doing', 'done', 'dropped')),
        due TEXT,
        due_time TEXT,
        estimate_minutes INTEGER,
        repeat TEXT,
        created_at TEXT NOT NULL,
        done_at TEXT,
        series_id INTEGER,
        activity TEXT
    );
    CREATE INDEX tasks_project ON tasks(project_id);
    CREATE INDEX tasks_parent ON tasks(parent_id);
    CREATE INDEX tasks_series ON tasks(series_id);
    -- A task's notes, each with when it was written, so they read as a
    -- log by day.
    CREATE TABLE notes (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        created_at TEXT NOT NULL,
        text TEXT NOT NULL
    );
    CREATE INDEX notes_task ON notes(task_id);
    -- Time booked to work on a task: a day, maybe a start time, a length
    -- in 15-minute steps. Many to a task; they go with it.
    CREATE TABLE bookings (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        day TEXT NOT NULL,
        start TEXT,
        minutes INTEGER NOT NULL CHECK (minutes >= 15 AND minutes % 15 = 0),
        dismissed INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX bookings_task ON bookings(task_id);
    CREATE INDEX bookings_day ON bookings(day);
    -- Work on a task, or a detour: never both. RESTRICT: a task with
    -- time on it can't be deleted (Db::delete_task says so first).
    CREATE TABLE sessions (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        started_at TEXT NOT NULL,
        ended_at TEXT,
        task_id INTEGER REFERENCES tasks(id) ON DELETE RESTRICT,
        activity TEXT,
        detour TEXT CHECK (detour IN ('interruption', 'break', 'meeting')),
        focus INTEGER CHECK (focus BETWEEN 1 AND 5),
        CHECK ((task_id IS NULL) = (detour IS NOT NULL)),
        CHECK (detour IS NULL OR activity IS NULL)
    );
    CREATE INDEX sessions_task ON sessions(task_id);
    CREATE INDEX sessions_started ON sessions(started_at);
    -- At most one runs. UNIQUE would ignore the NULLs, hence triggers
    -- (as in Jiary); a row may be written over itself (undo's upserts).
    CREATE TRIGGER one_running_insert BEFORE INSERT ON sessions
    WHEN NEW.ended_at IS NULL AND EXISTS
        (SELECT 1 FROM sessions WHERE ended_at IS NULL AND id IS NOT NEW.id)
    BEGIN SELECT RAISE(ABORT, 'another session is running'); END;
    CREATE TRIGGER one_running_update BEFORE UPDATE OF ended_at ON sessions
    WHEN NEW.ended_at IS NULL AND EXISTS
        (SELECT 1 FROM sessions WHERE ended_at IS NULL AND id IS NOT NEW.id)
    BEGIN SELECT RAISE(ABORT, 'another session is running'); END;",
    // 2: dailies, things rated 1 to 5 once a day (dailies.rs). Archived,
    // never deleted once rated, so their ratings stay.
    "CREATE TABLE dailies (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        position INTEGER NOT NULL,
        created_at TEXT NOT NULL,
        archived_at TEXT
    );
    CREATE TABLE daily_ratings (
        daily_id INTEGER NOT NULL REFERENCES dailies(id),
        day TEXT NOT NULL,
        rating INTEGER NOT NULL CHECK (rating BETWEEN 1 AND 5),
        PRIMARY KEY (daily_id, day)
    );",
    // 3: sections, the parts of a project; and where each task goes among
    // its siblings, set by hand. Existing tasks keep the order they were
    // made in.
    "CREATE TABLE sections (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        position INTEGER NOT NULL,
        folded INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL
    );
    CREATE INDEX sections_project ON sections(project_id);
    ALTER TABLE tasks ADD COLUMN section_id INTEGER
        REFERENCES sections(id) ON DELETE SET NULL;
    ALTER TABLE tasks ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
    UPDATE tasks SET position = id;
    CREATE INDEX tasks_section ON tasks(section_id);",
    // 4: areas, the parts of life projects belong to (work, home).
    "CREATE TABLE areas (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        position INTEGER NOT NULL,
        created_at TEXT NOT NULL
    );
    ALTER TABLE projects ADD COLUMN area_id INTEGER
        REFERENCES areas(id) ON DELETE SET NULL;",
    // 5: where each project goes in the sidebar, set by hand; they start
    // in the order of their names.
    "ALTER TABLE projects ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
    UPDATE projects SET position = 1 + (
        SELECT COUNT(*) FROM projects AS before
        WHERE before.name COLLATE NOCASE < projects.name COLLATE NOCASE
           OR (before.name COLLATE NOCASE = projects.name COLLATE NOCASE
               AND before.id < projects.id)
    );",
    // 6: a daily can be marked not done that day (rating 0), apart from
    // not rated at all. SQLite can't change a check in place: the table
    // is made again, its ratings copied.
    "CREATE TABLE daily_ratings_new (
        daily_id INTEGER NOT NULL REFERENCES dailies(id),
        day TEXT NOT NULL,
        rating INTEGER NOT NULL CHECK (rating BETWEEN 0 AND 5),
        PRIMARY KEY (daily_id, day)
    );
    INSERT INTO daily_ratings_new SELECT daily_id, day, rating FROM daily_ratings;
    DROP TABLE daily_ratings;
    ALTER TABLE daily_ratings_new RENAME TO daily_ratings;",
    // 7: a booking can have no length (0): booked for a day, or from a
    // time, with no length given (once 30 minutes). The table made again
    // for its check, the id counter kept so ids aren't reused.
    "CREATE TABLE bookings_new (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        day TEXT NOT NULL,
        start TEXT,
        minutes INTEGER NOT NULL
            CHECK (minutes = 0 OR (minutes >= 15 AND minutes % 15 = 0)),
        dismissed INTEGER NOT NULL DEFAULT 0
    );
    INSERT INTO bookings_new (id, task_id, day, start, minutes, dismissed)
        SELECT id, task_id, day, start, minutes, dismissed FROM bookings;
    DELETE FROM sqlite_sequence WHERE name = 'bookings_new';
    INSERT INTO sqlite_sequence (name, seq)
        SELECT 'bookings_new', seq FROM sqlite_sequence WHERE name = 'bookings';
    DROP TABLE bookings;
    ALTER TABLE bookings_new RENAME TO bookings;
    CREATE INDEX bookings_task ON bookings(task_id);
    CREATE INDEX bookings_day ON bookings(day);",
    // 8: a project's colour, its dot's (color.rs): a name, none unless
    // picked.
    "ALTER TABLE projects ADD COLUMN color TEXT;",
    // 9: a task's description (Markdown), apart from its notes.
    "ALTER TABLE tasks ADD COLUMN description TEXT;",
    // 10: projects and areas have a description, and a project a target
    // date; notes can be on a project or an area as well as a task. A
    // project's old notes column (never set by the apps) becomes its
    // description. SQLite can't let notes.task_id be null in place, so
    // the table is made again, its ids and their sequence kept.
    "ALTER TABLE projects ADD COLUMN description TEXT;
    UPDATE projects SET description = notes WHERE trim(coalesce(notes, '')) != '';
    ALTER TABLE projects ADD COLUMN target TEXT;
    ALTER TABLE areas ADD COLUMN description TEXT;
    CREATE TABLE notes_new (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        task_id INTEGER REFERENCES tasks(id) ON DELETE CASCADE,
        project_id INTEGER REFERENCES projects(id) ON DELETE CASCADE,
        area_id INTEGER REFERENCES areas(id) ON DELETE CASCADE,
        created_at TEXT NOT NULL,
        text TEXT NOT NULL,
        CHECK ((task_id IS NOT NULL) + (project_id IS NOT NULL) + (area_id IS NOT NULL) = 1)
    );
    INSERT INTO notes_new (id, task_id, created_at, text)
        SELECT id, task_id, created_at, text FROM notes;
    DELETE FROM sqlite_sequence WHERE name = 'notes_new';
    INSERT INTO sqlite_sequence (name, seq)
        SELECT 'notes_new', seq FROM sqlite_sequence WHERE name = 'notes';
    DROP TABLE notes;
    ALTER TABLE notes_new RENAME TO notes;
    CREATE INDEX notes_task ON notes(task_id);
    CREATE INDEX notes_project ON notes(project_id);
    CREATE INDEX notes_area ON notes(area_id);",
];

const TASK_COLUMNS: &str = "id, title, project_id, parent_id, status, due, due_time, \
                            estimate_minutes, repeat, created_at, done_at, series_id, activity, \
                            section_id, position, description";
const NOTE_COLUMNS: &str = "id, task_id, project_id, area_id, created_at, text";
const BOOKING_COLUMNS: &str = "id, task_id, day, start, minutes, dismissed";
const PROJECT_COLUMNS: &str = "id, name, description, created_at, archived_at, activity, area_id, \
                               position, color, target";
const SESSION_COLUMNS: &str = "id, started_at, ended_at, task_id, activity, detour, focus";

/// How far `{` and `}` move the running session's start.
pub const SHIFT_MINUTES: i64 = 5;

/// How long a statement waits for another connection's write before
/// failing.
const BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

pub struct Db {
    conn: Connection,
    /// Where it is, for its backups (backup.rs).
    path: std::path::PathBuf,
}

#[derive(Debug)]
pub enum DbError {
    Sqlite(rusqlite::Error),
    /// The db has run migration steps this Janner doesn't know.
    TooNew(i64),
    /// A change the rules don't allow; the message says why.
    Invalid(String),
}

impl std::fmt::Display for DbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DbError::Sqlite(e) => write!(f, "Database error: {e}"),
            DbError::TooNew(version) => write!(
                f,
                "The database is from a newer Janner (schema {version}); update Janner to open it."
            ),
            DbError::Invalid(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for DbError {}

impl From<rusqlite::Error> for DbError {
    fn from(e: rusqlite::Error) -> Self {
        DbError::Sqlite(e)
    }
}

fn invalid<T>(why: impl Into<String>) -> Result<T, DbError> {
    Err(DbError::Invalid(why.into()))
}

/// What a change touched, for [`Db::undo`] to put back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    projects_before: Vec<Project>,
    tasks_before: Vec<Task>,
    sessions_before: Vec<Session>,
    notes_before: Vec<Note>,
    bookings_before: Vec<Booking>,
    created_projects: Vec<i64>,
    created_tasks: Vec<i64>,
    created_sessions: Vec<i64>,
    created_notes: Vec<i64>,
    created_bookings: Vec<i64>,
    sections_before: Vec<Section>,
    created_sections: Vec<i64>,
    areas_before: Vec<Area>,
    created_areas: Vec<i64>,
    dailies_before: Vec<Daily>,
    ratings_before: Vec<Rating>,
    created_dailies: Vec<i64>,
}

impl Change {
    /// Nothing changed (say, a task set to the status it had).
    pub fn is_empty(&self) -> bool {
        *self == Change::default()
    }

    /// The tasks it made (a repeating task's next one, on done).
    pub fn created_tasks(&self) -> &[i64] {
        &self.created_tasks
    }

    /// `later`, made after this, folded in: undoing the two is one undo.
    /// What each touched first is what's put back.
    pub fn absorb(&mut self, later: Change) {
        let tasks = self.tasks_before.iter().map(|t| t.id).collect::<Vec<_>>();
        let projects = self
            .projects_before
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>();
        let sessions = self
            .sessions_before
            .iter()
            .map(|s| s.id)
            .collect::<Vec<_>>();
        self.tasks_before.extend(
            later
                .tasks_before
                .into_iter()
                .filter(|t| !tasks.contains(&t.id)),
        );
        self.projects_before.extend(
            later
                .projects_before
                .into_iter()
                .filter(|p| !projects.contains(&p.id)),
        );
        self.sessions_before.extend(
            later
                .sessions_before
                .into_iter()
                .filter(|s| !sessions.contains(&s.id)),
        );
        let notes = self.notes_before.iter().map(|n| n.id).collect::<Vec<_>>();
        self.notes_before.extend(
            later
                .notes_before
                .into_iter()
                .filter(|n| !notes.contains(&n.id)),
        );
        self.created_notes.extend(later.created_notes);
        let bookings = self
            .bookings_before
            .iter()
            .map(|b| b.id)
            .collect::<Vec<_>>();
        self.bookings_before.extend(
            later
                .bookings_before
                .into_iter()
                .filter(|b| !bookings.contains(&b.id)),
        );
        self.created_bookings.extend(later.created_bookings);
        self.created_projects.extend(later.created_projects);
        self.created_tasks.extend(later.created_tasks);
        self.created_sessions.extend(later.created_sessions);
        let dailies = self.dailies_before.iter().map(|d| d.id).collect::<Vec<_>>();
        self.dailies_before.extend(
            later
                .dailies_before
                .into_iter()
                .filter(|d| !dailies.contains(&d.id)),
        );
        let ratings = self
            .ratings_before
            .iter()
            .map(|r| (r.daily_id, r.day))
            .collect::<Vec<_>>();
        self.ratings_before.extend(
            later
                .ratings_before
                .into_iter()
                .filter(|r| !ratings.contains(&(r.daily_id, r.day))),
        );
        self.created_dailies.extend(later.created_dailies);
        let sections = self
            .sections_before
            .iter()
            .map(|s| s.id)
            .collect::<Vec<_>>();
        self.sections_before.extend(
            later
                .sections_before
                .into_iter()
                .filter(|s| !sections.contains(&s.id)),
        );
        self.created_sections.extend(later.created_sections);
        let areas = self.areas_before.iter().map(|a| a.id).collect::<Vec<_>>();
        self.areas_before.extend(
            later
                .areas_before
                .into_iter()
                .filter(|a| !areas.contains(&a.id)),
        );
        self.created_areas.extend(later.created_areas);
    }
}

impl Db {
    pub fn open_at(path: &Path) -> Result<Self, DbError> {
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        // Per connection, off by default. The journal stays SQLite's
        // default (not WAL), so the db is one plain file while Janner is
        // closed, for jsync.
        conn.pragma_update(None, "foreign_keys", true)?;
        // A copy first when this Janner is about to change the tables
        // (not a new planner's); then the day's. Neither stops it opening.
        let today = chrono::Local::now().date_naive();
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if (1..MIGRATIONS.len() as i64).contains(&version) {
            let _ = crate::backup::before_change(&conn, path, version, today);
        }
        migrate(&mut conn)?;
        let _ = crate::backup::daily(&conn, path, today);
        Ok(Self {
            conn,
            path: path.to_path_buf(),
        })
    }

    /// `today`'s backup, unless there is one (for a Janner left open
    /// past midnight). Whether it made one.
    pub fn backup_daily(&self, today: NaiveDate) -> Result<bool, DbError> {
        crate::backup::daily(&self.conn, &self.path, today)
    }

    /// SQLite's count of commits by other connections (`janner add` while
    /// the TUI is open): when it moves, what was read is out of date. This
    /// connection's own commits don't move it.
    pub fn data_version(&self) -> Result<i64, DbError> {
        Ok(self
            .conn
            .pragma_query_value(None, "data_version", |row| row.get(0))?)
    }

    /// All projects, archived ones too, by name.
    pub fn projects(&self) -> Result<Vec<Project>, DbError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {PROJECT_COLUMNS} FROM projects ORDER BY position, name COLLATE NOCASE, id"
        ))?;
        let rows = stmt.query_map([], read_project)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// All tasks, closed ones too, oldest first.
    pub fn tasks(&self) -> Result<Vec<Task>, DbError> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {TASK_COLUMNS} FROM tasks ORDER BY id"))?;
        let rows = stmt.query_map([], read_task)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Adds a task from `draft`, as a subtask of `parent` when given.
    /// Returns its id.
    pub fn add_task(
        &mut self,
        draft: &Draft,
        parent: Option<i64>,
        today: NaiveDate,
    ) -> Result<(i64, Change), DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let parent = parent.map(|id| task(&tx, id)).transpose()?;
        if parent.as_ref().is_some_and(|p| p.parent_id.is_some()) {
            return invalid("A subtask can't have subtasks of its own.");
        }
        let mut new = Task {
            id: 0,
            title: String::new(),
            project_id: None,
            section_id: None,
            position: next_position(&tx)?,
            parent_id: parent.as_ref().map(|p| p.id),
            status: Status::Todo,
            due: None,
            due_time: None,
            estimate_minutes: None,
            repeat: None,
            created_at: now(),
            done_at: None,
            series_id: None,
            activity: None,
            description: None,
        };
        apply_draft(&tx, &mut new, draft, parent.as_ref(), today, &mut change)?;
        let id = insert_task(&tx, &new)?;
        change.created_tasks.push(id);
        new.id = id;
        book_from_today(&tx, &new, &draft.bookings, today, &mut change)?;
        tx.commit()?;
        Ok((id, change))
    }

    /// Sets the fields quick add carries from `draft`, everything a draft
    /// leaves out cleared. Moving a task to another project moves its
    /// subtasks with it.
    pub fn edit_task(
        &mut self,
        id: i64,
        draft: &Draft,
        today: NaiveDate,
    ) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut edited = task(&tx, id)?;
        change.tasks_before.push(edited.clone());
        let parent = edited.parent_id.map(|p| task(&tx, p)).transpose()?;
        apply_draft(&tx, &mut edited, draft, parent.as_ref(), today, &mut change)?;
        upsert_task(&tx, &edited)?;
        book_from_today(&tx, &edited, &draft.bookings, today, &mut change)?;
        for mut sub in subtasks(&tx, id)? {
            if sub.project_id != edited.project_id {
                change.tasks_before.push(sub.clone());
                sub.project_id = edited.project_id;
                upsert_task(&tx, &sub)?;
            }
        }
        tx.commit()?;
        Ok(change)
    }

    /// Done or dropped, a repeating task makes its next occurrence (see
    /// DEVELOPMENT.md, *Tasks*); dropping one skips it.
    pub fn set_status(
        &mut self,
        id: i64,
        status: Status,
        today: NaiveDate,
    ) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut changed = task(&tx, id)?;
        if changed.status == status {
            return Ok(change);
        }
        let before = changed.clone();
        change.tasks_before.push(before.clone());
        changed.status = status;
        changed.done_at = status.is_closed().then(now);
        if let Some(rule) = before.repeat
            && status.is_closed()
            && !before.status.is_closed()
        {
            // The finished one keeps its place in the series but loses the
            // rule, so reopening it doesn't make a second next one.
            changed.repeat = None;
            changed.series_id = Some(before.series_id.unwrap_or(before.id));
            // Its days are its due date and its bookings, the earliest
            // the anchor the rule rolls from.
            let booked = bookings_of(&tx, id)?;
            let first_booked = booked.iter().map(|b| b.day).min();
            let anchor = [before.due, first_booked]
                .into_iter()
                .flatten()
                .min()
                .unwrap_or(today);
            let shift = rule.roll(anchor, today) - anchor;
            let moved = |day: NaiveDate| day.checked_add_signed(shift).unwrap_or(NaiveDate::MAX);
            let next = Task {
                status: Status::Todo,
                due: before.due.map(moved),
                created_at: now(),
                done_at: None,
                series_id: changed.series_id,
                ..before.clone()
            };
            let next_id = insert_task(&tx, &next)?;
            change.created_tasks.push(next_id);
            // Its bookings, moved as far; without any (or a due date), one
            // on the next day.
            let mut slots = booked
                .iter()
                .map(|b| Slot {
                    day: moved(b.day),
                    ..b.slot()
                })
                .collect::<Vec<_>>();
            if slots.is_empty() && before.due.is_none() {
                slots.push(Slot {
                    day: moved(anchor),
                    start: None,
                    minutes: NO_LENGTH,
                });
            }
            for slot in slots {
                change
                    .created_bookings
                    .push(insert_booking(&tx, next_id, slot)?);
            }
            // Each subtask is a series of its own, so time on one step of a
            // checklist adds up across occurrences too.
            for mut sub in subtasks(&tx, id)? {
                if sub.series_id.is_none() {
                    change.tasks_before.push(sub.clone());
                    sub.series_id = Some(sub.id);
                    upsert_task(&tx, &sub)?;
                }
                let sub_bookings = bookings_of(&tx, sub.id)?;
                let copy = Task {
                    parent_id: Some(next_id),
                    status: Status::Todo,
                    due: sub.due.map(moved),
                    created_at: now(),
                    done_at: None,
                    series_id: sub.series_id,
                    ..sub
                };
                let copy_id = insert_task(&tx, &copy)?;
                change.created_tasks.push(copy_id);
                for booking in sub_bookings {
                    let slot = Slot {
                        day: moved(booking.day),
                        ..booking.slot()
                    };
                    change
                        .created_bookings
                        .push(insert_booking(&tx, copy_id, slot)?);
                }
            }
        }
        // Done or dropped, its open subtasks are too, in the same change
        // (one undo): a closed task holds nothing left open.
        if status.is_closed() && !before.status.is_closed() {
            for mut sub in subtasks(&tx, id)? {
                if sub.status.is_closed() {
                    continue;
                }
                if !change.tasks_before.iter().any(|t| t.id == sub.id) {
                    change.tasks_before.push(sub.clone());
                }
                sub.status = status;
                sub.done_at = Some(now());
                upsert_task(&tx, &sub)?;
            }
        }
        upsert_task(&tx, &changed)?;
        // Done or dropped, its work stops.
        if status.is_closed()
            && let Some(running) = running(&tx)?
            && let Some(on) = running.task_id
            && (on == id || task(&tx, on)?.parent_id == Some(id))
        {
            end_running(&tx, now(), &mut change)?;
        }
        tx.commit()?;
        Ok(change)
    }

    /// Every booking, by day and time.
    pub fn bookings(&self) -> Result<Vec<Booking>, DbError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {BOOKING_COLUMNS} FROM bookings ORDER BY day, start IS NULL, start, id"
        ))?;
        let rows = stmt.query_map([], read_booking)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Sets task `id`'s bookings from today on (the details' field).
    pub fn set_bookings(
        &mut self,
        id: i64,
        slots: &[Slot],
        today: NaiveDate,
    ) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let booked = task(&tx, id)?;
        book_from_today(&tx, &booked, slots, today, &mut change)?;
        tx.commit()?;
        Ok(change)
    }

    /// Adds one booking to task `id`, leaving its others as they are.
    pub fn add_booking(&mut self, id: i64, slot: Slot) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        task(&tx, id)?;
        change.created_bookings.push(insert_booking(&tx, id, slot)?);
        tx.commit()?;
        Ok(change)
    }

    /// Booking `id` moved to `slot` (or made longer or shorter): dragged
    /// on a timeline.
    pub fn move_booking(&mut self, id: i64, slot: Slot) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut booking = tx.query_row(
            &format!("SELECT {BOOKING_COLUMNS} FROM bookings WHERE id = ?1"),
            [id],
            read_booking,
        )?;
        change.bookings_before.push(booking.clone());
        (booking.day, booking.start, booking.minutes) = (slot.day, slot.start, slot.minutes);
        // Moved is booked anew: no longer a missed one let go.
        booking.dismissed = false;
        upsert_booking(&tx, &booking)?;
        tx.commit()?;
        Ok(change)
    }

    /// `t` and `T`: books task `id` on `day` (no time, the default length)
    /// unless it's booked that day already; then takes that day's
    /// bookings off. Returns whether it's booked now.
    pub fn toggle_day(&mut self, id: i64, day: NaiveDate) -> Result<(bool, Change), DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        task(&tx, id)?;
        let that_day = bookings_of(&tx, id)?
            .into_iter()
            .filter(|b| b.day == day)
            .collect::<Vec<_>>();
        let booked = that_day.is_empty();
        match booked {
            true => {
                let slot = Slot {
                    day,
                    start: None,
                    minutes: NO_LENGTH,
                };
                change.created_bookings.push(insert_booking(&tx, id, slot)?);
            }
            false => {
                for booking in that_day {
                    tx.execute("DELETE FROM bookings WHERE id = ?1", [booking.id])?;
                    change.bookings_before.push(booking);
                }
            }
        }
        tx.commit()?;
        Ok((booked, change))
    }

    /// Booking `id` deleted; the booking it was.
    pub fn delete_booking(&mut self, id: i64) -> Result<(Booking, Change), DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let booking = tx
            .query_row(
                &format!("SELECT {BOOKING_COLUMNS} FROM bookings WHERE id = ?1"),
                [id],
                read_booking,
            )
            .optional()?
            .map_or_else(|| invalid(format!("There's no booking #{id}.")), Ok)?;
        tx.execute("DELETE FROM bookings WHERE id = ?1", [id])?;
        change.bookings_before.push(booking.clone());
        tx.commit()?;
        Ok((booking, change))
    }

    /// Lets go of missed bookings `ids`: they stop asking to be booked
    /// again.
    pub fn dismiss_bookings(&mut self, ids: &[i64]) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        for &id in ids {
            let mut booking = tx.query_row(
                &format!("SELECT {BOOKING_COLUMNS} FROM bookings WHERE id = ?1"),
                [id],
                read_booking,
            )?;
            change.bookings_before.push(booking.clone());
            booking.dismissed = true;
            upsert_booking(&tx, &booking)?;
        }
        tx.commit()?;
        Ok(change)
    }

    /// Every note, oldest first.
    pub fn notes(&self) -> Result<Vec<Note>, DbError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {NOTE_COLUMNS} FROM notes ORDER BY created_at, id"
        ))?;
        let rows = stmt.query_map([], read_note)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Writes a note on task `id`, dated `now`.
    pub fn add_note(
        &mut self,
        id: i64,
        text: &str,
        now: DateTime<Utc>,
    ) -> Result<(i64, Change), DbError> {
        self.add_note_on(NoteOn::Task(id), text, now)
    }

    /// A note on a task, a project or an area.
    pub fn add_note_on(
        &mut self,
        on: NoteOn,
        text: &str,
        now: DateTime<Utc>,
    ) -> Result<(i64, Change), DbError> {
        let text = text.trim();
        if text.is_empty() {
            return invalid("A note needs some text.");
        }
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        // There, or it's an error.
        match on {
            NoteOn::Task(id) => task(&tx, id).map(|_| ())?,
            NoteOn::Project(id) => project(&tx, id).map(|_| ())?,
            NoteOn::Area(id) => areas::area(&tx, id).map(|_| ())?,
        }
        let draft = Note {
            id: 0,
            on,
            created_at: now,
            text: text.to_string(),
        };
        tx.execute(
            "INSERT INTO notes (task_id, project_id, area_id, created_at, text)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                draft.task_id(),
                note_project(&draft),
                note_area(&draft),
                stamp(now),
                text
            ],
        )?;
        let note = tx.last_insert_rowid();
        change.created_notes.push(note);
        tx.commit()?;
        Ok((note, change))
    }

    /// Task `id` titled `title`, nothing else about it changed (the
    /// command line's `rename`; the apps edit the whole line).
    pub fn rename_task(&mut self, id: i64, title: &str) -> Result<Change, DbError> {
        let title = title.trim();
        if title.is_empty() {
            return invalid("A task needs a title.");
        }
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut renamed = task(&tx, id)?;
        if renamed.title == title {
            return Ok(change);
        }
        change.tasks_before.push(renamed.clone());
        renamed.title = title.to_string();
        upsert_task(&tx, &renamed)?;
        tx.commit()?;
        Ok(change)
    }

    /// Task `id`'s description set (empty: none).
    pub fn set_description(&mut self, id: i64, text: &str) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut described = task(&tx, id)?;
        let text = Some(text.trim())
            .filter(|t| !t.is_empty())
            .map(str::to_string);
        if described.description == text {
            return Ok(change);
        }
        change.tasks_before.push(described.clone());
        described.description = text;
        upsert_task(&tx, &described)?;
        tx.commit()?;
        Ok(change)
    }

    /// Rewrites note `id`, keeping its date; empty deletes it.
    pub fn edit_note(&mut self, id: i64, text: &str) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut edited = note(&tx, id)?;
        let text = text.trim();
        if edited.text == text {
            return Ok(change);
        }
        change.notes_before.push(edited.clone());
        match text.is_empty() {
            true => {
                tx.execute("DELETE FROM notes WHERE id = ?1", [id])?;
            }
            false => {
                edited.text = text.to_string();
                upsert_note(&tx, &edited)?;
            }
        }
        tx.commit()?;
        Ok(change)
    }

    /// Deletes a task and its subtasks, unless time is tracked on them.
    pub fn delete_task(&mut self, id: i64) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let deleted = task(&tx, id)?;
        let tracked: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM sessions WHERE task_id IN
                (SELECT id FROM tasks WHERE id = ?1 OR parent_id = ?1))",
            [id],
            |row| row.get(0),
        )?;
        if tracked {
            return invalid(format!(
                "{} has time tracked on it; drop it (-) instead.",
                deleted.title
            ));
        }
        change.tasks_before.push(deleted);
        change.tasks_before.extend(subtasks(&tx, id)?);
        // Their notes go with them (a cascade), and come back with undo.
        let mut stmt = tx.prepare(&format!(
            "SELECT {NOTE_COLUMNS} FROM notes WHERE task_id IN
                (SELECT id FROM tasks WHERE id = ?1 OR parent_id = ?1)"
        ))?;
        change.notes_before = stmt.query_map([id], read_note)?.collect::<Result<_, _>>()?;
        drop(stmt);
        let mut stmt = tx.prepare(&format!(
            "SELECT {BOOKING_COLUMNS} FROM bookings WHERE task_id IN
                (SELECT id FROM tasks WHERE id = ?1 OR parent_id = ?1)"
        ))?;
        change.bookings_before = stmt
            .query_map([id], read_booking)?
            .collect::<Result<_, _>>()?;
        drop(stmt);
        tx.execute("DELETE FROM tasks WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(change)
    }

    /// Renames a project and sets its activity (none clears it).
    /// A new project: its name, `@activity` and area (made if there's
    /// none by that name). Not when there's a project by that name.
    pub fn add_project(
        &mut self,
        name: &str,
        activity: Option<&str>,
        area: Option<&str>,
        color: Option<ProjectColor>,
        target: Option<NaiveDate>,
    ) -> Result<(i64, Change), DbError> {
        let name = name.trim();
        if name.is_empty() {
            return invalid("A project needs a name.");
        }
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        if let Some(found) = project_named(&tx, name)? {
            return invalid(format!("There's a project {} already.", found.name));
        }
        let id = project_for(&tx, name, &mut change)?;
        let mut made = project(&tx, id)?;
        made.activity = activity
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .map(str::to_string);
        made.area_id = match area.map(str::trim).filter(|a| !a.is_empty()) {
            Some(area) => Some(areas::area_for(&tx, area, &mut change)?),
            None => None,
        };
        made.color = color;
        made.target = target;
        upsert_project(&tx, &made)?;
        tx.commit()?;
        Ok((id, change))
    }

    /// Project `id`'s description, replaced; empty deletes it.
    pub fn set_project_description(&mut self, id: i64, text: &str) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut described = project(&tx, id)?;
        let text = Some(text.trim())
            .filter(|t| !t.is_empty())
            .map(str::to_string);
        if described.description == text {
            return Ok(change);
        }
        change.projects_before.push(described.clone());
        described.description = text;
        upsert_project(&tx, &described)?;
        tx.commit()?;
        Ok(change)
    }

    /// Project `id`'s target date set (none: no target).
    pub fn set_project_target(
        &mut self,
        id: i64,
        target: Option<NaiveDate>,
    ) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut aimed = project(&tx, id)?;
        if aimed.target == target {
            return Ok(change);
        }
        change.projects_before.push(aimed.clone());
        aimed.target = target;
        upsert_project(&tx, &aimed)?;
        tx.commit()?;
        Ok(change)
    }

    /// Project `id`'s colour set (none: back to none).
    pub fn set_project_color(
        &mut self,
        id: i64,
        color: Option<ProjectColor>,
    ) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut colored = project(&tx, id)?;
        if colored.color == color {
            return Ok(change);
        }
        change.projects_before.push(colored.clone());
        colored.color = color;
        upsert_project(&tx, &colored)?;
        tx.commit()?;
        Ok(change)
    }

    pub fn edit_project(
        &mut self,
        id: i64,
        name: &str,
        activity: Option<&str>,
        area: Option<&str>,
        color: Option<ProjectColor>,
        target: Option<NaiveDate>,
    ) -> Result<Change, DbError> {
        let name = name.trim();
        if name.is_empty() {
            return invalid("A project needs a name.");
        }
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        if let Some(other) = project_named(&tx, name)?
            && other.id != id
        {
            return invalid(format!("There's already a project named {}.", other.name));
        }
        let mut renamed = project(&tx, id)?;
        let activity = activity.map(str::trim).filter(|a| !a.is_empty());
        let area = match area.map(str::trim).filter(|a| !a.is_empty()) {
            Some(area) => Some(areas::area_for(&tx, area, &mut change)?),
            None => None,
        };
        if renamed.name == name
            && renamed.activity.as_deref() == activity
            && renamed.area_id == area
            && renamed.color == color
            && renamed.target == target
        {
            return Ok(change);
        }
        change.projects_before.push(renamed.clone());
        renamed.name = name.to_string();
        renamed.activity = activity.map(str::to_string);
        renamed.area_id = area;
        renamed.color = color;
        renamed.target = target;
        upsert_project(&tx, &renamed)?;
        tx.commit()?;
        Ok(change)
    }

    /// Archiving hides a project and its tasks from the views; nothing is
    /// deleted.
    pub fn set_archived(&mut self, id: i64, archived: bool) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut changed = project(&tx, id)?;
        if changed.archived_at.is_some() == archived {
            return Ok(change);
        }
        change.projects_before.push(changed.clone());
        changed.archived_at = archived.then(now);
        upsert_project(&tx, &changed)?;
        tx.commit()?;
        Ok(change)
    }

    /// Puts project `id` in area `area` (`None`: none), as `order` has
    /// that area's projects, it among them: positions 1, 2, … Only what
    /// changes is written.
    pub fn place_project(
        &mut self,
        id: i64,
        area: Option<i64>,
        order: &[i64],
    ) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        for (i, &other) in order.iter().enumerate() {
            let mut placed = project(&tx, other)?;
            let position = i as i64 + 1;
            let in_area = if other == id { area } else { placed.area_id };
            if (placed.position, placed.area_id) == (position, in_area) {
                continue;
            }
            change.projects_before.push(placed.clone());
            placed.position = position;
            placed.area_id = in_area;
            upsert_project(&tx, &placed)?;
        }
        tx.commit()?;
        Ok(change)
    }

    /// Deletes a project; its tasks stay, without a project. Not when
    /// time is tracked on its tasks: the time would lose its project.
    pub fn delete_project(&mut self, id: i64) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let deleted = project(&tx, id)?;
        let tracked: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM sessions JOIN tasks ON tasks.id = sessions.task_id
                WHERE tasks.project_id = ?1)",
            [id],
            |row| row.get(0),
        )?;
        if tracked {
            return invalid(format!(
                "{} has time tracked on it; archive it (z) instead.",
                deleted.name
            ));
        }
        change.projects_before.push(deleted);
        // Its sections go with it (and its tasks out of them).
        change.sections_before = sections::of_project(&tx, id)?;
        let mut stmt = tx.prepare(&format!(
            "SELECT {TASK_COLUMNS} FROM tasks WHERE project_id = ?1 ORDER BY id"
        ))?;
        change.tasks_before = stmt.query_map([id], read_task)?.collect::<Result<_, _>>()?;
        drop(stmt);
        // Its notes go with it.
        change.notes_before = notes_on(&tx, "project_id", id)?;
        tx.execute("DELETE FROM projects WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(change)
    }

    /// Every session, oldest first.
    pub fn sessions(&self) -> Result<Vec<Session>, DbError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {SESSION_COLUMNS} FROM sessions ORDER BY started_at, id"
        ))?;
        let rows = stmt.query_map([], read_session)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Starts work on task `id` at `now`, ending what runs, and marks the
    /// task doing. The session's activity is the task's, else its
    /// parent's, else its project's.
    pub fn start_work(&mut self, id: i64, now: DateTime<Utc>) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut on = task(&tx, id)?;
        if on.status.is_closed() {
            return invalid(format!(
                "{} is {}; x reopens it.",
                on.title,
                on.status.label()
            ));
        }
        let parent = on.parent_id.map(|p| task(&tx, p)).transpose()?;
        let project = match parent.as_ref().map_or(on.project_id, |p| p.project_id) {
            Some(p) => Some(project(&tx, p)?),
            None => None,
        };
        let activity = on
            .activity
            .clone()
            .or_else(|| parent.and_then(|p| p.activity))
            .or_else(|| project.and_then(|p| p.activity));
        end_running(&tx, now, &mut change)?;
        let session = Session {
            id: 0,
            started_at: now,
            ended_at: None,
            task_id: Some(id),
            activity,
            detour: None,
            focus: None,
        };
        change.created_sessions.push(insert_session(&tx, &session)?);
        if on.status == Status::Todo {
            change.tasks_before.push(on.clone());
            on.status = Status::Doing;
            upsert_task(&tx, &on)?;
        }
        tx.commit()?;
        Ok(change)
    }

    /// Steps away from what runs into `detour`. Nothing changes when it's
    /// that detour already; an interruption needs something to interrupt.
    pub fn start_detour(&mut self, detour: Detour, now: DateTime<Utc>) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let current = running(&tx)?;
        if current.as_ref().is_some_and(|s| s.detour == Some(detour)) {
            return Ok(change);
        }
        if detour == Detour::Interruption && current.is_none() {
            return invalid("Nothing is being worked on to step away from.");
        }
        end_running(&tx, now, &mut change)?;
        let session = Session {
            id: 0,
            started_at: now,
            ended_at: None,
            task_id: None,
            activity: None,
            detour: Some(detour),
            focus: None,
        };
        change.created_sessions.push(insert_session(&tx, &session)?);
        tx.commit()?;
        Ok(change)
    }

    /// Ends the running session at `now`.
    pub fn stop(&mut self, now: DateTime<Utc>) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        if !end_running(&tx, now, &mut change)? {
            return invalid("Nothing is being worked on.");
        }
        tx.commit()?;
        Ok(change)
    }

    /// Time away from the running work, from `since` to `back`, told
    /// after coming back: a detour (`as_detour`), with work going on
    /// from `back`; or, with none, the work stopped at `since`.
    pub fn count_away(
        &mut self,
        since: DateTime<Utc>,
        back: DateTime<Utc>,
        as_detour: Option<Detour>,
    ) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let Some(current) = running(&tx)?.filter(|s| s.task_id.is_some()) else {
            return invalid("Nothing is being worked on.");
        };
        let since = since.max(current.started_at);
        let back = back.max(since);
        end_running(&tx, since, &mut change)?;
        if let Some(detour) = as_detour {
            let away = Session {
                id: 0,
                started_at: since,
                ended_at: Some(back),
                task_id: None,
                activity: None,
                detour: Some(detour),
                focus: None,
            };
            change.created_sessions.push(insert_session(&tx, &away)?);
            let again = Session {
                id: 0,
                started_at: back,
                ended_at: None,
                ..current
            };
            change.created_sessions.push(insert_session(&tx, &again)?);
        }
        tx.commit()?;
        Ok(change)
    }

    /// Rates an ended session's focus, 1 to 5.
    pub fn set_focus(&mut self, id: i64, focus: u8) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut rated = session(&tx, id)?;
        if rated.ended_at.is_none() {
            return invalid("A session is rated once it ends.");
        }
        change.sessions_before.push(rated.clone());
        rated.focus = Some(focus);
        upsert_session(&tx, &rated)?;
        tx.commit()?;
        Ok(change)
    }

    /// Moves the running session's start by `minutes` (started late, or
    /// early), never past `now`. When it began as the one before ended (a
    /// switch), that one's end moves with it, keeping a minute; after a
    /// gap, the start stops at that end.
    pub fn shift_start(&mut self, minutes: i64, now: DateTime<Utc>) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let Some(mut current) = running(&tx)? else {
            return invalid("Nothing is being worked on.");
        };
        let before = tx
            .query_row(
                &format!(
                    "SELECT {SESSION_COLUMNS} FROM sessions WHERE id != ?1 AND started_at <= ?2
                     ORDER BY started_at DESC, id DESC LIMIT 1"
                ),
                params![current.id, stamp(current.started_at)],
                read_session,
            )
            .optional()?;
        let mut start = (current.started_at + TimeDelta::minutes(minutes)).min(now);
        let switched = before
            .as_ref()
            .is_some_and(|b| b.ended_at == Some(current.started_at));
        if let Some(mut before) = before {
            match switched {
                true => {
                    start = start.max(before.started_at + TimeDelta::minutes(1));
                    change.sessions_before.push(before.clone());
                    before.ended_at = Some(start);
                    upsert_session(&tx, &before)?;
                }
                false => start = start.max(before.ended_at.unwrap_or(start)),
            }
        }
        if start == current.started_at {
            return Ok(Change::default());
        }
        change.sessions_before.push(current.clone());
        current.started_at = start;
        upsert_session(&tx, &current)?;
        tx.commit()?;
        Ok(change)
    }

    /// Puts back what `change` touched and removes what it made. Sessions
    /// go first and come back last: they point at tasks.
    /// Undoes `change`, returning its inverse: what undoing that puts
    /// back is the db as it is now (redo).
    pub fn undo(&mut self, change: &Change) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let inverse = inverse(&tx, change)?;
        for id in &change.created_notes {
            tx.execute("DELETE FROM notes WHERE id = ?1", [id])?;
        }
        for id in &change.created_bookings {
            tx.execute("DELETE FROM bookings WHERE id = ?1", [id])?;
        }
        for id in &change.created_sessions {
            tx.execute("DELETE FROM sessions WHERE id = ?1", [id])?;
        }
        for id in &change.created_tasks {
            tx.execute("DELETE FROM tasks WHERE id = ?1", [id])?;
        }
        // Before the projects, which point at them.
        areas::restore(&tx, change)?;
        for project in &change.projects_before {
            upsert_project(&tx, project)?;
        }
        // Before the tasks, which point at them.
        sections::restore(&tx, change)?;
        // Parents before their subtasks, which point at them; not the ones
        // the change made (a task made then started).
        let mut tasks = change
            .tasks_before
            .iter()
            .filter(|t| !change.created_tasks.contains(&t.id))
            .collect::<Vec<_>>();
        tasks.sort_by_key(|t| t.parent_id.is_some());
        for task in tasks {
            upsert_task(&tx, task)?;
        }
        // The one that ran before last, so it's the one running after.
        let mut sessions = change
            .sessions_before
            .iter()
            .filter(|s| !change.created_sessions.contains(&s.id))
            .collect::<Vec<_>>();
        sessions.sort_by_key(|s| s.ended_at.is_none());
        for session in sessions {
            upsert_session(&tx, session)?;
        }
        for note in change
            .notes_before
            .iter()
            .filter(|n| !change.created_notes.contains(&n.id))
        {
            upsert_note(&tx, note)?;
        }
        for booking in change
            .bookings_before
            .iter()
            .filter(|b| !change.created_bookings.contains(&b.id))
        {
            upsert_booking(&tx, booking)?;
        }
        dailies::undo(&tx, change)?;
        // After the tasks that pointed at them are put back.
        sections::remove_created(&tx, change)?;
        areas::remove_created(&tx, change)?;
        for id in &change.created_projects {
            tx.execute("DELETE FROM projects WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(inverse)
    }
}

/// Row `id` of `table` as it is now, if it's there.
fn current<T>(
    conn: &Connection,
    columns: &str,
    table: &str,
    id: i64,
    read: fn(&Row) -> rusqlite::Result<T>,
) -> Result<Option<T>, DbError> {
    Ok(conn
        .query_row(
            &format!("SELECT {columns} FROM {table} WHERE id = ?1"),
            [id],
            read,
        )
        .optional()?)
}

/// What undoing `change` takes away, kept as a change of its own: every
/// row it touched as it is now (to put back), or, gone now, by id (to
/// take away again). Undoing this inverse is redoing `change`.
fn inverse(conn: &Connection, change: &Change) -> Result<Change, DbError> {
    let mut inv = Change::default();
    // The ids a table's rows were touched by: made, or changed.
    fn touched(created: &[i64], before: impl Iterator<Item = i64>) -> Vec<i64> {
        let mut ids = created.iter().copied().chain(before).collect::<Vec<_>>();
        ids.sort_unstable();
        ids.dedup();
        ids
    }
    macro_rules! table {
        ($before:ident, $created:ident, $columns:expr, $table:literal, $read:expr) => {
            let ids = touched(&change.$created, change.$before.iter().map(|r| r.id));
            for id in ids {
                match current(conn, $columns, $table, id, $read)? {
                    Some(row) => inv.$before.push(row),
                    None => inv.$created.push(id),
                }
            }
        };
    }
    table!(
        projects_before,
        created_projects,
        PROJECT_COLUMNS,
        "projects",
        read_project
    );
    table!(
        tasks_before,
        created_tasks,
        TASK_COLUMNS,
        "tasks",
        read_task
    );
    table!(
        sessions_before,
        created_sessions,
        SESSION_COLUMNS,
        "sessions",
        read_session
    );
    table!(
        notes_before,
        created_notes,
        NOTE_COLUMNS,
        "notes",
        read_note
    );
    table!(
        bookings_before,
        created_bookings,
        BOOKING_COLUMNS,
        "bookings",
        read_booking
    );
    table!(
        sections_before,
        created_sections,
        sections::SECTION_COLUMNS,
        "sections",
        sections::read_section
    );
    table!(
        areas_before,
        created_areas,
        areas::AREA_COLUMNS,
        "areas",
        areas::read_area
    );
    table!(
        dailies_before,
        created_dailies,
        dailies::DAILY_COLUMNS,
        "dailies",
        dailies::read_daily
    );
    // Ratings: each one touched as it is now (none, removed); a daily
    // the change made, its ratings now, put back with it.
    let rating_now = |daily_id: i64, day: NaiveDate| -> Result<Rating, DbError> {
        let rating: Option<u8> = conn
            .query_row(
                "SELECT rating FROM daily_ratings WHERE daily_id = ?1 AND day = ?2",
                params![daily_id, day.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(Rating {
            daily_id,
            day,
            rating,
        })
    };
    for r in &change.ratings_before {
        inv.ratings_before.push(rating_now(r.daily_id, r.day)?);
    }
    for &id in &change.created_dailies {
        let mut stmt = conn.prepare("SELECT day FROM daily_ratings WHERE daily_id = ?1")?;
        let days = stmt
            .query_map([id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for day in days.iter().filter_map(|d| d.parse().ok()) {
            inv.ratings_before.push(rating_now(id, day)?);
        }
    }
    Ok(inv)
}

fn migrate(conn: &mut Connection) -> Result<(), DbError> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version > MIGRATIONS.len() as i64 {
        return Err(DbError::TooNew(version));
    }
    for (done, step) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        // user_version is written with the step, so a step that fails
        // leaves the db as it was, to run again on the next open.
        let tx = conn.transaction()?;
        tx.execute_batch(step)?;
        tx.pragma_update(None, "user_version", done as i64 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

/// Sets `task`'s quick-add fields from `draft`, all but its bookings
/// (`book_from_today`, once it has an id). A subtask is always in its
/// parent's project and can't repeat.
fn apply_draft(
    conn: &Connection,
    task: &mut Task,
    draft: &Draft,
    parent: Option<&Task>,
    today: NaiveDate,
    change: &mut Change,
) -> Result<(), DbError> {
    let title = draft.title.trim();
    if title.is_empty() {
        return invalid("A task needs a title.");
    }
    task.project_id = match parent {
        Some(parent) => {
            if draft.project.is_some() {
                return invalid("A subtask is always in its task's project.");
            }
            if draft.repeat.is_some() {
                return invalid("A subtask can't repeat; its task can.");
            }
            parent.project_id
        }
        None => draft
            .project
            .as_deref()
            .map(|name| project_for(conn, name, change))
            .transpose()?,
    };
    let placed = (task.project_id, task.section_id);
    task.section_id = match (parent, task.project_id, draft.section.as_deref()) {
        (Some(_), _, Some(_)) => return invalid("A subtask is always in its task's section."),
        (Some(_), _, None) | (None, _, None) => None,
        (None, None, Some(_)) => {
            return invalid("Only a project has sections: p:project/section.");
        }
        (None, Some(project), Some(name)) => {
            Some(sections::section_for(conn, project, name, change)?)
        }
    };
    // Somewhere new: last there.
    if task.id != 0 && (task.project_id, task.section_id) != placed {
        task.position = next_position(conn)?;
    }
    task.title = title.to_string();
    if draft.due_time.is_some() && draft.due.is_none() {
        return invalid("A due time needs a day: due:fri 17:00.");
    }
    task.due = draft.due;
    task.due_time = draft.due_time;
    task.estimate_minutes = draft.estimate_minutes;
    task.repeat = draft.repeat;
    task.activity = draft.activity.clone();
    let _ = today;
    Ok(())
}

/// Replaces `task`'s bookings from today on with `slots`; earlier ones are
/// history and stay. A repeating task with no day at all is booked on the
/// rule's first day from today.
fn book_from_today(
    conn: &Connection,
    task: &Task,
    slots: &[Slot],
    today: NaiveDate,
    change: &mut Change,
) -> Result<(), DbError> {
    let mut slots = slots.to_vec();
    if let Some(rule) = task.repeat
        && slots.is_empty()
        && task.due.is_none()
    {
        slots.push(Slot {
            day: rule.first_from(today),
            start: None,
            minutes: NO_LENGTH,
        });
    }
    let current = bookings_of(conn, task.id)?
        .into_iter()
        .filter(|b| b.day >= today)
        .collect::<Vec<_>>();
    // The same bookings again change nothing (nothing to undo).
    let same =
        current.len() == slots.len() && current.iter().zip(&slots).all(|(b, s)| b.slot() == *s);
    if same {
        return Ok(());
    }
    for booking in current {
        conn.execute("DELETE FROM bookings WHERE id = ?1", [booking.id])?;
        change.bookings_before.push(booking);
    }
    for slot in slots {
        change
            .created_bookings
            .push(insert_booking(conn, task.id, slot)?);
    }
    Ok(())
}

/// The project named `name` (any case), created when there's none, and
/// unarchived when it's archived.
fn project_for(conn: &Connection, name: &str, change: &mut Change) -> Result<i64, DbError> {
    let name = name.trim();
    if name.is_empty() {
        return invalid("A project needs a name.");
    }
    match project_named(conn, name)? {
        Some(mut found) => {
            if found.archived_at.is_some() {
                change.projects_before.push(found.clone());
                found.archived_at = None;
                upsert_project(conn, &found)?;
            }
            Ok(found.id)
        }
        None => {
            conn.execute(
                "INSERT INTO projects (name, created_at, position)
                 VALUES (?1, ?2, (SELECT COALESCE(MAX(position), 0) + 1 FROM projects))",
                params![name, stamp(now())],
            )?;
            let id = conn.last_insert_rowid();
            change.created_projects.push(id);
            Ok(id)
        }
    }
}

fn task(conn: &Connection, id: i64) -> Result<Task, DbError> {
    conn.query_row(
        &format!("SELECT {TASK_COLUMNS} FROM tasks WHERE id = ?1"),
        [id],
        read_task,
    )
    .optional()?
    .map_or_else(|| invalid(format!("There's no task #{id}.")), Ok)
}

fn subtasks(conn: &Connection, id: i64) -> Result<Vec<Task>, DbError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {TASK_COLUMNS} FROM tasks WHERE parent_id = ?1 ORDER BY id"
    ))?;
    let rows = stmt.query_map([id], read_task)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn project(conn: &Connection, id: i64) -> Result<Project, DbError> {
    conn.query_row(
        &format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE id = ?1"),
        [id],
        read_project,
    )
    .optional()?
    .map_or_else(|| invalid(format!("There's no project #{id}.")), Ok)
}

fn project_named(conn: &Connection, name: &str) -> Result<Option<Project>, DbError> {
    Ok(conn
        .query_row(
            &format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE name = ?1"),
            [name],
            read_project,
        )
        .optional()?)
}

/// Inserts `task` as a new row (its `id` is ignored) and returns the id.
fn insert_task(conn: &Connection, task: &Task) -> Result<i64, DbError> {
    conn.execute(
        "INSERT INTO tasks (title, project_id, parent_id, status, due, due_time,
                            estimate_minutes, repeat, created_at, done_at, series_id, activity,
                            section_id, position, description)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            task.title,
            task.project_id,
            task.parent_id,
            task.status.as_str(),
            task.due.map(|d| d.to_string()),
            task.due_time.map(|t| t.format("%H:%M").to_string()),
            task.estimate_minutes,
            task.repeat.map(|r| r.to_string()),
            stamp(task.created_at),
            task.done_at.map(stamp),
            task.series_id,
            task.activity,
            task.section_id,
            task.position,
            task.description,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Writes `task` under its id, as a new row or over the one there. An
/// upsert rather than `INSERT OR REPLACE`, which deletes the old row first
/// and would take its subtasks with it.
fn upsert_task(conn: &Connection, task: &Task) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO tasks (id, title, project_id, parent_id, status, due, due_time,
                            estimate_minutes, repeat, created_at, done_at, series_id, activity,
                            section_id, position, description)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
         ON CONFLICT(id) DO UPDATE SET
            title = excluded.title, project_id = excluded.project_id,
            parent_id = excluded.parent_id,
            status = excluded.status, due = excluded.due, due_time = excluded.due_time,
            estimate_minutes = excluded.estimate_minutes, repeat = excluded.repeat,
            created_at = excluded.created_at, done_at = excluded.done_at,
            series_id = excluded.series_id, activity = excluded.activity,
            section_id = excluded.section_id, position = excluded.position,
            description = excluded.description",
        params![
            task.id,
            task.title,
            task.project_id,
            task.parent_id,
            task.status.as_str(),
            task.due.map(|d| d.to_string()),
            task.due_time.map(|t| t.format("%H:%M").to_string()),
            task.estimate_minutes,
            task.repeat.map(|r| r.to_string()),
            stamp(task.created_at),
            task.done_at.map(stamp),
            task.series_id,
            task.activity,
            task.section_id,
            task.position,
            task.description,
        ],
    )?;
    Ok(())
}

fn upsert_project(conn: &Connection, project: &Project) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO projects
            (id, name, description, created_at, archived_at, activity, area_id, position,
             color, target)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name, description = excluded.description,
            created_at = excluded.created_at, archived_at = excluded.archived_at,
            activity = excluded.activity, area_id = excluded.area_id,
            position = excluded.position, color = excluded.color, target = excluded.target",
        params![
            project.id,
            project.name,
            project.description,
            stamp(project.created_at),
            project.archived_at.map(stamp),
            project.activity,
            project.area_id,
            project.position,
            project.color.map(ProjectColor::as_str),
            project.target.map(|d| d.to_string()),
        ],
    )?;
    Ok(())
}

/// The running session, if any.
fn running(conn: &Connection) -> Result<Option<Session>, DbError> {
    Ok(conn
        .query_row(
            &format!("SELECT {SESSION_COLUMNS} FROM sessions WHERE ended_at IS NULL"),
            [],
            read_session,
        )
        .optional()?)
}

/// Ends the running session at `now`; false when none runs.
fn end_running(
    conn: &Connection,
    now: DateTime<Utc>,
    change: &mut Change,
) -> Result<bool, DbError> {
    let Some(mut current) = running(conn)? else {
        return Ok(false);
    };
    change.sessions_before.push(current.clone());
    current.ended_at = Some(now.max(current.started_at));
    upsert_session(conn, &current)?;
    Ok(true)
}

fn session(conn: &Connection, id: i64) -> Result<Session, DbError> {
    conn.query_row(
        &format!("SELECT {SESSION_COLUMNS} FROM sessions WHERE id = ?1"),
        [id],
        read_session,
    )
    .optional()?
    .map_or_else(|| invalid(format!("There's no session #{id}.")), Ok)
}

fn insert_session(conn: &Connection, session: &Session) -> Result<i64, DbError> {
    conn.execute(
        "INSERT INTO sessions (started_at, ended_at, task_id, activity, detour, focus)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            stamp(session.started_at),
            session.ended_at.map(stamp),
            session.task_id,
            session.activity,
            session.detour.map(Detour::as_str),
            session.focus,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

fn upsert_session(conn: &Connection, session: &Session) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO sessions (id, started_at, ended_at, task_id, activity, detour, focus)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET
            started_at = excluded.started_at, ended_at = excluded.ended_at,
            task_id = excluded.task_id, activity = excluded.activity,
            detour = excluded.detour, focus = excluded.focus",
        params![
            session.id,
            stamp(session.started_at),
            session.ended_at.map(stamp),
            session.task_id,
            session.activity,
            session.detour.map(Detour::as_str),
            session.focus,
        ],
    )?;
    Ok(())
}

fn read_session(row: &Row) -> rusqlite::Result<Session> {
    Ok(Session {
        id: row.get(0)?,
        started_at: parsed(row, 1, parse_stamp)?,
        ended_at: optional(row, 2, parse_stamp)?,
        task_id: row.get(3)?,
        activity: row.get(4)?,
        detour: optional(row, 5, Detour::parse)?,
        focus: row.get(6)?,
    })
}

fn bookings_of(conn: &Connection, task_id: i64) -> Result<Vec<Booking>, DbError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {BOOKING_COLUMNS} FROM bookings WHERE task_id = ?1
         ORDER BY day, start IS NULL, start, id"
    ))?;
    let rows = stmt.query_map([task_id], read_booking)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn insert_booking(conn: &Connection, task_id: i64, slot: Slot) -> Result<i64, DbError> {
    conn.execute(
        "INSERT INTO bookings (task_id, day, start, minutes) VALUES (?1, ?2, ?3, ?4)",
        params![
            task_id,
            slot.day.to_string(),
            slot.start.map(|t| t.format("%H:%M").to_string()),
            slot.minutes
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

fn upsert_booking(conn: &Connection, booking: &Booking) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO bookings (id, task_id, day, start, minutes, dismissed)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET
            task_id = excluded.task_id, day = excluded.day, start = excluded.start,
            minutes = excluded.minutes, dismissed = excluded.dismissed",
        params![
            booking.id,
            booking.task_id,
            booking.day.to_string(),
            booking.start.map(|t| t.format("%H:%M").to_string()),
            booking.minutes,
            booking.dismissed,
        ],
    )?;
    Ok(())
}

fn read_booking(row: &Row) -> rusqlite::Result<Booking> {
    Ok(Booking {
        id: row.get(0)?,
        task_id: row.get(1)?,
        day: parsed(row, 2, |s| s.parse().ok())?,
        start: optional(row, 3, |s| {
            chrono::NaiveTime::parse_from_str(s, "%H:%M").ok()
        })?,
        minutes: row.get(4)?,
        dismissed: row.get(5)?,
    })
}

/// The notes whose `column` (`project_id`, `area_id`) is `id`.
pub(super) fn notes_on(conn: &Connection, column: &str, id: i64) -> Result<Vec<Note>, DbError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {NOTE_COLUMNS} FROM notes WHERE {column} = ?1 ORDER BY id"
    ))?;
    let notes = stmt.query_map([id], read_note)?.collect::<Result<_, _>>()?;
    Ok(notes)
}

fn note(conn: &Connection, id: i64) -> Result<Note, DbError> {
    conn.query_row(
        &format!("SELECT {NOTE_COLUMNS} FROM notes WHERE id = ?1"),
        [id],
        read_note,
    )
    .optional()?
    .map_or_else(|| invalid(format!("There's no note #{id}.")), Ok)
}

fn upsert_note(conn: &Connection, note: &Note) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO notes (id, task_id, project_id, area_id, created_at, text)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET
            task_id = excluded.task_id, project_id = excluded.project_id,
            area_id = excluded.area_id, created_at = excluded.created_at, text = excluded.text",
        params![
            note.id,
            note.task_id(),
            note_project(note),
            note_area(note),
            stamp(note.created_at),
            note.text
        ],
    )?;
    Ok(())
}

fn note_project(note: &Note) -> Option<i64> {
    match note.on {
        NoteOn::Project(id) => Some(id),
        _ => None,
    }
}

fn note_area(note: &Note) -> Option<i64> {
    match note.on {
        NoteOn::Area(id) => Some(id),
        _ => None,
    }
}

fn read_note(row: &Row) -> rusqlite::Result<Note> {
    let ids: [Option<i64>; 3] = [row.get(1)?, row.get(2)?, row.get(3)?];
    let on = match ids {
        [Some(id), _, _] => NoteOn::Task(id),
        [_, Some(id), _] => NoteOn::Project(id),
        [_, _, Some(id)] => NoteOn::Area(id),
        // The table's CHECK keeps one set.
        [None, None, None] => {
            return Err(rusqlite::Error::InvalidColumnType(
                1,
                "task_id".to_string(),
                rusqlite::types::Type::Null,
            ));
        }
    };
    Ok(Note {
        id: row.get(0)?,
        on,
        created_at: parsed(row, 4, parse_stamp)?,
        text: row.get(5)?,
    })
}

fn read_task(row: &Row) -> rusqlite::Result<Task> {
    Ok(Task {
        id: row.get(0)?,
        title: row.get(1)?,
        project_id: row.get(2)?,
        parent_id: row.get(3)?,
        status: parsed(row, 4, Status::parse)?,
        due: optional(row, 5, |s| s.parse().ok())?,
        due_time: optional(row, 6, |s| {
            chrono::NaiveTime::parse_from_str(s, "%H:%M").ok()
        })?,
        estimate_minutes: row.get(7)?,
        repeat: optional(row, 8, Repeat::parse)?,
        created_at: parsed(row, 9, parse_stamp)?,
        done_at: optional(row, 10, parse_stamp)?,
        series_id: row.get(11)?,
        activity: row.get(12)?,
        section_id: row.get(13)?,
        position: row.get(14)?,
        description: row.get(15)?,
    })
}

fn read_project(row: &Row) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        created_at: parsed(row, 3, parse_stamp)?,
        archived_at: optional(row, 4, parse_stamp)?,
        activity: row.get(5)?,
        area_id: row.get(6)?,
        position: row.get(7)?,
        color: row
            .get::<_, Option<String>>(8)?
            .and_then(|c| ProjectColor::parse(&c)),
        target: optional(row, 9, |s| s.parse().ok())?,
    })
}

/// A text column read with `parse`; text it can't read is an error, not
/// a silent default.
fn parsed<T>(row: &Row, idx: usize, parse: impl Fn(&str) -> Option<T>) -> rusqlite::Result<T> {
    let text: String = row.get(idx)?;
    parse(&text).ok_or_else(|| unreadable(idx, &text))
}

fn optional<T>(
    row: &Row,
    idx: usize,
    parse: impl Fn(&str) -> Option<T>,
) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = row.get(idx)?;
    text.map(|text| parse(&text).ok_or_else(|| unreadable(idx, &text)))
        .transpose()
}

fn unreadable(idx: usize, text: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        idx,
        Type::Text,
        format!("can't read {text:?}").into(),
    )
}

/// Now, to the second: what a stored timestamp keeps.
/// A position after every task's: last among any siblings.
fn next_position(conn: &Connection) -> Result<i64, DbError> {
    Ok(conn.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM tasks",
        [],
        |row| row.get(0),
    )?)
}

fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap_or_default()
}

/// RFC 3339 with an explicit '+00:00', as Jiary stores its times.
fn stamp(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Secs, false)
}

fn parse_stamp(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

mod areas;
mod dailies;
mod sections;

#[cfg(test)]
mod tests;
