//! The db: tasks and projects in one SQLite file (see DEVELOPMENT.md,
//! *Growing the schema* and *Syncing between machines*).
//!
//! Every change runs in one transaction and returns a [`Change`]: the rows
//! it touched as they were, and the ones it made, so `undo` can put them
//! back, ids included.

use std::path::Path;

use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::repeat::Repeat;
use crate::task::{Draft, Project, Status, Task};

/// The schema, one step per entry, each run once. `PRAGMA user_version`
/// records how many have run; a new feature is a new step at the end, and
/// a step never changes once released.
const MIGRATIONS: &[&str] = &[
    // 1: projects, and tasks with their subtasks and repeat rules.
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
        archived_at TEXT
    );
    CREATE TABLE tasks (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        title TEXT NOT NULL,
        project_id INTEGER REFERENCES projects(id) ON DELETE SET NULL,
        parent_id INTEGER REFERENCES tasks(id) ON DELETE CASCADE,
        notes TEXT,
        status TEXT NOT NULL DEFAULT 'todo'
            CHECK (status IN ('todo', 'doing', 'done', 'dropped')),
        due TEXT,
        scheduled TEXT,
        estimate_minutes INTEGER,
        repeat TEXT,
        created_at TEXT NOT NULL,
        done_at TEXT,
        series_id INTEGER
    );
    CREATE INDEX tasks_project ON tasks(project_id);
    CREATE INDEX tasks_parent ON tasks(parent_id);
    CREATE INDEX tasks_series ON tasks(series_id);",
];

const TASK_COLUMNS: &str = "id, title, project_id, parent_id, notes, status, due, scheduled, \
                            estimate_minutes, repeat, created_at, done_at, series_id";
const PROJECT_COLUMNS: &str = "id, name, notes, created_at, archived_at";

/// How long a statement waits for another connection's write before
/// failing.
const BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

pub struct Db {
    conn: Connection,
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
    created_projects: Vec<i64>,
    created_tasks: Vec<i64>,
}

impl Change {
    /// Nothing changed (say, a task set to the status it had).
    pub fn is_empty(&self) -> bool {
        *self == Change::default()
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
        migrate(&mut conn)?;
        Ok(Self { conn })
    }

    /// All projects, archived ones too, by name.
    pub fn projects(&self) -> Result<Vec<Project>, DbError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {PROJECT_COLUMNS} FROM projects ORDER BY name COLLATE NOCASE, id"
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
            parent_id: parent.as_ref().map(|p| p.id),
            notes: None,
            status: Status::Todo,
            due: None,
            scheduled: None,
            estimate_minutes: None,
            repeat: None,
            created_at: now(),
            done_at: None,
            series_id: None,
        };
        apply_draft(&tx, &mut new, draft, parent.as_ref(), today, &mut change)?;
        let id = insert_task(&tx, &new)?;
        change.created_tasks.push(id);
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
            let anchor = before.scheduled.or(before.due).unwrap_or(today);
            let shift = rule.roll(anchor, today) - anchor;
            let moved = |day: Option<NaiveDate>| {
                day.map(|d| d.checked_add_signed(shift).unwrap_or(NaiveDate::MAX))
            };
            // Without either day (only from a db edited by hand), the
            // next one is scheduled.
            let scheduled = before.scheduled.or(before.due.is_none().then_some(anchor));
            let next = Task {
                status: Status::Todo,
                scheduled: moved(scheduled),
                due: moved(before.due),
                created_at: now(),
                done_at: None,
                series_id: changed.series_id,
                ..before.clone()
            };
            let next_id = insert_task(&tx, &next)?;
            change.created_tasks.push(next_id);
            // Each subtask is a series of its own, so time on one step of a
            // checklist adds up across occurrences too.
            for mut sub in subtasks(&tx, id)? {
                if sub.series_id.is_none() {
                    change.tasks_before.push(sub.clone());
                    sub.series_id = Some(sub.id);
                    upsert_task(&tx, &sub)?;
                }
                let copy = Task {
                    parent_id: Some(next_id),
                    status: Status::Todo,
                    scheduled: moved(sub.scheduled),
                    due: moved(sub.due),
                    created_at: now(),
                    done_at: None,
                    series_id: sub.series_id,
                    ..sub
                };
                change.created_tasks.push(insert_task(&tx, &copy)?);
            }
        }
        upsert_task(&tx, &changed)?;
        tx.commit()?;
        Ok(change)
    }

    /// Sets a task's notes; blank clears them.
    pub fn set_notes(&mut self, id: i64, notes: &str) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut changed = task(&tx, id)?;
        let notes = Some(notes.trim())
            .filter(|n| !n.is_empty())
            .map(str::to_string);
        if changed.notes == notes {
            return Ok(change);
        }
        change.tasks_before.push(changed.clone());
        changed.notes = notes;
        upsert_task(&tx, &changed)?;
        tx.commit()?;
        Ok(change)
    }

    /// Deletes a task and its subtasks.
    pub fn delete_task(&mut self, id: i64) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        change.tasks_before.push(task(&tx, id)?);
        change.tasks_before.extend(subtasks(&tx, id)?);
        tx.execute("DELETE FROM tasks WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(change)
    }

    pub fn rename_project(&mut self, id: i64, name: &str) -> Result<Change, DbError> {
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
        change.projects_before.push(renamed.clone());
        renamed.name = name.to_string();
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

    /// Deletes a project; its tasks stay, without a project.
    pub fn delete_project(&mut self, id: i64) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        change.projects_before.push(project(&tx, id)?);
        let mut stmt = tx.prepare(&format!(
            "SELECT {TASK_COLUMNS} FROM tasks WHERE project_id = ?1 ORDER BY id"
        ))?;
        change.tasks_before = stmt.query_map([id], read_task)?.collect::<Result<_, _>>()?;
        drop(stmt);
        tx.execute("DELETE FROM projects WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(change)
    }

    /// Puts back what `change` touched and removes what it made.
    pub fn undo(&mut self, change: &Change) -> Result<(), DbError> {
        let tx = self.conn.transaction()?;
        for id in &change.created_tasks {
            tx.execute("DELETE FROM tasks WHERE id = ?1", [id])?;
        }
        for project in &change.projects_before {
            upsert_project(&tx, project)?;
        }
        // Parents before their subtasks, which point at them.
        let mut tasks = change.tasks_before.iter().collect::<Vec<_>>();
        tasks.sort_by_key(|t| t.parent_id.is_some());
        for task in tasks {
            upsert_task(&tx, task)?;
        }
        for id in &change.created_projects {
            tx.execute("DELETE FROM projects WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }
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

/// Sets `task`'s quick-add fields from `draft`. A subtask is always in its
/// parent's project and can't repeat; a repeating task without a day is
/// scheduled for the rule's first day from today.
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
    task.title = title.to_string();
    task.due = draft.due;
    task.scheduled = draft.scheduled;
    task.estimate_minutes = draft.estimate_minutes;
    task.repeat = draft.repeat;
    if let Some(rule) = draft.repeat
        && task.scheduled.is_none()
        && task.due.is_none()
    {
        task.scheduled = Some(rule.first_from(today));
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
                "INSERT INTO projects (name, created_at) VALUES (?1, ?2)",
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
        "INSERT INTO tasks (title, project_id, parent_id, notes, status, due, scheduled,
                            estimate_minutes, repeat, created_at, done_at, series_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            task.title,
            task.project_id,
            task.parent_id,
            task.notes,
            task.status.as_str(),
            task.due.map(|d| d.to_string()),
            task.scheduled.map(|d| d.to_string()),
            task.estimate_minutes,
            task.repeat.map(|r| r.to_string()),
            stamp(task.created_at),
            task.done_at.map(stamp),
            task.series_id,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Writes `task` under its id, as a new row or over the one there. An
/// upsert rather than `INSERT OR REPLACE`, which deletes the old row first
/// and would take its subtasks with it.
fn upsert_task(conn: &Connection, task: &Task) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO tasks (id, title, project_id, parent_id, notes, status, due, scheduled,
                            estimate_minutes, repeat, created_at, done_at, series_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(id) DO UPDATE SET
            title = excluded.title, project_id = excluded.project_id,
            parent_id = excluded.parent_id, notes = excluded.notes,
            status = excluded.status, due = excluded.due, scheduled = excluded.scheduled,
            estimate_minutes = excluded.estimate_minutes, repeat = excluded.repeat,
            created_at = excluded.created_at, done_at = excluded.done_at,
            series_id = excluded.series_id",
        params![
            task.id,
            task.title,
            task.project_id,
            task.parent_id,
            task.notes,
            task.status.as_str(),
            task.due.map(|d| d.to_string()),
            task.scheduled.map(|d| d.to_string()),
            task.estimate_minutes,
            task.repeat.map(|r| r.to_string()),
            stamp(task.created_at),
            task.done_at.map(stamp),
            task.series_id,
        ],
    )?;
    Ok(())
}

fn upsert_project(conn: &Connection, project: &Project) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO projects (id, name, notes, created_at, archived_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name, notes = excluded.notes,
            created_at = excluded.created_at, archived_at = excluded.archived_at",
        params![
            project.id,
            project.name,
            project.notes,
            stamp(project.created_at),
            project.archived_at.map(stamp),
        ],
    )?;
    Ok(())
}

fn read_task(row: &Row) -> rusqlite::Result<Task> {
    Ok(Task {
        id: row.get(0)?,
        title: row.get(1)?,
        project_id: row.get(2)?,
        parent_id: row.get(3)?,
        notes: row.get(4)?,
        status: parsed(row, 5, Status::parse)?,
        due: optional(row, 6, |s| s.parse().ok())?,
        scheduled: optional(row, 7, |s| s.parse().ok())?,
        estimate_minutes: row.get(8)?,
        repeat: optional(row, 9, Repeat::parse)?,
        created_at: parsed(row, 10, parse_stamp)?,
        done_at: optional(row, 11, parse_stamp)?,
        series_id: row.get(12)?,
    })
}

fn read_project(row: &Row) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        notes: row.get(2)?,
        created_at: parsed(row, 3, parse_stamp)?,
        archived_at: optional(row, 4, parse_stamp)?,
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

#[cfg(test)]
mod tests;
