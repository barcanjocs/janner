//! A task's details as a front end lists them: its fields, then its
//! notes; each field shown and edited on its own, written as quick add
//! writes it (a day as `2026-11-30`), empty clearing it.

use crate::db::{Change, DbError};
use crate::planner::Planner;
use crate::quick_add;
use crate::repeat::Repeat;
use crate::task::{Draft, Task};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Title,
    /// A subtask's task, in place of a project: opened, it goes there.
    Parent,
    Project,
    /// Its bookings from today on.
    Booked,
    Due,
    Estimate,
    Repeat,
    Activity,
}

/// A line of a task's details: a field, or a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Field(Field),
    /// Its description, under its title (none yet: there to add one).
    Description,
    /// A note, by id.
    Note(i64),
    /// A project's or an area's name or field, on its page.
    Page(PageField),
}

/// A project's page's fields, each edited on its own as a task's are
/// (an area's page has its name alone).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageField {
    Name,
    Area,
    Due,
    Activity,
}

impl PageField {
    /// Its name in the details.
    pub fn name(self) -> &'static str {
        match self {
            PageField::Name => "name",
            PageField::Area => "area",
            PageField::Due => "due",
            PageField::Activity => "activity",
        }
    }

    /// What it's called while it's edited.
    pub fn title(self) -> &'static str {
        match self {
            PageField::Name => "Name",
            PageField::Area => "Area",
            PageField::Due => "Due date",
            PageField::Activity => "Activity",
        }
    }
}

impl Field {
    /// Its name in the details, as quick add's prefix where it has one.
    pub fn name(self) -> &'static str {
        match self {
            Field::Title => "title",
            Field::Parent => "parent",
            Field::Project => "project",
            Field::Booked => "on",
            Field::Due => "due",
            Field::Estimate => "est",
            Field::Repeat => "every",
            Field::Activity => "activity",
        }
    }

    /// What it's called while it's edited.
    pub fn title(self) -> &'static str {
        match self {
            Field::Title => "Title",
            Field::Parent => "Parent",
            Field::Project => "Project",
            Field::Booked => "Bookings",
            Field::Due => "Due date",
            Field::Estimate => "Estimate",
            Field::Repeat => "Repeat",
            Field::Activity => "Activity",
        }
    }
}

/// The fields `task` has, in order. A subtask has its task, its parent;
/// its project is its task's (shown, opened to go there, not edited),
/// and it has no repeat.
pub fn fields(task: &Task) -> Vec<Field> {
    let top = task.parent_id.is_none();
    [
        (Field::Title, true),
        (Field::Parent, !top),
        (Field::Project, true),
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

impl Planner {
    /// `task`'s items in order: its title, its description, its other
    /// fields, then its notes, newest first.
    pub fn items(&self, task: &Task) -> Vec<Item> {
        let notes = self.task_notes(task.id).map(|n| Item::Note(n.id));
        let mut items = fields(task)
            .into_iter()
            .map(Item::Field)
            .collect::<Vec<_>>();
        items.insert(1.min(items.len()), Item::Description);
        items.extend(notes);
        items
    }

    /// A project's or an area's items, on its page in the details, in
    /// the order they're shown, as a task's: its name, its description,
    /// a project's fields, then the notes, newest first.
    pub fn scope_items(&self, on: crate::task::NoteOn) -> Vec<Item> {
        let mut items = vec![Item::Page(PageField::Name), Item::Description];
        if let crate::task::NoteOn::Project(_) = on {
            items.extend([PageField::Area, PageField::Due, PageField::Activity].map(Item::Page));
        }
        items.extend(self.notes_on(on).map(|n| Item::Note(n.id)));
        items
    }

    /// `on`'s `field` as it's edited: the name, the area's name, the due
    /// day (`2027-03-01`), the activity; empty when it isn't set.
    pub fn page_field_text(&self, on: crate::task::NoteOn, field: PageField) -> String {
        use crate::task::NoteOn;
        match (on, field) {
            (NoteOn::Area(id), PageField::Name) => self.area(Some(id)).map(|a| a.name.clone()),
            (NoteOn::Project(id), field) => self.project(Some(id)).and_then(|p| match field {
                PageField::Name => Some(p.name.clone()),
                PageField::Area => self.area(p.area_id).map(|a| a.name.clone()),
                PageField::Due => p.target.map(|d| d.to_string()),
                PageField::Activity => p.activity.clone(),
            }),
            _ => None,
        }
        .unwrap_or_default()
    }

    /// `field` of `task` as it's edited: as quick add writes it, empty
    /// when it isn't set.
    pub fn field_text(&self, task: &Task, field: Field) -> String {
        match field {
            Field::Title => Some(task.title.clone()),
            Field::Parent => task
                .parent_id
                .and_then(|p| self.task(p))
                .map(|p| p.title.clone()),
            Field::Project => self.place_name(task),
            Field::Booked => Some(quick_add::format_slots(&self.future_slots(task.id))),
            Field::Due => task.due.map(|d| match task.due_time {
                Some(time) => format!("{d} {}", time.format("%H:%M")),
                None => d.to_string(),
            }),
            Field::Estimate => task.estimate_minutes.map(quick_add::format_estimate),
            Field::Repeat => task.repeat.map(|r| r.to_string()),
            Field::Activity => task.activity.clone(),
        }
        .unwrap_or_default()
    }

    /// Sets `field` of task `id` from `text`, the rest as it was; `record`
    /// the change after.
    pub fn save_field(&mut self, id: i64, field: Field, text: &str) -> Result<Change, DbError> {
        let today = self.today();
        let task = self
            .task(id)
            .ok_or_else(|| DbError::Invalid(format!("There's no task #{id}.")))?;
        let mut draft = Draft {
            title: task.title.clone(),
            project: match task.parent_id {
                Some(_) => None,
                None => self.project(task.project_id).map(|p| p.name.clone()),
            },
            section: match task.parent_id {
                Some(_) => None,
                None => self.section(task.section_id).map(|s| s.name.clone()),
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
            // Opened, it goes to the task (the front ends): not edited.
            Field::Parent => {
                return Err(invalid("A subtask stays under its task.".to_string()));
            }
            Field::Project => {
                (draft.project, draft.section) = match value {
                    Some(value) => quick_add::split_place(value),
                    None => (None, None),
                }
            }
            Field::Booked => {
                let slots = quick_add::parse_slots(text, today).map_err(invalid)?;
                return self.db.set_bookings(id, &slots, today);
            }
            // A day, and maybe a time: `fri 17:00`.
            Field::Due => {
                let mut words = text.split_whitespace();
                draft.due = words
                    .next()
                    .map(|v| quick_add::parse_date(v, today))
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
        self.db.edit_task(id, &draft, today)
    }
}
