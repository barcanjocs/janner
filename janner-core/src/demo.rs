//! `janner --demo` (debug builds only): fills an empty db with made-up
//! projects, tasks, bookings, sessions and notes to try Janner on. Today's
//! are laid out around now, so the day looks lived in whenever it's run;
//! the days before at fixed hours.

use chrono::{DateTime, Days, Local, NaiveDate, NaiveTime, TimeDelta, Timelike, Utc};

use crate::db::{Db, DbError};
use crate::quick_add;
use crate::repeat::Repeat;
use crate::session::Detour;
use crate::task::{Draft, Slot, Status};

/// Fills `db`, which must have no tasks yet; says what it made.
pub fn fill(db: &mut Db) -> Result<String, DbError> {
    if !db.tasks()?.is_empty() {
        return Err(DbError::Invalid(
            "The db has tasks already; --demo only fills an empty one.".to_string(),
        ));
    }
    let now = Local::now();
    let today = now.date_naive();
    let mut demo = Demo { db, today };
    demo.projects()?;

    // The Inbox: not sorted yet.
    demo.task("look into ICS parsing crates", |_| {})?;
    demo.task("buy a desk lamp", |_| {})?;
    demo.task("idea: a weekly review template", |_| {})?;

    // janner: the feature being built, booked across days.
    let timeline = demo.task("booking timeline view p:janner est:6h", |d| {
        d.due = Some(today + Days::new(3));
    })?;
    demo.book(timeline, -1, Some((9, 0)), 120)?;
    demo.book(timeline, 1, Some((10, 0)), 120)?;
    for (title, done) in [
        ("sketch the layout", true),
        ("draw the lanes", false),
        ("the now line", false),
    ] {
        let sub = demo.subtask(timeline, title)?;
        if done {
            demo.db.set_status(sub, Status::Done, today)?;
        }
    }
    let missed = demo.task("fix the flicker on resize p:janner est:1h", |_| {})?;
    demo.book(missed, -2, Some((15, 0)), 60)?;
    demo.task("write release notes p:janner est:1h", |d| {
        d.due = Some(today + Days::new(5));
    })?;
    let sync = demo.task("jsync: clearer conflict message p:janner est:45m", |_| {})?;

    // jiary: finished work, with its history.
    let rename = demo.task("port the rename fix p:jiary est:2h", |_| {})?;
    demo.book(rename, -4, Some((9, 30)), 120)?;
    let idle = demo.task("answer the issue about idle on Linux p:jiary", |_| {})?;
    demo.book(idle, 0, None, 30)?;

    // home.
    demo.task("pay rent p:home", |d| d.due = Some(today - Days::new(1)))?;
    let bank = demo.task("call the bank p:home", |_| {})?;
    demo.task("water the plants p:home", |d| {
        d.repeat = Repeat::parse("3d");
        d.bookings = vec![slot(today, None, 15)];
    })?;
    let dentist = demo.task("dentist p:home", |_| {})?;
    demo.book(dentist, 6, Some((10, 0)), 60)?;

    // writing.
    let blog = demo.task("draft a post on planning p:writing est:3h", |d| {
        d.due = Some(today + Days::new(10));
    })?;
    demo.book(blog, 2, Some((9, 0)), 90)?;
    demo.book(blog, 4, Some((9, 0)), 90)?;

    // The days before: some work most days, rated.
    let past = [
        (-6, rename, (9, 30), 95, 4),
        (-5, blog, (10, 0), 60, 4),
        (-4, rename, (9, 30), 110, 5),
        (-3, timeline, (14, 0), 75, 3),
        (-2, sync, (11, 0), 40, 2),
        (-1, timeline, (9, 0), 130, 4),
        (-1, blog, (15, 0), 45, 3),
    ];
    for (day, task, (hour, minute), minutes, focus) in past {
        let from = at(today, day, hour, minute);
        demo.work(task, from, from + TimeDelta::minutes(minutes), Some(focus))?;
    }
    demo.db.set_status(rename, Status::Done, today)?;
    let interrupted = at(today, -1, 13, 0);
    demo.db.start_work(timeline, interrupted)?;
    demo.db
        .start_detour(Detour::Interruption, interrupted + TimeDelta::minutes(20))?;
    demo.db
        .start_work(timeline, interrupted + TimeDelta::minutes(28))?;
    demo.db.stop(interrupted + TimeDelta::minutes(50))?;

    // Today, around now: a booking done earlier, one under way now, one
    // to come; work on them, some unplanned, a break, an interruption,
    // and the session running.
    let quarter = |t: DateTime<Local>| {
        let minute = t.minute() / 15 * 15;
        t.with_minute(minute)
            .and_then(|t| t.with_second(0))
            .unwrap_or(t)
    };
    let start_of_day = today
        .and_time(NaiveTime::MIN)
        .and_local_timezone(Local)
        .single();
    let clamp = |t: DateTime<Local>| start_of_day.map_or(t, |s| t.max(s));
    let earlier = clamp(quarter(now - TimeDelta::hours(5)));
    let current = clamp(quarter(now - TimeDelta::minutes(45)));
    let later = quarter(now + TimeDelta::minutes(90));
    demo.book_at(timeline, earlier, 120)?;
    demo.book_at(timeline, current, 120)?;
    if later.date_naive() == today {
        demo.book_at(bank, later, 30)?;
    }
    let utc = |t: DateTime<Local>| t.with_timezone(&Utc);
    let end = utc(now);
    let t0 = utc(earlier);
    let minutes = |m: i64| t0 + TimeDelta::minutes(m);
    // Each step only when it's already happened.
    if minutes(50) < end {
        demo.db.start_work(timeline, t0)?;
        demo.db.start_detour(Detour::Interruption, minutes(50))?;
    }
    if minutes(80) < end {
        demo.work(timeline, minutes(56), minutes(80), Some(4))?;
    }
    if minutes(130) < end {
        demo.work(sync, minutes(90), minutes(130), Some(3))?;
    }
    if minutes(175) < end {
        demo.db.start_detour(Detour::Break, minutes(140))?;
        demo.db.stop(minutes(175))?;
    }
    // The rest of the way to now, on the booking under way: running.
    let from = minutes(180).max(utc(current));
    if from < end {
        demo.db.start_work(timeline, from)?;
    }

    // Notes, over the days.
    let notes = [
        (
            timeline,
            -3,
            (14, 30),
            "Two lanes, booked and worked, side by side; a line for now.",
        ),
        (
            timeline,
            -1,
            (10, 40),
            "Interrupted by a call; picked it up from the lanes.",
        ),
        (
            timeline,
            0,
            (0, 0),
            "Shading unplanned work reads well. Detours need a lighter mark.",
        ),
        (
            sync,
            -2,
            (11, 30),
            "The message should say which side changed, and when.",
        ),
        (blog, -5, (11, 0), "Angle: plan the work, not the task."),
        (
            missed,
            -2,
            (16, 0),
            "Happens on iTerm when the window shrinks fast.",
        ),
    ];
    for (task, day, (hour, minute), text) in notes {
        let when = match day {
            0 => utc(now) - TimeDelta::minutes(10),
            _ => at(today, day, hour, minute),
        };
        demo.db.add_note(task, text, when)?;
    }

    let tasks = demo.db.tasks()?.len();
    let sessions = demo.db.sessions()?.len();
    let bookings = demo.db.bookings()?.len();
    Ok(format!(
        "Made {tasks} tasks in 4 projects and the Inbox, {bookings} bookings, {sessions} sessions and {} notes.",
        notes.len()
    ))
}

struct Demo<'a> {
    db: &'a mut Db,
    today: NaiveDate,
}

impl Demo<'_> {
    fn projects(&mut self) -> Result<(), DbError> {
        // Made by the first task in each, then given an activity.
        for (name, activity) in [
            ("janner", Some("programming")),
            ("jiary", Some("programming")),
            ("home", None),
            ("writing", Some("writing")),
        ] {
            let (id, _) = self.db.add_task(
                &Draft {
                    title: "placeholder".to_string(),
                    project: Some(name.to_string()),
                    ..Draft::default()
                },
                None,
                self.today,
            )?;
            self.db.delete_task(id)?;
            let project = self.db.projects()?.into_iter().find(|p| p.name == name);
            if let Some(project) = project {
                self.db
                    .edit_project(project.id, name, activity, None, None, None)?;
            }
        }
        Ok(())
    }

    /// A task from a quick-add line, changed by `more`.
    fn task(&mut self, line: &str, more: impl FnOnce(&mut Draft)) -> Result<i64, DbError> {
        let mut draft = quick_add::parse(line, self.today).map_err(DbError::Invalid)?;
        more(&mut draft);
        Ok(self.db.add_task(&draft, None, self.today)?.0)
    }

    fn subtask(&mut self, parent: i64, title: &str) -> Result<i64, DbError> {
        let draft = Draft {
            title: title.to_string(),
            ..Draft::default()
        };
        Ok(self.db.add_task(&draft, Some(parent), self.today)?.0)
    }

    /// A booking `day` days from today, past ones included.
    fn book(
        &mut self,
        id: i64,
        day: i64,
        start: Option<(u32, u32)>,
        minutes: i64,
    ) -> Result<(), DbError> {
        let day = offset(self.today, day);
        let start = start.and_then(|(h, m)| NaiveTime::from_hms_opt(h, m, 0));
        self.add_slot(id, slot(day, start, minutes))
    }

    fn book_at(&mut self, id: i64, from: DateTime<Local>, minutes: i64) -> Result<(), DbError> {
        self.add_slot(id, slot(from.date_naive(), Some(from.time()), minutes))
    }

    /// Adds `slot` to task `id`'s bookings, keeping the others.
    fn add_slot(&mut self, id: i64, slot: Slot) -> Result<(), DbError> {
        let mut slots = self
            .db
            .bookings()?
            .into_iter()
            .filter(|b| b.task_id == id && b.day >= self.today)
            .map(|b| b.slot())
            .collect::<Vec<_>>();
        if slot.day < self.today {
            // Past bookings aren't replaced by set_bookings: add it
            // directly, through an edit that keeps the rest.
            let task = self.db.tasks()?.into_iter().find(|t| t.id == id);
            let Some(task) = task else { return Ok(()) };
            let project = self
                .db
                .projects()?
                .into_iter()
                .find(|p| Some(p.id) == task.project_id)
                .map(|p| p.name);
            let line = quick_add::format(&task, project.as_deref(), &[]);
            let mut draft = quick_add::parse(&line, self.today).map_err(DbError::Invalid)?;
            slots.push(slot);
            draft.bookings = slots;
            self.db.edit_task(id, &draft, self.today)?;
            return Ok(());
        }
        slots.push(slot);
        self.db.set_bookings(id, &slots, self.today)?;
        Ok(())
    }

    /// A finished session on task `id`, rated `focus`.
    fn work(
        &mut self,
        id: i64,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        focus: Option<u8>,
    ) -> Result<(), DbError> {
        if from >= to {
            return Ok(());
        }
        self.db.start_work(id, from)?;
        self.db.stop(to)?;
        if let Some(focus) = focus
            && let Some(session) = self
                .db
                .sessions()?
                .into_iter()
                .rfind(|s| s.task_id == Some(id))
        {
            self.db.set_focus(session.id, focus)?;
        }
        Ok(())
    }
}

fn slot(day: NaiveDate, start: Option<NaiveTime>, minutes: i64) -> Slot {
    Slot {
        day,
        start,
        minutes,
    }
}

fn offset(today: NaiveDate, days: i64) -> NaiveDate {
    match days >= 0 {
        true => today + Days::new(days as u64),
        false => today - Days::new(days.unsigned_abs()),
    }
}

/// `hour`:`minute` local, `day` days from `today`.
fn at(today: NaiveDate, day: i64, hour: u32, minute: u32) -> DateTime<Utc> {
    let time = NaiveTime::from_hms_opt(hour, minute, 0).unwrap_or(NaiveTime::MIN);
    offset(today, day)
        .and_time(time)
        .and_local_timezone(Local)
        .earliest()
        .map_or_else(Utc::now, |t| t.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_fills_an_empty_db_once_with_sessions_that_never_overlap() {
        let dir = std::env::temp_dir().join(format!("janner-demo-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("janner.db");
        let _ = std::fs::remove_file(&path);
        let mut db = Db::open_at(&path).unwrap();
        fill(&mut db).unwrap();
        assert!(db.tasks().unwrap().len() > 15);
        assert!(!db.bookings().unwrap().is_empty());
        let sessions = db.sessions().unwrap();
        for pair in sessions.windows(2) {
            let end = pair[0].ended_at.expect("only the last one runs");
            assert!(end <= pair[1].started_at, "{pair:?}");
        }
        assert!(sessions.iter().filter(|s| s.ended_at.is_none()).count() <= 1);
        // Never twice.
        assert!(fill(&mut db).is_err());
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
