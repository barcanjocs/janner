//! What a front end does to the planner, each as one call: it makes the
//! change through the db and says what happened, in a sentence a front
//! end can show as it is ("Deleted call the bank and its 2 subtasks.").
//! None of them records the change: the front end hands `Done::change` to
//! `Planner::record` (with whatever it does around that, such as asking
//! for focus after work ends), and adds its own hints to the summary.

use chrono::{DateTime, Days, Local, NaiveDate, Utc};

use crate::booking::{self, clock};
use crate::days::fmt_day;
use crate::db::{Change, DbError};
use crate::describe::plural;
use crate::details::Field;
use crate::planner::Planner;
use crate::quick_add;
use crate::session::{Detour, FOCUS};
use crate::task::{NoteOn, Status, Task};
use crate::views::{board_column, board_status};

/// Where a project is dropped in the sidebar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ProjectDrop {
    /// On another project: where it is, in its area.
    Project(i64),
    /// On an area: last in it.
    Area(i64),
    /// Out of any area: last of the projects in none.
    NoArea,
}

/// A change made, and what to say about it.
#[derive(Debug)]
pub struct Done {
    pub change: Change,
    /// What happened, as a sentence.
    pub summary: String,
    /// The task it was about, for a front end to select; none when the
    /// selection should stay (a capture, a project renamed).
    pub task: Option<i64>,
    /// The note it wrote.
    pub note: Option<i64>,
}

impl Done {
    pub(crate) fn new(change: Change, summary: impl Into<String>, task: Option<i64>) -> Self {
        Self {
            change,
            summary: summary.into(),
            task,
            note: None,
        }
    }
}

fn invalid<T>(why: impl Into<String>) -> Result<T, DbError> {
    Err(DbError::Invalid(why.into()))
}

impl Planner {
    fn task_or_err(&self, id: i64) -> Result<Task, DbError> {
        match self.task(id) {
            Some(task) => Ok(task.clone()),
            None => invalid(format!("There's no task #{id}.")),
        }
    }

    /// A task from quick add's `line`, as a subtask of `parent` when given.
    pub fn add(&mut self, line: &str, parent: Option<i64>) -> Result<Done, DbError> {
        let today = self.today();
        let draft = quick_add::parse(line, today).map_err(DbError::Invalid)?;
        let (id, change) = self.db.add_task(&draft, parent, today)?;
        Ok(Done::new(
            change,
            format!("Added {}.", draft.title),
            Some(id),
        ))
    }

    /// A task from `line`, worked on at once.
    pub fn add_and_work(&mut self, line: &str) -> Result<Done, DbError> {
        let today = self.today();
        let draft = quick_add::parse(line, today).map_err(DbError::Invalid)?;
        let (id, mut change) = self.db.add_task(&draft, None, today)?;
        match self.db.start_work(id, self.now()) {
            Ok(started) => change.absorb(started),
            Err(e) => {
                // Not half done: the task goes too.
                let _ = self.db.undo(&change);
                return Err(e);
            }
        }
        Ok(Done::new(
            change,
            format!("Working on {}.", draft.title),
            Some(id),
        ))
    }

    /// A task caught on the way, into its project or the Inbox; the
    /// selection stays where it is.
    pub fn capture(&mut self, line: &str) -> Result<Done, DbError> {
        let today = self.today();
        let draft = quick_add::parse(line, today).map_err(DbError::Invalid)?;
        let to = draft
            .project
            .clone()
            .unwrap_or_else(|| "the Inbox".to_string());
        let (_, change) = self.db.add_task(&draft, None, today)?;
        Ok(Done::new(
            change,
            format!("Captured {} to {to}.", draft.title),
            None,
        ))
    }

    /// Task `id` rewritten from quick add's `line`.
    pub fn edit(&mut self, id: i64, line: &str) -> Result<Done, DbError> {
        let today = self.today();
        let draft = quick_add::parse(line, today).map_err(DbError::Invalid)?;
        let change = self.db.edit_task(id, &draft, today)?;
        let summary = format!("Saved {}.", draft.title.trim());
        Ok(Done::new(change, summary, Some(id)))
    }

    /// One field of task `id`, from `text` (see `details`).
    pub fn edit_field(&mut self, id: i64, field: Field, text: &str) -> Result<Done, DbError> {
        let change = self.save_field(id, field, text)?;
        let title = self.task(id).map_or(String::new(), |t| t.title.clone());
        Ok(Done::new(change, format!("Saved {title}."), Some(id)))
    }

    /// A note on task `id`, dated now.
    pub fn note(&mut self, id: i64, text: &str) -> Result<Done, DbError> {
        let (note, change) = self.db.add_note(id, text, self.now())?;
        let title = self.task(id).map_or(String::new(), |t| t.title.clone());
        Ok(Done {
            note: Some(note),
            ..Done::new(change, format!("Noted on {title}."), Some(id))
        })
    }

    /// A note on a project or an area (or a task), dated now.
    pub fn note_on(&mut self, on: NoteOn, text: &str) -> Result<Done, DbError> {
        if let NoteOn::Task(id) = on {
            return self.note(id, text);
        }
        let (note, change) = self.db.add_note_on(on, text, self.now())?;
        Ok(Done {
            note: Some(note),
            ..Done::new(change, format!("Noted on {}.", self.name_of(on)), None)
        })
    }

    /// What a note on `on` is on, by name.
    fn name_of(&self, on: NoteOn) -> String {
        match on {
            NoteOn::Task(id) => self.task(id).map(|t| t.title.clone()),
            NoteOn::Project(id) => self.project(Some(id)).map(|p| p.name.clone()),
            NoteOn::Area(id) => self.area(Some(id)).map(|a| a.name.clone()),
        }
        .unwrap_or_default()
    }

    /// Project `id`'s description, set or (empty) taken away.
    pub fn describe_project(&mut self, id: i64, text: &str) -> Result<Done, DbError> {
        let had = self
            .project(Some(id))
            .ok_or_else(|| DbError::Invalid(format!("There's no project #{id}.")))?
            .description
            .is_some();
        let change = self.db.set_project_description(id, text)?;
        Ok(Done::new(change, described(had, text), None))
    }

    /// Area `id`'s description, set or (empty) taken away.
    pub fn describe_area(&mut self, id: i64, text: &str) -> Result<Done, DbError> {
        let had = self
            .area(Some(id))
            .ok_or_else(|| DbError::Invalid(format!("There's no area #{id}.")))?
            .description
            .is_some();
        let change = self.db.set_area_description(id, text)?;
        Ok(Done::new(change, described(had, text), None))
    }

    /// Project `id`'s due date set (none: no due date).
    pub fn set_project_target(
        &mut self,
        id: i64,
        target: Option<chrono::NaiveDate>,
    ) -> Result<Done, DbError> {
        let change = self.db.set_project_target(id, target)?;
        let name = self.name_of(NoteOn::Project(id));
        let summary = match target {
            Some(day) => format!("{name} is due {}.", fmt_day(day, self.today())),
            None => format!("{name} has no due date now."),
        };
        Ok(Done::new(change, summary, None))
    }

    /// Task `id`'s description, set or (empty) taken away.
    pub fn describe(&mut self, id: i64, text: &str) -> Result<Done, DbError> {
        let had = self.task_or_err(id)?.description.is_some();
        let change = self.db.set_description(id, text)?;
        Ok(Done::new(change, described(had, text), Some(id)))
    }

    pub fn edit_note(&mut self, id: i64, text: &str) -> Result<Done, DbError> {
        let task = self
            .notes()
            .iter()
            .find(|n| n.id == id)
            .and_then(|n| n.task_id());
        let change = self.db.edit_note(id, text)?;
        let summary = match text.trim().is_empty() {
            true => "Deleted the note.",
            false => "Saved the note.",
        };
        Ok(Done::new(change, summary, task))
    }

    /// Project `id` renamed, from a line like quick add's: its name, and
    /// maybe `@activity`.
    pub fn rename_project(&mut self, id: i64, line: &str) -> Result<Done, DbError> {
        let line = quick_add::parse_project(line, self.today()).map_err(DbError::Invalid)?;
        let change = self.db.edit_project(
            id,
            &line.name,
            line.activity.as_deref(),
            line.area.as_deref(),
            line.color,
            line.target,
        )?;
        Ok(Done::new(
            change,
            format!("Saved {}.", line.name.trim()),
            None,
        ))
    }

    /// Project `id`'s `field` set from `text`, the rest as it was; empty
    /// clears it (a name can't be).
    pub fn edit_project_field(
        &mut self,
        id: i64,
        field: crate::details::PageField,
        text: &str,
    ) -> Result<Done, DbError> {
        use crate::details::PageField;
        let project = self
            .project(Some(id))
            .ok_or_else(|| DbError::Invalid(format!("There's no project #{id}.")))?;
        let mut name = project.name.clone();
        let mut activity = project.activity.clone();
        let mut area = self.area(project.area_id).map(|a| a.name.clone());
        let mut target = project.target;
        let color = project.color;
        let text = text.trim();
        let value = (!text.is_empty()).then(|| text.to_string());
        match field {
            PageField::Name => match value {
                Some(value) => name = value,
                None => return Err(DbError::Invalid("A project needs a name.".to_string())),
            },
            PageField::Area => area = value,
            PageField::Due => {
                target = value
                    .map(|v| quick_add::parse_date(&v, self.today()))
                    .transpose()
                    .map_err(DbError::Invalid)?;
            }
            // As quick add writes it or not: `@"deep work"` or deep work.
            PageField::Activity => {
                activity = value.map(|v| {
                    let v = v.strip_prefix('@').unwrap_or(&v);
                    v.trim_matches('"').trim().to_string()
                });
            }
        }
        let change = self.db.edit_project(
            id,
            &name,
            activity.as_deref(),
            area.as_deref(),
            color,
            target,
        )?;
        Ok(Done::new(change, format!("Saved {name}."), None))
    }

    /// Sets `status` on task `id`, or back to to do when it has it. A
    /// repeating task's next one is made, and the summary says when.
    pub fn toggle_status(&mut self, id: i64, status: Status) -> Result<Done, DbError> {
        let task = self.task_or_err(id)?;
        let today = self.today();
        let status = match task.status == status {
            true => Status::Todo,
            false => status,
        };
        // Closing it closes its open subtasks too (Db::set_status).
        let open_subtasks = match status.is_closed() && !task.status.is_closed() {
            true => self
                .tasks()
                .iter()
                .filter(|t| t.parent_id == Some(id) && !t.status.is_closed())
                .count(),
            false => 0,
        };
        let with = match open_subtasks {
            0 => String::new(),
            n => format!(" and its {}", plural(n, "open subtask")),
        };
        let mut summary = match status {
            Status::Todo if task.status == Status::Doing => {
                format!("Put {} back to to do.", task.title)
            }
            Status::Todo => format!("Reopened {}.", task.title),
            Status::Doing => format!("Started {}.", task.title),
            Status::Done => format!("Finished {}{with}.", task.title),
            Status::Dropped => format!("Dropped {}{with}.", task.title),
        };
        if let Some(rule) = task.repeat
            && status.is_closed()
            && !task.status.is_closed()
        {
            let first_booked = self.bookings_of(id).map(|b| b.day).min();
            let anchor = [task.due, first_booked]
                .into_iter()
                .flatten()
                .min()
                .unwrap_or(today);
            let next = rule.roll(anchor, today);
            summary = format!("{summary} Next: {}.", fmt_day(next, today));
        }
        let change = self.db.set_status(id, status, today)?;
        Ok(Done::new(change, summary, Some(id)))
    }

    /// Work on task `id` from now, ending what runs.
    pub fn work_on(&mut self, id: i64) -> Result<Done, DbError> {
        let task = self.task_or_err(id)?;
        let change = self.db.start_work(id, self.now())?;
        Ok(Done::new(
            change,
            format!("Working on {}.", task.title),
            Some(id),
        ))
    }

    /// Stops what runs.
    pub fn stop(&mut self) -> Result<Done, DbError> {
        let Some(running) = self.running().cloned() else {
            return invalid("Nothing is being worked on.");
        };
        let summary = format!(
            "Stopped {} after {}.",
            self.session_name(&running),
            quick_add::format_estimate(running.duration(self.now()).num_minutes())
        );
        let change = self.db.stop(self.now())?;
        Ok(Done::new(change, summary, None))
    }

    /// Steps away from what runs into `detour`.
    pub fn step_away(&mut self, detour: Detour) -> Result<Done, DbError> {
        let change = self.db.start_detour(detour, self.now())?;
        Ok(Done::new(change, format!("{}.", detour.name()), None))
    }

    /// Back to the task worked on last.
    pub fn resume(&mut self) -> Result<Done, DbError> {
        let Some(task) = self.last_work_task().cloned() else {
            return invalid("No work to go back to yet.");
        };
        if self.running().is_some_and(|s| s.task_id == Some(task.id)) {
            return invalid(format!("Already working on {}.", task.title));
        }
        let change = self.db.start_work(task.id, self.now())?;
        Ok(Done::new(
            change,
            format!("Back to {}.", task.title),
            Some(task.id),
        ))
    }

    /// Time away from the running task, `since` to `back` (the user
    /// was gone, the computer idle or asleep): a detour, the work going
    /// on from `back`; or, as `None`, the work stopped when they left.
    pub fn count_away(
        &mut self,
        since: DateTime<Utc>,
        back: DateTime<Utc>,
        as_detour: Option<Detour>,
    ) -> Result<Done, DbError> {
        let Some((started, task)) = self.running().and_then(|s| {
            let task = self.task(s.task_id?)?;
            Some((s.started_at, task.clone()))
        }) else {
            return invalid("Nothing is being worked on.");
        };
        let since = since.max(started);
        let back = back.max(since);
        let change = self.db.count_away(since, back, as_detour)?;
        let hm = |t: DateTime<Utc>| t.with_timezone(&Local).format("%H:%M").to_string();
        let summary = match as_detour {
            Some(detour) => format!(
                "{} {}–{}, then back to {}.",
                detour.name(),
                hm(since),
                hm(back),
                task.title
            ),
            None => format!("Stopped {} at {}.", task.title, hm(since)),
        };
        // Not about a task to select: it's about time, wherever you are.
        Ok(Done::new(change, summary, None))
    }

    /// A new daily, last in the list.
    pub fn add_daily(&mut self, name: &str) -> Result<Done, DbError> {
        let (_, change) = self.db.add_daily(name, self.now())?;
        Ok(Done::new(
            change,
            format!("Added {} to the dailies.", name.trim()),
            None,
        ))
    }

    pub fn rename_daily(&mut self, id: i64, name: &str) -> Result<Done, DbError> {
        let change = self.db.rename_daily(id, name)?;
        Ok(Done::new(
            change,
            format!("Renamed to {}.", name.trim()),
            None,
        ))
    }

    /// Daily `id` off the list, its ratings kept.
    pub fn remove_daily(&mut self, id: i64) -> Result<Done, DbError> {
        let Some(daily) = self.daily(id).cloned() else {
            return invalid(format!("There's no daily #{id}."));
        };
        let change = self.db.archive_daily(id, self.now())?;
        Ok(Done::new(
            change,
            format!("Removed {} from the dailies.", daily.name),
            None,
        ))
    }

    /// Daily `id` one up the list, or down.
    pub fn move_daily(&mut self, id: i64, up: bool) -> Result<Done, DbError> {
        let name = self.daily(id).map_or(String::new(), |d| d.name.clone());
        let change = self.db.move_daily(id, up)?;
        let way = if up { "up" } else { "down" };
        Ok(Done::new(change, format!("Moved {name} {way}."), None))
    }

    /// Rates daily `id` on `day`, 1 to 5, or 0: not done that day. The
    /// rating it has already clears it.
    pub fn rate_daily(&mut self, id: i64, day: NaiveDate, rating: u8) -> Result<Done, DbError> {
        let Some(daily) = self.daily(id).cloned() else {
            return invalid(format!("There's no daily #{id}."));
        };
        let when = fmt_day(day, self.today());
        let (rating, summary) = match self.daily_rating(id, day) == Some(rating) {
            true => (None, format!("{} cleared for {when}.", daily.name)),
            false if rating == crate::dailies::NOT_DONE => {
                (Some(rating), format!("{}: not done {when}.", daily.name))
            }
            false => (
                Some(rating),
                format!("{}: {rating} for {when}.", daily.name),
            ),
        };
        let change = self.db.rate_daily(id, day, rating)?;
        Ok(Done::new(change, summary, None))
    }

    /// The running session's start moved by `minutes`.
    pub fn shift_start(&mut self, minutes: i64) -> Result<Done, DbError> {
        let change = self.db.shift_start(minutes, self.now())?;
        let started = self
            .db
            .sessions()?
            .into_iter()
            .find(|s| s.ended_at.is_none());
        let summary = match started {
            Some(s) => format!(
                "Started at {}.",
                s.started_at.with_timezone(&Local).format("%H:%M")
            ),
            None => String::new(),
        };
        Ok(Done::new(change, summary, None))
    }

    /// Rates session `id`'s focus, 1 to 5. A front end records it with
    /// `record_with_last`, so it's undone with the stop that asked.
    pub fn rate(&mut self, id: i64, focus: u8) -> Result<Done, DbError> {
        let change = self.db.set_focus(id, focus)?;
        let word = FOCUS[usize::from(focus.clamp(1, 5) - 1)];
        Ok(Done::new(
            change,
            format!("Rated your focus: {word}."),
            None,
        ))
    }

    /// Books task `id` on the day `days` from today (no time, the default
    /// length), unless it's booked then already; then takes that day's
    /// bookings off.
    pub fn toggle_day(&mut self, id: i64, days: u64) -> Result<Done, DbError> {
        let task = self.task_or_err(id)?;
        let today = self.today();
        let day = today + Days::new(days);
        let when = fmt_day(day, today);
        let (booked, change) = self.db.toggle_day(id, day)?;
        let summary = match booked {
            true => format!("{} is booked for {when}.", task.title),
            false => format!("{} isn't booked for {when} any more.", task.title),
        };
        Ok(Done::new(change, summary, Some(id)))
    }

    /// Task `id` taken off `day`: its bookings that day gone. Only ever
    /// takes off (`toggle_day` books too).
    pub fn take_off_day(&mut self, id: i64, day: NaiveDate) -> Result<Done, DbError> {
        let task = self.task_or_err(id)?;
        let when = fmt_day(day, self.today());
        if !self.bookings_of(id).any(|b| b.day == day) {
            return Err(DbError::Invalid(format!(
                "{} isn't booked for {when}.",
                task.title
            )));
        }
        let title = task.title.clone();
        let (_, change) = self.db.toggle_day(id, day)?;
        Ok(Done::new(
            change,
            format!("Took {title} off {when}."),
            Some(id),
        ))
    }

    /// Booking `id` taken away (the details' ✕ on it).
    pub fn remove_booking(&mut self, id: i64) -> Result<Done, DbError> {
        let (booking, change) = self.db.delete_booking(id)?;
        let title = self
            .task(booking.task_id)
            .map_or(String::new(), |t| t.title.clone());
        let when = crate::describe::fmt_booked(booking.slot(), self.today());
        Ok(Done::new(
            change,
            format!("Took {title} off {when}."),
            Some(booking.task_id),
        ))
    }

    /// Books task `id` on `day` from `start` for `minutes` (minutes from
    /// midnight).
    pub fn book(
        &mut self,
        id: i64,
        day: NaiveDate,
        start: i64,
        minutes: i64,
    ) -> Result<Done, DbError> {
        let task = self.task_or_err(id)?;
        let change = self
            .db
            .add_booking(id, booking::slot(day, start, minutes))?;
        let summary = format!(
            "Booked {} for {} {}–{}.",
            task.title,
            fmt_day(day, self.today()),
            clock(start),
            clock(start + minutes)
        );
        Ok(Done::new(change, summary, Some(id)))
    }

    /// Booking `id` moved to `day` from `start` for `minutes`: dragged on
    /// a timeline, or made longer or shorter there.
    pub fn move_booking(
        &mut self,
        id: i64,
        day: NaiveDate,
        start: i64,
        minutes: i64,
    ) -> Result<Done, DbError> {
        let Some(booking) = self.bookings().iter().find(|b| b.id == id).cloned() else {
            return Err(DbError::Invalid("That booking is gone.".to_string()));
        };
        let task = self.task_or_err(booking.task_id)?;
        let change = self
            .db
            .move_booking(id, booking::slot(day, start, minutes))?;
        let summary = format!(
            "Moved {} to {} {}–{}.",
            task.title,
            fmt_day(day, self.today()),
            clock(start),
            clock(start + minutes)
        );
        Ok(Done::new(change, summary, Some(booking.task_id)))
    }

    /// A task from `line`, booked on `day` from `start` for `minutes`.
    pub fn add_in_slot(
        &mut self,
        line: &str,
        day: NaiveDate,
        start: i64,
        minutes: i64,
    ) -> Result<Done, DbError> {
        let today = self.today();
        let mut draft = quick_add::parse(line, today).map_err(DbError::Invalid)?;
        draft.bookings.push(booking::slot(day, start, minutes));
        let (id, change) = self.db.add_task(&draft, None, today)?;
        let summary = format!(
            "Added {}, booked {} {}–{}.",
            draft.title,
            fmt_day(day, today),
            clock(start),
            clock(start + minutes)
        );
        Ok(Done::new(change, summary, Some(id)))
    }

    /// Lets go of task `id`'s missed bookings (see `missed`).
    pub fn let_go_missed(&mut self, id: i64) -> Result<Done, DbError> {
        let task = self.task_or_err(id)?;
        let ids = self.missed(&task).iter().map(|b| b.id).collect::<Vec<_>>();
        let change = self.db.dismiss_bookings(&ids)?;
        Ok(Done::new(
            change,
            format!("Let go of {}'s missed booking.", task.title),
            Some(id),
        ))
    }

    /// Moves task `id` to project `name`, made if there's none by it;
    /// none moves it to the Inbox.
    pub fn move_to(&mut self, id: i64, name: Option<&str>) -> Result<Done, DbError> {
        let task = self.task_or_err(id)?;
        let summary = match name {
            None => format!("Moved {} to the Inbox.", task.title),
            Some(name) => {
                let exists = self
                    .projects()
                    .iter()
                    .any(|p| p.name.eq_ignore_ascii_case(name));
                match exists {
                    true => format!("Moved {} to {name}.", task.title),
                    false => format!("Moved {} to {name}, a new project.", task.title),
                }
            }
        };
        let change = self.save_field(id, Field::Project, name.unwrap_or(""))?;
        Ok(Done::new(change, summary, Some(id)))
    }

    /// Area `area`'s projects (`None`: those in none), in their order.
    fn projects_in(&self, area: Option<i64>) -> Vec<i64> {
        let mut projects = self
            .projects()
            .iter()
            .filter(|p| p.area_id == area)
            .collect::<Vec<_>>();
        projects.sort_by_key(|p| (p.position, p.id));
        projects.into_iter().map(|p| p.id).collect()
    }

    /// Project `id` dropped (dragged) in the sidebar: on a project, it
    /// takes that one's place and area (after it, when it came from above
    /// in the same area); on an area, last in it; else last in none.
    pub fn drop_project(&mut self, id: i64, onto: ProjectDrop) -> Result<Done, DbError> {
        let Some(project) = self.project(Some(id)).cloned() else {
            return invalid(format!("There's no project #{id}."));
        };
        let (area, before) = match onto {
            ProjectDrop::Project(target) if target == id => {
                return Ok(Done::new(Change::default(), String::new(), None));
            }
            ProjectDrop::Project(target) => match self.project(Some(target)) {
                Some(t) => (t.area_id, Some(target)),
                None => return invalid(format!("There's no project #{target}.")),
            },
            ProjectDrop::Area(area) => (Some(area), None),
            ProjectDrop::NoArea => (None, None),
        };
        let mut order = self.projects_in(area);
        let from = order.iter().position(|&p| p == id);
        order.retain(|&p| p != id);
        let at = match before.and_then(|t| order.iter().position(|&p| p == t)) {
            Some(at) if from.is_some_and(|from| from <= at) => at + 1,
            Some(at) => at,
            None => order.len(),
        };
        order.insert(at, id);
        let change = self.db.place_project(id, area, &order)?;
        let summary = match (area != project.area_id, self.area(area)) {
            (true, Some(a)) => format!("Moved {} to {}.", project.name, a.name),
            (true, None) => format!("Moved {} out of its area.", project.name),
            (false, _) => format!("Moved {}.", project.name),
        };
        Ok(Done::new(change, summary, None))
    }

    /// `J` `K` on a project in the sidebar: it down or up its area's.
    pub fn move_project(&mut self, id: i64, up: bool) -> Result<Done, DbError> {
        let Some(project) = self.project(Some(id)).cloned() else {
            return invalid(format!("There's no project #{id}."));
        };
        let mut order = self.projects_in(project.area_id);
        let at = order.iter().position(|&p| p == id).unwrap_or(0);
        let next = match up {
            true => at.checked_sub(1),
            false => Some(at + 1).filter(|&i| i < order.len()),
        };
        let Some(next) = next else {
            return Ok(Done::new(Change::default(), String::new(), None));
        };
        order.swap(at, next);
        let change = self.db.place_project(id, project.area_id, &order)?;
        let way = if up { "up" } else { "down" };
        Ok(Done::new(
            change,
            format!("Moved {} {way}.", project.name),
            None,
        ))
    }

    /// Area `id` dropped on area `onto`: in its place (after it, when it
    /// came from above).
    pub fn drop_area(&mut self, id: i64, onto: i64) -> Result<Done, DbError> {
        let name = self
            .area(Some(id))
            .map_or(String::new(), |a| a.name.clone());
        let mut order = self.areas().iter().map(|a| a.id).collect::<Vec<_>>();
        let from = order.iter().position(|&a| a == id);
        order.retain(|&a| a != id);
        let at = match order.iter().position(|&a| a == onto) {
            Some(at) if from.is_some_and(|from| from <= at) => at + 1,
            Some(at) => at,
            None => order.len(),
        };
        order.insert(at, id);
        let change = self.db.order_areas(&order)?;
        Ok(Done::new(change, format!("Moved {name}."), None))
    }

    /// A new project from its line: `name @activity a:area`.
    pub fn add_project(&mut self, line: &str) -> Result<Done, DbError> {
        let line = quick_add::parse_project(line, self.today()).map_err(DbError::Invalid)?;
        let (_, change) = self.db.add_project(
            &line.name,
            line.activity.as_deref(),
            line.area.as_deref(),
            line.color,
            line.target,
        )?;
        let summary = match &line.area {
            Some(area) => format!("Added the project {} to {area}.", line.name.trim()),
            None => format!("Added the project {}.", line.name.trim()),
        };
        Ok(Done::new(change, summary, None))
    }

    /// Project `id`'s dot coloured `color` (none: back to none).
    pub fn set_project_color(
        &mut self,
        id: i64,
        color: Option<crate::color::ProjectColor>,
    ) -> Result<Done, DbError> {
        let name = self
            .project(Some(id))
            .map_or(String::new(), |p| p.name.clone());
        let change = self.db.set_project_color(id, color)?;
        let summary = match color {
            Some(color) => format!("{name} is {} now.", color.as_str()),
            None => format!("{name} has no colour now."),
        };
        Ok(Done::new(change, summary, None))
    }

    /// A new area, last in the sidebar.
    pub fn add_area(&mut self, name: &str) -> Result<Done, DbError> {
        let (_, change) = self.db.add_area(name)?;
        Ok(Done::new(
            change,
            format!(
                "Added the area {}. a:{} on a project's line puts it there.",
                name.trim(),
                name.trim()
            ),
            None,
        ))
    }

    pub fn rename_area(&mut self, id: i64, name: &str) -> Result<Done, DbError> {
        let change = self.db.rename_area(id, name)?;
        Ok(Done::new(
            change,
            format!("Renamed to {}.", name.trim()),
            None,
        ))
    }

    /// Deletes area `id`; its projects stay, in none.
    pub fn delete_area(&mut self, id: i64) -> Result<Done, DbError> {
        let Some(area) = self.area(Some(id)).cloned() else {
            return invalid(format!("There's no area #{id}."));
        };
        let held = self
            .projects()
            .iter()
            .filter(|p| p.area_id == Some(id))
            .count();
        let change = self.db.delete_area(id)?;
        let summary = match held {
            0 => format!("Deleted the area {}.", area.name),
            n => format!(
                "Deleted the area {}; its {} stay, in none.",
                area.name,
                plural(n, "project")
            ),
        };
        Ok(Done::new(change, summary, None))
    }

    pub fn move_area(&mut self, id: i64, up: bool) -> Result<Done, DbError> {
        let name = self
            .area(Some(id))
            .map_or(String::new(), |a| a.name.clone());
        let change = self.db.move_area(id, up)?;
        let way = if up { "up" } else { "down" };
        Ok(Done::new(change, format!("Moved {name} {way}."), None))
    }

    /// A new section, last in project `project`.
    pub fn add_section(&mut self, project: i64, name: &str) -> Result<Done, DbError> {
        let Some(owner) = self.project(Some(project)).cloned() else {
            return invalid(format!("There's no project #{project}."));
        };
        let (_, change) = self.db.add_section(project, name)?;
        Ok(Done::new(
            change,
            format!("Added the section {} to {}.", name.trim(), owner.name),
            None,
        ))
    }

    pub fn rename_section(&mut self, id: i64, name: &str) -> Result<Done, DbError> {
        let change = self.db.rename_section(id, name)?;
        Ok(Done::new(
            change,
            format!("Renamed to {}.", name.trim()),
            None,
        ))
    }

    /// Deletes section `id`; its tasks stay in its project.
    pub fn delete_section(&mut self, id: i64) -> Result<Done, DbError> {
        let Some(section) = self.section(Some(id)).cloned() else {
            return invalid(format!("There's no section #{id}."));
        };
        let held = self
            .tasks()
            .iter()
            .filter(|t| t.section_id == Some(id))
            .count();
        let project = self
            .project(Some(section.project_id))
            .map_or(String::new(), |p| p.name.clone());
        let change = self.db.delete_section(id)?;
        let summary = match held {
            0 => format!("Deleted the section {}.", section.name),
            n => format!(
                "Deleted the section {}; its {} stay in {project}.",
                section.name,
                plural(n, "task")
            ),
        };
        Ok(Done::new(change, summary, None))
    }

    pub fn move_section(&mut self, id: i64, up: bool) -> Result<Done, DbError> {
        let name = self
            .section(Some(id))
            .map_or(String::new(), |s| s.name.clone());
        let change = self.db.move_section(id, up)?;
        let way = if up { "up" } else { "down" };
        Ok(Done::new(change, format!("Moved {name} {way}."), None))
    }

    /// Folds section `id` (its heading alone shows), or unfolds it.
    pub fn toggle_folded(&mut self, id: i64) -> Result<Done, DbError> {
        let Some(section) = self.section(Some(id)).cloned() else {
            return invalid(format!("There's no section #{id}."));
        };
        let change = self.db.set_folded(id, !section.folded)?;
        let summary = match section.folded {
            true => format!("Unfolded {}.", section.name),
            false => format!("Folded {}.", section.name),
        };
        Ok(Done::new(change, summary, None))
    }

    /// Task `id` one up among its siblings, or down: past the first or
    /// last of its section, into the one before or after (none, the
    /// project's own, comes first). A subtask stays under its task.
    pub fn move_task(&mut self, id: i64, up: bool) -> Result<Done, DbError> {
        let task = self.task_or_err(id)?;
        let order = |tasks: Vec<&Task>| {
            let mut tasks = tasks;
            tasks.sort_by_key(|t| (t.status.is_closed(), t.position, t.id));
            tasks.into_iter().map(|t| t.id).collect::<Vec<_>>()
        };
        let siblings = |section: Option<i64>| {
            order(
                self.tasks()
                    .iter()
                    .filter(|t| match task.parent_id {
                        Some(parent) => t.parent_id == Some(parent),
                        None => {
                            t.parent_id.is_none()
                                && t.project_id == task.project_id
                                && t.section_id == section
                        }
                    })
                    .collect(),
            )
        };
        let mut ids = siblings(task.section_id);
        let at = ids.iter().position(|&i| i == id).unwrap_or(0);
        let next = match up {
            true => at.checked_sub(1),
            false => Some(at + 1).filter(|&i| i < ids.len()),
        };
        if let Some(next) = next {
            ids.swap(at, next);
            let change = self.db.reorder_tasks(&ids, task.section_id)?;
            let way = if up { "up" } else { "down" };
            return Ok(Done::new(
                change,
                format!("Moved {} {way}.", task.title),
                Some(id),
            ));
        }
        // Past the end of its section: into the next one along.
        let Some(project) = task.project_id.filter(|_| task.parent_id.is_none()) else {
            return Ok(Done::new(Change::default(), String::new(), Some(id)));
        };
        let groups = std::iter::once(None)
            .chain(self.sections_of(project).map(|s| Some(s.id)))
            .collect::<Vec<_>>();
        let here = groups
            .iter()
            .position(|&g| g == task.section_id)
            .unwrap_or(0);
        let there = match up {
            true => here.checked_sub(1),
            false => Some(here + 1).filter(|&i| i < groups.len()),
        };
        let Some(target) = there.map(|i| groups[i]) else {
            return Ok(Done::new(Change::default(), String::new(), Some(id)));
        };
        let mut ids = siblings(target);
        match up {
            true => ids.push(id),
            false => ids.insert(0, id),
        }
        let change = self.db.reorder_tasks(&ids, target)?;
        let summary = match self.section(target) {
            Some(section) => format!("Moved {} to {}.", task.title, section.name),
            None => format!("Moved {} out of its section.", task.title),
        };
        Ok(Done::new(change, summary, Some(id)))
    }

    /// Task `id`'s siblings where it is, or would be in `section`: its
    /// task's subtasks, or its project's top-level tasks in that section;
    /// in their order, closed last.
    fn siblings(&self, task: &Task, section: Option<i64>) -> Vec<i64> {
        let mut tasks = self
            .tasks()
            .iter()
            .filter(|t| match task.parent_id {
                Some(parent) => t.parent_id == Some(parent),
                None => {
                    t.parent_id.is_none()
                        && t.project_id == task.project_id
                        && t.section_id == section
                }
            })
            .collect::<Vec<_>>();
        tasks.sort_by_key(|t| (t.status.is_closed(), t.position, t.id));
        tasks.into_iter().map(|t| t.id).collect()
    }

    /// A board's card to column `column` (0 To do, 1 Doing, 2 Done):
    /// its status set to the column's. Nothing when it's there already.
    pub fn move_to_column(&mut self, id: i64, column: usize) -> Result<Done, DbError> {
        let task = self.task_or_err(id)?;
        if board_column(task.status) == column.min(2) {
            return Ok(Done::new(Change::default(), String::new(), Some(id)));
        }
        self.toggle_status(id, board_status(column))
    }

    /// A board's card up or down its column, among the cards there; past
    /// either end of its band, into the band (section) before or after.
    pub fn move_card(&mut self, id: i64, up: bool) -> Result<Done, DbError> {
        let task = self.task_or_err(id)?;
        if task.parent_id.is_some() {
            return self.move_task(id, up);
        }
        let column = board_column(task.status);
        let in_column = |ids: &[i64]| {
            ids.iter()
                .copied()
                .filter(|&i| {
                    self.task(i)
                        .is_some_and(|t| board_column(t.status) == column)
                })
                .collect::<Vec<_>>()
        };
        let mut ids = self.siblings(&task, task.section_id);
        let cards = in_column(&ids);
        let at = cards.iter().position(|&i| i == id).unwrap_or(0);
        let next = match up {
            true => at.checked_sub(1),
            false => Some(at + 1).filter(|&i| i < cards.len()),
        };
        if let Some(next) = next {
            let (a, b) = (
                ids.iter().position(|&i| i == id).unwrap_or(0),
                ids.iter().position(|&i| i == cards[next]).unwrap_or(0),
            );
            ids.swap(a, b);
            let change = self.db.reorder_tasks(&ids, task.section_id)?;
            let way = if up { "up" } else { "down" };
            return Ok(Done::new(
                change,
                format!("Moved {} {way}.", task.title),
                Some(id),
            ));
        }
        let Some(project) = task.project_id else {
            return Ok(Done::new(Change::default(), String::new(), Some(id)));
        };
        let groups = std::iter::once(None)
            .chain(self.sections_of(project).map(|s| Some(s.id)))
            .collect::<Vec<_>>();
        let here = groups
            .iter()
            .position(|&g| g == task.section_id)
            .unwrap_or(0);
        let there = match up {
            true => here.checked_sub(1),
            false => Some(here + 1).filter(|&i| i < groups.len()),
        };
        let Some(target) = there.map(|i| groups[i]) else {
            return Ok(Done::new(Change::default(), String::new(), Some(id)));
        };
        let mut ids = self.siblings(&task, target);
        let cards = in_column(&ids);
        // Up: after the band's last card there; down: before its first.
        let at = match up {
            true => cards
                .last()
                .and_then(|last| ids.iter().position(|i| i == last))
                .map_or(ids.len(), |i| i + 1),
            false => cards
                .first()
                .and_then(|first| ids.iter().position(|i| i == first))
                .unwrap_or(0),
        };
        ids.insert(at, id);
        let change = self.db.reorder_tasks(&ids, target)?;
        let summary = match self.section(target) {
            Some(section) => format!("Moved {} to {}.", task.title, section.name),
            None => format!("Moved {} out of its section.", task.title),
        };
        Ok(Done::new(change, summary, Some(id)))
    }

    /// Task `id` dropped on task `onto` (dragged): where `onto` is, after
    /// it when it came from above in the same section, else before it. A
    /// subtask moves among its task's; a task dropped on a subtask goes by
    /// its task. Not into another project (`p` does that).
    pub fn drop_on_task(&mut self, id: i64, onto: i64) -> Result<Done, DbError> {
        let task = self.task_or_err(id)?;
        let mut target = self.task_or_err(onto)?;
        if task.parent_id.is_none()
            && let Some(parent) = target.parent_id
        {
            target = self.task_or_err(parent)?;
        }
        if target.id == id {
            return Ok(Done::new(Change::default(), String::new(), Some(id)));
        }
        if task.parent_id.is_some() && task.parent_id != target.parent_id {
            return invalid("A subtask moves among its own task's.");
        }
        if task.project_id != target.project_id {
            return invalid(format!(
                "{} is in another project: p moves it there.",
                task.title
            ));
        }
        let section = target.section_id;
        let mut ids = self.siblings(&task, section);
        let from = ids.iter().position(|&i| i == id);
        ids.retain(|&i| i != id);
        let at = ids.iter().position(|&i| i == target.id).unwrap_or(0);
        let came_from_above = from.is_some_and(|from| from <= at && section == task.section_id);
        ids.insert(if came_from_above { at + 1 } else { at }, id);
        let change = self.db.reorder_tasks(&ids, section)?;
        let summary = match (section != task.section_id, self.section(section)) {
            (true, Some(s)) => format!("Moved {} to {}.", task.title, s.name),
            (true, None) => format!("Moved {} out of its section.", task.title),
            (false, _) => format!("Moved {}.", task.title),
        };
        Ok(Done::new(change, summary, Some(id)))
    }

    /// Task `id` dropped on a heading: the top of section `section` of
    /// its project (`None`: the tasks in no section).
    pub fn drop_in_section(&mut self, id: i64, section: Option<i64>) -> Result<Done, DbError> {
        let task = self.task_or_err(id)?;
        if task.parent_id.is_some() {
            return invalid("A subtask stays with its task.");
        }
        if let Some(s) = self.section(section)
            && Some(s.project_id) != task.project_id
        {
            return invalid(format!(
                "{} is in another project: p moves it there.",
                task.title
            ));
        }
        let mut ids = self.siblings(&task, section);
        ids.retain(|&i| i != id);
        ids.insert(0, id);
        let change = self.db.reorder_tasks(&ids, section)?;
        let summary = match self.section(section) {
            Some(s) => format!("Moved {} to {}.", task.title, s.name),
            None => format!("Moved {} to the top.", task.title),
        };
        Ok(Done::new(change, summary, Some(id)))
    }

    /// Deletes task `id` and its subtasks.
    pub fn delete_task(&mut self, id: i64) -> Result<Done, DbError> {
        let task = self.task_or_err(id)?;
        let subtasks = self
            .tasks()
            .iter()
            .filter(|t| t.parent_id == Some(id))
            .count();
        let summary = match subtasks {
            0 => format!("Deleted {}.", task.title),
            1 => format!("Deleted {} and its subtask.", task.title),
            n => format!("Deleted {} and its {n} subtasks.", task.title),
        };
        let change = self.db.delete_task(id)?;
        Ok(Done::new(change, summary, None))
    }

    /// Deletes project `id`, keeping its tasks, without a project.
    pub fn delete_project(&mut self, id: i64) -> Result<Done, DbError> {
        let Some(name) = self.project(Some(id)).map(|p| p.name.clone()) else {
            return invalid(format!("There's no project #{id}."));
        };
        let change = self.db.delete_project(id)?;
        Ok(Done::new(
            change,
            format!("Deleted project {name}; its tasks are kept, without a project."),
            None,
        ))
    }

    /// Archives project `id`, or brings it back.
    pub fn set_archived(&mut self, id: i64, archive: bool) -> Result<Done, DbError> {
        let Some(name) = self.project(Some(id)).map(|p| p.name.clone()) else {
            return invalid(format!("There's no project #{id}."));
        };
        let change = self.db.set_archived(id, archive)?;
        let summary = match archive {
            true => format!("Archived {name}."),
            false => format!("Unarchived {name}."),
        };
        Ok(Done::new(change, summary, None))
    }

    /// Where `task` is: "for tomorrow", "with no day, in janner", "in the
    /// Inbox"; for saying where a task went that the view doesn't list.
    pub fn whereabouts(&self, task: &Task) -> String {
        match self.soonest(task) {
            Some(day) => format!("for {}", fmt_day(day, self.today())),
            None => match self.project(task.project_id) {
                Some(project) => format!("with no day, in {}", project.name),
                None => "in the Inbox".to_string(),
            },
        }
    }
}

/// What saving a description says: it saved it, deleted it (`had` one,
/// `text` empty), or there was nothing to save.
fn described(had: bool, text: &str) -> &'static str {
    match (had, text.trim().is_empty()) {
        (_, false) => "Saved the description.",
        (true, true) => "Deleted the description.",
        (false, true) => "No description to save.",
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::db::Db;

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    /// A planner on a throwaway db. `planner` first, so its connection
    /// closes before the dir is removed.
    struct Tmp {
        planner: Planner,
        dir: PathBuf,
    }

    impl Tmp {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "janner-actions-test-{}-{}",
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

        /// Does it and records it, as a front end would.
        fn act(&mut self, action: impl FnOnce(&mut Planner) -> Result<Done, DbError>) -> Done {
            let done = action(&mut self.planner).unwrap();
            let kept = Done {
                change: Change::default(),
                summary: done.summary.clone(),
                task: done.task,
                note: done.note,
            };
            self.planner.record(done.change).unwrap();
            kept
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_subtask_is_listed_on_its_own_days_as_a_task() {
        use crate::views::{Heading, Row, View, Views};
        let mut tmp = Tmp::new();
        let today = tmp.planner.today();
        let yesterday = today - chrono::Days::new(1);
        let paper = tmp
            .act(|p| p.add("write the paper p:research", None))
            .task
            .unwrap();
        let figures = tmp
            .act(|p| p.add(&format!("draw the figures on:{today}"), Some(paper)))
            .task
            .unwrap();
        let draft = tmp
            .act(|p| p.add(&format!("draft it on:{yesterday}"), Some(paper)))
            .task
            .unwrap();
        let rows = |p: &Planner, view| Views::new(p, false).build_rows(view);
        // Today: the subtask on its own, its task not being on today,
        // under its task's dimmed row (whose it is, not counted).
        let today_rows = rows(&tmp.planner, View::Today);
        assert_eq!(
            today_rows,
            [
                Row::Heading(Heading::Day(today)),
                Row::Parent(paper),
                Row::Task(figures)
            ]
        );
        assert!(tmp.planner.nested(&today_rows, 2));
        assert_eq!(tmp.planner.open_listed(&today_rows).len(), 1);
        assert_eq!(tmp.planner.open_listed(&today_rows)[0].id, figures);
        // It names its project (its task's), as a task does.
        let task = tmp.planner.task(figures).unwrap().clone();
        let said = Views::new(&tmp.planner, false)
            .row_details(&task, Some(Heading::Day(today)), true)
            .into_iter()
            .map(|s| s.text)
            .collect::<Vec<_>>();
        assert_eq!(said[0], "research");
        assert!(
            !said.iter().any(|s| s.contains("write the paper")),
            "{said:?}"
        );
        // The one missed: under Missed, on its own.
        let overview = rows(&tmp.planner, View::Overview);
        let missed = overview
            .iter()
            .position(|r| *r == Row::Heading(Heading::Missed))
            .unwrap();
        assert_eq!(
            overview[missed + 1..missed + 3],
            [Row::Parent(paper), Row::Task(draft)]
        );
        // Its task on today too: it carries both, each listed once.
        let done = tmp.planner.book(paper, today, 23 * 60, 30).unwrap();
        tmp.planner.record(done.change).unwrap();
        let today_rows = rows(&tmp.planner, View::Today);
        assert_eq!(
            today_rows,
            [
                Row::Heading(Heading::Day(today)),
                Row::Task(paper),
                Row::Task(figures),
                Row::Task(draft),
            ]
        );
        assert!(tmp.planner.nested(&today_rows, 2));
        assert_eq!(tmp.planner.open_listed(&today_rows).len(), 1);
    }

    #[test]
    fn a_missed_day_let_go_of_puts_a_task_back_in_the_inbox() {
        let mut tmp = Tmp::new();
        let yesterday = tmp.planner.today() - chrono::Days::new(1);
        let line = format!("call the bank on:{yesterday}");
        let id = tmp.act(|p| p.add(&line, None)).task.unwrap();
        let task = |p: &Planner| p.task(id).unwrap().clone();
        // Missed: it shows as that, not in the Inbox too.
        assert!(!tmp.planner.missed(&task(&tmp.planner)).is_empty());
        assert!(!tmp.planner.in_inbox(&task(&tmp.planner)));
        // Let go of: back in the Inbox, not lost.
        tmp.act(|p| p.let_go_missed(id));
        assert!(tmp.planner.missed(&task(&tmp.planner)).is_empty());
        assert!(tmp.planner.in_inbox(&task(&tmp.planner)));
        // Booked again: dealt with, out of it.
        let today = format!("{}", tmp.planner.today());
        tmp.act(|p| p.edit_field(id, crate::details::Field::Booked, &today));
        assert!(!tmp.planner.in_inbox(&task(&tmp.planner)));
        // Done, with a day once: not the Inbox's.
        tmp.act(|p| p.toggle_status(id, Status::Done));
        assert!(!tmp.planner.in_inbox(&task(&tmp.planner)));
    }

    #[test]
    fn a_task_goes_in_progress_without_a_session() {
        let mut tmp = Tmp::new();
        let id = tmp.act(|p| p.add("tidy the desk", None)).task.unwrap();
        let status = |tmp: &Tmp| tmp.planner.task(id).unwrap().status;
        let started = tmp.act(|p| p.toggle_status(id, Status::Doing));
        assert_eq!(started.summary, "Started tidy the desk.");
        assert_eq!(status(&tmp), Status::Doing);
        assert!(tmp.planner.running().is_none());
        // Again: back to to do.
        let back = tmp.act(|p| p.toggle_status(id, Status::Doing));
        assert_eq!(back.summary, "Put tidy the desk back to to do.");
        assert_eq!(status(&tmp), Status::Todo);
    }

    #[test]
    fn closing_a_task_closes_its_open_subtasks_in_one_undo() {
        let mut tmp = Tmp::new();
        let id = tmp
            .act(|p| p.add("write the paper p:paper", None))
            .task
            .unwrap();
        let mut subs = Vec::new();
        for title in ["draft", "figures", "references"] {
            subs.push(tmp.act(|p| p.add(title, Some(id))).task.unwrap());
        }
        // One already done stays as it was.
        tmp.act(|p| p.toggle_status(subs[0], Status::Done));
        let status = |p: &Planner, id: i64| p.task(id).unwrap().status;
        let done = tmp.act(|p| p.toggle_status(id, Status::Done));
        assert_eq!(
            done.summary,
            "Finished write the paper and its 2 open subtasks."
        );
        for &sub in &subs {
            assert_eq!(status(&tmp.planner, sub), Status::Done);
        }
        // One undo: the task and the two subtasks open again; the first
        // stays done.
        tmp.planner.undo().unwrap();
        assert_eq!(status(&tmp.planner, id), Status::Todo);
        assert_eq!(status(&tmp.planner, subs[0]), Status::Done);
        assert_eq!(status(&tmp.planner, subs[1]), Status::Todo);
        assert_eq!(status(&tmp.planner, subs[2]), Status::Todo);
        // Dropped, they're dropped; reopened, they stay so.
        let dropped = tmp.act(|p| p.toggle_status(id, Status::Dropped));
        assert_eq!(
            dropped.summary,
            "Dropped write the paper and its 2 open subtasks."
        );
        assert_eq!(status(&tmp.planner, subs[2]), Status::Dropped);
        tmp.act(|p| p.toggle_status(id, Status::Dropped));
        assert_eq!(status(&tmp.planner, id), Status::Todo);
        assert_eq!(status(&tmp.planner, subs[2]), Status::Dropped);
    }

    #[test]
    fn actions_say_what_they_did_and_about_which_task() {
        let mut tmp = Tmp::new();
        let added = tmp.act(|p| p.add("call the bank p:home", None));
        assert_eq!(added.summary, "Added call the bank.");
        let id = added.task.unwrap();
        let sub = tmp.act(|p| p.add("ask about the fee", Some(id)));
        assert_eq!(sub.summary, "Added ask about the fee.");

        let noted = tmp.act(|p| p.note(id, "they said Monday"));
        assert_eq!(
            (noted.task, noted.summary.as_str()),
            (Some(id), "Noted on call the bank.")
        );
        assert!(noted.note.is_some());

        let done = tmp.act(|p| p.toggle_status(id, Status::Done));
        assert_eq!(
            done.summary,
            "Finished call the bank and its 1 open subtask."
        );
        // Again: back to to do.
        let reopened = tmp.act(|p| p.toggle_status(id, Status::Done));
        assert_eq!(reopened.summary, "Reopened call the bank.");

        let moved = tmp.act(|p| p.move_to(id, Some("errands")));
        assert_eq!(
            moved.summary,
            "Moved call the bank to errands, a new project."
        );
        let moved = tmp.act(|p| p.move_to(id, Some("home")));
        assert_eq!(moved.summary, "Moved call the bank to home.");
        let task = tmp.planner.task(id).unwrap().clone();
        assert_eq!(tmp.planner.whereabouts(&task), "with no day, in home");

        let deleted = tmp.act(|p| p.delete_task(id));
        assert_eq!(deleted.summary, "Deleted call the bank and its subtask.");
        assert_eq!(deleted.task, None);
        assert!(tmp.planner.tasks().is_empty());
    }

    #[test]
    fn a_repeating_task_says_when_the_next_is() {
        let mut tmp = Tmp::new();
        let id = tmp
            .act(|p| p.add("water plants every:day", None))
            .task
            .unwrap();
        let done = tmp.act(|p| p.toggle_status(id, Status::Done));
        assert_eq!(done.summary, "Finished water plants. Next: tomorrow.");
    }

    #[test]
    fn work_stop_and_resume() {
        let mut tmp = Tmp::new();
        let err = tmp.planner.stop().unwrap_err().to_string();
        assert!(err.contains("Nothing is being worked on"), "{err}");
        assert!(tmp.planner.resume().is_err());
        let id = tmp.act(|p| p.add("write", None)).task.unwrap();
        let working = tmp.act(|p| p.work_on(id));
        assert_eq!(working.summary, "Working on write.");
        assert!(tmp.planner.resume().is_err(), "already on it");
        let stopped = tmp.act(|p| p.stop());
        assert_eq!(stopped.summary, "Stopped write after 0m.");
        let back = tmp.act(|p| p.resume());
        assert_eq!(
            (back.summary.as_str(), back.task),
            ("Back to write.", Some(id))
        );
    }

    #[test]
    fn time_away_says_what_it_became() {
        let mut tmp = Tmp::new();
        assert!(
            tmp.planner
                .count_away(Utc::now(), Utc::now(), None)
                .is_err()
        );
        let id = tmp.act(|p| p.add("write", None)).task.unwrap();
        tmp.act(|p| p.work_on(id));
        let now = Utc::now();
        let hm = |t: DateTime<Utc>| t.with_timezone(&Local).format("%H:%M").to_string();
        // Since before the work began: from its start.
        let since = now - chrono::TimeDelta::hours(1);
        let away = tmp.act(|p| p.count_away(since, now, Some(Detour::Break)));
        let started = hm(tmp.planner.sessions()[0].started_at);
        assert_eq!(
            away.summary,
            format!("Break {started}–{}, then back to write.", hm(now))
        );
        assert_eq!(tmp.planner.running().unwrap().task_id, Some(id));
        let stopped = tmp.act(|p| p.count_away(now, now, None));
        assert_eq!(stopped.summary, format!("Stopped write at {}.", hm(now)));
        assert!(tmp.planner.running().is_none());
    }

    #[test]
    fn rating_a_daily_again_with_the_same_clears_it() {
        let mut tmp = Tmp::new();
        let added = tmp.act(|p| p.add_daily("Gym"));
        assert_eq!(added.summary, "Added Gym to the dailies.");
        let id = tmp.planner.dailies().next().unwrap().id;
        let today = tmp.planner.today();
        assert_eq!(tmp.planner.unrated(today), 1);
        let rated = tmp.act(|p| p.rate_daily(id, today, 4));
        assert_eq!(rated.summary, "Gym: 4 for today.");
        assert_eq!(tmp.planner.daily_rating(id, today), Some(4));
        assert_eq!(tmp.planner.unrated(today), 0);
        let cleared = tmp.act(|p| p.rate_daily(id, today, 4));
        assert_eq!(cleared.summary, "Gym cleared for today.");
        assert_eq!(tmp.planner.daily_rating(id, today), None);
        // 0: not done that day; rated, so not left to rate.
        let skipped = tmp.act(|p| p.rate_daily(id, today, 0));
        assert_eq!(skipped.summary, "Gym: not done today.");
        assert_eq!(tmp.planner.unrated(today), 0);
        tmp.act(|p| p.rate_daily(id, today, 0));
        assert_eq!(tmp.planner.daily_rating(id, today), None);
        let removed = tmp.act(|p| p.remove_daily(id));
        assert_eq!(removed.summary, "Removed Gym from the dailies.");
        assert_eq!(tmp.planner.dailies().count(), 0);
    }

    /// Project `name`'s list as its rows' names: tasks as they are,
    /// sections as `## name`.
    fn listed(planner: &Planner, project: &str) -> Vec<String> {
        use crate::views::{Heading, Row, View, Views};
        let id = planner
            .projects()
            .iter()
            .find(|p| p.name == project)
            .unwrap()
            .id;
        Views::new(planner, false)
            .build_rows(View::Project(Some(id)))
            .into_iter()
            .map(|row| match row {
                Row::Task(id) => planner.task(id).unwrap().title.clone(),
                Row::Heading(Heading::Section(id)) => {
                    format!("## {}", planner.section(Some(id)).unwrap().name)
                }
                other => format!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn sections_split_a_project_and_tasks_keep_the_order_given() {
        let mut tmp = Tmp::new();
        let add = |tmp: &mut Tmp, line: &str| tmp.act(|p| p.add(line, None)).task.unwrap();
        let a = add(&mut tmp, "a p:janner");
        let b = add(&mut tmp, "b p:janner");
        let intro = add(&mut tmp, "intro p:janner/docs");
        add(&mut tmp, "faq p:janner/Docs");
        let cut = add(&mut tmp, "cut it p:janner/release");
        assert_eq!(
            listed(&tmp.planner, "janner"),
            ["a", "b", "## docs", "intro", "faq", "## release", "cut it"]
        );
        assert_eq!(
            tmp.planner
                .place_name(tmp.planner.task(intro).unwrap())
                .as_deref(),
            Some("janner/docs")
        );

        // Within a section, then past its ends into the next.
        tmp.act(|p| p.move_task(b, true));
        assert_eq!(listed(&tmp.planner, "janner")[..2], ["b", "a"]);
        tmp.act(|p| p.move_task(a, false));
        assert_eq!(
            listed(&tmp.planner, "janner")[..4],
            ["b", "## docs", "a", "intro"]
        );
        let moved = tmp.act(|p| p.move_task(cut, true));
        assert_eq!(moved.summary, "Moved cut it to docs.");
        assert_eq!(
            listed(&tmp.planner, "janner"),
            ["b", "## docs", "a", "intro", "faq", "cut it", "## release"]
        );
        // Undone: back where it was.
        tmp.planner.undo().unwrap();
        assert_eq!(listed(&tmp.planner, "janner").last().unwrap(), "cut it");

        // Folded: its heading alone.
        let docs = tmp.planner.task(intro).unwrap().section_id.unwrap();
        tmp.act(|p| p.toggle_folded(docs));
        assert_eq!(
            listed(&tmp.planner, "janner"),
            ["b", "## docs", "## release", "cut it"]
        );
        tmp.act(|p| p.toggle_folded(docs));

        // Sections move; deleting one keeps its tasks, first in the project.
        tmp.act(|p| p.move_section(docs, false));
        assert_eq!(listed(&tmp.planner, "janner")[1], "## release");
        let deleted = tmp.act(|p| p.delete_section(docs));
        assert_eq!(
            deleted.summary,
            "Deleted the section docs; its 3 tasks stay in janner."
        );
        assert_eq!(
            listed(&tmp.planner, "janner"),
            ["b", "a", "intro", "faq", "## release", "cut it"]
        );
        tmp.planner.undo().unwrap();
        assert_eq!(listed(&tmp.planner, "janner")[3], "## docs");

        // Editing the line moves a task between sections, last there.
        tmp.act(|p| p.edit(intro, "intro p:janner/release"));
        assert_eq!(
            listed(&tmp.planner, "janner"),
            ["b", "## release", "cut it", "intro", "## docs", "a", "faq"]
        );
        // A subtask goes with its task, and can't name a section.
        assert!(tmp.planner.add("step p:janner/docs", Some(cut)).is_err());
        let step = tmp.act(|p| p.add("step", Some(cut))).task.unwrap();
        assert_eq!(tmp.planner.task(step).unwrap().section_id, None);
        // Only a project has sections.
        assert!(tmp.planner.add("x p:/docs", None).is_err());
    }

    #[test]
    fn a_dropped_task_lands_where_it_was_dropped() {
        let mut tmp = Tmp::new();
        let add = |tmp: &mut Tmp, line: &str| tmp.act(|p| p.add(line, None)).task.unwrap();
        let a = add(&mut tmp, "a p:janner");
        let b = add(&mut tmp, "b p:janner");
        let c = add(&mut tmp, "c p:janner");
        let intro = add(&mut tmp, "intro p:janner/docs");
        // Down onto c: after it. Up onto a: before it.
        tmp.act(|p| p.drop_on_task(a, c));
        assert_eq!(listed(&tmp.planner, "janner")[..3], ["b", "c", "a"]);
        tmp.act(|p| p.drop_on_task(a, b));
        assert_eq!(listed(&tmp.planner, "janner")[..3], ["a", "b", "c"]);
        // Onto a task in a section: into it, before that task.
        let moved = tmp.act(|p| p.drop_on_task(b, intro));
        assert_eq!(moved.summary, "Moved b to docs.");
        assert_eq!(
            listed(&tmp.planner, "janner"),
            ["a", "c", "## docs", "b", "intro"]
        );
        // On a heading: the top of that section, or of none.
        let docs = tmp.planner.task(intro).unwrap().section_id;
        tmp.act(|p| p.drop_in_section(intro, docs));
        assert_eq!(listed(&tmp.planner, "janner")[3..], ["intro", "b"]);
        tmp.act(|p| p.drop_in_section(b, None));
        assert_eq!(listed(&tmp.planner, "janner")[..3], ["b", "a", "c"]);
        // Not into another project, and a subtask stays with its task.
        let other = add(&mut tmp, "x p:home");
        assert!(tmp.planner.drop_on_task(other, a).is_err());
        let step = tmp.act(|p| p.add("step", Some(a))).task.unwrap();
        assert!(tmp.planner.drop_on_task(step, c).is_err());
        assert!(tmp.planner.drop_in_section(step, None).is_err());
    }

    /// Project `name`'s board as its columns' names.
    fn board(planner: &Planner, project: &str) -> Vec<Vec<String>> {
        use crate::views::{Heading, Row, Views};
        let id = planner
            .projects()
            .iter()
            .find(|p| p.name == project)
            .unwrap()
            .id;
        Views::new(planner, false)
            .build_board(Some(id))
            .into_iter()
            .map(|column| {
                column
                    .into_iter()
                    .map(|row| match row {
                        Row::Task(id) => planner.task(id).unwrap().title.clone(),
                        Row::Heading(Heading::Section(id)) => {
                            format!("## {}", planner.section(Some(id)).unwrap().name)
                        }
                        other => format!("{other:?}"),
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_board_is_columns_by_status_with_sections_across() {
        let mut tmp = Tmp::new();
        let add = |tmp: &mut Tmp, line: &str| tmp.act(|p| p.add(line, None)).task.unwrap();
        let a = add(&mut tmp, "a p:janner");
        let b = add(&mut tmp, "b p:janner");
        let intro = add(&mut tmp, "intro p:janner/docs");
        add(&mut tmp, "faq p:janner/docs");
        tmp.act(|p| p.add("a step", Some(a)));
        assert_eq!(
            board(&tmp.planner, "janner"),
            [
                vec!["a", "b", "## docs", "intro", "faq"],
                vec!["## docs"],
                vec!["## docs"]
            ]
        );
        // L: a column right; the status follows.
        let moved = tmp.act(|p| p.move_to_column(intro, 1));
        assert_eq!(moved.summary, "Started intro.");
        assert_eq!(tmp.planner.task(intro).unwrap().status, Status::Doing);
        tmp.act(|p| p.move_to_column(b, 2));
        assert_eq!(
            board(&tmp.planner, "janner"),
            [
                vec!["a", "## docs", "faq"],
                vec!["## docs", "intro"],
                vec!["b", "## docs"]
            ]
        );
        // Back to To do reopens it.
        tmp.act(|p| p.move_to_column(b, 0));
        assert_eq!(tmp.planner.task(b).unwrap().status, Status::Todo);
        // J K among the column's cards, then into the next band.
        tmp.act(|p| p.move_card(a, false));
        assert_eq!(
            board(&tmp.planner, "janner")[0],
            ["b", "a", "## docs", "faq"]
        );
        tmp.act(|p| p.move_card(a, false));
        assert_eq!(
            board(&tmp.planner, "janner")[0],
            ["b", "## docs", "a", "faq"]
        );
        // intro is in Doing, so a stays before faq, and the list agrees.
        assert_eq!(
            listed(&tmp.planner, "janner"),
            ["b", "## docs", "intro", "a", "a step", "faq"]
        );
    }

    #[test]
    fn areas_group_projects_and_focus_narrows_the_day_views() {
        use crate::views::{Row, View, Views};
        let mut tmp = Tmp::new();
        let add = |tmp: &mut Tmp, line: &str| tmp.act(|p| p.add(line, None)).task.unwrap();
        let fix = add(&mut tmp, "fix it p:janner on:today");
        let milk = add(&mut tmp, "buy milk p:home on:today");
        add(&mut tmp, "idea on:today");
        let project = |tmp: &Tmp, name: &str| {
            tmp.planner
                .projects()
                .iter()
                .find(|p| p.name == name)
                .unwrap()
                .id
        };
        let janner = project(&tmp, "janner");
        // a: on a project's line puts it in an area, made then.
        tmp.act(|p| p.rename_project(janner, "janner @programming a:Work"));
        let work = tmp.planner.areas()[0].id;
        assert_eq!(tmp.planner.areas()[0].name, "Work");
        assert_eq!(
            tmp.planner.project(Some(janner)).unwrap().area_id,
            Some(work)
        );

        // The sidebar: projects in none, then each area and its projects.
        let views = Views::new(&tmp.planner, false);
        let tail = views
            .build_sidebar()
            .into_iter()
            .skip(View::SIDEBAR.len())
            .map(|e| tmp.planner.view_name(e.view).to_string())
            .collect::<Vec<_>>();
        assert_eq!(tail, ["Work", "janner", "home"]);
        assert_eq!(
            views.build_rows(View::Area(work)),
            [
                Row::Heading(crate::views::Heading::Project(Some(janner))),
                Row::Task(fix)
            ]
        );

        // Focused on Work: Today has its tasks alone; projects, all theirs.
        let focused = views.focused(Some(work));
        let today = focused.build_rows(View::Today);
        assert!(today.contains(&Row::Task(fix)));
        assert!(!today.contains(&Row::Task(milk)));
        let home = project(&tmp, "home");
        assert!(
            focused
                .build_rows(View::Project(Some(home)))
                .contains(&Row::Task(milk))
        );

        // Deleting the area keeps its projects, in none; undo puts it back.
        let deleted = tmp.act(|p| p.delete_area(work));
        assert_eq!(
            deleted.summary,
            "Deleted the area Work; its 1 project stay, in none."
        );
        assert_eq!(tmp.planner.project(Some(janner)).unwrap().area_id, None);
        tmp.planner.undo().unwrap();
        assert_eq!(
            tmp.planner.project(Some(janner)).unwrap().area_id,
            Some(work)
        );
        // Undoing the line that made it takes the area away.
        tmp.act(|p| p.rename_project(janner, "janner a:Side"));
        assert_eq!(tmp.planner.areas().len(), 2);
        tmp.planner.undo().unwrap();
        assert_eq!(tmp.planner.areas().len(), 1);
    }

    #[test]
    fn projects_and_areas_are_added_on_their_own() {
        let mut tmp = Tmp::new();
        let added = tmp.act(|p| p.add_project("side quest @writing a:Home"));
        assert_eq!(added.summary, "Added the project side quest to Home.");
        let project = tmp.planner.projects()[0].clone();
        assert_eq!(project.activity.as_deref(), Some("writing"));
        assert_eq!(tmp.planner.area(project.area_id).unwrap().name, "Home");
        assert!(tmp.planner.add_project("Side Quest").is_err(), "taken");
        assert!(tmp.planner.add_project(" ").is_err());
        tmp.act(|p| p.add_area("Work"));
        assert_eq!(tmp.planner.areas().len(), 2);
        assert!(tmp.planner.add_area("work").is_err(), "taken");
        // Undone, the area goes; then the project and the area it made.
        tmp.planner.undo().unwrap();
        assert_eq!(tmp.planner.areas().len(), 1);
    }

    #[test]
    fn projects_are_dragged_into_order_and_between_areas() {
        let mut tmp = Tmp::new();
        for line in ["alpha a:Work", "beta a:Work", "gamma", "delta"] {
            tmp.act(|p| p.add_project(line));
        }
        let id = |tmp: &Tmp, name: &str| {
            tmp.planner
                .projects()
                .iter()
                .find(|p| p.name == name)
                .unwrap()
                .id
        };
        let names = |tmp: &Tmp| {
            tmp.planner
                .projects()
                .iter()
                .map(|p| {
                    let area = tmp.planner.area(p.area_id).map_or("-", |a| a.name.as_str());
                    format!("{area}:{}", p.name)
                })
                .collect::<Vec<_>>()
        };
        let (alpha, beta, gamma, delta) = (
            id(&tmp, "alpha"),
            id(&tmp, "beta"),
            id(&tmp, "gamma"),
            id(&tmp, "delta"),
        );
        // Down onto beta: after it.
        tmp.act(|p| p.drop_project(alpha, ProjectDrop::Project(beta)));
        // Onto a project in none: out of Work, before it.
        let moved = tmp.act(|p| p.drop_project(beta, ProjectDrop::Project(delta)));
        assert_eq!(moved.summary, "Moved beta out of its area.");
        // Onto an area: last in it.
        let work = tmp_area(&tmp);
        tmp.act(|p| p.drop_project(gamma, ProjectDrop::Area(work)));
        let all = names(&tmp);
        let work = all
            .iter()
            .filter(|n| n.starts_with("Work:"))
            .cloned()
            .collect::<Vec<_>>();
        let none = all
            .iter()
            .filter(|n| n.starts_with("-:"))
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(work, ["Work:alpha", "Work:gamma"]);
        assert_eq!(none, ["-:beta", "-:delta"]);
        // J K within its area; and one undo puts a drop back.
        tmp.act(|p| p.move_project(delta, true));
        assert_eq!(
            names(&tmp)
                .iter()
                .filter(|n| n.starts_with("-:"))
                .cloned()
                .collect::<Vec<_>>(),
            ["-:delta", "-:beta"]
        );
        tmp.planner.undo().unwrap();
        tmp.act(|p| p.drop_project(gamma, ProjectDrop::NoArea));
        assert_eq!(tmp.planner.project(Some(gamma)).unwrap().area_id, None);

        fn tmp_area(tmp: &Tmp) -> i64 {
            tmp.planner.areas()[0].id
        }
    }

    #[test]
    fn deleting_a_project_takes_its_sections_and_undo_brings_them_back() {
        let mut tmp = Tmp::new();
        let id = tmp.act(|p| p.add("intro p:book/one", None)).task.unwrap();
        let project = tmp.planner.task(id).unwrap().project_id.unwrap();
        tmp.act(|p| p.delete_project(project));
        let task = tmp.planner.task(id).unwrap();
        assert_eq!((task.project_id, task.section_id), (None, None));
        tmp.planner.undo().unwrap();
        assert_eq!(listed(&tmp.planner, "book"), ["## one", "intro"]);
    }

    #[test]
    fn booking_says_when() {
        let mut tmp = Tmp::new();
        let id = tmp.act(|p| p.add("write", None)).task.unwrap();
        let today = tmp.planner.today();
        let booked = tmp.act(|p| p.book(id, today, 14 * 60, 45));
        assert_eq!(booked.summary, "Booked write for today 14:00–14:45.");
        let toggled = tmp.act(|p| p.toggle_day(id, 1));
        assert_eq!(toggled.summary, "write is booked for tomorrow.");
        let toggled = tmp.act(|p| p.toggle_day(id, 1));
        assert_eq!(toggled.summary, "write isn't booked for tomorrow any more.");
        let slot = tmp.act(|p| p.add_in_slot("review", today, 9 * 60, 30));
        assert_eq!(slot.summary, "Added review, booked today 09:00–09:30.");
    }
}
