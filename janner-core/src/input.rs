//! The input box both front ends open: what it's for (`Purpose`), how
//! it's titled and hinted, and what saving it does (`Planner::save_input`)
//! and selects after (`After`). The front ends keep only the box itself
//! (its text and cursor, drawn their way) and applying `After` to their
//! panes.

use chrono::NaiveDate;

use crate::actions::Done;
use crate::db::DbError;
use crate::details::{Field, PageField};
use crate::planner::Planner;
use crate::task::NoteOn;
use crate::views::{Heading, Row, View};

/// What the box is for: the line it holds goes there when saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// A new task; with `parent`, a subtask.
    Add {
        parent: Option<i64>,
    },
    /// A new task, worked on at once.
    Work,
    /// A task caught on the way: into the Inbox, the view left as it is.
    Capture,
    Edit(i64),
    /// A new note on a task.
    Note(i64),
    /// A note rewritten (empty deletes it).
    EditNote(i64),
    /// One field of a task, from the details.
    Field(i64, Field),
    /// A project's field on its page, on its own (an area's name is
    /// `RenameArea`).
    ProjectField(i64, PageField),
    Rename(i64),
    /// A new daily (in the Dailies).
    AddDaily,
    RenameDaily(i64),
    /// A new section, in a project.
    AddSection(i64),
    RenameSection(i64),
    RenameArea(i64),
    AddProject,
    AddArea,
    /// The pomodoro settings, as a line (`soft 25/5`): saved to the
    /// settings, which are the front end's to keep.
    Pomodoro,
    /// The calendars' ICS links: to the settings too.
    Calendars,
    /// A task's description (Markdown).
    Describe(i64),
    /// A new note on a project or an area.
    NoteOn(NoteOn),
    /// A project's or an area's description.
    DescribeOn(NoteOn),
}

/// "the project", as a box's title says what it's on.
fn on_kind(on: NoteOn) -> &'static str {
    match on {
        NoteOn::Task(_) => "the task",
        NoteOn::Project(_) => "the project",
        NoteOn::Area(_) => "the area",
    }
}

impl Purpose {
    /// The box's title.
    pub fn title(self) -> String {
        match self {
            Purpose::Add { parent: None } => "Add a task".to_string(),
            Purpose::Add { parent: Some(_) } => "Add a subtask".to_string(),
            Purpose::Work => "Work on something new".to_string(),
            Purpose::Capture => "Capture to the Inbox".to_string(),
            Purpose::Edit(_) => "Edit the task".to_string(),
            Purpose::Note(_) => "New note".to_string(),
            Purpose::EditNote(_) => "Edit the note".to_string(),
            Purpose::Describe(_) => "Description".to_string(),
            Purpose::NoteOn(on) => format!("New note on {}", on_kind(on)),
            Purpose::DescribeOn(on) => format!("Description of {}", on_kind(on)),
            Purpose::Field(_, field) => field.title().to_string(),
            Purpose::ProjectField(_, field) => format!("{} of the project", field.title()),
            Purpose::Rename(_) => "Edit the project".to_string(),
            Purpose::AddDaily => "Add a daily".to_string(),
            Purpose::RenameDaily(_) => "Rename the daily".to_string(),
            Purpose::AddSection(_) => "Add a section".to_string(),
            Purpose::RenameSection(_) => "Rename the section".to_string(),
            Purpose::RenameArea(_) => "Rename the area".to_string(),
            Purpose::AddProject => "New project".to_string(),
            Purpose::AddArea => "New area".to_string(),
            Purpose::Pomodoro => "Pomodoros".to_string(),
            Purpose::Calendars => "Calendars".to_string(),
        }
    }

    /// A due date's box: a month under it picks the day by mouse too.
    pub fn takes_day(self) -> bool {
        matches!(
            self,
            Purpose::Field(_, Field::Due) | Purpose::ProjectField(_, PageField::Due)
        )
    }

    /// A note: Shift+Enter breaks the line, and a paste keeps its line
    /// breaks. Everything else is one line.
    pub fn multiline(self) -> bool {
        matches!(
            self,
            Purpose::Note(_)
                | Purpose::EditNote(_)
                | Purpose::Describe(_)
                | Purpose::NoteOn(_)
                | Purpose::DescribeOn(_)
        )
    }

    /// What the empty box suggests.
    pub fn placeholder(self) -> &'static str {
        match self {
            Purpose::Add { .. } | Purpose::Work => "plan the week p:home on:mon est:1h @writing",
            Purpose::Capture => "what came up; sort it later",
            Purpose::AddDaily => "Gym, Mood, Sleep, Productivity…",
            Purpose::AddSection(_) => "v1.0, Docs, Backlog…",
            Purpose::AddProject => "garden @outdoors a:Home",
            Purpose::AddArea => "Work, Home, Health…",
            Purpose::Pomodoro => "off, hard 25/5, soft 50/10",
            Purpose::Calendars => "https://calendar.google.com/calendar/ical/…/basic.ics",
            Purpose::Note(_) => "what you did, tried, or learned",
            Purpose::Describe(_) => "what it is, what done looks like, links",
            Purpose::NoteOn(_) => "progress, decisions, what changed",
            Purpose::DescribeOn(_) => "what it's for, what done looks like, links",
            Purpose::Field(_, Field::Booked) => "mon 14:00 45m, wed, 16:00",
            Purpose::Field(_, Field::Due) => "fri, fri 17:00, 2026-12-01",
            Purpose::Field(_, Field::Estimate) => "30m, 1h, 1h30",
            Purpose::Field(_, Field::Repeat) => "day, weekday, week, month, mon,thu, 2w",
            Purpose::ProjectField(_, PageField::Due) => "fri, 2027-03-01",
            Purpose::ProjectField(_, PageField::Area) => "Work, Home…",
            _ => "",
        }
    }

    /// What the box's foot says.
    pub fn hint(self) -> &'static str {
        match self {
            Purpose::Add { .. } | Purpose::Work | Purpose::Capture | Purpose::Edit(_) => {
                "Enter saves · Esc cancels · p: on: due: est: every: @ · Tab completes"
            }
            Purpose::Rename(_) => {
                "Enter saves · Esc cancels · @ sets its tasks' activity · Tab completes @"
            }
            Purpose::Note(_) | Purpose::NoteOn(_) => {
                "Enter saves · Shift+Enter new line · Esc cancels"
            }
            Purpose::Describe(_) | Purpose::DescribeOn(_) => {
                "Enter saves · Shift+Enter new line · Esc cancels · empty takes it away"
            }
            Purpose::EditNote(_) => {
                "Enter saves · Shift+Enter new line · Esc cancels · empty deletes it"
            }
            Purpose::Field(_, Field::Activity) => {
                "Enter saves · Esc cancels · empty clears · Tab completes"
            }
            Purpose::Field(_, Field::Booked) => {
                "Enter saves · Esc cancels · empty clears · a day, a time, a length, commas between"
            }
            Purpose::Field(_, Field::Due) => {
                "Enter saves · Esc cancels · empty clears · a day (or a click on one), and a time if it has one"
            }
            Purpose::ProjectField(_, PageField::Due) => {
                "Enter saves · Esc cancels · empty clears · a day, or a click on one"
            }
            Purpose::Field(..) => "Enter saves · Esc cancels · empty clears",
            Purpose::ProjectField(_, PageField::Name) => "Enter saves · Esc cancels",
            Purpose::ProjectField(_, PageField::Activity) => {
                "Enter saves · Esc cancels · empty clears · its tasks' activity · Tab completes"
            }
            Purpose::ProjectField(_, PageField::Area) => {
                "Enter saves · Esc cancels · empty clears · a new name makes the area"
            }
            Purpose::AddDaily
            | Purpose::RenameDaily(_)
            | Purpose::AddSection(_)
            | Purpose::RenameSection(_)
            | Purpose::RenameArea(_)
            | Purpose::AddArea => "Enter saves · Esc cancels",
            Purpose::AddProject => {
                "Enter saves · Esc cancels · @ its tasks' activity · a: its area"
            }
            Purpose::Pomodoro => {
                "off, hard (work stops for the break) or soft (it shows the break's earned), \
                 then work/break minutes, silent or sound · Enter saves · Esc cancels"
            }
            Purpose::Calendars => {
                "each calendar's secret iCal/ICS link, spaces between · shown as busy time, \
                 never changed · empty for none · Enter saves · Esc cancels"
            }
        }
    }
}

/// What a front end selects once the box is saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    /// What was selected stays (a capture: the view as it was).
    Keep,
    /// The list's last row (a new daily).
    LastRow,
    /// `view` shown, its sidebar entry picked (a new project or area).
    Show(View),
    /// `row` selected (a new section's heading).
    Select(Row),
    /// Task `task` selected; `note`, written just now, picked in its
    /// details.
    Task { task: i64, note: Option<i64> },
    /// Nothing to select.
    Nothing,
}

impl Planner {
    /// The box for `purpose` saved with `text`: the change made, to
    /// record; then `after_input` says what to select. Not for
    /// `Purpose::Pomodoro`, whose line goes to the settings
    /// (`Pomodoro::parse`).
    pub fn save_input(&mut self, purpose: Purpose, text: &str) -> Result<Done, DbError> {
        match purpose {
            Purpose::Add { parent } => self.add(text, parent),
            Purpose::Work => self.add_and_work(text),
            Purpose::Edit(id) => self.edit(id, text),
            Purpose::Note(id) => self.note(id, text),
            Purpose::EditNote(note) => self.edit_note(note, text),
            Purpose::Describe(id) => self.describe(id, text),
            Purpose::NoteOn(on) => self.note_on(on, text),
            Purpose::DescribeOn(on) => match on {
                NoteOn::Task(id) => self.describe(id, text),
                NoteOn::Project(id) => self.describe_project(id, text),
                NoteOn::Area(id) => self.describe_area(id, text),
            },
            Purpose::Field(id, field) => self.edit_field(id, field, text),
            Purpose::Capture => self.capture(text),
            Purpose::Rename(id) => self.rename_project(id, text),
            Purpose::ProjectField(id, field) => self.edit_project_field(id, field, text),
            Purpose::AddDaily => self.add_daily(text),
            Purpose::RenameDaily(id) => self.rename_daily(id, text),
            Purpose::AddSection(project) => self.add_section(project, text),
            Purpose::RenameSection(id) => self.rename_section(id, text),
            Purpose::RenameArea(id) => self.rename_area(id, text),
            Purpose::AddProject => self.add_project(text),
            Purpose::AddArea => self.add_area(text),
            Purpose::Pomodoro | Purpose::Calendars => Err(DbError::Invalid(
                "This line goes to the settings.".to_string(),
            )),
        }
    }

    /// What to select once the box for `purpose` is saved, its change
    /// recorded (so what it made is here): `task` and `note` are what it
    /// gave back (`Done::task`, `Done::note`).
    pub fn after_input(&self, purpose: Purpose, task: Option<i64>, note: Option<i64>) -> After {
        match purpose {
            Purpose::Capture => After::Keep,
            Purpose::AddDaily => After::LastRow,
            Purpose::AddProject => self
                .projects()
                .iter()
                .max_by_key(|p| p.id)
                .map_or(After::Nothing, |p| After::Show(View::Project(Some(p.id)))),
            Purpose::AddArea => self
                .areas()
                .iter()
                .max_by_key(|a| a.id)
                .map_or(After::Nothing, |a| After::Show(View::Area(a.id))),
            // A new section is its project's last: its heading selected.
            Purpose::AddSection(project) => self
                .sections_of(project)
                .last()
                .map_or(After::Nothing, |s| {
                    After::Select(Row::Heading(Heading::Section(s.id)))
                }),
            _ => match task {
                Some(task) => After::Task { task, note },
                None => After::Nothing,
            },
        }
    }
}

/// The day a due date's line says, if its first word reads as one.
pub fn typed_day(text: &str, today: NaiveDate) -> Option<NaiveDate> {
    let first = text.split_whitespace().next()?;
    crate::quick_add::parse_date(first, today).ok()
}

/// A due date's line with `day` picked on the month: the day in place
/// of its first word (or before a time written alone), a time kept.
pub fn with_day(text: &str, day: NaiveDate) -> String {
    let mut words = text.split_whitespace().peekable();
    if words
        .peek()
        .is_some_and(|w| crate::quick_add::parse_time(w).is_none())
    {
        words.next();
    }
    std::iter::once(day.format("%Y-%m-%d").to_string())
        .chain(words.map(str::to_string))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn a_due_line_says_its_day() {
        let today = day("2026-12-25");
        assert_eq!(
            typed_day("2027-01-03 17:00", today),
            Some(day("2027-01-03"))
        );
        assert_eq!(typed_day("tomorrow", today), Some(day("2026-12-26")));
        assert_eq!(typed_day("", today), None);
        assert_eq!(typed_day("soon", today), None);
    }

    #[test]
    fn a_day_picked_keeps_the_time() {
        let picked = day("2027-01-08");
        assert_eq!(with_day("", picked), "2027-01-08");
        assert_eq!(with_day("fri", picked), "2027-01-08");
        assert_eq!(with_day("fri 17:00", picked), "2027-01-08 17:00");
        assert_eq!(with_day("17:00", picked), "2027-01-08 17:00");
    }
}
