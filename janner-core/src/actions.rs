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
use crate::details::Field;
use crate::planner::Planner;
use crate::quick_add;
use crate::session::{Detour, FOCUS};
use crate::task::{Status, Task};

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
    fn new(change: Change, summary: impl Into<String>, task: Option<i64>) -> Self {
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
        match self.db.start_work(id, Utc::now()) {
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
        Ok(Done::new(change, "Saved.", Some(id)))
    }

    /// One field of task `id`, from `text` (see `details`).
    pub fn edit_field(&mut self, id: i64, field: Field, text: &str) -> Result<Done, DbError> {
        let change = self.save_field(id, field, text)?;
        Ok(Done::new(change, "Saved.", Some(id)))
    }

    /// A note on task `id`, dated now.
    pub fn note(&mut self, id: i64, text: &str) -> Result<Done, DbError> {
        let (note, change) = self.db.add_note(id, text, Utc::now())?;
        Ok(Done {
            note: Some(note),
            ..Done::new(change, "Noted.", Some(id))
        })
    }

    /// Note `id` rewritten; empty deletes it.
    pub fn edit_note(&mut self, id: i64, text: &str) -> Result<Done, DbError> {
        let task = self.notes().iter().find(|n| n.id == id).map(|n| n.task_id);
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
        let (name, activity) = quick_add::parse_project(line).map_err(DbError::Invalid)?;
        let change = self.db.edit_project(id, &name, activity.as_deref())?;
        Ok(Done::new(change, "Saved.", None))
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
        let mut summary = match status {
            Status::Todo => format!("Reopened {}.", task.title),
            Status::Doing => format!("Started {}.", task.title),
            Status::Done => format!("Done: {}.", task.title),
            Status::Dropped => format!("Dropped {}.", task.title),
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
        let change = self.db.start_work(id, Utc::now())?;
        Ok(Done::new(
            change,
            format!("Working on {}.", task.title),
            Some(id),
        ))
    }

    /// Stops what runs.
    pub fn stop(&mut self) -> Result<Done, DbError> {
        let Some(running) = self.running().cloned() else {
            return invalid("Nothing is running.");
        };
        let summary = format!(
            "Stopped {} after {}.",
            self.session_name(&running),
            quick_add::format_estimate(running.duration(Utc::now()).num_minutes())
        );
        let change = self.db.stop(Utc::now())?;
        Ok(Done::new(change, summary, None))
    }

    /// Steps away from what runs into `detour`.
    pub fn step_away(&mut self, detour: Detour) -> Result<Done, DbError> {
        let change = self.db.start_detour(detour, Utc::now())?;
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
        let change = self.db.start_work(task.id, Utc::now())?;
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
            return invalid("No task is being worked on.");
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
        let (_, change) = self.db.add_daily(name, Utc::now())?;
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
        let change = self.db.archive_daily(id, Utc::now())?;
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

    /// Rates daily `id` on `day`, 1 to 5; the rating it has already
    /// clears it.
    pub fn rate_daily(&mut self, id: i64, day: NaiveDate, rating: u8) -> Result<Done, DbError> {
        let Some(daily) = self.daily(id).cloned() else {
            return invalid(format!("There's no daily #{id}."));
        };
        let when = fmt_day(day, self.today());
        let (rating, summary) = match self.daily_rating(id, day) == Some(rating) {
            true => (None, format!("{} cleared for {when}.", daily.name)),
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
        let change = self.db.shift_start(minutes, Utc::now())?;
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
        Ok(Done::new(change, format!("Focus: {word}."), None))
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
    fn actions_say_what_they_did_and_about_which_task() {
        let mut tmp = Tmp::new();
        let added = tmp.act(|p| p.add("call the bank p:home", None));
        assert_eq!(added.summary, "Added call the bank.");
        let id = added.task.unwrap();
        let sub = tmp.act(|p| p.add("ask about the fee", Some(id)));
        assert_eq!(sub.summary, "Added ask about the fee.");

        let noted = tmp.act(|p| p.note(id, "they said Monday"));
        assert_eq!((noted.task, noted.summary.as_str()), (Some(id), "Noted."));
        assert!(noted.note.is_some());

        let done = tmp.act(|p| p.toggle_status(id, Status::Done));
        assert_eq!(done.summary, "Done: call the bank.");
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
        assert_eq!(done.summary, "Done: water plants. Next: tomorrow.");
    }

    #[test]
    fn work_stop_and_resume() {
        let mut tmp = Tmp::new();
        let err = tmp.planner.stop().unwrap_err().to_string();
        assert!(err.contains("Nothing is running"), "{err}");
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
        let removed = tmp.act(|p| p.remove_daily(id));
        assert_eq!(removed.summary, "Removed Gym from the dailies.");
        assert_eq!(tmp.planner.dailies().count(), 0);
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
