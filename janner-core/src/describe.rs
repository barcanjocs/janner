//! What a front end says about things, in words: a task's details on its
//! line, how a booking went, how a day is going, what a view holds, and
//! what was worked on when. Each piece has a `Tone`, which a front end
//! shows its own way (the TUI in its colours, a GUI in its theme's).

use chrono::{Datelike, Local, NaiveDate, Timelike, Utc};

use crate::days::fmt_day;
use crate::details::Field;
use crate::planner::Planner;
use crate::quick_add;
use crate::session::Detour;
use crate::task::NO_LENGTH;
use crate::task::{Booking, Slot, Status, Task};
use crate::views::{Heading, Row, View, Views, overdue};

/// How a piece of text should look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// As text is.
    Plain,
    /// Quieter: what's said about something.
    Detail,
    /// Good to see: booked time, what's going on now.
    Notice,
    /// Needs a look: due today, missed, short.
    Warn,
    /// Gone wrong: overdue, missed outright.
    Bad,
    /// A project's name, quiet, after its dot in its colour (none
    /// picked: a faint one).
    Project(Option<crate::color::ProjectColor>),
}

/// Some text, and how it should look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub text: String,
    pub tone: Tone,
}

impl Said {
    pub(crate) fn new(text: impl Into<String>, tone: Tone) -> Self {
        Self {
            text: text.into(),
            tone,
        }
    }
}

/// A slot as `14:00–14:45`, `14:00` with no length, or its length when
/// it has no time (nothing, with neither).
pub fn fmt_slot(slot: Slot) -> String {
    match (slot.span(), slot.minutes) {
        (Some((start, _)), NO_LENGTH) => start.format("%H:%M").to_string(),
        (Some((start, end)), _) => format!("{}–{}", start.format("%H:%M"), end.format("%H:%M")),
        (None, NO_LENGTH) => String::new(),
        (None, minutes) => quick_add::format_estimate(minutes),
    }
}

/// A booking as `tomorrow 14:00–15:00`, `mon 45m`, or the day alone.
pub fn fmt_booked(slot: Slot, today: NaiveDate) -> String {
    let day = crate::days::fmt_day(slot.day, today);
    match fmt_slot(slot) {
        when if when.is_empty() => day,
        when => format!("{day} {when}"),
    }
}

/// A status as `[ ] `, `[~] ` (in progress), `[x] ` or `[-] `.
pub fn mark(status: Status) -> &'static str {
    match status {
        Status::Todo => "[ ] ",
        Status::Doing => "[~] ",
        Status::Done => "[x] ",
        Status::Dropped => "[-] ",
    }
}

/// What kind of time a stretch of the worked lane was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkKind {
    /// On a task booked that day (or a subtask of one).
    Planned,
    /// On a task that wasn't.
    Unplanned,
    /// A break or a meeting.
    Away,
    Interruption,
}

/// A stretch of a day's time: minutes from midnight, and what it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worked {
    pub from: i64,
    pub to: i64,
    pub kind: WorkKind,
    /// Its task's title, or the detour.
    pub name: String,
    /// Its task, unless it's a detour.
    pub task: Option<i64>,
}

fn minutes_of(time: chrono::NaiveTime) -> i64 {
    i64::from(time.hour() * 60 + time.minute())
}

impl Planner {
    /// What a task line says about time: spent against the estimate
    /// (`1h10/2h`), or either alone. Time shows from a minute on, or while
    /// it runs.
    pub fn time_label(&self, task: &Task) -> Option<String> {
        let spent = self.spent(task.id, self.now());
        let estimate = task.estimate_minutes.map(quick_add::format_estimate);
        let running = self.running().is_some_and(|s| s.task_id == Some(task.id));
        match (spent.num_minutes() == 0 && !running, estimate) {
            (true, estimate) => estimate,
            (false, None) => Some(quick_add::format_estimate(spent.num_minutes())),
            (false, Some(estimate)) => Some(format!(
                "{}/{estimate}",
                quick_add::format_estimate(spent.num_minutes())
            )),
        }
    }

    /// How a booking of task `id` went: booked (ahead), so far (today),
    /// met, short, missed (let go or not).
    pub fn booking_outcome(&self, id: i64, booking: &Booking) -> Said {
        let worked = self.worked_on(id, booking.day).num_minutes();
        let length = quick_add::format_estimate(booking.minutes);
        // With no length, any work on the day meets it.
        let of = match booking.minutes {
            NO_LENGTH => String::new(),
            _ => format!(" of {length}"),
        };
        match booking.day.cmp(&self.today()) {
            std::cmp::Ordering::Greater => Said::new("booked", Tone::Detail),
            std::cmp::Ordering::Equal => Said::new(
                format!("{}{of} so far", quick_add::format_estimate(worked)),
                Tone::Notice,
            ),
            std::cmp::Ordering::Less if worked > 0 && worked >= booking.minutes => {
                Said::new("met", Tone::Detail)
            }
            std::cmp::Ordering::Less if worked > 0 => Said::new(
                format!("short: {} of {length}", quick_add::format_estimate(worked)),
                Tone::Warn,
            ),
            std::cmp::Ordering::Less if booking.dismissed => {
                Said::new("missed, let go", Tone::Detail)
            }
            std::cmp::Ordering::Less => Said::new("missed", Tone::Bad),
        }
    }

    /// What adding under `heading` starts the line with: its `p:` or
    /// `on:`, so the task lands there.
    pub fn add_line_for(&self, heading: Option<Heading>) -> String {
        match heading {
            Some(Heading::Project(id)) => match self.project(id) {
                Some(project) => format!(" {}", p_word(&project.name)),
                None => String::new(),
            },
            Some(Heading::Section(id)) => {
                match self
                    .section(Some(id))
                    .and_then(|s| Some((s, self.project(Some(s.project_id))?)))
                {
                    Some((section, project)) => {
                        format!(" {}", p_word(&format!("{}/{}", project.name, section.name)))
                    }
                    None => String::new(),
                }
            }
            Some(Heading::Day(day)) => match (day - self.today()).num_days() {
                0 => " on:today".to_string(),
                1 => " on:tomorrow".to_string(),
                _ => format!(" on:{day}"),
            },
            Some(
                Heading::Doing
                | Heading::Overdue
                | Heading::Missed
                | Heading::NeedsBooking
                | Heading::LeftFromToday,
            )
            | None => String::new(),
        }
    }
}

impl<'a> Views<'a> {
    /// What a task's line says after its title, piece by piece: its
    /// project (with `names_project`, for lists that mix them), its slot
    /// under a day, what it missed under Missed, what's left to book
    /// under Needs booking, else its next booking; then its due date, its
    /// time, its repeat and how many subtasks are done.
    pub fn row_details(
        &self,
        task: &Task,
        under: Option<Heading>,
        names_project: bool,
    ) -> Vec<Said> {
        let planner = self.planner;
        let today = planner.today();
        let mut said = Vec::new();
        if names_project && let Some(project) = planner.project(task.project_id) {
            said.push(Said::new(
                project.name.clone(),
                Tone::Project(project.color),
            ));
        }
        match under {
            Some(Heading::Day(day)) => {
                let slots = planner
                    .bookings_of(task.id)
                    .filter(|b| b.day == day)
                    .map(|b| fmt_slot(b.slot()))
                    .filter(|slot| !slot.is_empty())
                    .collect::<Vec<_>>();
                if !slots.is_empty() {
                    said.push(Said::new(slots.join(", "), Tone::Notice));
                }
            }
            Some(Heading::Missed) => {
                if let Some(last) = planner.missed(task).last() {
                    said.push(Said::new(
                        format!("missed {}", fmt_day(last.day, today)),
                        Tone::Warn,
                    ));
                }
            }
            Some(Heading::NeedsBooking) => {
                let text = match planner.to_book(task) {
                    Some(0) | None => "nothing booked".to_string(),
                    Some(minutes) => format!("{} to book", quick_add::format_estimate(minutes)),
                };
                said.push(Said::new(text, Tone::Warn));
            }
            _ => {
                let mut next = planner.bookings_of(task.id).filter(|b| b.day >= today);
                if let Some(first) = next.next() {
                    let mut text = format!("on {}", fmt_booked(first.slot(), today));
                    let more = next.count();
                    if more > 0 {
                        text.push_str(&format!(" +{more}"));
                    }
                    said.push(Said::new(text, Tone::Detail));
                }
            }
        }
        if let Some(day) = task.due {
            let now = self.local_now().naive_local();
            let tone = match day.cmp(&today) {
                _ if task.status.is_closed() => Tone::Detail,
                _ if overdue(task, now) => Tone::Bad,
                std::cmp::Ordering::Equal => Tone::Warn,
                _ => Tone::Detail,
            };
            let mut text = format!("due {}", fmt_day(day, today));
            if let Some(time) = task.due_time {
                text.push_str(&format!(" {}", time.format("%H:%M")));
            }
            said.push(Said::new(text, tone));
        }
        if let Some(time) = planner.time_label(task) {
            said.push(Said::new(time, Tone::Detail));
        }
        if let Some(rule) = task.repeat {
            said.push(Said::new(format!("every {rule}"), Tone::Detail));
        }
        let subtasks = planner
            .tasks()
            .iter()
            .filter(|t| t.parent_id == Some(task.id))
            .collect::<Vec<_>>();
        if !subtasks.is_empty() {
            let done = subtasks.iter().filter(|t| t.status.is_closed()).count();
            said.push(Said::new(
                format!("{done}/{}", subtasks.len()),
                Tone::Detail,
            ));
        }
        said
    }

    /// The bookings on `day` of the tasks shown.
    pub fn day_bookings(&self, day: NaiveDate) -> Vec<&'a Booking> {
        let planner = self.planner;
        planner
            .bookings()
            .iter()
            .filter(|b| b.day == day)
            .filter(|b| planner.task(b.task_id).is_some_and(|t| self.shown(t)))
            .collect()
    }

    /// How `day` is going: `worked 3h10 of 4h30 booked · 1h05 unplanned ·
    /// 2 interruptions · focus 3.8`, the parts it has.
    pub fn day_summary(&self, day: NaiveDate) -> String {
        let planner = self.planner;
        let fmt = |minutes: i64| quick_add::format_estimate(minutes);
        let sessions = planner
            .sessions()
            .iter()
            .filter(|s| s.started_at.with_timezone(&Local).date_naive() == day)
            .collect::<Vec<_>>();
        let worked: i64 = sessions
            .iter()
            .filter(|s| s.is_work())
            .map(|s| s.duration(self.now()).num_minutes())
            .sum();
        let bookings = self.day_bookings(day);
        let booked: i64 = bookings.iter().map(|b| b.minutes).sum();
        let booked_tasks = bookings.iter().map(|b| b.task_id).collect::<Vec<_>>();
        let unplanned: i64 = sessions
            .iter()
            .filter(|s| s.task_id.is_some_and(|t| !booked_tasks.contains(&t)))
            .filter(|s| {
                // A subtask's work counts for its task's booking.
                s.task_id
                    .and_then(|t| planner.task(t))
                    .and_then(|t| t.parent_id)
                    .is_none_or(|p| !booked_tasks.contains(&p))
            })
            .map(|s| s.duration(self.now()).num_minutes())
            .sum();
        let interruptions = sessions
            .iter()
            .filter(|s| s.detour == Some(Detour::Interruption))
            .count();
        let rated = sessions.iter().filter_map(|s| s.focus).collect::<Vec<_>>();
        let mut parts = vec![match booked {
            0 => format!("worked {}", fmt(worked)),
            _ => format!("worked {} of {} booked", fmt(worked), fmt(booked)),
        }];
        if unplanned > 0 {
            parts.push(format!("{} unplanned", fmt(unplanned)));
        }
        if interruptions > 0 {
            parts.push(plural(interruptions, "interruption"));
        }
        if !rated.is_empty() {
            let average = rated.iter().map(|&f| f64::from(f)).sum::<f64>() / rated.len() as f64;
            parts.push(format!("focus {average:.1}"));
        }
        parts.join(" · ")
    }

    /// What was worked on `day`, as the worked lane shows it: work on a
    /// task booked that day, unplanned work, breaks and meetings,
    /// interruptions; minutes from midnight, the running session's to now.
    pub fn worked(&self, day: NaiveDate) -> Vec<Worked> {
        let planner = self.planner;
        let booked = self
            .day_bookings(day)
            .iter()
            .map(|b| b.task_id)
            .collect::<Vec<_>>();
        let at = |t: chrono::DateTime<Utc>| minutes_of(t.with_timezone(&Local).time());
        planner
            .sessions()
            .iter()
            .filter(|s| s.started_at.with_timezone(&Local).date_naive() == day)
            .map(|s| {
                let from = at(s.started_at);
                let to = at(s.ended_at.unwrap_or_else(|| self.now())).max(from + 1);
                let task = s.task_id.and_then(|id| planner.task(id));
                let planned = task.is_some_and(|t| {
                    booked.contains(&t.id) || t.parent_id.is_some_and(|p| booked.contains(&p))
                });
                let kind = match s.detour {
                    Some(Detour::Interruption) => WorkKind::Interruption,
                    Some(_) => WorkKind::Away,
                    None if planned => WorkKind::Planned,
                    None => WorkKind::Unplanned,
                };
                Worked {
                    from,
                    to,
                    kind,
                    name: planner.session_name(s),
                    task: s.task_id,
                }
            })
            .collect()
    }

    /// The timed bookings on `day` as minutes from midnight, with their
    /// task's id and title, for a timeline.
    pub fn timed(&self, day: NaiveDate) -> Vec<(i64, i64, i64, &'a str)> {
        let planner = self.planner;
        self.day_bookings(day)
            .into_iter()
            .filter_map(|b| {
                let (from, _) = b.slot().span()?;
                let title = planner.task(b.task_id).map_or("", |t| t.title.as_str());
                Some((
                    minutes_of(from),
                    minutes_of(from) + b.minutes,
                    b.task_id,
                    title,
                ))
            })
            .collect()
    }

    /// What `rows` of `view` hold, in a few lines: its name, how many open
    /// tasks, the time estimated for them; Today's adds the day's work
    /// and interruptions.
    pub fn summary(&self, view: View, rows: &[Row]) -> Vec<Said> {
        let planner = self.planner;
        if view == View::Dailies {
            let count = planner.dailies().count();
            let left = planner.unrated(planner.today());
            return vec![
                Said::new("Dailies", Tone::Plain),
                Said::new(
                    match count {
                        1 => "1 daily".to_string(),
                        n => format!("{n} dailies"),
                    },
                    Tone::Detail,
                ),
                match (count, left) {
                    (0, _) => Said::new("a adds one: Gym, Mood, Productivity…", Tone::Detail),
                    (_, 0) => Said::new("all rated today", Tone::Notice),
                    (_, n) => Said::new(format!("{n} to rate today"), Tone::Warn),
                },
            ];
        }
        let open = rows
            .iter()
            .filter_map(|row| match row {
                Row::Task(id) => planner.task(*id),
                Row::Heading(_) | Row::Daily(_) => None,
            })
            .filter(|t| t.parent_id.is_none() && !t.status.is_closed())
            .collect::<Vec<_>>();
        let mut said = vec![
            Said::new(planner.view_name(view), Tone::Plain),
            Said::new(
                match open.len() {
                    0 => "nothing open".to_string(),
                    n => format!("{} open", plural(n, "task")),
                },
                Tone::Detail,
            ),
        ];
        if let View::Project(Some(id)) = view
            && let Some(target) = planner.project(Some(id)).and_then(|p| p.target)
        {
            said.push(target_said(target, planner.today(), !open.is_empty()));
        }
        let estimated = open
            .iter()
            .filter_map(|t| t.estimate_minutes)
            .collect::<Vec<_>>();
        if !estimated.is_empty() {
            let total = estimated.iter().sum();
            said.push(Said::new(
                format!(
                    "{} estimated, for {} of them",
                    quick_add::format_estimate(total),
                    estimated.len()
                ),
                Tone::Detail,
            ));
        }
        if view == View::Today {
            let today = planner
                .sessions()
                .iter()
                .filter(|s| s.started_at.with_timezone(&Local).date_naive() == planner.today())
                .collect::<Vec<_>>();
            let worked: chrono::TimeDelta = today
                .iter()
                .filter(|s| s.is_work())
                .map(|s| s.duration(self.now()))
                .sum();
            let interruptions = today
                .iter()
                .filter(|s| s.detour == Some(Detour::Interruption))
                .count();
            said.push(Said::new(
                format!(
                    "{} worked today, {}",
                    quick_add::format_estimate(worked.num_minutes()),
                    plural(interruptions, "interruption")
                ),
                Tone::Detail,
            ));
        }
        said.extend(self.place_stats(view));
        said
    }

    /// A project's or an area's history, after its counts: where it sits,
    /// the time worked on it (in all, this week and last), when last, how
    /// many done and what's booked from today. None for other views.
    fn place_stats(&self, view: View) -> Vec<Said> {
        let planner = self.planner;
        // A task's project: a subtask's is its task's.
        let project_of = |task_id: i64| {
            let task = planner.task(task_id)?;
            match task.parent_id {
                Some(parent) => planner.task(parent)?.project_id,
                None => task.project_id,
            }
        };
        let within: Box<dyn Fn(Option<i64>) -> bool> = match view {
            View::Project(Some(id)) => Box::new(move |p| p == Some(id)),
            View::Area(area) => Box::new(move |p: Option<i64>| {
                planner.project(p).is_some_and(|p| p.area_id == Some(area))
            }),
            _ => return Vec::new(),
        };
        let mut said = Vec::new();
        // Where it sits, and what its work is.
        if let View::Project(Some(id)) = view
            && let Some(project) = planner.project(Some(id))
        {
            let mut parts = Vec::new();
            if let Some(area) = planner.area(project.area_id) {
                parts.push(format!("in {}", area.name));
            }
            if let Some(activity) = &project.activity {
                parts.push(format!("@{activity}"));
            }
            if let Some(archived) = project.archived_at {
                parts.push(format!(
                    "archived {}",
                    fmt_day(archived.with_timezone(&Local).date_naive(), planner.today())
                ));
            }
            if !parts.is_empty() {
                said.push(Said::new(parts.join(" · "), Tone::Detail));
            }
        }
        let now = self.now();
        let today = planner.today();
        let week_start =
            today - chrono::Days::new(u64::from(today.weekday().num_days_from_monday()));
        let last_week = week_start - chrono::Days::new(7);
        let sessions = planner
            .sessions()
            .iter()
            .filter(|s| s.is_work() && s.task_id.is_some_and(|t| within(project_of(t))))
            .collect::<Vec<_>>();
        let minutes = |from: Option<NaiveDate>, to: Option<NaiveDate>| -> i64 {
            sessions
                .iter()
                .filter(|s| {
                    let day = s.started_at.with_timezone(&Local).date_naive();
                    from.is_none_or(|f| day >= f) && to.is_none_or(|t| day < t)
                })
                .map(|s| s.duration(now).num_minutes())
                .sum()
        };
        let fmt = quick_add::format_estimate;
        match sessions.iter().map(|s| s.started_at).min() {
            None => said.push(Said::new("not worked on yet", Tone::Detail)),
            Some(first) => {
                let since = first.with_timezone(&Local).date_naive();
                said.push(Said::new(
                    format!(
                        "worked {} in all, since {}",
                        fmt(minutes(None, None)),
                        fmt_day(since, today)
                    ),
                    Tone::Notice,
                ));
                let some = |m: i64| match m {
                    0 => "nothing".to_string(),
                    m => fmt(m),
                };
                said.push(Said::new(
                    format!(
                        "{} this week · {} last week",
                        some(minutes(Some(week_start), None)),
                        some(minutes(Some(last_week), Some(week_start)))
                    ),
                    Tone::Detail,
                ));
                if let Some(last) = sessions.iter().map(|s| s.started_at).max() {
                    said.push(Said::new(
                        format!(
                            "last worked {}",
                            fmt_day(last.with_timezone(&Local).date_naive(), today)
                        ),
                        Tone::Detail,
                    ));
                }
            }
        }
        let done = planner
            .tasks()
            .iter()
            .filter(|t| t.parent_id.is_none() && t.status == Status::Done && within(t.project_id))
            .count();
        let booked: i64 = planner
            .bookings()
            .iter()
            .filter(|b| b.day >= today && within(project_of(b.task_id)))
            .filter(|b| {
                planner
                    .task(b.task_id)
                    .is_some_and(|t| !t.status.is_closed())
            })
            .map(|b| b.minutes)
            .sum();
        let mut parts = Vec::new();
        if done > 0 {
            parts.push(format!("{done} done"));
        }
        if booked > 0 {
            parts.push(format!("{} booked from today", fmt(booked)));
        }
        if !parts.is_empty() {
            said.push(Said::new(parts.join(" · "), Tone::Detail));
        }
        said
    }
}

/// `p:janner`, or `p:"side project"` when it has a space.
fn p_word(place: &str) -> String {
    match place.contains(' ') {
        true => format!("p:\"{place}\""),
        false => format!("p:{place}"),
    }
}

impl Planner {
    /// What a new project's line starts with: ` a:Work` when `view` is an
    /// area, or a project in one.
    pub fn new_project_line(&self, view: View) -> String {
        let area = match view {
            View::Area(id) => Some(id),
            View::Project(project) => self.project(project).and_then(|p| p.area_id),
            _ => None,
        };
        match self.area(area) {
            Some(area) if area.name.contains(' ') => format!(" a:\"{}\"", area.name),
            Some(area) => format!(" a:{}", area.name),
            None => String::new(),
        }
    }

    /// Section `id` in the details: its name, its project, how many tasks
    /// it holds and the time estimated for them.
    pub fn section_details(&self, id: i64) -> Vec<Said> {
        let Some(section) = self.section(Some(id)) else {
            return Vec::new();
        };
        let project = self
            .project(Some(section.project_id))
            .map_or(String::new(), |p| p.name.clone());
        let open = self
            .tasks()
            .iter()
            .filter(|t| t.section_id == Some(id) && t.parent_id.is_none())
            .filter(|t| !t.status.is_closed())
            .collect::<Vec<_>>();
        let mut said = vec![
            Said::new(section.name.clone(), Tone::Plain),
            Said::new(format!("a section of {project}"), Tone::Detail),
            Said::new(
                match open.len() {
                    0 => "nothing open".to_string(),
                    n => format!("{} open", plural(n, "task")),
                },
                Tone::Detail,
            ),
        ];
        let estimated = open
            .iter()
            .filter_map(|t| t.estimate_minutes)
            .collect::<Vec<_>>();
        if !estimated.is_empty() {
            said.push(Said::new(
                format!(
                    "{} estimated, for {} of them",
                    quick_add::format_estimate(estimated.iter().sum()),
                    estimated.len()
                ),
                Tone::Detail,
            ));
        }
        if section.folded {
            said.push(Said::new("folded: Enter shows its tasks", Tone::Detail));
        }
        said
    }
}

/// How many days a daily's details look back over.
pub const DAILY_HISTORY: u64 = 14;

impl Planner {
    /// Daily `id` in the details, as of `day`: its name, its rating that
    /// day, then the two weeks up to it, newest first (`Sat 19  ●●●●○`),
    /// and their average.
    pub fn daily_details(&self, id: i64, day: NaiveDate) -> Vec<Said> {
        let Some(daily) = self.daily(id) else {
            return Vec::new();
        };
        let when = fmt_day(day, self.today());
        let mut said = vec![
            Said::new(daily.name.clone(), Tone::Plain),
            match self.daily_rating(id, day) {
                Some(crate::dailies::NOT_DONE) => {
                    Said::new(format!("not done {when}"), Tone::Detail)
                }
                Some(rating) => Said::new(format!("{rating} of 5 {when}"), Tone::Notice),
                None => Said::new(
                    format!("not rated {when}: 1–5 rates it, 0 if not done"),
                    Tone::Warn,
                ),
            },
            Said::new("", Tone::Plain),
            Said::new(format!("The {DAILY_HISTORY} days to {when}"), Tone::Plain),
        ];
        let (history, average) = self.daily_history(id, day, DAILY_HISTORY);
        let done = history
            .iter()
            .filter(|(_, r)| r.is_some_and(|r| r != crate::dailies::NOT_DONE))
            .count();
        let skipped = history
            .iter()
            .filter(|(_, r)| *r == Some(crate::dailies::NOT_DONE))
            .count();
        let unrated = history.iter().filter(|(_, r)| r.is_none()).count();
        for (on, rating) in history.into_iter().rev() {
            let number = crate::dailies::number(rating);
            said.push(Said::new(
                format!(
                    "{:<8}{} {number}",
                    on.format("%a %-d"),
                    crate::dailies::dots(rating)
                ),
                Tone::Detail,
            ));
        }
        said.push(Said::new("", Tone::Plain));
        // `9 of 14 days, average 3.8 · 3 not done · 2 unrated`
        let mut summary = match average {
            Some(average) => format!("{done} of {DAILY_HISTORY} days, average {average:.1}"),
            None => "none rated yet".to_string(),
        };
        if skipped > 0 {
            summary.push_str(&format!(" · {skipped} not done"));
        }
        if unrated > 0 && average.is_some() {
            summary.push_str(&format!(" · {unrated} unrated"));
        }
        said.push(Said::new(summary, Tone::Detail));
        said
    }
}

/// "1 task", "3 tasks".
pub fn plural(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

impl Planner {
    /// A task's field as the details show it; `None` when it's not set.
    pub fn field_value(&self, task: &Task, field: Field) -> Option<String> {
        let today = self.today();
        match field {
            Field::Title => Some(task.title.clone()),
            Field::Project => self.project(task.project_id).map(|p| p.name.clone()),
            Field::Booked => {
                let slots = self
                    .bookings_of(task.id)
                    .filter(|b| b.day >= today)
                    .map(|b| fmt_booked(b.slot(), today))
                    .collect::<Vec<_>>();
                (!slots.is_empty()).then(|| slots.join(", "))
            }
            Field::Due => task.due.map(|d| match task.due_time {
                Some(time) => format!("{} {}", fmt_day(d, today), time.format("%H:%M")),
                None => fmt_day(d, today),
            }),
            Field::Estimate => task.estimate_minutes.map(quick_add::format_estimate),
            Field::Repeat => task.repeat.map(|r| r.to_string()),
            Field::Activity => task.activity.clone(),
        }
    }

    /// What the details say under a task's fields: the time on it, on its
    /// series (repeating), when it was added, and when done or dropped.
    pub fn task_facts(&self, task: &Task) -> Vec<(&'static str, String)> {
        let (now, today) = (self.now(), self.today());
        let mut facts = Vec::new();
        let spent = self.spent(task.id, now).num_minutes();
        if spent > 0 {
            facts.push(("spent", quick_add::format_estimate(spent)));
        }
        let series = task.series_id.unwrap_or(task.id);
        let occurrences = self
            .tasks()
            .iter()
            .filter(|t| t.series_id == Some(series))
            .map(|t| t.id)
            .collect::<Vec<_>>();
        if occurrences.len() > 1 {
            let total: chrono::TimeDelta = occurrences.iter().map(|&id| self.spent(id, now)).sum();
            facts.push((
                "series",
                format!(
                    "{} over {}",
                    quick_add::format_estimate(total.num_minutes()),
                    plural(occurrences.len(), "time")
                ),
            ));
        }
        let day = |at: chrono::DateTime<Utc>| fmt_day(at.with_timezone(&Local).date_naive(), today);
        facts.push(("added", day(task.created_at)));
        if let Some(done) = task.done_at {
            let name = match task.status {
                Status::Dropped => "dropped",
                _ => "done",
            };
            facts.push((name, day(done)));
        }
        facts
    }
}

/// A project's target date as its summary says it: when, and how far
/// off; past it with tasks `open`, said as gone wrong.
pub fn target_said(target: NaiveDate, today: NaiveDate, open: bool) -> Said {
    let when = fmt_day(target, today);
    let days = (target - today).num_days();
    let away = |days: i64| match days {
        1 => "1 day".to_string(),
        2..14 => format!("{days} days"),
        _ => plural(((days + 3) / 7) as usize, "week"),
    };
    match days {
        ..0 if open => Said::new(
            format!("past its target, {when} ({} ago)", away(-days)),
            Tone::Bad,
        ),
        ..0 => Said::new(format!("target was {when}"), Tone::Detail),
        0 => Said::new("target today", Tone::Warn),
        _ => Said::new(format!("target {when} (in {})", away(days)), Tone::Detail),
    }
}

/// What an empty list says, the same in both apps: how to begin, the
/// first time; else that there's nothing here, and (with `hints`) what
/// adds one, and `.` when closed tasks are hidden.
pub fn empty_list(planner: &Planner, view: View, show_closed: bool, hints: bool) -> String {
    if view == View::Dailies {
        return "No dailies yet. a adds one, like Gym, Mood or Productivity, to rate 1 to 5 \
                each day."
            .to_string();
    }
    if planner.tasks().is_empty() {
        return "No tasks yet. a adds one, like: plan the week p:home on:mon every:week"
            .to_string();
    }
    match (hints, show_closed) {
        (false, _) => "Nothing here.".to_string(),
        (true, true) => "Nothing here. a adds a task.".to_string(),
        (true, false) => "Nothing here. a adds a task; . shows closed ones.".to_string(),
    }
}
