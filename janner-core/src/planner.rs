//! The planner as a front end holds it: the db, everything in it loaded
//! for the views to read, the last change (for undo), and the day the
//! views read against. A front end makes changes through `db`, then hands
//! the `Change` to `record`; `catch_up` takes in what others (the CLI)
//! wrote meanwhile.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Local, NaiveDate, NaiveTime, TimeDelta, Utc};

use crate::dailies::Daily;
use crate::db::{Change, Db, DbError};
use crate::session::Session;
use crate::task::{Area, Booking, Note, NoteOn, Project, Section, Slot, Task};

/// Where the planner's time comes from: the system's clock, or (in
/// tests) a time set, so what depends on now doesn't depend on when the
/// tests run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Clock {
    #[default]
    System,
    At(DateTime<Utc>),
}

impl Clock {
    pub fn now(self) -> DateTime<Utc> {
        match self {
            Clock::System => Utc::now(),
            Clock::At(at) => at,
        }
    }
}

/// How many changes undo keeps: past them, the oldest go.
pub const UNDO_DEPTH: usize = 100;

pub struct Planner {
    /// Where changes are made; `record` each one after.
    pub db: Db,
    /// Every read of the time goes through it (`now`, `local_now`).
    clock: Clock,
    projects: Vec<Project>,
    /// By project and position.
    sections: Vec<Section>,
    /// In order.
    areas: Vec<Area>,
    tasks: Vec<Task>,
    sessions: Vec<Session>,
    notes: Vec<Note>,
    bookings: Vec<Booking>,
    /// All dailies, archived ones too, in order; and their ratings.
    dailies: Vec<Daily>,
    ratings: BTreeMap<(i64, NaiveDate), u8>,
    /// The meetings in the calendars read (calendar.rs): set by a front
    /// end from its copies, not kept in the db.
    events: Vec<crate::calendar::Event>,
    /// The day quick add's dates count from and the views read against;
    /// renewed on every reload.
    today: NaiveDate,
    /// `Db::data_version` as of the last reload, to see writes from
    /// outside.
    db_version: i64,
    /// The changes made here, newest last, each with what it said: `undo`
    /// takes them back one by one, newest first (`UNDO_DEPTH` at most).
    undo: Vec<(Change, String)>,
    /// What undo took back, newest last, to `redo`: each the undone
    /// change's inverse (`Db::undo`), with what the change said. A new
    /// change clears it.
    redo: Vec<(Change, String)>,
}

impl Planner {
    /// The planner in `db`, loaded.
    pub fn new(db: Db) -> Result<Self, DbError> {
        let mut planner = Self {
            db,
            clock: Clock::System,
            projects: Vec::new(),
            sections: Vec::new(),
            areas: Vec::new(),
            tasks: Vec::new(),
            sessions: Vec::new(),
            notes: Vec::new(),
            bookings: Vec::new(),
            dailies: Vec::new(),
            ratings: BTreeMap::new(),
            events: Vec::new(),
            today: Clock::System.now().with_timezone(&Local).date_naive(),
            db_version: 0,
            undo: Vec::new(),
            redo: Vec::new(),
        };
        planner.reload()?;
        Ok(planner)
    }

    /// The calendars' meetings, as a front end read them.
    pub fn set_events(&mut self, events: Vec<crate::calendar::Event>) {
        self.events = events;
    }

    /// The calendars' meetings on `day`: those timed with their minutes
    /// that day, then the all-day ones (minutes `None`).
    pub fn events_on(&self, day: NaiveDate) -> Vec<(&crate::calendar::Event, Option<(i64, i64)>)> {
        let mut on = self
            .events
            .iter()
            .filter_map(|e| e.minutes_on(day).map(|m| (e, Some(m))))
            .collect::<Vec<_>>();
        on.sort_by_key(|(_, m)| *m);
        on.extend(
            self.events
                .iter()
                .filter(|e| e.all_day_on(day))
                .map(|e| (e, None)),
        );
        on
    }

    /// The time, as the planner's clock has it.
    pub fn now(&self) -> DateTime<Utc> {
        self.clock.now()
    }

    /// The same, in local time: what day it is, what time of day.
    pub fn local_now(&self) -> DateTime<Local> {
        self.now().with_timezone(&Local)
    }

    /// Sets the clock (tests: a time; `today` follows), and reloads.
    pub fn set_clock(&mut self, clock: Clock) -> Result<(), DbError> {
        self.clock = clock;
        self.reload()
    }

    /// Copies everything from the db, and renews `today`.
    pub fn reload(&mut self) -> Result<(), DbError> {
        self.today = self.local_now().date_naive();
        self.db_version = self.db.data_version()?;
        self.projects = self.db.projects()?;
        self.sections = self.db.sections()?;
        self.areas = self.db.areas()?;
        self.tasks = self.db.tasks()?;
        self.sessions = self.db.sessions()?;
        self.notes = self.db.notes()?;
        self.bookings = self.db.bookings()?;
        self.dailies = self.db.dailies()?;
        self.ratings = self
            .db
            .daily_ratings()?
            .into_iter()
            .filter_map(|r| Some(((r.daily_id, r.day), r.rating?)))
            .collect();
        Ok(())
    }

    /// Reloads when something else (`janner add`, `janner note`) wrote to
    /// the db since the last reload, and forgets the last change: undoing
    /// it could put back rows written since. True when it reloaded. Cheap:
    /// a front end calls it on every tick.
    /// Past midnight it reloads too, so `today` is the new day for a
    /// Janner left open (the last change stays undoable then).
    pub fn catch_up(&mut self) -> Result<bool, DbError> {
        self.catch_up_on(self.local_now().date_naive())
    }

    /// `catch_up` with the date it is `day`.
    fn catch_up_on(&mut self, day: NaiveDate) -> Result<bool, DbError> {
        let written = self.db.data_version()? != self.db_version;
        if !written && day == self.today {
            return Ok(false);
        }
        if written {
            self.undo.clear();
            self.redo.clear();
        }
        self.reload()?;
        Ok(true)
    }

    /// After a change through `db`: kept for undo, and reloaded. False
    /// when nothing changed (nothing to undo then, nor to reload).
    pub fn record(&mut self, change: Change) -> Result<bool, DbError> {
        self.record_as(change, "")
    }

    /// `record`, keeping what the change said (`Finished x.`), so undoing
    /// it can say what it took back.
    pub fn record_as(&mut self, change: Change, said: &str) -> Result<bool, DbError> {
        if change.is_empty() {
            return Ok(false);
        }
        self.undo.push((change, said.to_string()));
        // A new change: what was undone stays undone.
        self.redo.clear();
        if self.undo.len() > UNDO_DEPTH {
            self.undo.remove(0);
        }
        self.reload()?;
        Ok(true)
    }

    /// As `record`, but undone together with the last change (a focus
    /// rating with the stop that asked for it).
    pub fn record_with_last(&mut self, change: Change) -> Result<(), DbError> {
        match self.undo.last_mut() {
            Some((undo, _)) => undo.absorb(change),
            None => self.undo.push((change, String::new())),
        }
        self.reload()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// What the change `undo` takes back next said, if it said anything.
    pub fn undo_said(&self) -> Option<&str> {
        self.undo
            .last()
            .map(|(_, said)| said.as_str())
            .filter(|said| !said.is_empty())
    }

    /// How many changes `undo` can still take back.
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    /// Undoes the newest change kept; false when there's none. On an
    /// error it's kept, to try again.
    pub fn undo(&mut self) -> Result<bool, DbError> {
        let Some((change, said)) = self.undo.pop() else {
            return Ok(false);
        };
        match self.db.undo(&change) {
            Ok(inverse) => self.redo.push((inverse, said)),
            Err(e) => {
                self.undo.push((change, said));
                return Err(e);
            }
        }
        self.reload()?;
        Ok(true)
    }

    /// What the change `redo` puts back next said, if it said anything.
    pub fn redo_said(&self) -> Option<&str> {
        self.redo
            .last()
            .map(|(_, said)| said.as_str())
            .filter(|said| !said.is_empty())
    }

    /// How many undone changes `redo` can still put back.
    pub fn redo_depth(&self) -> usize {
        self.redo.len()
    }

    /// Puts back the change undo took back last; false when there's none.
    /// It's undoable again. On an error it's kept, to try again.
    pub fn redo(&mut self) -> Result<bool, DbError> {
        let Some((inverse, said)) = self.redo.pop() else {
            return Ok(false);
        };
        match self.db.undo(&inverse) {
            Ok(change) => self.undo.push((change, said)),
            Err(e) => {
                self.redo.push((inverse, said));
                return Err(e);
            }
        }
        self.reload()?;
        Ok(true)
    }

    /// All projects, archived ones too, by name.
    pub fn projects(&self) -> &[Project] {
        &self.projects
    }

    /// All areas, in order.
    pub fn areas(&self) -> &[Area] {
        &self.areas
    }

    pub fn area(&self, id: Option<i64>) -> Option<&Area> {
        let id = id?;
        self.areas.iter().find(|a| a.id == id)
    }

    pub fn section(&self, id: Option<i64>) -> Option<&Section> {
        let id = id?;
        self.sections.iter().find(|s| s.id == id)
    }

    /// Project `project`'s sections, in order.
    /// Every project's sections, by position.
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    pub fn sections_of(&self, project: i64) -> impl Iterator<Item = &Section> {
        self.sections
            .iter()
            .filter(move |s| s.project_id == project)
    }

    /// Section `id`'s open top-level tasks.
    pub fn section_open(&self, id: i64) -> usize {
        self.tasks
            .iter()
            .filter(|t| t.section_id == Some(id) && t.parent_id.is_none())
            .filter(|t| !t.status.is_closed())
            .count()
    }

    /// Where a top-level task is, as `p:` takes it: `janner/docs`, or
    /// `janner`; `None` in the Inbox, and for a subtask (it's where its
    /// task is).
    pub fn place_name(&self, task: &Task) -> Option<String> {
        if task.parent_id.is_some() {
            return None;
        }
        let project = self.project(task.project_id)?;
        Some(match self.section(task.section_id) {
            Some(section) => format!("{}/{}", project.name, section.name),
            None => project.name.clone(),
        })
    }

    /// All tasks, by id.
    pub fn tasks(&self) -> &[Task] {
        &self.tasks
    }

    /// All sessions, by start.
    pub fn sessions(&self) -> &[Session] {
        &self.sessions
    }

    /// All notes, oldest first.
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// The dailies listed (not archived), in order.
    pub fn dailies(&self) -> impl Iterator<Item = &Daily> {
        self.dailies.iter().filter(|d| d.archived_at.is_none())
    }

    pub fn daily(&self, id: i64) -> Option<&Daily> {
        self.dailies.iter().find(|d| d.id == id)
    }

    /// Daily `id`'s rating on `day`, if it has one.
    pub fn daily_rating(&self, id: i64, day: NaiveDate) -> Option<u8> {
        self.ratings.get(&(id, day)).copied()
    }

    /// Daily `id`'s ratings over the `days` days up to `last`, oldest
    /// first, and their average (of the days rated).
    pub fn daily_history(
        &self,
        id: i64,
        last: NaiveDate,
        days: u64,
    ) -> (Vec<(NaiveDate, Option<u8>)>, Option<f64>) {
        let history = (0..days)
            .rev()
            .filter_map(|back| last.checked_sub_days(chrono::Days::new(back)))
            .map(|day| (day, self.daily_rating(id, day)))
            .collect::<Vec<_>>();
        // Days it happened: not those it was marked not done.
        let rated = history
            .iter()
            .filter_map(|(_, r)| *r)
            .filter(|&r| r != crate::dailies::NOT_DONE)
            .collect::<Vec<_>>();
        let average = (!rated.is_empty())
            .then(|| rated.iter().map(|&r| f64::from(r)).sum::<f64>() / rated.len() as f64);
        (history, average)
    }

    /// How many listed dailies `day` has no rating for.
    pub fn unrated(&self, day: NaiveDate) -> usize {
        self.dailies()
            .filter(|d| self.daily_rating(d.id, day).is_none())
            .count()
    }

    /// All bookings, by day and time.
    pub fn bookings(&self) -> &[Booking] {
        &self.bookings
    }

    pub fn today(&self) -> NaiveDate {
        self.today
    }

    /// Today's backup of the planner, unless there is one (backup.rs):
    /// for a Janner kept open past midnight. Whether it made one.
    pub fn backup_daily(&self) -> Result<bool, DbError> {
        self.db.backup_daily(self.local_now().date_naive())
    }

    pub fn task(&self, id: i64) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    /// Whether `task` counts in "N tasks open": open, and a task or a
    /// subtask whose task is closed (left open after it), as subtasks
    /// otherwise count with their task.
    pub fn counts_open(&self, task: &Task) -> bool {
        if task.status.is_closed() {
            return false;
        }
        match task.parent_id {
            None => true,
            Some(parent) => self.task(parent).is_none_or(|p| p.status.is_closed()),
        }
    }

    /// Whether `rows[index]` is a subtask drawn under its task: right
    /// after it (or its other subtasks), as a project's list has them, or
    /// after its task's dimmed row (`Row::Parent`) where it's listed on
    /// its own (on its day, under Missed…).
    pub fn nested(&self, rows: &[crate::views::Row], index: usize) -> bool {
        self.nested_under(rows, index).is_some()
    }

    /// What `rows[index]`, a subtask, is drawn under: `Some(true)` its
    /// task's row, `Some(false)` its task's dimmed one; `None` neither.
    fn nested_under(&self, rows: &[crate::views::Row], index: usize) -> Option<bool> {
        use crate::views::Row;
        let Some(Row::Task(id)) = rows.get(index) else {
            return None;
        };
        let parent = self.task(*id)?.parent_id?;
        rows[..index].iter().rev().find_map(|row| match row {
            Row::Task(t) if *t == parent => Some(Some(true)),
            Row::Parent(t) if *t == parent => Some(Some(false)),
            Row::Task(t) if self.task(*t).is_some_and(|t| t.parent_id == Some(parent)) => None,
            _ => Some(None),
        })?
    }

    /// The open tasks `rows` count in "N open": each listed as a task,
    /// and a subtask under a closed task (see `counts_open`); a subtask
    /// under its open task counts with it.
    pub fn open_listed(&self, rows: &[crate::views::Row]) -> Vec<&Task> {
        rows.iter()
            .enumerate()
            .filter_map(|(i, row)| match row {
                crate::views::Row::Task(id) => self.task(*id).map(|t| (i, t)),
                _ => None,
            })
            // A subtask under its task's dimmed row is listed on its own.
            .filter(|(i, t)| {
                !t.status.is_closed()
                    && (self.counts_open(t) || self.nested_under(rows, *i) != Some(true))
            })
            .map(|(_, t)| t)
            .collect()
    }

    /// `task`'s own, or its task's when it's a subtask: where it is.
    pub fn top_of<'a>(&'a self, task: &'a Task) -> &'a Task {
        task.parent_id.and_then(|p| self.task(p)).unwrap_or(task)
    }

    pub fn project(&self, id: Option<i64>) -> Option<&Project> {
        self.projects.iter().find(|p| Some(p.id) == id)
    }

    /// The running session, if any.
    pub fn running(&self) -> Option<&Session> {
        self.sessions.iter().find(|s| s.ended_at.is_none())
    }

    /// The task worked on last, which resuming goes back to.
    pub fn last_work_task(&self) -> Option<&Task> {
        let session = self.sessions.iter().rev().find(|s| s.task_id.is_some())?;
        self.task(session.task_id?)
    }

    /// A session as the strip and notices name it: its task's title, or
    /// its detour.
    pub fn session_name(&self, session: &Session) -> String {
        match (session.detour, session.task_id.and_then(|id| self.task(id))) {
            (Some(detour), _) => detour.name().to_string(),
            (None, Some(task)) => task.title.clone(),
            (None, None) => "work".to_string(),
        }
    }

    /// Time on task `id` and its subtasks, the running session's so far.
    pub fn spent(&self, id: i64, now: DateTime<Utc>) -> TimeDelta {
        let subtask = |task_id| self.task(task_id).is_some_and(|t| t.parent_id == Some(id));
        self.sessions
            .iter()
            .filter(|s| s.task_id.is_some_and(|t| t == id || subtask(t)))
            .map(|s| s.duration(now))
            .sum()
    }

    /// The sessions on task `id` and its subtasks, newest first: those
    /// `spent` adds up.
    pub fn task_sessions(&self, id: i64) -> Vec<&Session> {
        let subtask = |task_id| self.task(task_id).is_some_and(|t| t.parent_id == Some(id));
        self.sessions
            .iter()
            .rev()
            .filter(|s| s.task_id.is_some_and(|t| t == id || subtask(t)))
            .collect()
    }

    /// A session's subtask's title, when it's on a subtask of `id` rather
    /// than on `id` itself.
    pub fn session_subtask(&self, session: &Session, id: i64) -> Option<&str> {
        let on = session.task_id.filter(|&t| t != id)?;
        self.task(on).map(|t| t.title.as_str())
    }

    /// Task `id`'s notes, newest first.
    pub fn task_notes(&self, id: i64) -> impl Iterator<Item = &Note> {
        self.notes
            .iter()
            .rev()
            .filter(move |n| n.on == NoteOn::Task(id))
    }

    /// The description of what `on` is (a task, a project, an area), as
    /// it's edited: empty when it has none.
    pub fn description_of(&self, on: NoteOn) -> String {
        match on {
            NoteOn::Task(id) => self.task(id).and_then(|t| t.description.clone()),
            NoteOn::Project(id) => self.project(Some(id)).and_then(|p| p.description.clone()),
            NoteOn::Area(id) => self.area(Some(id)).and_then(|a| a.description.clone()),
        }
        .unwrap_or_default()
    }

    /// The notes on `on` (a project, an area), newest first.
    pub fn notes_on(&self, on: NoteOn) -> impl Iterator<Item = &Note> {
        self.notes.iter().rev().filter(move |n| n.on == on)
    }

    /// Task `id`'s bookings, by day and time.
    pub fn bookings_of(&self, id: i64) -> impl Iterator<Item = &Booking> {
        self.bookings.iter().filter(move |b| b.task_id == id)
    }

    /// The open tasks booked for `now`, today, with their bookings, by
    /// start: what the menu bar offers to start.
    pub fn booked_now(&self, now: NaiveTime) -> Vec<(&Task, &Booking)> {
        let mut booked = self
            .bookings
            .iter()
            .filter(|b| b.day == self.today)
            .filter(|b| {
                b.slot()
                    .span()
                    .is_some_and(|(start, end)| start <= now && now < end)
            })
            .filter_map(|b| Some((self.task(b.task_id)?, b)))
            .filter(|(task, _)| !task.status.is_closed())
            .collect::<Vec<_>>();
        booked.sort_by_key(|(_, b)| b.start);
        booked
    }

    /// What's booked next today, starting after `now`, open: the soonest.
    pub fn booked_next(&self, now: NaiveTime) -> Option<(&Task, &Booking)> {
        self.bookings
            .iter()
            .filter(|b| b.day == self.today)
            .filter(|b| b.start.is_some_and(|start| start > now))
            .filter_map(|b| Some((self.task(b.task_id)?, b)))
            .filter(|(task, _)| !task.status.is_closed())
            .min_by_key(|(_, b)| b.start)
    }

    /// Task `id`'s bookings from today on, as quick add writes them.
    pub fn future_slots(&self, id: i64) -> Vec<Slot> {
        self.bookings_of(id)
            .filter(|b| b.day >= self.today)
            .map(Booking::slot)
            .collect()
    }

    /// The days `task` shows on in the calendars: each day it's booked,
    /// and its due day.
    pub fn days_of(&self, task: &Task) -> BTreeSet<NaiveDate> {
        self.bookings_of(task.id)
            .map(|b| b.day)
            .chain(task.due)
            .collect()
    }

    /// The soonest day it's coming up on: its first booking from today, or
    /// its due date, whichever is earlier; else its last booking.
    pub fn soonest(&self, task: &Task) -> Option<NaiveDate> {
        let next = self
            .bookings_of(task.id)
            .map(|b| b.day)
            .find(|d| *d >= self.today);
        [next, task.due]
            .into_iter()
            .flatten()
            .min()
            .or_else(|| self.bookings_of(task.id).map(|b| b.day).last())
    }

    /// Time on task `id` (and its subtasks) on `day`.
    pub fn worked_on(&self, id: i64, day: NaiveDate) -> TimeDelta {
        let on_it = |task_id: i64| {
            task_id == id || self.task(task_id).is_some_and(|t| t.parent_id == Some(id))
        };
        self.sessions
            .iter()
            .filter(|s| s.task_id.is_some_and(on_it))
            .filter(|s| s.started_at.with_timezone(&Local).date_naive() == day)
            .map(|s| s.duration(self.now()))
            .sum()
    }

    /// Whether `task` is in the Inbox: not filed yet, with no project,
    /// no due date and no day ahead (asked for 2026-12-21: given a day,
    /// it's been dealt with, though it has no project). An open one whose
    /// days have all passed is back, unless it shows as missed: else,
    /// its missed day let go of (`z`), it would be in no list at all. A
    /// closed one stays out if it ever had a day.
    pub fn in_inbox(&self, task: &Task) -> bool {
        if task.project_id.is_some() || task.due.is_some() {
            return false;
        }
        let mut days = self.bookings_of(task.id).map(|b| b.day);
        match task.status.is_closed() {
            true => days.next().is_none(),
            false => !days.any(|day| day >= self.today) && self.missed(task).is_empty(),
        }
    }

    /// The bookings `task` missed: on a day before today, with no work on
    /// it that day, not let go of; none once it's booked again from today
    /// or it's closed.
    pub fn missed(&self, task: &Task) -> Vec<&Booking> {
        let rebooked = self.bookings_of(task.id).any(|b| b.day >= self.today);
        if task.status.is_closed() || rebooked {
            return Vec::new();
        }
        self.bookings_of(task.id)
            .filter(|b| b.day < self.today && !b.dismissed)
            .filter(|b| self.worked_on(task.id, b.day).is_zero())
            .collect()
    }

    /// How much more `task` needs booked: with a due date, and open, what
    /// its estimate still lacks after the work so far and its bookings
    /// from today (or, with no estimate, a booking at all). `None` when
    /// it's covered.
    pub fn to_book(&self, task: &Task) -> Option<i64> {
        if task.due.is_none() || task.status.is_closed() {
            return None;
        }
        let booked: i64 = self
            .bookings_of(task.id)
            .filter(|b| b.day >= self.today)
            .map(|b| b.minutes)
            .sum();
        match task.estimate_minutes {
            Some(estimate) => {
                let spent = self.spent(task.id, self.now()).num_minutes();
                let lacking = estimate - spent - booked;
                (lacking > 0).then_some(lacking)
            }
            None => (booked == 0).then_some(0),
        }
    }

    /// Every activity used, on sessions, tasks or projects: the most
    /// recently started first, each once (in any case).
    pub fn activities(&self) -> Vec<String> {
        let used = self
            .sessions
            .iter()
            .rev()
            .filter_map(|s| s.activity.as_ref())
            .chain(self.tasks.iter().rev().filter_map(|t| t.activity.as_ref()))
            .chain(self.projects.iter().filter_map(|p| p.activity.as_ref()));
        let mut activities: Vec<String> = Vec::new();
        for activity in used {
            if !activities.iter().any(|a| a.eq_ignore_ascii_case(activity)) {
                activities.push(activity.clone());
            }
        }
        activities
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::task::Draft;

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    /// A planner on a throwaway db, and the db's dir. `planner` is
    /// declared first so its connection closes before the dir is removed.
    struct Tmp {
        planner: Planner,
        dir: PathBuf,
    }

    impl Tmp {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "janner-planner-test-{}-{}",
                std::process::id(),
                TEST_COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let db = Db::open_at(&dir.join("janner.db")).unwrap();
            Self {
                planner: Planner::new(db).unwrap(),
                dir,
            }
        }

        fn add(&mut self, title: &str) -> i64 {
            let draft = Draft {
                title: title.to_string(),
                ..Draft::default()
            };
            let today = self.planner.today();
            let (id, change) = self.planner.db.add_task(&draft, None, today).unwrap();
            assert!(self.planner.record(change).unwrap());
            id
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_recorded_change_shows_and_undoes() {
        let mut tmp = Tmp::new();
        let id = tmp.add("call the bank");
        assert_eq!(tmp.planner.task(id).unwrap().title, "call the bank");
        assert!(tmp.planner.can_undo());
        assert!(tmp.planner.undo().unwrap());
        assert!(tmp.planner.tasks().is_empty());
        // Once: there's nothing left to undo.
        assert!(!tmp.planner.undo().unwrap());
        // An empty change isn't kept.
        assert!(!tmp.planner.record(Change::default()).unwrap());
    }

    #[test]
    fn undo_takes_back_one_change_at_a_time_newest_first() {
        let mut tmp = Tmp::new();
        let id = tmp.add("call the bank");
        let done = tmp
            .planner
            .toggle_status(id, crate::task::Status::Done)
            .unwrap();
        tmp.planner.record_as(done.change, &done.summary).unwrap();
        let done = tmp.planner.note(id, "rate's 4.1%").unwrap();
        tmp.planner.record_as(done.change, &done.summary).unwrap();
        assert_eq!(tmp.planner.undo_depth(), 3);
        // The note first, then the finishing, then the adding.
        assert_eq!(tmp.planner.undo_said(), Some("Noted on call the bank."));
        assert!(tmp.planner.undo().unwrap());
        assert_eq!(tmp.planner.task_notes(id).count(), 0);
        assert_eq!(tmp.planner.undo_said(), Some("Finished call the bank."));
        assert!(tmp.planner.undo().unwrap());
        assert_eq!(
            tmp.planner.task(id).unwrap().status,
            crate::task::Status::Todo
        );
        assert!(tmp.planner.undo().unwrap());
        assert!(tmp.planner.task(id).is_none());
        assert!(!tmp.planner.undo().unwrap());
        // Only so many are kept.
        for i in 0..UNDO_DEPTH + 5 {
            tmp.add(&format!("task {i}"));
        }
        assert_eq!(tmp.planner.undo_depth(), UNDO_DEPTH);
    }

    #[test]
    fn redo_puts_back_what_undo_took_and_a_new_change_ends_it() {
        let mut tmp = Tmp::new();
        let act = |p: &mut Planner, done: crate::actions::Done| {
            let said = done.summary.clone();
            p.record_as(done.change, &said).unwrap();
        };
        let done = tmp.planner.capture("plan the trip p:travel").unwrap();
        act(&mut tmp.planner, done);
        let trip = tmp.planner.tasks()[0].id;
        let done = tmp.planner.add("book flights", Some(trip)).unwrap();
        act(&mut tmp.planner, done);
        let done = tmp.planner.note(trip, "window seats").unwrap();
        act(&mut tmp.planner, done);
        let done = tmp
            .planner
            .toggle_status(trip, crate::task::Status::Done)
            .unwrap();
        act(&mut tmp.planner, done);
        let done = tmp.planner.capture("call mum").unwrap();
        act(&mut tmp.planner, done);
        let mum = tmp
            .planner
            .tasks()
            .iter()
            .find(|t| t.title == "call mum")
            .unwrap()
            .id;
        let done = tmp.planner.delete_task(trip).unwrap();
        act(&mut tmp.planner, done);
        // What there is after all that, to come back to.
        let state = |p: &Planner| {
            let tasks = p
                .tasks()
                .iter()
                .map(|t| (t.id, t.title.clone(), t.status, t.parent_id, t.project_id))
                .collect::<Vec<_>>();
            let notes = p
                .notes()
                .iter()
                .map(|n| (n.id, n.text.clone()))
                .collect::<Vec<_>>();
            let projects = p
                .projects()
                .iter()
                .map(|x| x.name.clone())
                .collect::<Vec<_>>();
            (tasks, notes, projects)
        };
        let after = state(&tmp.planner);
        let mut states = vec![after.clone()];
        while tmp.planner.undo().unwrap() {
            states.push(state(&tmp.planner));
        }
        assert!(tmp.planner.tasks().is_empty());
        assert_eq!(
            tmp.planner.redo_said(),
            Some("Captured plan the trip to travel.")
        );
        // Each redo comes back through the same states, in turn.
        states.pop();
        while let Some(expected) = states.pop() {
            assert!(tmp.planner.redo().unwrap());
            assert_eq!(state(&tmp.planner), expected);
        }
        assert!(!tmp.planner.redo().unwrap());
        assert_eq!(state(&tmp.planner), after);
        // Undone again, then a new change: there's nothing to redo.
        assert!(tmp.planner.undo().unwrap());
        assert_eq!(tmp.planner.redo_depth(), 1);
        let done = tmp
            .planner
            .toggle_status(mum, crate::task::Status::Done)
            .unwrap();
        act(&mut tmp.planner, done);
        assert_eq!(tmp.planner.redo_depth(), 0);
        assert!(!tmp.planner.redo().unwrap());
    }

    #[test]
    fn a_task_in_progress_is_in_progress_whatever_its_day() {
        let mut tmp = Tmp::new();
        let done = tmp
            .planner
            .capture("check the bank accounts on:today")
            .unwrap();
        tmp.planner.record(done.change).unwrap();
        let id = tmp.planner.tasks()[0].id;
        let done = tmp.planner.work_on(id).unwrap();
        tmp.planner.record(done.change).unwrap();
        let done = tmp.planner.stop().unwrap();
        tmp.planner.record(done.change).unwrap();
        assert_eq!(
            tmp.planner.task(id).unwrap().status,
            crate::task::Status::Doing
        );
        let views = crate::views::Views::new(&tmp.planner, false);
        let doing = views
            .attention()
            .doing
            .iter()
            .map(|t| t.id)
            .collect::<Vec<_>>();
        assert_eq!(doing, [id]);
    }

    #[test]
    fn a_task_comes_off_a_day_or_one_booking_at_a_time() {
        let mut tmp = Tmp::new();
        let today = tmp.planner.today();
        let thursday = today + chrono::Days::new(3);
        let id = tmp.add("review");
        for (start, minutes) in [(10 * 60, 60), (15 * 60, 30)] {
            let done = tmp.planner.book(id, thursday, start, minutes).unwrap();
            tmp.planner.record(done.change).unwrap();
        }
        assert_eq!(tmp.planner.bookings_of(id).count(), 2);
        // Off a day it isn't on: said, nothing changed.
        assert!(tmp.planner.take_off_day(id, today).is_err());
        // Off Thursday: both of that day's go; undo brings them back.
        let done = tmp.planner.take_off_day(id, thursday).unwrap();
        assert!(
            done.summary.starts_with("Took review off "),
            "{}",
            done.summary
        );
        tmp.planner.record(done.change).unwrap();
        assert_eq!(tmp.planner.bookings_of(id).count(), 0);
        tmp.planner.undo().unwrap();
        assert_eq!(tmp.planner.bookings_of(id).count(), 2);
        // One booking alone (the details' ✕).
        let first = tmp.planner.bookings_of(id).next().unwrap().id;
        let done = tmp.planner.remove_booking(first).unwrap();
        assert!(done.summary.contains("10:00–11:00"), "{}", done.summary);
        tmp.planner.record(done.change).unwrap();
        let left = tmp
            .planner
            .bookings_of(id)
            .map(|b| b.id)
            .collect::<Vec<_>>();
        assert_eq!(left.len(), 1);
        assert_ne!(left[0], first);
        tmp.planner.undo().unwrap();
        assert_eq!(tmp.planner.bookings_of(id).count(), 2);
    }

    #[test]
    fn catch_up_takes_in_other_writes_and_forgets_undo() {
        let mut tmp = Tmp::new();
        let id = tmp.add("call the bank");
        // Its own writes aren't news.
        assert!(!tmp.planner.catch_up().unwrap());
        assert!(tmp.planner.can_undo());

        let mut other = Db::open_at(&tmp.dir.join("janner.db")).unwrap();
        other.add_note(id, "they said Monday", Utc::now()).unwrap();
        assert!(tmp.planner.notes().is_empty());
        assert!(tmp.planner.catch_up().unwrap());
        assert_eq!(tmp.planner.task_notes(id).count(), 1);
        assert!(!tmp.planner.can_undo());
        assert!(!tmp.planner.catch_up().unwrap());
    }

    #[test]
    fn the_input_box_saves_and_says_what_to_select() {
        use crate::input::{After, Purpose};
        use crate::views::View;
        let mut tmp = Tmp::new();
        let mut save = |purpose, text: &str| {
            let done = tmp.planner.save_input(purpose, text).unwrap();
            let (task, note) = (done.task, done.note);
            tmp.planner.record(done.change).unwrap();
            tmp.planner.after_input(purpose, task, note)
        };
        // A new project is shown; a task, selected; a capture, nothing moves.
        assert!(matches!(
            save(Purpose::AddProject, "garden"),
            After::Show(View::Project(Some(_)))
        ));
        assert!(matches!(
            save(Purpose::Add { parent: None }, "plant tulips p:garden"),
            After::Task { .. }
        ));
        assert_eq!(save(Purpose::Capture, "call mum"), After::Keep);
        assert_eq!(save(Purpose::AddDaily, "Mood"), After::LastRow);
        // The pomodoro line isn't the planner's.
        assert!(tmp.planner.save_input(Purpose::Pomodoro, "soft").is_err());
    }

    #[test]
    fn a_task_with_no_project_is_never_lost_to_an_areas_focus() {
        use crate::views::{Row, View, Views};
        let mut tmp = Tmp::new();
        let done = tmp.planner.add_area("Work").unwrap();
        tmp.planner.record(done.change).unwrap();
        let area = tmp.planner.areas()[0].id;
        let done = tmp.planner.add_project("office a:Work").unwrap();
        tmp.planner.record(done.change).unwrap();
        assert_eq!(tmp.planner.projects()[0].area_id, Some(area));
        let mut add = |line: &str| {
            let done = tmp.planner.add(line, None).unwrap();
            tmp.planner.record(done.change).unwrap();
            done.task.unwrap()
        };
        let dated = add("call mum on:tomorrow");
        let unfiled = add("someday maybe");
        // Work in focus: neither is in an area, yet the unfiled one's in
        // the Overview's Inbox, and the dated one on its day.
        let views = Views::new(&tmp.planner, false).focused(Some(area));
        let rows = views.build_rows(View::Overview);
        assert!(rows.contains(&Row::Task(unfiled)), "{rows:?}");
        let rows = views.build_rows(View::Tomorrow);
        assert!(rows.contains(&Row::Task(dated)), "{rows:?}");
    }

    #[test]
    fn the_booking_picker_moves_by_its_keys_and_books() {
        use crate::booker::{Booker, Step};
        use crate::control::Key;
        let mut tmp = Tmp::new();
        let id = tmp.add("swim");
        let tomorrow = tmp.planner.today().succ_opt().unwrap();
        // Tomorrow, nothing booked: from 08:00, 30 minutes.
        let mut picker = Booker::for_task(&tmp.planner, id, tomorrow);
        assert_eq!(
            (picker.day, picker.start, picker.minutes),
            (tomorrow, 8 * 60, 30)
        );
        let mut press = |key| picker.key(key, &tmp.planner);
        // j k by a step, J longer; 2200 typed jumps there.
        assert_eq!(press(Key::Char('j')), Step::Stay);
        press(Key::Char('J'));
        for c in "2200".chars() {
            press(Key::Char(c));
        }
        assert_eq!((picker.start, picker.minutes), (22 * 60, 45));
        assert_eq!(picker.key(Key::Enter, &tmp.planner), Step::Book);
        let done = picker.book(&mut tmp.planner).unwrap();
        tmp.planner.record(done.change).unwrap();
        let booked = &tmp.planner.bookings()[0];
        assert_eq!((booked.day, booked.minutes), (tomorrow, 45));
        // A full day: g says so.
        let mut full = Booker::for_task(&tmp.planner, id, tomorrow);
        full.minutes = 24 * 60;
        assert!(matches!(
            full.key(Key::Char('g'), &tmp.planner),
            Step::Tell(_)
        ));
    }

    #[test]
    fn the_clock_can_be_set_and_what_depends_on_now_follows() {
        use chrono::TimeZone;
        let mut tmp = Tmp::new();
        let today = tmp.planner.today();
        let at = |h, m| {
            let local = today.and_hms_opt(h, m, 0).unwrap();
            Clock::At(
                Local
                    .from_local_datetime(&local)
                    .single()
                    .unwrap()
                    .with_timezone(&Utc),
            )
        };
        // Today's timeline opens an hour before now, whenever that is.
        tmp.planner.set_clock(at(9, 30)).unwrap();
        let views = crate::views::Views::new(&tmp.planner, false);
        assert_eq!(views.timeline_opens(&[today], 30), 8 * 60 + 30);
        tmp.planner.set_clock(at(15, 10)).unwrap();
        let views = crate::views::Views::new(&tmp.planner, false);
        assert_eq!(views.timeline_opens(&[today], 30), 14 * 60);
        // And free time today starts now.
        assert_eq!(views.first_free(today, 60), Some(15 * 60 + 15));
    }

    #[test]
    fn the_morning_header_says_yesterday_today_and_whats_soon() {
        use chrono::TimeZone;
        let mut tmp = Tmp::new();
        let today = tmp.planner.today();
        let at = |day: NaiveDate, h, m| {
            Clock::At(
                Local
                    .from_local_datetime(&day.and_hms_opt(h, m, 0).unwrap())
                    .single()
                    .unwrap()
                    .with_timezone(&Utc),
            )
        };
        let yesterday = today - chrono::Days::new(1);
        let lines = |p: &Planner| {
            crate::views::Views::new(p, false)
                .morning()
                .into_iter()
                .map(|l| format!("{}: {}", l.label, l.said.text))
                .collect::<Vec<_>>()
        };
        tmp.planner.set_clock(at(today, 9, 0)).unwrap();
        // Nothing at all: just how today stands.
        assert_eq!(
            lines(&tmp.planner),
            ["Today: nothing booked · 13h free till 22:00"]
        );
        // Yesterday, a booking missed.
        let bank = tmp.add("call the bank");
        let done = tmp.planner.book(bank, yesterday, 10 * 60, 60).unwrap();
        tmp.planner.record(done.change).unwrap();
        // Today, two hours from 14:00 and one due.
        let notes = tmp.add("release notes");
        let done = tmp.planner.book(notes, today, 14 * 60, 120).unwrap();
        tmp.planner.record(done.change).unwrap();
        let done = tmp
            .planner
            .capture(&format!("pay rent due:{today}"))
            .unwrap();
        tmp.planner.record(done.change).unwrap();
        // Soon: due the day after tomorrow.
        let lamp = today + chrono::Days::new(2);
        let done = tmp
            .planner
            .capture(&format!("buy a lamp due:{lamp}"))
            .unwrap();
        tmp.planner.record(done.change).unwrap();
        let said = lines(&tmp.planner);
        assert_eq!(said[0], "Yesterday: nothing worked of 1h booked · 1 missed");
        assert_eq!(
            said[1],
            "Today: 2h booked · 11h free till 22:00 · next 14:00 release notes · 1 due"
        );
        assert_eq!(
            said[2],
            format!("Soon: buy a lamp due {}", lamp.format("%a"))
        );
        // Late, more booked than fits: said as a warning.
        tmp.planner.set_clock(at(today, 21, 0)).unwrap();
        for title in ["late thing", "another"] {
            let late = tmp.add(title);
            let done = tmp.planner.book(late, today, 21 * 60, 60).unwrap();
            tmp.planner.record(done.change).unwrap();
        }
        let today_line = crate::views::Views::new(&tmp.planner, false)
            .morning()
            .into_iter()
            .find(|l| l.label == "Today")
            .unwrap();
        assert!(
            today_line.said.text.contains("more than fits before 22:00"),
            "{}",
            today_line.said.text
        );
        assert_eq!(today_line.said.tone, crate::describe::Tone::Warn);
    }

    #[test]
    fn a_projects_page_says_the_time_worked_on_it() {
        let mut tmp = Tmp::new();
        let done = tmp.planner.add_project("garden @outdoors").unwrap();
        tmp.planner.record(done.change).unwrap();
        let garden = tmp
            .planner
            .projects()
            .iter()
            .find(|p| p.name == "garden")
            .unwrap()
            .id;
        let on = crate::task::NoteOn::Project(garden);
        let facts = |p: &Planner| p.page(on).unwrap().facts;
        let page = tmp.planner.page(on).unwrap();
        assert!(
            page.fields
                .iter()
                .any(|(n, v)| n.name() == "activity" && v.as_ref().unwrap().text == "outdoors"),
            "{page:?}"
        );
        // Not worked on: no spent, as a task's.
        assert!(!facts(&tmp.planner).iter().any(|(n, _)| *n == "spent"));
        // Worked on: said, with when.
        let done = tmp.planner.capture("weed the beds p:garden").unwrap();
        tmp.planner.record(done.change).unwrap();
        let id = tmp
            .planner
            .tasks()
            .iter()
            .find(|t| t.title == "weed the beds")
            .unwrap()
            .id;
        let done = tmp.planner.work_on(id).unwrap();
        tmp.planner.record(done.change).unwrap();
        let facts = facts(&tmp.planner);
        assert!(
            facts.contains(&("spent", "0m since today".to_string())),
            "{facts:?}"
        );
        assert!(facts.contains(&("last", "today".to_string())), "{facts:?}");
    }

    #[test]
    fn a_tasks_sessions_are_its_subtasks_too_as_spent_counts_them() {
        let mut tmp = Tmp::new();
        let task = tmp.add("explore");
        let done = tmp.planner.add("estimate", Some(task)).unwrap();
        tmp.planner.record(done.change).unwrap();
        let sub = tmp
            .planner
            .tasks()
            .iter()
            .find(|t| t.title == "estimate")
            .unwrap()
            .id;
        for id in [sub, task] {
            let done = tmp.planner.work_on(id).unwrap();
            tmp.planner.record(done.change).unwrap();
        }
        let sessions = tmp.planner.task_sessions(task);
        assert_eq!(sessions.len(), 2);
        // Newest first; the subtask's says which.
        assert_eq!(tmp.planner.session_subtask(sessions[0], task), None);
        assert_eq!(
            tmp.planner.session_subtask(sessions[1], task),
            Some("estimate")
        );
        let now = tmp.planner.now();
        let summed: chrono::TimeDelta = sessions.iter().map(|s| s.duration(now)).sum();
        assert_eq!(summed, tmp.planner.spent(task, now));
    }

    #[test]
    fn calendar_meetings_take_time_but_free_ones_dont() {
        use crate::calendar::{Event, When};
        use chrono::TimeZone;
        let mut tmp = Tmp::new();
        let today = tmp.planner.today();
        let at = |h, m| {
            Local
                .from_local_datetime(&today.and_hms_opt(h, m, 0).unwrap())
                .single()
                .unwrap()
                .with_timezone(&Utc)
        };
        tmp.planner.set_clock(Clock::At(at(9, 0))).unwrap();
        let meeting = |title: &str, from, to, busy| Event {
            title: title.to_string(),
            when: When::Timed {
                start: at(from, 0),
                end: at(to, 0),
            },
            busy,
            location: None,
            description: None,
            url: None,
            calendar: None,
        };
        tmp.planner.set_events(vec![
            meeting("Design review", 9, 11, true),
            meeting("Focus time", 11, 12, false),
        ]);
        let views = crate::views::Views::new(&tmp.planner, false);
        // The busy one's hours are taken; the free one's aren't.
        assert_eq!(views.first_free(today, 60), Some(11 * 60));
        let today_line = views
            .morning()
            .into_iter()
            .find(|l| l.label == "Today")
            .unwrap();
        assert!(
            today_line.said.text.contains("2h in meetings"),
            "{}",
            today_line.said.text
        );
        assert!(
            today_line.said.text.contains("next 09:00 Design review"),
            "{}",
            today_line.said.text
        );
    }

    #[test]
    fn search_finds_by_title_project_and_notes() {
        let mut tmp = Tmp::new();
        for line in [
            "write the release notes p:janner",
            "buy milk",
            "call the bank",
        ] {
            let done = tmp.planner.capture(line).unwrap();
            tmp.planner.record(done.change).unwrap();
        }
        let id = |p: &Planner, t: &str| p.tasks().iter().find(|x| x.title == t).unwrap().id;
        let bank = id(&tmp.planner, "call the bank");
        let done = tmp
            .planner
            .note(bank, "ask about the mortgage rate")
            .unwrap();
        tmp.planner.record(done.change).unwrap();
        let titles = |p: &Planner, q: &str| {
            p.search(q)
                .iter()
                .map(|h| h.task.title.clone())
                .collect::<Vec<_>>()
        };
        // Title words in any order and case; a project's name.
        assert_eq!(
            titles(&tmp.planner, "NOTES release"),
            ["write the release notes"]
        );
        assert_eq!(titles(&tmp.planner, "janner"), ["write the release notes"]);
        // In a note, with the snippet.
        let hits = tmp.planner.search("mortgage");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].note.as_deref(), Some("ask about the mortgage rate"));
        // Every word must be somewhere: title and note together count.
        assert_eq!(titles(&tmp.planner, "bank mortgage"), ["call the bank"]);
        assert!(titles(&tmp.planner, "bank milk").is_empty());
        assert!(tmp.planner.search("  ").is_empty());
        // Closed ones last.
        let milk = id(&tmp.planner, "buy milk");
        let done = tmp
            .planner
            .toggle_status(milk, crate::task::Status::Done)
            .unwrap();
        tmp.planner.record(done.change).unwrap();
        let done = tmp.planner.capture("milk the cows").unwrap();
        tmp.planner.record(done.change).unwrap();
        assert_eq!(titles(&tmp.planner, "milk"), ["milk the cows", "buy milk"]);
    }

    #[test]
    fn a_description_stays_on_the_task_and_its_next_one() {
        let mut tmp = Tmp::new();
        let done = tmp.planner.capture("review the budget every:week").unwrap();
        tmp.planner.record(done.change).unwrap();
        let id = tmp.planner.tasks()[0].id;
        let done = tmp
            .planner
            .describe(id, "  Check **rent** and bills.\n")
            .unwrap();
        tmp.planner.record(done.change).unwrap();
        let described = |p: &Planner, id| p.task(id).unwrap().description.clone();
        assert_eq!(
            described(&tmp.planner, id).as_deref(),
            Some("Check **rent** and bills.")
        );
        // Found by search; not a note.
        assert_eq!(tmp.planner.search("bills")[0].task.id, id);
        assert_eq!(tmp.planner.task_notes(id).count(), 0);
        // A repeat's next one keeps it.
        let done = tmp
            .planner
            .toggle_status(id, crate::task::Status::Done)
            .unwrap();
        tmp.planner.record(done.change).unwrap();
        let next = tmp.planner.tasks().iter().find(|t| t.id != id).unwrap().id;
        assert!(described(&tmp.planner, next).is_some());
        // Emptied, it's gone; undo brings it back.
        let done = tmp.planner.describe(id, "  ").unwrap();
        tmp.planner.record(done.change).unwrap();
        assert_eq!(described(&tmp.planner, id), None);
        assert!(tmp.planner.undo().unwrap());
        assert!(described(&tmp.planner, id).is_some());
    }

    #[test]
    fn a_new_day_is_caught_up_with_undo_kept() {
        let mut tmp = Tmp::new();
        tmp.add("call the bank");
        assert!(tmp.planner.can_undo());
        // Open since yesterday: the next look renews today.
        let real = tmp.planner.today;
        tmp.planner.today = real.pred_opt().unwrap();
        assert!(tmp.planner.catch_up_on(real).unwrap());
        assert_eq!(tmp.planner.today(), real);
        assert!(tmp.planner.can_undo());
        assert!(!tmp.planner.catch_up_on(real).unwrap());
    }

    #[test]
    fn booked_now_is_what_is_booked_at_this_time_today() {
        let mut tmp = Tmp::new();
        let bank = tmp.add("call the bank");
        let rent = tmp.add("pay rent");
        let today = tmp.planner.today();
        let tomorrow = today.succ_opt().unwrap();
        // Tomorrow's doesn't count.
        for (id, day, start, minutes) in [
            (bank, today, 9 * 60, 60),
            (rent, today, 9 * 60 + 30, 30),
            (rent, tomorrow, 9 * 60, 60),
        ] {
            let done = tmp.planner.book(id, day, start, minutes).unwrap();
            tmp.planner.record(done.change).unwrap();
        }
        let at = |h, m| NaiveTime::from_hms_opt(h, m, 0).unwrap();
        let names = |t| {
            tmp.planner
                .booked_now(t)
                .iter()
                .map(|(task, _)| task.title.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(at(8, 59)), Vec::<String>::new());
        assert_eq!(names(at(9, 0)), ["call the bank"]);
        assert_eq!(names(at(9, 45)), ["call the bank", "pay rent"]);
        // A slot's end is the next one's start, not its own.
        assert_eq!(names(at(10, 0)), Vec::<String>::new());
        // Next: the soonest still to start.
        let next = |t| {
            tmp.planner
                .booked_next(t)
                .map(|(task, _)| task.title.clone())
        };
        assert_eq!(next(at(8, 0)).as_deref(), Some("call the bank"));
        assert_eq!(next(at(9, 10)).as_deref(), Some("pay rent"));
        assert_eq!(next(at(9, 45)), None);
    }

    #[test]
    fn free_time_runs_to_midnight_and_timelines_open_in_the_morning() {
        let mut tmp = Tmp::new();
        let id = tmp.add("long day");
        let tomorrow = tmp.planner.today().succ_opt().unwrap();
        let views = crate::views::Views::new(&tmp.planner, false);
        // Nothing booked: free from 08:00, and the timeline opens there.
        assert_eq!(views.first_free(tomorrow, 60), Some(8 * 60));
        assert_eq!(views.timeline_opens(&[tomorrow], 30), 8 * 60);
        // Booked 06:15 to 22:00: free after, as late as it fits.
        let done = tmp.planner.book(id, tomorrow, 6 * 60 + 15, 945).unwrap();
        tmp.planner.record(done.change).unwrap();
        let views = crate::views::Views::new(&tmp.planner, false);
        assert_eq!(views.first_free(tomorrow, 60), Some(22 * 60));
        assert_eq!(views.first_free(tomorrow, 150), None);
        // An earlier booking opens it earlier, on its row.
        assert_eq!(views.timeline_opens(&[tomorrow], 30), 6 * 60);
    }

    #[test]
    fn hard_pomodoros_stop_for_a_break_then_end_it() {
        use crate::pomodoro::{Mode, Phase, Pomodoro};
        use chrono::TimeDelta;
        let mut tmp = Tmp::new();
        let id = tmp.add("write");
        let min = TimeDelta::minutes;
        let hard = Pomodoro {
            mode: Mode::Hard,
            work: 25,
            rest: 5,
            since: None,
            sound: true,
        };
        let soft = Pomodoro {
            mode: Mode::Soft,
            ..hard
        };
        // Whole seconds, as the db keeps times.
        let now = chrono::DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap();
        let start = now - min(40);
        let change = tmp.planner.db.start_work(id, start).unwrap();
        tmp.planner.record(change).unwrap();
        assert_eq!(
            tmp.planner.pomodoro(&hard, start + min(10)),
            Some(Phase::Working { left: min(15) })
        );
        assert_eq!(
            tmp.planner.pomodoro(&soft, now),
            Some(Phase::Earned { over: min(15) })
        );
        // Soft never steps; off shows nothing.
        assert!(tmp.planner.pomodoro_step(&soft, now).unwrap().is_none());
        assert_eq!(tmp.planner.pomodoro(&Pomodoro::default(), now), None);
        // Hard: the work stopped at 25 minutes, a break from then...
        let done = tmp.planner.pomodoro_step(&hard, now).unwrap().unwrap();
        assert!(
            done.summary.starts_with("Pomodoro done: 25m on write."),
            "{}",
            done.summary
        );
        tmp.planner.record(done.change).unwrap();
        let rest = tmp.planner.running().unwrap().clone();
        assert_eq!(rest.started_at, start + min(25));
        assert_eq!(
            tmp.planner.pomodoro(&hard, now),
            Some(Phase::Rested { over: min(10) })
        );
        // ... ended at its five.
        let done = tmp.planner.pomodoro_step(&hard, now).unwrap().unwrap();
        tmp.planner.record(done.change).unwrap();
        assert!(tmp.planner.running().is_none());
        let ended = tmp
            .planner
            .sessions()
            .iter()
            .find(|s| s.id == rest.id)
            .unwrap();
        assert_eq!(ended.ended_at, Some(start + min(30)));
        // Work from before they were turned on isn't theirs.
        let later = Pomodoro {
            since: Some(now),
            ..hard
        };
        let change = tmp.planner.db.start_work(id, now - min(1)).unwrap();
        tmp.planner.record(change).unwrap();
        assert_eq!(tmp.planner.pomodoro(&later, now + min(40)), None);
        assert!(
            tmp.planner
                .pomodoro_step(&later, now + min(40))
                .unwrap()
                .is_none()
        );
        // A break taken out of the blue isn't the pomodoro's.
        let change = tmp
            .planner
            .db
            .start_detour(crate::session::Detour::Break, now)
            .unwrap();
        tmp.planner.record(change).unwrap();
        assert_eq!(tmp.planner.pomodoro(&hard, now + min(9)), None);
    }

    #[test]
    fn a_booking_moves_and_undo_puts_it_back() {
        let mut tmp = Tmp::new();
        let id = tmp.add("swim");
        let tomorrow = tmp.planner.today().succ_opt().unwrap();
        let done = tmp.planner.book(id, tomorrow, 9 * 60, 60).unwrap();
        tmp.planner.record(done.change).unwrap();
        let booking = tmp.planner.bookings()[0].id;
        let slot = |tmp: &Tmp| {
            let b = &tmp.planner.bookings()[0];
            (
                b.id,
                b.slot()
                    .span()
                    .map(|(from, _)| from.format("%H:%M").to_string()),
                b.minutes,
            )
        };
        let done = tmp
            .planner
            .move_booking(booking, tomorrow, 22 * 60 + 30, 90)
            .unwrap();
        assert_eq!(done.summary, "Moved swim to tomorrow 22:30–24:00.");
        tmp.planner.record(done.change).unwrap();
        assert_eq!(slot(&tmp), (booking, Some("22:30".to_string()), 90));
        tmp.planner.undo().unwrap();
        assert_eq!(slot(&tmp), (booking, Some("09:00".to_string()), 60));
    }
}
