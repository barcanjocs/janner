//! The views and what each lists, built from `App::projects` and
//! `App::tasks` after every change (never while drawing): `sidebar` for
//! the sidebar, `rows` for the list views, `columns` for the calendars
//! (the week's seven days, the month's weeks of them).
//!
//! The date views place top-level tasks by their days; a subtask always
//! shows under its task, wherever that is.

use std::collections::BTreeSet;

use chrono::{Datelike, Days, Local, Months, NaiveDate, NaiveDateTime, TimeDelta};

use janner_core::task::{Booking, Status, Task};

use super::App;

/// What the list shows: the sidebar's selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum View {
    /// What needs a decision: overdue, missed, short of bookings, in
    /// progress with no day, and the Inbox.
    Overview,
    Today,
    /// Tomorrow, to plan it the evening before.
    Tomorrow,
    Upcoming,
    Week,
    /// A box a day, a row a week.
    Month,
    /// Every task, by project.
    Projects,
    /// One project's tasks, or (`None`) the Inbox: the tasks without one,
    /// not yet sorted into a project.
    Project(Option<i64>),
}

impl View {
    /// The Inbox, the tasks with no project yet; where new tasks go unless
    /// they say.
    pub(super) const INBOX: View = View::Project(None);

    /// The sidebar's first entries, always there; `1`–`8` pick them.
    pub(super) const FIXED: [View; 8] = [
        View::Overview,
        View::INBOX,
        View::Today,
        View::Tomorrow,
        View::Upcoming,
        View::Week,
        View::Month,
        View::Projects,
    ];

    /// Ordered by day rather than by project.
    pub(super) fn by_day(self) -> bool {
        matches!(
            self,
            View::Today | View::Tomorrow | View::Upcoming | View::Week | View::Month
        )
    }

    /// A calendar of days, in `columns` rather than `rows`.
    pub(super) fn is_grid(self) -> bool {
        matches!(self, View::Week | View::Month)
    }
}

/// How many Inbox tasks the Overview lists (the Inbox has them all).
pub(super) const OVERVIEW_INBOX: usize = 5;

/// What the Overview gathers, each group's top-level tasks.
pub(super) struct Attention<'a> {
    pub(super) overdue: Vec<&'a Task>,
    pub(super) missed: Vec<&'a Task>,
    pub(super) to_book: Vec<&'a Task>,
    /// In progress, with no day ahead.
    pub(super) doing: Vec<&'a Task>,
    /// All the Inbox's open tasks.
    pub(super) inbox: Vec<&'a Task>,
}

impl Attention<'_> {
    /// `2 overdue · 1 missed · 3 to book · 4 in the Inbox`, the groups
    /// with something in them; `None` when nothing needs a decision.
    pub(super) fn summary(&self) -> Option<String> {
        self.summary_with([
            "overdue",
            "missed",
            "to book",
            "in progress, no day",
            "in the Inbox",
        ])
    }

    /// The same, shorter, for Today's attention line.
    pub(super) fn short_summary(&self) -> Option<String> {
        self.summary_with(["overdue", "missed", "to book", "no day", "in Inbox"])
    }

    fn summary_with(&self, words: [&str; 5]) -> Option<String> {
        let parts = [
            (self.overdue.len(), words[0]),
            (self.missed.len(), words[1]),
            (self.to_book.len(), words[2]),
            (self.doing.len(), words[3]),
            (self.inbox.len(), words[4]),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect::<Vec<_>>();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// The tasks in it, each once (a task can be in two groups).
    pub(super) fn count(&self) -> usize {
        let mut ids = [
            &self.overdue,
            &self.missed,
            &self.to_book,
            &self.doing,
            &self.inbox,
        ]
        .into_iter()
        .flatten()
        .map(|t| t.id)
        .collect::<Vec<_>>();
        ids.sort_unstable();
        ids.dedup();
        ids.len()
    }
}

/// A sidebar entry: its view and how many open tasks it lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) view: View,
    pub(super) open: usize,
}

/// A line of a view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Row {
    Heading(Heading),
    Task(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Heading {
    /// A project, or (`None`) the tasks without one.
    Project(Option<i64>),
    /// Tasks being done that have no day (Today).
    Doing,
    /// Open tasks whose due date has passed (Today).
    Overdue,
    /// Open tasks booked on a day that passed with no work on them, and
    /// not booked again (Today).
    Missed,
    /// Open tasks with a due date and less booked from today than they
    /// still need (Today, Tomorrow).
    NeedsBooking,
    /// Open tasks booked today and not tomorrow: what's left to carry over
    /// (Tomorrow).
    LeftFromToday,
    Day(NaiveDate),
}

/// Overdue: open, and its due date (and time, if it has one) has passed.
pub(super) fn overdue(task: &Task, now: NaiveDateTime) -> bool {
    let Some(day) = task.due else {
        return false;
    };
    let passed = match task.due_time {
        Some(time) => day.and_time(time) < now,
        None => day < now.date(),
    };
    !task.status.is_closed() && passed
}

/// How many days after today Upcoming always shows, empty or not, so
/// there's a heading to add to; later days show when they have tasks.
const UPCOMING_DAYS: u64 = 7;

/// The month `offset` months from `today`'s: its first day, the Monday
/// its grid starts on, and how many weeks the grid has (4 to 6).
pub(super) fn month_grid(today: NaiveDate, offset: i64) -> (NaiveDate, NaiveDate, usize) {
    let this = today.with_day(1).unwrap_or(today);
    let months = Months::new(offset.unsigned_abs() as u32);
    let first = match offset >= 0 {
        true => this.checked_add_months(months),
        false => this.checked_sub_months(months),
    }
    .unwrap_or(this);
    let next = first.checked_add_months(Months::new(1)).unwrap_or(first);
    let start = week_start(first, 0);
    let days = (next - start).num_days() as usize;
    (first, start, days.div_ceil(7))
}

/// The Monday of the week `offset` weeks from `today`'s.
pub(super) fn week_start(today: NaiveDate, offset: i64) -> NaiveDate {
    let monday = today - Days::new(today.weekday().num_days_from_monday().into());
    monday + TimeDelta::weeks(offset)
}

impl App {
    /// `task`'s bookings, by day and time.
    pub(super) fn bookings_of(&self, id: i64) -> impl Iterator<Item = &Booking> {
        self.bookings.iter().filter(move |b| b.task_id == id)
    }

    /// The days `task` shows on in the calendars: each day it's booked,
    /// and its due day.
    pub(super) fn days_of(&self, task: &Task) -> BTreeSet<NaiveDate> {
        self.bookings_of(task.id)
            .map(|b| b.day)
            .chain(task.due)
            .collect()
    }

    /// The soonest day it's coming up on: its first booking from today, or
    /// its due date, whichever is earlier; else its last booking.
    pub(super) fn soonest(&self, task: &Task) -> Option<NaiveDate> {
        let next = self
            .bookings_of(task.id)
            .map(|b| b.day)
            .find(|d| *d >= self.today);
        [next, task.due]
            .into_iter()
            .flatten()
            .min()
            .or_else(|| self.bookings_of(task.id).map(|b| b.day).last())
    }

    /// Time on task `id` (and its subtasks) on `day`.
    pub(super) fn worked_on(&self, id: i64, day: NaiveDate) -> TimeDelta {
        let on_it = |task_id: i64| {
            task_id == id || self.task(task_id).is_some_and(|t| t.parent_id == Some(id))
        };
        self.sessions
            .iter()
            .filter(|s| s.task_id.is_some_and(on_it))
            .filter(|s| s.started_at.with_timezone(&Local).date_naive() == day)
            .map(|s| s.duration(chrono::Utc::now()))
            .sum()
    }

    /// The bookings `task` missed: on a day before today, with no work on
    /// it that day, not let go of; none once it's booked again from today
    /// or it's closed.
    pub(super) fn missed(&self, task: &Task) -> Vec<&Booking> {
        let rebooked = self.bookings_of(task.id).any(|b| b.day >= self.today);
        if task.status.is_closed() || rebooked {
            return Vec::new();
        }
        self.bookings_of(task.id)
            .filter(|b| b.day < self.today && !b.dismissed)
            .filter(|b| self.worked_on(task.id, b.day).is_zero())
            .collect()
    }

    /// How much more `task` needs booked: with a due date, and open, what
    /// its estimate still lacks after the work so far and its bookings
    /// from today (or, with no estimate, a booking at all). `None` when
    /// it's covered.
    pub(super) fn to_book(&self, task: &Task) -> Option<i64> {
        if task.due.is_none() || task.status.is_closed() {
            return None;
        }
        let booked: i64 = self
            .bookings_of(task.id)
            .filter(|b| b.day >= self.today)
            .map(|b| b.minutes)
            .sum();
        match task.estimate_minutes {
            Some(estimate) => {
                let spent = self.spent(task.id, chrono::Utc::now()).num_minutes();
                let lacking = estimate - spent - booked;
                (lacking > 0).then_some(lacking)
            }
            None => (booked == 0).then_some(0),
        }
    }

    /// Whether the views show `task`: open ones always, closed ones with
    /// `.`.
    pub(super) fn shown(&self, task: &Task) -> bool {
        self.show_closed || !task.status.is_closed()
    }

    /// Top-level tasks the views can show (not in archived projects,
    /// unless `.`): being done, then to do, then closed; the soonest first.
    fn top_tasks(&self) -> Vec<&Task> {
        let mut top = self
            .tasks
            .iter()
            .filter(|t| t.parent_id.is_none() && self.shown(t))
            .filter(|t| {
                self.show_closed
                    || self
                        .project(t.project_id)
                        .is_none_or(|p| p.archived_at.is_none())
            })
            .collect::<Vec<_>>();
        top.sort_by_key(|t| {
            let rank = match t.status {
                Status::Doing => 0,
                Status::Todo => 1,
                Status::Done => 2,
                Status::Dropped => 3,
            };
            let soonest = self.soonest(t);
            (rank, soonest.is_none(), soonest, t.id)
        });
        top
    }

    /// `task`, then its shown subtasks.
    fn push_task(&self, rows: &mut Vec<Row>, task: &Task) {
        rows.push(Row::Task(task.id));
        rows.extend(
            self.tasks
                .iter()
                .filter(|t| t.parent_id == Some(task.id) && self.shown(t))
                .map(|t| Row::Task(t.id)),
        );
    }

    /// A heading and its tasks.
    fn push_group<'a>(
        &self,
        rows: &mut Vec<Row>,
        heading: Heading,
        tasks: impl IntoIterator<Item = &'a Task>,
    ) {
        rows.push(Row::Heading(heading));
        for task in tasks {
            self.push_task(rows, task);
        }
    }

    /// The sidebar: the fixed views, then the projects (archived ones
    /// with `.`).
    pub(super) fn build_sidebar(&self) -> Vec<Entry> {
        let projects = self
            .projects
            .iter()
            .filter(|p| self.show_closed || p.archived_at.is_none())
            .map(|p| View::Project(Some(p.id)));
        View::FIXED
            .into_iter()
            .chain(projects)
            .map(|view| Entry {
                view,
                open: self.open_count(view),
            })
            .collect()
    }

    /// How many open top-level tasks `view` lists (the week: this one).
    fn open_count(&self, view: View) -> usize {
        let rows = match view {
            View::Overview => return self.attention().count(),
            View::Week => self.build_columns(0).concat(),
            View::Month => {
                let (first, start, _) = month_grid(self.today, 0);
                let month = |day: &NaiveDate| day.month() == first.month();
                let (_, days) = self.build_month(0);
                days.into_iter()
                    .enumerate()
                    .filter(|(i, _)| month(&(start + Days::new(*i as u64))))
                    .flat_map(|(_, rows)| rows)
                    .collect::<Vec<_>>()
            }
            _ => self.build_rows(view),
        };
        rows.iter()
            .filter_map(|row| match row {
                Row::Task(id) => self.task(*id),
                Row::Heading(_) => None,
            })
            .filter(|t| t.parent_id.is_none() && !t.status.is_closed())
            .count()
    }

    /// What needs a decision now (see `Attention`).
    pub(super) fn attention(&self) -> Attention<'_> {
        let top = self
            .top_tasks()
            .into_iter()
            .filter(|t| !t.status.is_closed())
            .collect::<Vec<_>>();
        let now = Local::now().naive_local();
        let today = self.today;
        let mut overdue_tasks = top
            .iter()
            .copied()
            .filter(|t| overdue(t, now))
            .collect::<Vec<_>>();
        // Longest overdue first (stable: ties keep the list order).
        overdue_tasks.sort_by_key(|t| t.due);
        Attention {
            missed: top
                .iter()
                .copied()
                .filter(|t| !self.missed(t).is_empty())
                .collect(),
            // Overdue ones are flagged already.
            to_book: top
                .iter()
                .copied()
                .filter(|t| !overdue(t, now) && self.to_book(t).is_some())
                .collect(),
            doing: top
                .iter()
                .copied()
                .filter(|t| t.status == Status::Doing && self.soonest(t).is_none_or(|d| d < today))
                .filter(|t| !overdue(t, now))
                .collect(),
            inbox: top
                .iter()
                .copied()
                .filter(|t| t.project_id.is_none())
                .collect(),
            overdue: overdue_tasks,
        }
    }

    /// The tasks on `day` among `top`: booked or due then. Those with a
    /// time first, by it, then the rest as they come.
    pub(super) fn on_day<'a>(&self, top: &[&'a Task], day: NaiveDate) -> Vec<&'a Task> {
        let mut tasks = top
            .iter()
            .copied()
            .filter(|t| self.days_of(t).contains(&day))
            .collect::<Vec<_>>();
        tasks.sort_by_key(|t| {
            let start = self
                .bookings_of(t.id)
                .filter(|b| b.day == day)
                .filter_map(|b| b.start)
                .min()
                .or(t.due_time.filter(|_| t.due == Some(day)));
            (start.is_none(), start)
        });
        tasks
    }

    /// The rows of a list view (none for the calendars, which have
    /// columns).
    pub(super) fn build_rows(&self, view: View) -> Vec<Row> {
        let top = self.top_tasks();
        let today = self.today;
        let now = Local::now().naive_local();
        let on = |day: NaiveDate| self.on_day(&top, day);
        let mut rows = Vec::new();
        match view {
            View::Overview => {
                let attention = self.attention();
                let groups = [
                    (Heading::Overdue, attention.overdue),
                    (Heading::Missed, attention.missed),
                    (Heading::NeedsBooking, attention.to_book),
                    (Heading::Doing, attention.doing),
                ];
                for (heading, tasks) in groups {
                    if !tasks.is_empty() {
                        self.push_group(&mut rows, heading, tasks);
                    }
                }
                if !attention.inbox.is_empty() {
                    let first = attention.inbox.into_iter().take(OVERVIEW_INBOX);
                    self.push_group(&mut rows, Heading::Project(None), first);
                }
            }
            // Just today: what's booked or due, timed first.
            View::Today => {
                self.push_group(&mut rows, Heading::Day(today), on(today));
            }
            View::Tomorrow => {
                let tomorrow = today + Days::new(1);
                self.push_group(&mut rows, Heading::Day(tomorrow), on(tomorrow));
                let left = on(today)
                    .into_iter()
                    .filter(|t| !t.status.is_closed() && !self.days_of(t).contains(&tomorrow))
                    .filter(|t| !overdue(t, now))
                    .collect::<Vec<_>>();
                if !left.is_empty() {
                    self.push_group(&mut rows, Heading::LeftFromToday, left);
                }
                let unbooked = top
                    .iter()
                    .copied()
                    .filter(|t| !overdue(t, now) && self.to_book(t).is_some())
                    .filter(|t| !self.days_of(t).contains(&tomorrow))
                    .collect::<Vec<_>>();
                if !unbooked.is_empty() {
                    self.push_group(&mut rows, Heading::NeedsBooking, unbooked);
                }
            }
            View::Upcoming => {
                let last_always = today + Days::new(UPCOMING_DAYS);
                for n in 1..=UPCOMING_DAYS {
                    let day = today + Days::new(n);
                    self.push_group(&mut rows, Heading::Day(day), on(day));
                }
                let later = top
                    .iter()
                    .flat_map(|t| self.days_of(t))
                    .filter(|day| *day > last_always)
                    .collect::<BTreeSet<_>>();
                for day in later {
                    self.push_group(&mut rows, Heading::Day(day), on(day));
                }
            }
            View::Week | View::Month => {}
            View::Projects => {
                let groups = std::iter::once(None).chain(
                    self.projects
                        .iter()
                        .filter(|p| self.show_closed || p.archived_at.is_none())
                        .map(|p| Some(p.id)),
                );
                for group in groups {
                    let tasks = top
                        .iter()
                        .copied()
                        .filter(|t| t.project_id == group)
                        .collect::<Vec<_>>();
                    // The tasks without a project only head the list when
                    // there are some.
                    if group.is_some() || !tasks.is_empty() {
                        self.push_group(&mut rows, Heading::Project(group), tasks);
                    }
                }
            }
            // The list's title names the project: no heading.
            View::Project(group) => {
                for task in top.iter().filter(|t| t.project_id == group) {
                    self.push_task(&mut rows, task);
                }
            }
        }
        rows
    }

    /// The seven columns of the week `offset` weeks from this one, Monday
    /// first, each a day heading and the tasks on that day. Unlike Today,
    /// a task stays on its day once it's overdue: the week is a calendar.
    pub(super) fn build_columns(&self, offset: i64) -> Vec<Vec<Row>> {
        self.build_days(week_start(self.today, offset), 7)
    }

    /// The month `offset` months from this one, a cell a day from the
    /// Monday its first week starts on to the Sunday its last ends on;
    /// with the number of weeks.
    pub(super) fn build_month(&self, offset: i64) -> (usize, Vec<Vec<Row>>) {
        let (_, start, weeks) = month_grid(self.today, offset);
        (weeks, self.build_days(start, weeks as u64 * 7))
    }

    /// What the current view's calendar shows: the week's or the month's
    /// days; none for a list.
    pub(super) fn build_grid(&self) -> Vec<Vec<Row>> {
        match self.view {
            View::Week => self.build_columns(self.week_offset),
            View::Month => self.build_month(self.month_offset).1,
            _ => Vec::new(),
        }
    }

    /// `count` days from `start`, each a day heading and its tasks.
    fn build_days(&self, start: NaiveDate, count: u64) -> Vec<Vec<Row>> {
        let top = self.top_tasks();
        (0..count)
            .map(|n| {
                let day = start + Days::new(n);
                let mut column = Vec::new();
                self.push_group(&mut column, Heading::Day(day), self.on_day(&top, day));
                column
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveTime, Utc};

    use super::*;

    fn date(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn task(due: Option<&str>, due_time: Option<&str>, status: Status) -> Task {
        Task {
            id: 1,
            title: "t".to_string(),
            project_id: None,
            parent_id: None,
            status,
            due: due.map(date),
            due_time: due_time.map(|t| NaiveTime::parse_from_str(t, "%H:%M").unwrap()),
            estimate_minutes: None,
            repeat: None,
            created_at: Utc::now(),
            done_at: None,
            series_id: None,
            activity: None,
        }
    }

    #[test]
    fn only_a_due_date_makes_a_task_overdue() {
        let now = date("2026-11-22").and_hms_opt(15, 0, 0).unwrap();
        let open = |d, t| overdue(&task(d, t, Status::Todo), now);
        assert!(!open(None, None));
        assert!(open(Some("2026-11-21"), None));
        // Due today: not until the day's over, or its time has passed.
        assert!(!open(Some("2026-11-22"), None));
        assert!(open(Some("2026-11-22"), Some("14:00")));
        assert!(!open(Some("2026-11-22"), Some("17:00")));
        // A closed task is never overdue.
        assert!(!overdue(&task(Some("2026-11-21"), None, Status::Done), now));
    }

    #[test]
    fn weeks_start_on_monday() {
        assert_eq!(week_start(date("2026-11-22"), 0), date("2026-11-16"));
        assert_eq!(week_start(date("2026-11-23"), 0), date("2026-11-23"));
        assert_eq!(week_start(date("2026-11-23"), 1), date("2026-11-30"));
        assert_eq!(week_start(date("2026-11-23"), -1), date("2026-11-16"));
    }
}
