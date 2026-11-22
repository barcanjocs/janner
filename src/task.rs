//! Tasks and projects as the app sees them (see DEVELOPMENT.md, *Tasks*).

use chrono::{DateTime, NaiveDate, Utc};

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

    /// Done or dropped: nothing left to do.
    pub fn is_closed(self) -> bool {
        matches!(self, Status::Done | Status::Dropped)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub id: i64,
    pub name: String,
    pub notes: Option<String>,
    /// What its tasks' work is unless they say (`@programming`).
    pub activity: Option<String>,
    pub created_at: DateTime<Utc>,
    pub archived_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    /// Permanent: never reused or renumbered, since time tracked on a task
    /// will point at it by id.
    pub id: i64,
    pub title: String,
    pub project_id: Option<i64>,
    /// Set on subtasks, which have no subtasks of their own.
    pub parent_id: Option<i64>,
    pub status: Status,
    pub due: Option<NaiveDate>,
    /// The day you mean to do it.
    pub scheduled: Option<NaiveDate>,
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
}

/// A note on a task, one of many, each kept with when it was written.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: i64,
    pub task_id: i64,
    pub created_at: DateTime<Utc>,
    pub text: String,
}

/// What quick add sets on a task: the fields a line of text can carry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub title: String,
    /// A project's name, created if there's none by that name.
    pub project: Option<String>,
    pub due: Option<NaiveDate>,
    pub scheduled: Option<NaiveDate>,
    pub estimate_minutes: Option<i64>,
    pub repeat: Option<Repeat>,
    pub activity: Option<String>,
}
