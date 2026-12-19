//! The details pane's items: a task's fields, then its notes. `j` `k`
//! pick one when the pane is focused, and `e` (or `Enter`) opens it on its
//! own line; empty clears a field and deletes a note.

use janner_core::db::{Change, DbError};
use janner_core::quick_add;
use janner_core::repeat::Repeat;
use janner_core::task::{Draft, Note, Task};

use super::{App, Pane, Purpose};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Title,
    Project,
    /// Its bookings from today on.
    Booked,
    Due,
    Estimate,
    Repeat,
    Activity,
}

/// What `j` `k` pick in the details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Field(Field),
    /// A note, by id.
    Note(i64),
}

impl Field {
    /// Its name in the pane, as quick add's prefix where it has one.
    pub(super) fn name(self) -> &'static str {
        match self {
            Field::Title => "title",
            Field::Project => "project",
            Field::Booked => "on",
            Field::Due => "due",
            Field::Estimate => "est",
            Field::Repeat => "every",
            Field::Activity => "activity",
        }
    }

    /// The input box's title while it's edited.
    pub(super) fn title(self) -> &'static str {
        match self {
            Field::Title => "Title",
            Field::Project => "Project",
            Field::Booked => "Bookings",
            Field::Due => "Due date",
            Field::Estimate => "Estimate",
            Field::Repeat => "Repeat",
            Field::Activity => "Activity",
        }
    }
}

/// The fields `task` has, in the pane's order. A subtask's project and
/// repeat are its task's, so it has neither.
pub(super) fn fields(task: &Task) -> Vec<Field> {
    let top = task.parent_id.is_none();
    [
        (Field::Title, true),
        (Field::Project, top),
        (Field::Booked, true),
        (Field::Due, true),
        (Field::Estimate, true),
        (Field::Repeat, top),
        (Field::Activity, true),
    ]
    .into_iter()
    .filter_map(|(field, has)| has.then_some(field))
    .collect()
}

impl App {
    /// `task`'s items in the pane's order: its fields, then its notes,
    /// newest first.
    pub(super) fn items(&self, task: &Task) -> Vec<Item> {
        let notes = self.task_notes(task.id).map(|n| Item::Note(n.id));
        fields(task)
            .into_iter()
            .map(Item::Field)
            .chain(notes)
            .collect()
    }

    /// The task's notes, newest first.
    pub(super) fn task_notes(&self, id: i64) -> impl Iterator<Item = &Note> {
        self.notes.iter().rev().filter(move |n| n.task_id == id)
    }

    /// The item the pane is on, when it shows a task.
    pub(super) fn selected_item(&self) -> Option<Item> {
        let items = self.items(self.selected_task()?);
        items.get(self.detail_item.min(items.len() - 1)).copied()
    }

    pub(super) fn move_item(&mut self, delta: isize) {
        let Some(task) = self.selected_task() else {
            return;
        };
        let last = self.items(task).len() - 1;
        self.detail_item = self
            .detail_item
            .min(last)
            .saturating_add_signed(delta)
            .min(last);
    }

    /// `e` in the pane: the selected field on its own line, as it's
    /// written in quick add (a day as `2026-11-30`), or the selected note.
    pub(super) fn open_item(&mut self) {
        let (Some(task), Some(item)) = (self.selected_task(), self.selected_item()) else {
            return;
        };
        let field = match item {
            Item::Field(field) => field,
            Item::Note(id) => {
                let note = self.notes.iter().find(|n| n.id == id);
                let text = note.map(|n| n.text.clone()).unwrap_or_default();
                let cursor = text.chars().count();
                return self.open(Purpose::EditNote(id), text, cursor);
            }
        };
        let id = task.id;
        let task = task.clone();
        let text = match field {
            Field::Title => Some(task.title.clone()),
            Field::Project => self.project(task.project_id).map(|p| p.name.clone()),
            Field::Booked => Some(quick_add::format_slots(&self.future_slots(id))),
            Field::Due => task.due.map(|d| match task.due_time {
                Some(time) => format!("{d} {}", time.format("%H:%M")),
                None => d.to_string(),
            }),
            Field::Estimate => task.estimate_minutes.map(quick_add::format_estimate),
            Field::Repeat => task.repeat.map(|r| r.to_string()),
            Field::Activity => task.activity.clone(),
        }
        .unwrap_or_default();
        let cursor = text.chars().count();
        self.open(Purpose::Field(id, field), text, cursor);
    }

    /// Sets `field` of task `id` from `text`, the rest as it was.
    pub(super) fn save_field(
        &mut self,
        id: i64,
        field: Field,
        text: &str,
    ) -> Result<Change, DbError> {
        let task = self
            .task(id)
            .ok_or_else(|| DbError::Invalid(format!("There's no task #{id}.")))?;
        let mut draft = Draft {
            title: task.title.clone(),
            project: match task.parent_id {
                Some(_) => None,
                None => self.project(task.project_id).map(|p| p.name.clone()),
            },
            due: task.due,
            due_time: task.due_time,
            bookings: self.future_slots(id),
            estimate_minutes: task.estimate_minutes,
            repeat: task.repeat,
            activity: task.activity.clone(),
        };
        let text = text.trim();
        let value = (!text.is_empty()).then_some(text);
        let invalid = DbError::Invalid;
        match field {
            Field::Title => draft.title = text.to_string(),
            Field::Project => draft.project = value.map(str::to_string),
            Field::Booked => {
                let slots = quick_add::parse_slots(text, self.today).map_err(invalid)?;
                return self.db.set_bookings(id, &slots, self.today);
            }
            // A day, and maybe a time: `fri 17:00`.
            Field::Due => {
                let mut words = text.split_whitespace();
                draft.due = words
                    .next()
                    .map(|v| quick_add::parse_date(v, self.today))
                    .transpose()
                    .map_err(invalid)?;
                draft.due_time = match words.next() {
                    Some(v) => Some(
                        quick_add::parse_time(v)
                            .ok_or_else(|| invalid(format!("{v} isn't a time; try 17:00.")))?,
                    ),
                    None => None,
                };
            }
            Field::Estimate => {
                draft.estimate_minutes = value
                    .map(quick_add::parse_estimate)
                    .transpose()
                    .map_err(invalid)?;
            }
            Field::Repeat => {
                draft.repeat = value
                    .map(|v| {
                        Repeat::parse(v).ok_or_else(|| {
                            format!(
                                "{v} isn't a repeat; try day, weekday, week, month, mon,thu or 2w."
                            )
                        })
                    })
                    .transpose()
                    .map_err(invalid)?;
            }
            // As quick add writes it or not: `@"deep work"` or deep work.
            Field::Activity => {
                draft.activity = value.map(|v| {
                    let v = v.strip_prefix('@').unwrap_or(v);
                    v.trim_matches('"').trim().to_string()
                });
            }
        }
        self.db.edit_task(id, &draft, self.today)
    }

    /// Focus the details, when they're on screen.
    pub(super) fn focus_details(&mut self) {
        if self.details_shown.get() {
            self.focus = Pane::Details;
        }
    }
}
