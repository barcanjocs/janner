//! The details pane's fields: which a task has, the text each is edited
//! as, and saving one. `j` `k` pick a field when the pane is focused, and
//! `e` (or `Enter`) opens it on its own line; empty clears it.

use crate::db::{Change, DbError};
use crate::quick_add;
use crate::repeat::Repeat;
use crate::task::{Draft, Task};

use super::{App, Pane, Purpose};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Title,
    Project,
    Scheduled,
    Due,
    Estimate,
    Repeat,
    Activity,
    Notes,
}

impl Field {
    /// Its name in the pane, as quick add's prefix where it has one.
    pub(super) fn name(self) -> &'static str {
        match self {
            Field::Title => "title",
            Field::Project => "project",
            Field::Scheduled => "on",
            Field::Due => "due",
            Field::Estimate => "est",
            Field::Repeat => "every",
            Field::Activity => "activity",
            Field::Notes => "notes",
        }
    }

    /// The input line's label while it's edited.
    pub(super) fn label(self) -> &'static str {
        match self {
            Field::Title => "Title: ",
            Field::Project => "Project: ",
            Field::Scheduled => "On: ",
            Field::Due => "Due: ",
            Field::Estimate => "Estimate: ",
            Field::Repeat => "Every: ",
            Field::Activity => "Activity: ",
            Field::Notes => "Notes: ",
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
        (Field::Scheduled, true),
        (Field::Due, true),
        (Field::Estimate, true),
        (Field::Repeat, top),
        (Field::Activity, true),
        (Field::Notes, true),
    ]
    .into_iter()
    .filter_map(|(field, has)| has.then_some(field))
    .collect()
}

impl App {
    /// The field the pane is on, when it shows a task.
    pub(super) fn selected_field(&self) -> Option<Field> {
        let fields = fields(self.selected_task()?);
        fields.get(self.detail_field.min(fields.len() - 1)).copied()
    }

    pub(super) fn move_field(&mut self, delta: isize) {
        let Some(task) = self.selected_task() else {
            return;
        };
        let last = fields(task).len() - 1;
        self.detail_field = self
            .detail_field
            .min(last)
            .saturating_add_signed(delta)
            .min(last);
    }

    /// `e` in the pane: the selected field on its own line, as it's
    /// written in quick add (a day as `2026-11-30`).
    pub(super) fn open_field(&mut self) {
        let (Some(task), Some(field)) = (self.selected_task(), self.selected_field()) else {
            return;
        };
        if field == Field::Notes {
            return self.open_notes();
        }
        let id = task.id;
        let text = match field {
            Field::Title => Some(task.title.clone()),
            Field::Project => self.project(task.project_id).map(|p| p.name.clone()),
            Field::Scheduled => task.scheduled.map(|d| d.to_string()),
            Field::Due => task.due.map(|d| d.to_string()),
            Field::Estimate => task.estimate_minutes.map(quick_add::format_estimate),
            Field::Repeat => task.repeat.map(|r| r.to_string()),
            Field::Activity => task.activity.clone(),
            Field::Notes => None,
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
            scheduled: task.scheduled,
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
            Field::Scheduled => {
                draft.scheduled = value
                    .map(|v| quick_add::parse_date(v, self.today))
                    .transpose()
                    .map_err(invalid)?;
            }
            Field::Due => {
                draft.due = value
                    .map(|v| quick_add::parse_date(v, self.today))
                    .transpose()
                    .map_err(invalid)?;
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
            Field::Notes => return self.db.set_notes(id, text),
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
