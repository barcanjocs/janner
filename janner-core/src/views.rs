//! The views and what each lists, from a `Planner`: the sidebar's
//! entries, the rows of the list views, and the days of the calendars
//! (the week's seven, the month's weeks of them). A front end builds them
//! after every change and draws from what it built.
//!
//! The date views place top-level tasks by their days; a subtask always
//! shows under its task, wherever that is.

use std::collections::HashSet;

use chrono::{DateTime, Datelike, Days, Local, Months, NaiveDate, NaiveDateTime, TimeDelta, Utc};

use crate::planner::Planner;
use crate::task::{Status, Task};

/// What the list shows: the sidebar's selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// What needs a decision: overdue, missed, short of bookings, in
    /// progress with no day, and the Inbox.
    Overview,
    Today,
    /// Tomorrow, to plan it the evening before.
    Tomorrow,
    Week,
    /// A box a day, a row a week.
    Month,
    /// Every task, by project.
    Projects,
    /// A day's dailies, each rated 1 to 5 (dailies.rs).
    Dailies,
    /// One project's tasks, or (`None`) the Inbox: the tasks without one,
    /// not yet sorted into a project.
    Project(Option<i64>),
    /// An area's projects' tasks, by project.
    Area(i64),
}

impl View {
    /// The Inbox, the tasks with no project yet; where new tasks go unless
    /// they say.
    pub const INBOX: View = View::Project(None);

    /// The sidebar's first entries, always there; `1`–`8` pick them.
    pub const FIXED: [View; 8] = [
        View::Overview,
        View::INBOX,
        View::Today,
        View::Tomorrow,
        View::Week,
        View::Month,
        View::Projects,
        View::Dailies,
    ];

    /// The sidebar's order of them: the Dailies first, the day's check-in;
    /// Projects last, its projects following it.
    pub const SIDEBAR: [View; 8] = [
        View::Dailies,
        View::Overview,
        View::INBOX,
        View::Today,
        View::Tomorrow,
        View::Week,
        View::Month,
        View::Projects,
    ];

    /// Ordered by day rather than by project.
    pub fn by_day(self) -> bool {
        matches!(
            self,
            View::Today | View::Tomorrow | View::Week | View::Month
        )
    }

    /// Narrowed to the area in focus, when there's one: the day views and
    /// the Overview. The rest show what's in them whatever the focus.
    pub fn follows_focus(self) -> bool {
        matches!(
            self,
            View::Overview | View::Today | View::Tomorrow | View::Week | View::Month
        )
    }

    /// A calendar of days, in `columns` rather than `rows`.
    pub fn is_grid(self) -> bool {
        matches!(self, View::Week | View::Month)
    }
}

/// How long a board's Done keeps what was done, in days.
pub const BOARD_DONE_DAYS: i64 = 7;

/// A board's columns, by name.
pub const BOARD_COLUMNS: [&str; 3] = ["To do", "Doing", "Done"];

/// Which of a board's columns a task with `status` is in.
pub fn board_column(status: Status) -> usize {
    match status {
        Status::Todo => 0,
        Status::Doing => 1,
        Status::Done | Status::Dropped => 2,
    }
}

/// The status a task gets in column `column` of a board.
pub fn board_status(column: usize) -> Status {
    match column {
        0 => Status::Todo,
        1 => Status::Doing,
        _ => Status::Done,
    }
}

/// What the Overview gathers, each group's top-level tasks.
pub struct Attention<'a> {
    pub overdue: Vec<&'a Task>,
    pub missed: Vec<&'a Task>,
    pub to_book: Vec<&'a Task>,
    /// In progress, with no day ahead.
    pub doing: Vec<&'a Task>,
    /// All the Inbox's open tasks.
    pub inbox: Vec<&'a Task>,
}

impl Attention<'_> {
    /// Its subtasks whose task is in it too dropped: that carries them.
    fn alone(mut self) -> Self {
        let parents = [
            &self.overdue,
            &self.missed,
            &self.to_book,
            &self.doing,
            &self.inbox,
        ]
        .into_iter()
        .flatten()
        .filter(|t| t.parent_id.is_none())
        .map(|t| t.id)
        .collect::<std::collections::HashSet<_>>();
        for group in [
            &mut self.overdue,
            &mut self.missed,
            &mut self.to_book,
            &mut self.doing,
        ] {
            group.retain(|t| t.parent_id.is_none_or(|p| !parents.contains(&p)));
        }
        self
    }

    /// `2 overdue · 1 missed · 3 to book · 4 in the Inbox`, the groups
    /// with something in them; `None` when nothing needs a decision.
    pub fn summary(&self) -> Option<String> {
        let words = [
            "overdue",
            "missed",
            "to book",
            "in progress",
            "in the Inbox",
        ];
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
    pub fn count(&self) -> usize {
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
pub struct Entry {
    pub view: View,
    pub open: usize,
}

/// A line of a view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Heading(Heading),
    Task(i64),
    /// A daily, in the Dailies.
    Daily(i64),
    /// A subtask's task, dimmed above it where the subtask is listed and
    /// its task isn't (on its day, under Missed), so its `└` points at
    /// its own task: there to say whose it is, not counted; picked, its
    /// details.
    Parent(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heading {
    /// A project, or (`None`) the tasks without one.
    Project(Option<i64>),
    /// A part of a project, over its tasks (a project's list, Projects).
    Section(i64),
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

impl Planner {
    /// A view's name: the sidebar's, and the list's title.
    pub fn view_name(&self, view: View) -> &str {
        match view {
            View::Overview => "Overview",
            View::Today => "Today",
            View::Tomorrow => "Tomorrow",
            View::Week => "Week",
            View::Month => "Month",
            View::Projects => "Projects",
            View::Dailies => "Dailies",
            View::Area(id) => self.area(Some(id)).map_or("Area", |a| a.name.as_str()),
            View::Project(id) => self.project(id).map_or("Inbox", |p| p.name.as_str()),
        }
    }

    /// A heading's name, as a list shows it.
    pub fn heading_name(&self, heading: Heading) -> String {
        match heading {
            Heading::Project(id) => self.view_name(View::Project(id)).to_string(),
            Heading::Doing => "In progress".to_string(),
            Heading::Overdue => "Overdue".to_string(),
            Heading::Missed => "Missed".to_string(),
            Heading::NeedsBooking => "Needs booking".to_string(),
            Heading::LeftFromToday => "Left from today".to_string(),
            Heading::Section(id) => self
                .section(Some(id))
                .map_or(String::new(), |s| s.name.clone()),
            Heading::Day(day) => crate::days::day_heading(day, self.today()),
        }
    }
}

/// Overdue: open, and its due date (and time, if it has one) has passed.
pub fn overdue(task: &Task, now: NaiveDateTime) -> bool {
    let Some(day) = task.due else {
        return false;
    };
    let passed = match task.due_time {
        Some(time) => day.and_time(time) < now,
        None => day < now.date(),
    };
    !task.status.is_closed() && passed
}

/// The month `offset` months from `today`'s: its first day, the Monday
/// its grid starts on, and how many weeks the grid has (4 to 6).
pub fn month_grid(today: NaiveDate, offset: i64) -> (NaiveDate, NaiveDate, usize) {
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
pub fn week_start(today: NaiveDate, offset: i64) -> NaiveDate {
    let monday = today - Days::new(today.weekday().num_days_from_monday().into());
    monday + TimeDelta::weeks(offset)
}

/// The views as a front end shows them: closed tasks and archived
/// projects too, or not (`.` in the TUI).
#[derive(Clone, Copy)]
pub struct Views<'a> {
    pub(crate) planner: &'a Planner,
    show_closed: bool,
    /// The area in focus: the day views and the Overview show its tasks
    /// alone.
    focus: Option<i64>,
}

impl<'a> Views<'a> {
    /// The planner's time (its clock).
    pub fn now(&self) -> DateTime<Utc> {
        self.planner.now()
    }

    pub fn local_now(&self) -> DateTime<Local> {
        self.planner.local_now()
    }

    pub fn new(planner: &'a Planner, show_closed: bool) -> Self {
        Self {
            planner,
            show_closed,
            focus: None,
        }
    }

    /// Narrowed to area `focus`, where a view follows it.
    pub fn focused(self, focus: Option<i64>) -> Self {
        Self { focus, ..self }
    }

    /// As `view` shows: focused only where it follows the focus.
    fn for_view(self, view: View) -> Self {
        match view.follows_focus() {
            true => self,
            false => Self {
                focus: None,
                ..self
            },
        }
    }

    /// Whether `task` is in the area in focus (always, with none).
    pub fn in_focus(&self, task: &Task) -> bool {
        let Some(area) = self.focus else {
            return true;
        };
        let project = match task.parent_id.and_then(|p| self.planner.task(p)) {
            Some(parent) => parent.project_id,
            None => task.project_id,
        };
        // A task in no project is in no area: focus is for narrowing the
        // areas down, not for hiding it (it would be nowhere).
        match self.planner.project(project) {
            Some(p) => p.area_id == Some(area),
            None => true,
        }
    }

    /// Whether the views show `task`: open ones always, closed ones with
    /// `.`.
    pub fn shown(&self, task: &Task) -> bool {
        self.show_closed || !task.status.is_closed()
    }

    /// Top-level tasks the views can show (not in archived projects,
    /// unless `.`): being done, then to do, then closed; the soonest first.
    /// A closed one with a subtask left open shows, to show that.
    fn top_tasks(&self) -> Vec<&'a Task> {
        let holding: std::collections::HashSet<i64> = self
            .planner
            .tasks()
            .iter()
            .filter(|t| !t.status.is_closed())
            .filter_map(|t| t.parent_id)
            .collect();
        let mut top = self
            .planner
            .tasks()
            .iter()
            .filter(|t| t.parent_id.is_none() && self.in_focus(t))
            .filter(|t| self.shown(t) || holding.contains(&t.id))
            .filter(|t| {
                self.show_closed
                    || self
                        .planner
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
            let soonest = self.planner.soonest(t);
            (rank, soonest.is_none(), soonest, t.id)
        });
        top
    }

    /// What the day views and the Overview's groups pick from: the
    /// top-level tasks `top`, then their shown subtasks, which go by their
    /// own days, due dates and status too: a subtask is a task.
    fn listable(&self, top: &[&'a Task]) -> Vec<&'a Task> {
        let ids = top.iter().map(|t| t.id).collect::<HashSet<_>>();
        let mut all = top.to_vec();
        all.extend(
            self.planner
                .tasks()
                .iter()
                .filter(|t| t.parent_id.is_some_and(|p| ids.contains(&p)) && self.shown(t)),
        );
        all
    }

    /// `groups`, each its heading and its tasks, a task once: a subtask
    /// is listed on its own only where its task isn't (which carries it
    /// under it). A day's heading shows empty; another group, only with
    /// something in it.
    fn push_groups(&self, rows: &mut Vec<Row>, groups: Vec<(Heading, Vec<&'a Task>)>) {
        let parents = groups
            .iter()
            .flat_map(|(_, tasks)| tasks.iter())
            .filter(|t| t.parent_id.is_none())
            .map(|t| t.id)
            .collect::<HashSet<_>>();
        let mut seen = HashSet::new();
        for (heading, tasks) in groups {
            let tasks = tasks
                .into_iter()
                .filter(|t| t.parent_id.is_none_or(|p| !parents.contains(&p)))
                .filter(|t| seen.insert(t.id))
                .collect::<Vec<_>>();
            if !tasks.is_empty() || matches!(heading, Heading::Day(_)) {
                self.push_group(rows, heading, tasks);
            }
        }
    }

    /// `task`, then its shown subtasks.
    /// A task's row and its subtasks', in their order.
    fn push_task(&self, rows: &mut Vec<Row>, task: &Task) {
        rows.push(Row::Task(task.id));
        let mut subtasks = self
            .planner
            .tasks()
            .iter()
            .filter(|t| t.parent_id == Some(task.id) && self.shown(t))
            .collect::<Vec<_>>();
        subtasks.sort_by_key(|t| (t.position, t.id));
        rows.extend(subtasks.into_iter().map(|t| Row::Task(t.id)));
    }

    /// A project's tasks (`None`: the Inbox's), in the order they were
    /// put in by hand, closed ones last: those in no section first, then
    /// each section's under its heading (its heading alone, folded).
    fn push_project(&self, rows: &mut Vec<Row>, project: Option<i64>, top: &[&'a Task]) {
        // The Inbox: what's not filed yet (`Planner::in_inbox`).
        let mut tasks = top
            .iter()
            .copied()
            .filter(|t| t.project_id == project)
            .filter(|t| project.is_some() || self.planner.in_inbox(t))
            .collect::<Vec<_>>();
        tasks.sort_by_key(|t| (t.status.is_closed(), t.position, t.id));
        let in_section =
            |section: Option<i64>| tasks.iter().filter(move |t| t.section_id == section);
        let sections = project.map(|p| self.planner.sections_of(p).collect::<Vec<_>>());
        // A task whose section is gone shows with those in none.
        let known = |t: &&&Task| {
            sections
                .as_ref()
                .is_some_and(|all| all.iter().any(|s| Some(s.id) == t.section_id))
        };
        for task in tasks.iter().filter(|t| !known(t)) {
            self.push_task(rows, task);
        }
        for section in sections.iter().flatten() {
            rows.push(Row::Heading(Heading::Section(section.id)));
            if !section.folded {
                for task in in_section(Some(section.id)) {
                    self.push_task(rows, task);
                }
            }
        }
    }

    /// A heading and its tasks.
    fn push_group<'t>(
        &self,
        rows: &mut Vec<Row>,
        heading: Heading,
        tasks: impl IntoIterator<Item = &'t Task>,
    ) {
        rows.push(Row::Heading(heading));
        let tasks = tasks.into_iter().collect::<Vec<_>>();
        let mut pushed = HashSet::new();
        for (i, task) in tasks.iter().enumerate() {
            if !pushed.insert(task.id) {
                continue;
            }
            let Some(parent) = task.parent_id else {
                self.push_task(rows, task);
                continue;
            };
            // On its own: its task above it, dimmed, and its siblings
            // here with it under that.
            rows.push(Row::Parent(parent));
            rows.push(Row::Task(task.id));
            for sibling in tasks[i + 1..]
                .iter()
                .filter(|t| t.parent_id == Some(parent))
            {
                pushed.insert(sibling.id);
                rows.push(Row::Task(sibling.id));
            }
        }
    }

    /// The sidebar: the fixed views, then the projects (archived ones
    /// with `.`).
    pub fn build_sidebar(&self) -> Vec<Entry> {
        // Under Projects: each area, its projects under it; then the
        // projects in none.
        let shown = |p: &&crate::task::Project| self.show_closed || p.archived_at.is_none();
        let loose = self
            .planner
            .projects()
            .iter()
            .filter(shown)
            .filter(|p| p.area_id.is_none())
            .map(|p| View::Project(Some(p.id)));
        let areas = self.planner.areas().iter().flat_map(|area| {
            std::iter::once(View::Area(area.id)).chain(
                self.planner
                    .projects()
                    .iter()
                    .filter(shown)
                    .filter(move |p| p.area_id == Some(area.id))
                    .map(|p| View::Project(Some(p.id))),
            )
        });
        View::SIDEBAR
            .into_iter()
            .chain(areas)
            .chain(loose)
            .map(|view| Entry {
                view,
                open: self.open_count(view),
            })
            .collect()
    }

    /// How many open top-level tasks `view` lists (the week: this one).
    fn open_count(&self, view: View) -> usize {
        let views = self.for_view(view);
        views.count_open(view)
    }

    fn count_open(&self, view: View) -> usize {
        let rows = match view {
            View::Overview => return self.attention().count(),
            // The dailies today has no rating for.
            View::Dailies => return self.planner.unrated(self.planner.today()),
            View::Week => self.build_columns(0).concat(),
            View::Month => {
                let (first, start, _) = month_grid(self.planner.today(), 0);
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
        self.planner.open_listed(&rows).len()
    }

    /// What needs a decision now (see `Attention`).
    pub fn attention(&self) -> Attention<'a> {
        let top = self.top_tasks();
        // Subtasks too, by their own (see `listable`).
        let top = self
            .listable(&top)
            .into_iter()
            .filter(|t| !t.status.is_closed())
            .collect::<Vec<_>>();
        let now = self.local_now().naive_local();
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
                .filter(|t| !self.planner.missed(t).is_empty())
                .collect(),
            // Overdue ones are flagged already.
            to_book: top
                .iter()
                .copied()
                .filter(|t| !overdue(t, now) && self.planner.to_book(t).is_some())
                .collect(),
            doing: top
                .iter()
                .copied()
                // Every task in progress, whatever day it's on (asked for
                // 2026-12-21: one booked today went missing from here);
                // overdue ones are flagged already.
                .filter(|t| t.status == Status::Doing)
                .filter(|t| !overdue(t, now))
                .collect(),
            // The Inbox whatever area's in focus: its tasks are in none.
            inbox: self
                .focused(None)
                .top_tasks()
                .into_iter()
                .filter(|t| !t.status.is_closed() && self.planner.in_inbox(t))
                .collect(),
            overdue: overdue_tasks,
        }
        .alone()
    }

    /// The tasks on `day` among `top`: booked or due then. Those with a
    /// time first, by it, then the rest as they come.
    pub fn on_day(&self, top: &[&'a Task], day: NaiveDate) -> Vec<&'a Task> {
        let mut tasks = top
            .iter()
            .copied()
            .filter(|t| self.planner.days_of(t).contains(&day))
            .collect::<Vec<_>>();
        tasks.sort_by_key(|t| {
            let start = self
                .planner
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
    pub fn build_rows(&self, view: View) -> Vec<Row> {
        if self.focus.is_some() && !view.follows_focus() {
            return self.for_view(view).build_rows(view);
        }
        let top = self.top_tasks();
        // The days and the groups go by subtasks' own too.
        let listable = self.listable(&top);
        let today = self.planner.today();
        let now = self.local_now().naive_local();
        let on = |day: NaiveDate| self.on_day(&listable, day);
        let mut rows = Vec::new();
        match view {
            View::Overview => {
                let attention = self.attention();
                self.push_groups(
                    &mut rows,
                    vec![
                        (Heading::Overdue, attention.overdue),
                        (Heading::Missed, attention.missed),
                        (Heading::NeedsBooking, attention.to_book),
                        (Heading::Doing, attention.doing),
                    ],
                );
                // The Inbox: what's not filed, whatever area's in focus.
                // (A task on a day is filed, by its day, project or not:
                // its days show it, focus or not; asked for 2026-12-21.)
                if !attention.inbox.is_empty() {
                    self.push_group(&mut rows, Heading::Project(None), attention.inbox);
                }
            }
            // Just today: what's booked or due, timed first.
            View::Today => {
                self.push_groups(&mut rows, vec![(Heading::Day(today), on(today))]);
            }
            View::Tomorrow => {
                let tomorrow = today + Days::new(1);
                let left = on(today)
                    .into_iter()
                    .filter(|t| {
                        !t.status.is_closed() && !self.planner.days_of(t).contains(&tomorrow)
                    })
                    .filter(|t| !overdue(t, now))
                    .collect::<Vec<_>>();
                let unbooked = listable
                    .iter()
                    .copied()
                    .filter(|t| !overdue(t, now) && self.planner.to_book(t).is_some())
                    .filter(|t| !self.planner.days_of(t).contains(&tomorrow))
                    .collect::<Vec<_>>();
                self.push_groups(
                    &mut rows,
                    vec![
                        (Heading::Day(tomorrow), on(tomorrow)),
                        (Heading::LeftFromToday, left),
                        (Heading::NeedsBooking, unbooked),
                    ],
                );
            }
            View::Week | View::Month => {}
            View::Dailies => rows.extend(self.planner.dailies().map(|d| Row::Daily(d.id))),
            // Projects alone: the Inbox isn't one, nor are tasks with
            // none (the Overview has those).
            View::Projects => {
                let projects = self
                    .planner
                    .projects()
                    .iter()
                    .filter(|p| self.show_closed || p.archived_at.is_none())
                    .map(|p| Some(p.id))
                    .collect::<Vec<_>>();
                for group in projects {
                    rows.push(Row::Heading(Heading::Project(group)));
                    self.push_project(&mut rows, group, &top);
                }
            }
            // The list's title names the project: no heading.
            View::Project(group) => self.push_project(&mut rows, group, &top),
            // The area's projects, by name, each under its heading.
            View::Area(area) => {
                let projects = self
                    .planner
                    .projects()
                    .iter()
                    .filter(|p| p.area_id == Some(area))
                    .filter(|p| self.show_closed || p.archived_at.is_none());
                for project in projects {
                    rows.push(Row::Heading(Heading::Project(Some(project.id))));
                    self.push_project(&mut rows, Some(project.id), &top);
                }
            }
        }
        rows
    }

    /// Project `project`'s board (`None`: the Inbox's): To do, Doing and
    /// Done, each its tasks in no section first, then each section's
    /// heading and its tasks (folded, the heading alone), so the bands
    /// line up across. Done holds what was done in the last week; with
    /// closed tasks shown, all of them, and the dropped. Top-level tasks
    /// only: a card counts its subtasks.
    pub fn build_board(&self, project: Option<i64>) -> Vec<Vec<Row>> {
        let week_ago = self.now() - chrono::TimeDelta::days(BOARD_DONE_DAYS);
        let mut tasks = self
            .planner
            .tasks()
            .iter()
            .filter(|t| t.parent_id.is_none() && t.project_id == project)
            .filter(|t| project.is_some() || self.planner.in_inbox(t))
            .filter(|t| match t.status {
                Status::Todo | Status::Doing => true,
                Status::Done => self.show_closed || t.done_at.is_some_and(|at| at >= week_ago),
                Status::Dropped => self.show_closed,
            })
            .collect::<Vec<_>>();
        tasks.sort_by_key(|t| (t.position, t.id));
        let sections = project
            .map(|p| self.planner.sections_of(p).collect::<Vec<_>>())
            .unwrap_or_default();
        let known = |t: &Task| sections.iter().any(|s| Some(s.id) == t.section_id);
        (0..3)
            .map(|column| {
                let here = |t: &&&Task| board_column(t.status) == column;
                let mut rows = tasks
                    .iter()
                    .filter(here)
                    .filter(|t| !known(t))
                    .map(|t| Row::Task(t.id))
                    .collect::<Vec<_>>();
                for section in &sections {
                    rows.push(Row::Heading(Heading::Section(section.id)));
                    if !section.folded {
                        rows.extend(
                            tasks
                                .iter()
                                .filter(here)
                                .filter(|t| t.section_id == Some(section.id))
                                .map(|t| Row::Task(t.id)),
                        );
                    }
                }
                rows
            })
            .collect()
    }

    /// The seven columns of the week `offset` weeks from this one, Monday
    /// first, each a day heading and the tasks on that day. Unlike Today,
    /// a task stays on its day once it's overdue: the week is a calendar.
    pub fn build_columns(&self, offset: i64) -> Vec<Vec<Row>> {
        self.build_days(week_start(self.planner.today(), offset), 7)
    }

    /// The month `offset` months from this one, a cell a day from the
    /// Monday its first week starts on to the Sunday its last ends on;
    /// with the number of weeks.
    pub fn build_month(&self, offset: i64) -> (usize, Vec<Vec<Row>>) {
        let (_, start, weeks) = month_grid(self.planner.today(), offset);
        (weeks, self.build_days(start, weeks as u64 * 7))
    }

    /// `count` days from `start`, each a day heading and its tasks.
    fn build_days(&self, start: NaiveDate, count: u64) -> Vec<Vec<Row>> {
        let top = self.top_tasks();
        let listable = self.listable(&top);
        (0..count)
            .map(|n| {
                let day = start + Days::new(n);
                let mut column = Vec::new();
                self.push_groups(
                    &mut column,
                    vec![(Heading::Day(day), self.on_day(&listable, day))],
                );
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
            section_id: None,
            position: 1,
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
            description: None,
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
