//! A project's or an area's page in the details, laid out as a task's
//! is: its name, a status line under it, its description, its fields
//! (each set or a dash) and then the facts (the time on it, when added).
//! Both front ends draw it with their task details' parts.

use chrono::{Datelike, Local, NaiveDate, Utc};

use crate::days::fmt_day;
use crate::describe::{Said, Tone, due_said, plural};
use crate::details::PageField;
use crate::planner::Planner;
use crate::quick_add;
use crate::task::{NoteOn, Status};

/// What a project's or an area's page shows (see the module).
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub title: String,
    /// Under the title, as a task's status: its open tasks.
    pub status: Said,
    /// As a task's fields: a project's area, due date and activity, None
    /// shown as a dash. An area has none.
    pub fields: Vec<(PageField, Option<Said>)>,
    /// As a task's facts: only those it has.
    pub facts: Vec<(&'static str, String)>,
}

/// The work on a project or an area, in minutes, and when.
pub(crate) struct PlaceTime {
    pub(crate) total: i64,
    pub(crate) this_week: i64,
    pub(crate) last_week: i64,
    pub(crate) first: Option<NaiveDate>,
    pub(crate) last: Option<NaiveDate>,
    /// Its tasks done (top-level).
    pub(crate) done: usize,
    /// Booked from today on, for tasks still open.
    pub(crate) booked: i64,
}

impl Planner {
    /// Whether project `project` is `on`, or in it (an area).
    fn within(&self, on: NoteOn, project: Option<i64>) -> bool {
        match on {
            NoteOn::Project(id) => project == Some(id),
            NoteOn::Area(area) => self
                .project(project)
                .is_some_and(|p| p.area_id == Some(area)),
            NoteOn::Task(_) => false,
        }
    }

    /// A task's project: a subtask's is its task's.
    fn project_of(&self, task_id: i64) -> Option<i64> {
        let task = self.task(task_id)?;
        match task.parent_id {
            Some(parent) => self.task(parent)?.project_id,
            None => task.project_id,
        }
    }

    /// The time worked on `on`, done and booked (see `PlaceTime`).
    pub(crate) fn place_time(&self, on: NoteOn) -> PlaceTime {
        let (now, today) = (self.now(), self.today());
        let week_start =
            today - chrono::Days::new(u64::from(today.weekday().num_days_from_monday()));
        let last_week = week_start - chrono::Days::new(7);
        let sessions = self
            .sessions()
            .iter()
            .filter(|s| {
                s.is_work()
                    && s.task_id
                        .is_some_and(|t| self.within(on, self.project_of(t)))
            })
            .collect::<Vec<_>>();
        let day = |at: chrono::DateTime<Utc>| at.with_timezone(&Local).date_naive();
        let minutes = |from: Option<NaiveDate>, to: Option<NaiveDate>| -> i64 {
            sessions
                .iter()
                .filter(|s| {
                    let day = day(s.started_at);
                    from.is_none_or(|f| day >= f) && to.is_none_or(|t| day < t)
                })
                .map(|s| s.duration(now).num_minutes())
                .sum()
        };
        let done = self
            .tasks()
            .iter()
            .filter(|t| {
                t.parent_id.is_none() && t.status == Status::Done && self.within(on, t.project_id)
            })
            .count();
        let booked = self
            .bookings()
            .iter()
            .filter(|b| b.day >= today && self.within(on, self.project_of(b.task_id)))
            .filter(|b| self.task(b.task_id).is_some_and(|t| !t.status.is_closed()))
            .map(|b| b.minutes)
            .sum();
        PlaceTime {
            total: minutes(None, None),
            this_week: minutes(Some(week_start), None),
            last_week: minutes(Some(last_week), Some(week_start)),
            first: sessions.iter().map(|s| s.started_at).min().map(day),
            last: sessions.iter().map(|s| s.started_at).max().map(day),
            done,
            booked,
        }
    }

    /// `on`'s page (see the module); None for a task, or one that's gone.
    pub fn page(&self, on: NoteOn) -> Option<Page> {
        let today = self.today();
        let day = |at: chrono::DateTime<Utc>| fmt_day(at.with_timezone(&Local).date_naive(), today);
        let open = self
            .tasks()
            .iter()
            .filter(|t| self.counts_open(t) && self.within(on, self.top_of(t).project_id))
            .collect::<Vec<_>>();
        let open_said = match open.len() {
            0 => "nothing open".to_string(),
            n => format!("{} open", plural(n, "task")),
        };
        let (title, status, fields, added, archived) = match on {
            NoteOn::Project(id) => {
                let project = self.project(Some(id))?;
                let due = project
                    .target
                    .map(|due| due_said(due, today, !open.is_empty()));
                let fields = vec![
                    (
                        PageField::Area,
                        self.area(project.area_id)
                            .map(|a| Said::new(a.name.clone(), Tone::Plain)),
                    ),
                    (PageField::Due, due),
                    (
                        PageField::Activity,
                        project
                            .activity
                            .as_ref()
                            .map(|a| Said::new(a.clone(), Tone::Plain)),
                    ),
                ];
                let status = match project.archived_at {
                    Some(_) => format!("archived · {open_said}"),
                    None => open_said,
                };
                (
                    project.name.clone(),
                    status,
                    fields,
                    project.created_at,
                    project.archived_at,
                )
            }
            NoteOn::Area(id) => {
                let area = self.area(Some(id))?;
                let projects = self
                    .projects()
                    .iter()
                    .filter(|p| p.area_id == Some(id) && p.archived_at.is_none())
                    .count();
                let status = format!("{} · {open_said}", plural(projects, "project"));
                (area.name.clone(), status, Vec::new(), area.created_at, None)
            }
            NoteOn::Task(_) => return None,
        };
        let fmt = quick_add::format_estimate;
        let mut facts = Vec::new();
        let estimated = open
            .iter()
            .filter_map(|t| t.estimate_minutes)
            .collect::<Vec<_>>();
        if !estimated.is_empty() {
            facts.push((
                "est",
                format!(
                    "{} for {}",
                    fmt(estimated.iter().sum()),
                    plural(estimated.len(), "task")
                ),
            ));
        }
        let time = self.place_time(on);
        if let Some(first) = time.first {
            facts.push((
                "spent",
                format!("{} since {}", fmt(time.total), fmt_day(first, today)),
            ));
            let some = |m: i64| match m {
                0 => "nothing".to_string(),
                m => fmt(m),
            };
            facts.push((
                "this week",
                format!(
                    "{} · {} last week",
                    some(time.this_week),
                    some(time.last_week)
                ),
            ));
        }
        if let Some(last) = time.last {
            facts.push(("last", fmt_day(last, today)));
        }
        if time.booked > 0 {
            facts.push(("booked", format!("{} from today", fmt(time.booked))));
        }
        if time.done > 0 {
            facts.push(("done", plural(time.done, "task")));
        }
        facts.push(("added", day(added)));
        if let Some(archived) = archived {
            facts.push(("archived", day(archived)));
        }
        Some(Page {
            title,
            status: Said::new(status, Tone::Detail),
            fields,
            facts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn an_open_subtask_of_a_done_task_counts_as_open() {
        let dir = std::env::temp_dir().join(format!("janner-page-sub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut planner = Planner::new(Db::open_at(&dir.join("janner.db")).unwrap()).unwrap();
        let done = planner.add("write the paper p:paper", None).unwrap();
        planner.record(done.change).unwrap();
        let paper = done.task.unwrap();
        let done = planner.add("answer the reviewers", Some(paper)).unwrap();
        planner.record(done.change).unwrap();
        let reviewers = done.task.unwrap();
        let done = planner.toggle_status(paper, Status::Done).unwrap();
        planner.record(done.change).unwrap();
        // Done with its subtask: reopen the subtask, the task stays done.
        if planner.task(reviewers).unwrap().status.is_closed() {
            let done = planner.toggle_status(reviewers, Status::Done).unwrap();
            planner.record(done.change).unwrap();
        }
        assert!(planner.task(paper).unwrap().status.is_closed());
        assert!(!planner.task(reviewers).unwrap().status.is_closed());
        let project = planner.projects()[0].id;
        let page = planner.page(NoteOn::Project(project)).unwrap();
        assert_eq!(page.status.text, "1 task open");
        // The sidebar's count says so too, and the list shows it with
        // closed tasks hidden.
        let views = crate::views::Views::new(&planner, false);
        let entry = views
            .build_sidebar()
            .into_iter()
            .find(|e| e.view == crate::views::View::Project(Some(project)))
            .unwrap();
        assert_eq!(entry.open, 1);
        let rows = views.build_rows(crate::views::View::Project(Some(project)));
        assert!(
            rows.contains(&crate::views::Row::Task(reviewers)),
            "{rows:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_projects_page_has_its_fields_and_facts_as_a_tasks() {
        let dir = std::env::temp_dir().join(format!("janner-page-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut planner = Planner::new(Db::open_at(&dir.join("janner.db")).unwrap()).unwrap();
        let done = planner.add_area("Home").unwrap();
        planner.record(done.change).unwrap();
        let done = planner.add_project("garden a:Home @gardening").unwrap();
        planner.record(done.change).unwrap();
        for line in ["plant bulbs p:garden est:1h", "rake p:garden"] {
            let done = planner.add(line, None).unwrap();
            planner.record(done.change).unwrap();
        }
        let garden = planner.projects()[0].id;
        let home = planner.areas()[0].id;

        let page = planner.page(NoteOn::Project(garden)).unwrap();
        assert_eq!(page.title, "garden");
        assert_eq!(page.status.text, "2 tasks open");
        let field = |name: &str| {
            page.fields
                .iter()
                .find(|(n, _)| n.name() == name)
                .and_then(|(_, said)| said.as_ref().map(|s| s.text.clone()))
        };
        assert_eq!(field("area").as_deref(), Some("Home"));
        assert_eq!(field("activity").as_deref(), Some("gardening"));
        assert_eq!(field("due"), None);
        assert_eq!(page.facts[0], ("est", "1h for 1 task".to_string()));
        assert_eq!(page.facts.last().unwrap().0, "added");

        let area = planner.page(NoteOn::Area(home)).unwrap();
        assert_eq!(area.title, "Home");
        assert_eq!(area.status.text, "1 project · 2 tasks open");
        assert!(area.fields.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
