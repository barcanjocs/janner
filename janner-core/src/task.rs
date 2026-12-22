//! Tasks and projects as the app sees them (see DEVELOPMENT.md, *Tasks*).

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};

use crate::repeat::Repeat;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Todo,
    Doing,
    Done,
    Dropped,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Todo => "todo",
            Status::Doing => "doing",
            Status::Done => "done",
            Status::Dropped => "dropped",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Status::Todo, Status::Doing, Status::Done, Status::Dropped]
            .into_iter()
            .find(|s| s.as_str() == text)
    }

    /// As the app shows it: doing is "in progress" (started, not
    /// finished), so it doesn't read as running now.
    pub fn label(self) -> &'static str {
        match self {
            Status::Todo => "to do",
            Status::Doing => "in progress",
            Status::Done => "done",
            Status::Dropped => "dropped",
        }
    }

    /// Done or dropped: nothing left to do.
    pub fn is_closed(self) -> bool {
        matches!(self, Status::Done | Status::Dropped)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub id: i64,
    pub name: String,
    /// What it is, in Markdown, as a task's description: kept at the top
    /// of its page in the details, apart from its notes.
    pub description: Option<String>,
    /// When it should be finished by (`due:` on its line).
    pub target: Option<NaiveDate>,
    /// What its tasks' work is unless they say (`@programming`).
    pub activity: Option<String>,
    /// The area it's in (`a:work` on its line), if any.
    pub area_id: Option<i64>,
    /// Where it goes in the sidebar, among its area's (or the ones in
    /// none): the lowest first. Set by dragging (or `J` `K`).
    pub position: i64,
    pub created_at: DateTime<Utc>,
    pub archived_at: Option<DateTime<Utc>>,
    /// Its dot's colour (color.rs), if picked.
    pub color: Option<crate::color::ProjectColor>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    /// Permanent: never reused or renumbered, since time tracked on a task
    /// will point at it by id.
    pub id: i64,
    pub title: String,
    pub project_id: Option<i64>,
    /// The part of its project it's in, if any (a top-level task's; a
    /// subtask is where its task is).
    pub section_id: Option<i64>,
    /// Where it goes among its siblings (its section's tasks, its task's
    /// subtasks): the lowest first. Set by hand (`J` `K`); a new task
    /// goes last.
    pub position: i64,
    /// Set on subtasks, which have no subtasks of their own.
    pub parent_id: Option<i64>,
    pub status: Status,
    /// The latest it must be done by: a day, and maybe a time on it.
    pub due: Option<NaiveDate>,
    pub due_time: Option<NaiveTime>,
    pub estimate_minutes: Option<i64>,
    pub repeat: Option<Repeat>,
    pub created_at: DateTime<Utc>,
    /// When it was done or dropped.
    pub done_at: Option<DateTime<Utc>>,
    /// The repeat series it's an occurrence of: the first occurrence's id,
    /// shared by every later one (and set on the first when the second is
    /// made). `None` for a task that has never repeated.
    pub series_id: Option<i64>,
    /// What kind of work it is (`@writing`), copied onto each session on
    /// it; else its parent's, else its project's.
    pub activity: Option<String>,
    /// What it is, in Markdown: kept at the top of its details, apart
    /// from the notes' log (`D`, `:describe`, `janner describe`).
    pub description: Option<String>,
}

/// Time booked to work on a task: a day, maybe a start time, and how
/// long. A task can have any number; it's done when it's done, not when
/// its bookings are used (see DEVELOPMENT.md, *Bookings*).
#[derive(Clone, Debug, PartialEq)]
pub struct Booking {
    pub id: i64,
    pub task_id: i64,
    pub day: NaiveDate,
    pub start: Option<NaiveTime>,
    /// A multiple of `BOOKING_STEP`, at least `BOOKING_STEP`; or
    /// `NO_LENGTH`.
    pub minutes: i64,
    /// Missed, and let go of rather than booked again.
    pub dismissed: bool,
}

/// A booking's length unless it says: none, a day (or a time) booked
/// without one (asked for 2026-12-20; it was 30 minutes).
pub const NO_LENGTH: i64 = 0;
/// A slot the picker (`o`) offers when the task says nothing of how long
/// it needs.
pub const SLOT_DEFAULT: i64 = 30;
/// The step lengths go in (which is also the shortest).
pub const BOOKING_STEP: i64 = 15;

/// A booking as quick add writes it, before it's stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub day: NaiveDate,
    pub start: Option<NaiveTime>,
    pub minutes: i64,
}

impl Slot {
    /// The slot's start and end, when it has a start.
    pub fn span(self) -> Option<(NaiveTime, NaiveTime)> {
        let start = self.start?;
        Some((start, start + chrono::TimeDelta::minutes(self.minutes)))
    }
}

impl Booking {
    pub fn slot(&self) -> Slot {
        Slot {
            day: self.day,
            start: self.start,
            minutes: self.minutes,
        }
    }
}

/// A note on a task, a project or an area, one of many, each kept with
/// when it was written.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: i64,
    pub on: NoteOn,
    pub created_at: DateTime<Utc>,
    pub text: String,
}

/// What a note is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteOn {
    Task(i64),
    Project(i64),
    Area(i64),
}

impl Note {
    /// The task it's on, if it's on one.
    pub fn task_id(&self) -> Option<i64> {
        match self.on {
            NoteOn::Task(id) => Some(id),
            _ => None,
        }
    }
}

/// A part of life a project belongs to: work, home, health. The sidebar
/// groups projects by area; focusing one narrows the day views to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub id: i64,
    pub name: String,
    /// What it is, in Markdown, as a project's description.
    pub description: Option<String>,
    /// Where it goes in the sidebar: the lowest first.
    pub position: i64,
    pub created_at: DateTime<Utc>,
}

/// A part of a project, a heading over its tasks (`p:janner/docs`).
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub id: i64,
    pub project_id: i64,
    pub name: String,
    /// Where it goes in its project: the lowest first.
    pub position: i64,
    /// Shown as its heading alone, its tasks hidden.
    pub folded: bool,
    pub created_at: DateTime<Utc>,
}

/// What quick add sets on a task: the fields a line of text can carry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub title: String,
    /// A project's name, created if there's none by that name.
    pub project: Option<String>,
    /// A section of that project, made if it has none by that name
    /// (`p:janner/docs`).
    pub section: Option<String>,
    pub due: Option<NaiveDate>,
    pub due_time: Option<NaiveTime>,
    /// Its bookings from today on (`on:`): they replace the ones it had
    /// from today; earlier ones are history and stay.
    pub bookings: Vec<Slot>,
    pub estimate_minutes: Option<i64>,
    pub repeat: Option<Repeat>,
    pub activity: Option<String>,
}
