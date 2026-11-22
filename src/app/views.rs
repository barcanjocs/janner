//! The views and what each lists, built from `App::projects` and
//! `App::tasks` after every change (never while drawing): `sidebar` for
//! the sidebar, `rows` for the list views, `columns` for the calendars
//! (the week's seven days, the month's weeks of them).
//!
//! The date views place top-level tasks by their days; a subtask always
//! shows under its task, wherever that is.

use std::collections::BTreeSet;

use chrono::{Datelike, Days, Months, NaiveDate, TimeDelta};

use crate::task::{Status, Task};

use super::App;

/// What the list shows: the sidebar's selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum View {
    Today,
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

    /// The sidebar's first entries, always there; `1`–`6` pick them.
    pub(super) const FIXED: [View; 6] = [
        View::INBOX,
        View::Today,
        View::Upcoming,
        View::Week,
        View::Month,
        View::Projects,
    ];

    /// Ordered by day rather than by project.
    pub(super) fn by_day(self) -> bool {
        matches!(
            self,
            View::Today | View::Upcoming | View::Week | View::Month
        )
    }

    /// A calendar of days, in `columns` rather than `rows`.
    pub(super) fn is_grid(self) -> bool {
        matches!(self, View::Week | View::Month)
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
    /// Open tasks whose day has passed (Today).
    Overdue,
    Day(NaiveDate),
}

/// Where Today and Upcoming put a top-level task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Overdue,
    Day(NaiveDate),
    Undated,
}

/// Overdue when it's open and its due date or scheduled day has passed;
/// otherwise on the earlier of the two (a task due before the day you
/// meant to do it shows on the day it's due).
pub(super) fn place(task: &Task, today: NaiveDate) -> Place {
    let passed = |day: Option<NaiveDate>| day.is_some_and(|d| d < today);
    if !task.status.is_closed() && (passed(task.due) || passed(task.scheduled)) {
        return Place::Overdue;
    }
    match first_day(task) {
        Some(day) => Place::Day(day),
        None => Place::Undated,
    }
}

/// The earlier of a task's scheduled day and due date.
pub(super) fn first_day(task: &Task) -> Option<NaiveDate> {
    [task.scheduled, task.due].into_iter().flatten().min()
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
            let soonest = first_day(t);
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

    /// The rows of a list view (none for the week, which has columns).
    pub(super) fn build_rows(&self, view: View) -> Vec<Row> {
        let top = self.top_tasks();
        let today = self.today;
        let on = |day: NaiveDate| {
            top.iter()
                .copied()
                .filter(|t| place(t, today) == Place::Day(day))
                .collect::<Vec<_>>()
        };
        let mut rows = Vec::new();
        match view {
            View::Today => {
                let doing = top
                    .iter()
                    .copied()
                    .filter(|t| t.status == Status::Doing && place(t, today) == Place::Undated)
                    .collect::<Vec<_>>();
                if !doing.is_empty() {
                    self.push_group(&mut rows, Heading::Doing, doing);
                }
                let mut overdue = top
                    .iter()
                    .copied()
                    .filter(|t| place(t, today) == Place::Overdue)
                    .collect::<Vec<_>>();
                // Longest overdue first (stable: ties keep the list order).
                overdue.sort_by_key(|t| first_day(t));
                if !overdue.is_empty() {
                    self.push_group(&mut rows, Heading::Overdue, overdue);
                }
                self.push_group(&mut rows, Heading::Day(today), on(today));
            }
            View::Upcoming => {
                let last_always = today + Days::new(UPCOMING_DAYS);
                for n in 1..=UPCOMING_DAYS {
                    let day = today + Days::new(n);
                    self.push_group(&mut rows, Heading::Day(day), on(day));
                }
                let later = top
                    .iter()
                    .filter_map(|t| match place(t, today) {
                        Place::Day(day) if day > last_always => Some(day),
                        _ => None,
                    })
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
                let tasks = top.iter().copied().filter(|t| first_day(t) == Some(day));
                self.push_group(&mut column, Heading::Day(day), tasks);
                column
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    fn date(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn task(scheduled: Option<&str>, due: Option<&str>, status: Status) -> Task {
        Task {
            id: 1,
            title: "t".to_string(),
            project_id: None,
            parent_id: None,
            status,
            due: due.map(date),
            scheduled: scheduled.map(date),
            estimate_minutes: None,
            repeat: None,
            created_at: Utc::now(),
            done_at: None,
            series_id: None,
            activity: None,
        }
    }

    #[test]
    fn where_a_task_goes() {
        let today = date("2026-11-22");
        let open = |s, d| place(&task(s, d, Status::Todo), today);
        assert_eq!(open(None, None), Place::Undated);
        assert_eq!(open(Some("2026-11-22"), None), Place::Day(today));
        assert_eq!(
            open(Some("2026-11-25"), None),
            Place::Day(date("2026-11-25"))
        );
        // Due before the day you meant to do it: on the day it's due.
        assert_eq!(
            open(Some("2026-11-25"), Some("2026-11-23")),
            Place::Day(date("2026-11-23"))
        );
        // A passed day, scheduled or due, is overdue.
        assert_eq!(open(Some("2026-11-21"), None), Place::Overdue);
        assert_eq!(open(Some("2026-11-24"), Some("2026-11-20")), Place::Overdue);
        // A closed task is never overdue.
        let done = task(Some("2026-11-21"), None, Status::Done);
        assert_eq!(place(&done, today), Place::Day(date("2026-11-21")));
    }

    #[test]
    fn weeks_start_on_monday() {
        assert_eq!(week_start(date("2026-11-22"), 0), date("2026-11-16"));
        assert_eq!(week_start(date("2026-11-23"), 0), date("2026-11-23"));
        assert_eq!(week_start(date("2026-11-23"), 1), date("2026-11-30"));
        assert_eq!(week_start(date("2026-11-23"), -1), date("2026-11-16"));
    }
}
