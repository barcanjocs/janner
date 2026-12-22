//! A project as Markdown, or an area's projects, everything in them: its tasks open and closed,
//! in their sections and in the app's order, each with its fields, its
//! description, its subtasks, its bookings, the time worked on it and
//! its notes. For the user to keep, share or hand to someone else; the
//! CLI's `janner export`, and `:export` (and a project's menu) in the
//! apps, which save it to the Downloads folder.
//!
//! Written from plain records (`Records`), so the CLI, which reads the db
//! without a planner, makes the same file the apps do.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, NaiveDate, Utc};

use crate::planner::Planner;
use crate::quick_add::format_estimate;
use crate::session::{FOCUS, Session};
use crate::task::{Area, Booking, NO_LENGTH, Note, NoteOn, Project, Section, Status, Task};

/// Everything an export reads.
pub struct Records<'a> {
    pub areas: &'a [Area],
    pub projects: &'a [Project],
    pub sections: &'a [Section],
    pub tasks: &'a [Task],
    pub notes: &'a [Note],
    pub bookings: &'a [Booking],
    pub sessions: &'a [Session],
}

impl Planner {
    /// What it holds, for an export.
    pub fn records(&self) -> Records<'_> {
        Records {
            areas: self.areas(),
            projects: self.projects(),
            sections: self.sections(),
            tasks: self.tasks(),
            notes: self.notes(),
            bookings: self.bookings(),
            sessions: self.sessions(),
        }
    }
}

/// An export: the file's name and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    pub file_name: String,
    pub text: String,
}

/// Project `project` as Markdown (`None`: the Inbox), as of `now`;
/// `None` when there's no such project.
pub fn project(records: &Records, project: Option<i64>, now: DateTime<Utc>) -> Option<Export> {
    let found = match project {
        Some(id) => Some(records.projects.iter().find(|p| p.id == id)?),
        None => None,
    };
    let name = found.map_or("Inbox", |p| p.name.as_str());
    let doc = Doc { records, now };
    let mut out = Vec::new();
    doc.project(found, project, 1, &mut out);
    Some(doc.export(name, out))
}

/// Area `area` as Markdown: its projects, each as `project` writes it
/// a heading level down, in the sidebar's order, archived ones last;
/// `None` when there's no such area.
pub fn area(records: &Records, area: i64, now: DateTime<Utc>) -> Option<Export> {
    let found = records.areas.iter().find(|a| a.id == area)?;
    let doc = Doc { records, now };
    let mut projects = records
        .projects
        .iter()
        .filter(|p| p.area_id == Some(area))
        .collect::<Vec<_>>();
    projects.sort_by_key(|p| (p.archived_at.is_some(), p.position, p.id));
    let mut out = vec![
        format!("# {}", escape(&found.name)),
        String::new(),
        capitalized(&doc.exported()),
    ];
    if let Some(description) = found
        .description
        .as_deref()
        .filter(|d| !d.trim().is_empty())
    {
        out.push(String::new());
        out.extend(description.trim_end().lines().map(str::to_string));
    }
    doc.notes(NoteOn::Area(area), "", &mut out);
    out.push(String::new());
    let tasks = projects
        .iter()
        .flat_map(|p| doc.top_tasks(Some(p.id)))
        .collect::<Vec<_>>();
    let archived = projects.iter().filter(|p| p.archived_at.is_some()).count();
    let mut count = plural(projects.len(), "project");
    if archived > 0 {
        count.push_str(&format!(" ({archived} archived)"));
    }
    out.push(match (projects.is_empty(), tasks.is_empty()) {
        (true, _) => "No projects.".to_string(),
        (false, true) => format!("{count}, no tasks."),
        (false, false) => format!("{count} · {}", doc.summary(&tasks)),
    });
    for project in projects {
        out.push(String::new());
        doc.project(Some(project), Some(project.id), 2, &mut out);
    }
    Some(doc.export(&found.name, out))
}

/// Where the apps save an export: the Downloads folder, else home.
pub fn default_dir() -> Option<PathBuf> {
    dirs::download_dir().or_else(dirs::home_dir)
}

/// Writes `export` into `dir`, never over a file there: a second one the
/// same day is `… 2.md`. Returns where it went.
pub fn save(dir: &Path, export: &Export) -> std::io::Result<PathBuf> {
    let stem = export.file_name.trim_end_matches(".md");
    for n in 1.. {
        let name = match n {
            1 => export.file_name.clone(),
            n => format!("{stem} {n}.md"),
        };
        let path = dir.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                use std::io::Write;
                file.write_all(export.text.as_bytes())?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!("some number is free")
}

/// Saves `export` into `dir` (none: there's nowhere) and says where it
/// went, as both apps say it; or why it couldn't.
pub fn save_and_say(dir: Option<&Path>, export: &Export) -> Result<String, String> {
    let dir = dir.ok_or("Couldn't export: there's no Downloads or home folder.")?;
    match save(dir, export) {
        Ok(path) => Ok(format!("Exported to {}.", display_path(&path))),
        Err(e) => Err(format!("Couldn't export to {}: {e}", display_path(dir))),
    }
}

/// `path` as the user reads it: `~/Downloads/…` under home.
pub fn display_path(path: &Path) -> String {
    match dirs::home_dir().and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

struct Doc<'a> {
    records: &'a Records<'a>,
    now: DateTime<Utc>,
}

impl Doc<'_> {
    /// `out`, the lines of a document called `name`, as a file.
    fn export(&self, name: &str, mut out: Vec<String>) -> Export {
        out.push(String::new());
        let date = self.now.with_timezone(&Local).format("%Y-%m-%d");
        Export {
            file_name: format!("{} {date}.md", file_safe(name)),
            text: out.join("\n"),
        }
    }

    /// `exported Tue 22 Dec 2026 14:05`.
    fn exported(&self) -> String {
        let local = self.now.with_timezone(&Local);
        format!(
            "exported {} {}",
            long_day(local.date_naive()),
            local.format("%H:%M")
        )
    }

    /// Project `id`'s tasks (`None`: the Inbox's), not their subtasks, in
    /// the app's order: by hand, closed ones last.
    fn top_tasks(&self, id: Option<i64>) -> Vec<&Task> {
        let mut tasks = self
            .records
            .tasks
            .iter()
            .filter(|t| t.parent_id.is_none() && t.project_id == id)
            .filter(|t| id.is_some() || self.in_inbox(t))
            .collect::<Vec<_>>();
        tasks.sort_by_key(|t| (t.status.is_closed(), t.position, t.id));
        tasks
    }

    /// Project `project` (`found`; none: the Inbox) under a heading
    /// `level` deep, its sections a level deeper. On its own (level 1),
    /// it says its area and when it was exported; in an area's, the
    /// area's heading does.
    fn project(
        &self,
        found: Option<&Project>,
        project: Option<i64>,
        level: usize,
        out: &mut Vec<String>,
    ) {
        let records = self.records;
        let name = found.map_or("Inbox", |p| p.name.as_str());
        let alone = level == 1;
        out.push(format!("{} {}", "#".repeat(level), escape(name)));

        // Where it is, when it's for and when this was made, then its
        // description and its notes.
        let mut about = Vec::new();
        if alone
            && let Some(area) =
                found.and_then(|p| records.areas.iter().find(|a| Some(a.id) == p.area_id))
        {
            about.push(format!("In {}", escape(&area.name)));
        }
        if let Some(target) = found.and_then(|p| p.target) {
            about.push(format!("target {}", long_day(target)));
        }
        if let Some(at) = found.and_then(|p| p.archived_at) {
            about.push(format!("archived {}", day(at)));
        }
        if alone {
            about.push(self.exported());
        }
        if !about.is_empty() {
            out.push(String::new());
            out.push(capitalized(&about.join(" · ")));
        }
        if let Some(description) = found
            .and_then(|p| p.description.as_deref())
            .filter(|d| !d.trim().is_empty())
        {
            out.push(String::new());
            out.extend(description.trim_end().lines().map(str::to_string));
        }
        if let Some(project) = found {
            self.notes(NoteOn::Project(project.id), "", out);
        }

        // Its tasks: those filed nowhere first, then each section's.
        let tasks = self.top_tasks(project);
        let mut sections = records
            .sections
            .iter()
            .filter(|s| project == Some(s.project_id))
            .collect::<Vec<_>>();
        sections.sort_by_key(|s| (s.position, s.id));
        let known = |t: &Task| sections.iter().any(|s| Some(s.id) == t.section_id);

        out.push(String::new());
        out.push(self.summary(&tasks));
        for task in tasks.iter().filter(|t| !known(t)) {
            out.push(String::new());
            self.task(task, 0, out);
        }
        for section in &sections {
            out.push(String::new());
            out.push(format!(
                "{} {}",
                "#".repeat(level + 1),
                escape(&section.name)
            ));
            let mut any = false;
            for task in tasks.iter().filter(|t| t.section_id == Some(section.id)) {
                out.push(String::new());
                self.task(task, 0, out);
                any = true;
            }
            if !any {
                out.push(String::new());
                out.push("*No tasks.*".to_string());
            }
        }
    }

    fn in_inbox(&self, task: &Task) -> bool {
        task.project_id.is_none()
            && task.due.is_none()
            && !self.records.bookings.iter().any(|b| b.task_id == task.id)
    }

    fn subtasks(&self, id: i64) -> Vec<&Task> {
        let mut subtasks = self
            .records
            .tasks
            .iter()
            .filter(|t| t.parent_id == Some(id))
            .collect::<Vec<_>>();
        subtasks.sort_by_key(|t| (t.position, t.id));
        subtasks
    }

    /// Time on `ids`, a running session's so far.
    fn spent(&self, ids: &[i64]) -> i64 {
        self.records
            .sessions
            .iter()
            .filter(|s| s.task_id.is_some_and(|t| ids.contains(&t)))
            .map(|s| s.duration(self.now).num_minutes())
            .sum()
    }

    /// `12 tasks: 7 to do, 1 in progress, 3 done, 1 dropped · 3 subtasks ·
    /// 14h30 spent`.
    fn summary(&self, tasks: &[&Task]) -> String {
        if tasks.is_empty() {
            return "No tasks.".to_string();
        }
        let count = |status| tasks.iter().filter(|t| t.status == status).count();
        let counts = [
            (Status::Todo, "to do"),
            (Status::Doing, "in progress"),
            (Status::Done, "done"),
            (Status::Dropped, "dropped"),
        ]
        .into_iter()
        .map(|(status, name)| (count(status), name))
        .filter(|(n, _)| *n > 0)
        .map(|(n, name)| format!("{n} {name}"))
        .collect::<Vec<_>>();
        let mut parts = vec![format!(
            "{}: {}",
            plural(tasks.len(), "task"),
            counts.join(", ")
        )];
        let mut ids = tasks.iter().map(|t| t.id).collect::<Vec<_>>();
        let subtasks = tasks
            .iter()
            .flat_map(|t| self.subtasks(t.id))
            .map(|t| t.id)
            .collect::<Vec<_>>();
        if !subtasks.is_empty() {
            parts.push(plural(subtasks.len(), "subtask"));
        }
        ids.extend(subtasks);
        let spent = self.spent(&ids);
        if spent > 0 {
            parts.push(format!("{} spent", format_estimate(spent)));
        }
        parts.join(" · ")
    }

    /// `task` as a list item `depth` deep, all of it under its line.
    fn task(&self, task: &Task, depth: usize, out: &mut Vec<String>) {
        let pad = "  ".repeat(depth);
        // Its content lines up under the text after `- `.
        let inner = format!("{pad}  ");
        let title = escape(&task.title);
        out.push(match task.status {
            Status::Todo | Status::Doing => format!("{pad}- [ ] {title}"),
            Status::Done => format!("{pad}- [x] {title}"),
            // No box: a dropped task wasn't done.
            Status::Dropped => format!("{pad}- ~~{title}~~"),
        });
        let block = |out: &mut Vec<String>, text: &str| {
            out.push(String::new());
            out.extend(text.trim_end().lines().map(|line| match line {
                "" => String::new(),
                line => format!("{inner}{line}"),
            }));
        };

        let facts = self.facts(task);
        if !facts.is_empty() {
            out.push(format!("{inner}{}", capitalized(&facts.join(" · "))));
        }
        if let Some(description) = task.description.as_deref().filter(|d| !d.trim().is_empty()) {
            block(out, description);
        }
        let subtasks = self.subtasks(task.id);
        if !subtasks.is_empty() {
            out.push(String::new());
            for sub in subtasks {
                self.task(sub, depth + 1, out);
            }
        }

        let mut bookings = self
            .records
            .bookings
            .iter()
            .filter(|b| b.task_id == task.id)
            .collect::<Vec<_>>();
        bookings.sort_by_key(|b| (b.day, b.start));
        if !bookings.is_empty() {
            out.push(String::new());
            out.push(format!("{inner}**Booked**"));
            out.push(String::new());
            for booking in bookings {
                let mut line = long_day(booking.day);
                if let Some(start) = booking.start {
                    line.push_str(&format!(" {}", start.format("%H:%M")));
                }
                if booking.minutes != NO_LENGTH {
                    line.push_str(&format!(", {}", format_estimate(booking.minutes)));
                }
                if booking.dismissed {
                    line.push_str(" (missed, let go)");
                }
                out.push(format!("{inner}- {line}"));
            }
        }

        let sessions = self
            .records
            .sessions
            .iter()
            .filter(|s| s.task_id == Some(task.id))
            .collect::<Vec<_>>();
        if !sessions.is_empty() {
            out.push(String::new());
            out.push(format!("{inner}**Worked**"));
            out.push(String::new());
            for session in sessions {
                let start = session.started_at.with_timezone(&Local);
                let end = match session.ended_at {
                    Some(end) => end.with_timezone(&Local).format("%H:%M").to_string(),
                    None => "now".to_string(),
                };
                let mut line = format!(
                    "{} {}–{end} · {}",
                    long_day(start.date_naive()),
                    start.format("%H:%M"),
                    format_estimate(session.duration(self.now).num_minutes())
                );
                if let Some(focus) = session
                    .focus
                    .and_then(|f| FOCUS.get(usize::from(f).checked_sub(1)?))
                {
                    line.push_str(&format!(" · focus {focus}"));
                }
                out.push(format!("{inner}- {line}"));
            }
        }

        self.notes(NoteOn::Task(task.id), &inner, out);
    }

    /// The notes on `on`, oldest first, under a bold **Notes**, each
    /// under when it was written; every line after `inner`.
    fn notes(&self, on: NoteOn, inner: &str, out: &mut Vec<String>) {
        let notes = self
            .records
            .notes
            .iter()
            .filter(|n| n.on == on)
            .collect::<Vec<_>>();
        if notes.is_empty() {
            return;
        }
        out.push(String::new());
        out.push(format!("{inner}**Notes**"));
        for note in notes {
            let at = note.created_at.with_timezone(&Local);
            out.push(String::new());
            out.push(format!(
                "{inner}*{} {}*",
                long_day(at.date_naive()),
                at.format("%H:%M")
            ));
            out.push(String::new());
            out.extend(note.text.trim_end().lines().map(|line| match line {
                "" => String::new(),
                line => format!("{inner}{line}"),
            }));
        }
    }

    /// What's set on `task`, and its dates: `in progress · due Thu 24 Dec
    /// 2026 15:00 · estimate 1h · every week · @writing · 2h10 spent ·
    /// added Tue 1 Dec 2026`.
    fn facts(&self, task: &Task) -> Vec<String> {
        let mut facts = Vec::new();
        if task.status == Status::Doing {
            facts.push("in progress".to_string());
        }
        if let Some(due) = task.due {
            let time = task
                .due_time
                .map(|t| format!(" {}", t.format("%H:%M")))
                .unwrap_or_default();
            facts.push(format!("due {}{time}", long_day(due)));
        }
        if let Some(minutes) = task.estimate_minutes {
            facts.push(format!("estimate {}", format_estimate(minutes)));
        }
        if let Some(repeat) = task.repeat {
            facts.push(format!("every {repeat}"));
        }
        if let Some(activity) = &task.activity {
            facts.push(format!("@{}", escape(activity)));
        }
        let mut ids = vec![task.id];
        ids.extend(self.subtasks(task.id).iter().map(|t| t.id));
        let spent = self.spent(&ids);
        if spent > 0 {
            facts.push(format!("{} spent", format_estimate(spent)));
        }
        facts.push(format!("added {}", day(task.created_at)));
        if let Some(at) = task.done_at {
            let name = match task.status {
                Status::Dropped => "dropped",
                _ => "done",
            };
            facts.push(format!("{name} {}", day(at)));
        }
        facts
    }
}

/// `Tue 22 Dec 2026`: whole, since an export is read later.
fn long_day(day: NaiveDate) -> String {
    day.format("%a %-d %b %Y").to_string()
}

fn day(at: DateTime<Utc>) -> String {
    long_day(at.with_timezone(&Local).date_naive())
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn plural(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

/// `text` as Markdown reads it literally: what would make it bold, a
/// link, code and the like escaped.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '~' | '|' | '#'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A name a file can have on any system: no slashes, colons and the like.
fn file_safe(name: &str) -> String {
    let safe = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect::<String>();
    match safe.trim().trim_start_matches('.') {
        "" => "Project".to_string(),
        safe => safe.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveTime, TimeZone};

    fn at(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        Local
            .with_ymd_and_hms(2026, 12, day, hour, minute, 0)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn task(id: i64, title: &str, status: Status) -> Task {
        Task {
            id,
            title: title.to_string(),
            project_id: Some(1),
            section_id: None,
            position: id,
            parent_id: None,
            status,
            due: None,
            due_time: None,
            estimate_minutes: None,
            repeat: None,
            created_at: at(1, 9, 0),
            done_at: None,
            series_id: None,
            activity: None,
            description: None,
        }
    }

    #[test]
    fn a_project_with_everything_in_it() {
        let areas = [Area {
            id: 1,
            name: "Work".to_string(),
            description: None,
            position: 0,
            created_at: at(1, 9, 0),
        }];
        let projects = [Project {
            id: 1,
            name: "Janner".to_string(),
            description: Some("The planner.".to_string()),
            target: None,
            activity: None,
            area_id: Some(1),
            position: 0,
            created_at: at(1, 9, 0),
            archived_at: None,
            color: None,
        }];
        let sections = [
            Section {
                id: 1,
                project_id: 1,
                name: "Docs".to_string(),
                position: 0,
                folded: true,
                created_at: at(1, 9, 0),
            },
            Section {
                id: 2,
                project_id: 1,
                name: "Later".to_string(),
                position: 1,
                folded: false,
                created_at: at(1, 9, 0),
            },
        ];
        let tasks = [
            Task {
                due: NaiveDate::from_ymd_opt(2026, 12, 24),
                due_time: NaiveTime::from_hms_opt(15, 0, 0),
                estimate_minutes: Some(60),
                activity: Some("writing".to_string()),
                description: Some("What changed.\n\n- [ ] the *list*".to_string()),
                ..task(1, "Write the release notes", Status::Doing)
            },
            Task {
                parent_id: Some(1),
                done_at: Some(at(20, 15, 0)),
                ..task(2, "Draft it", Status::Done)
            },
            Task {
                done_at: Some(at(10, 9, 0)),
                ..task(3, "Old *idea*", Status::Dropped)
            },
            Task {
                section_id: Some(1),
                ..task(4, "Write the manual", Status::Todo)
            },
            // Another project's: not in it.
            Task {
                project_id: Some(2),
                ..task(5, "Elsewhere", Status::Todo)
            },
        ];
        let notes = [Note {
            id: 1,
            on: NoteOn::Task(1),
            created_at: at(20, 14, 2),
            text: "Half done.\nMore tomorrow.".to_string(),
        }];
        let bookings = [Booking {
            id: 1,
            task_id: 1,
            day: NaiveDate::from_ymd_opt(2026, 12, 21).unwrap(),
            start: NaiveTime::from_hms_opt(14, 0, 0),
            minutes: 45,
            dismissed: false,
        }];
        let sessions = [Session {
            id: 1,
            started_at: at(20, 14, 2),
            ended_at: Some(at(20, 14, 47)),
            task_id: Some(2),
            activity: None,
            detour: None,
            focus: Some(4),
        }];
        let records = Records {
            areas: &areas,
            projects: &projects,
            sections: &sections,
            tasks: &tasks,
            notes: &notes,
            bookings: &bookings,
            sessions: &sessions,
        };
        let export = project(&records, Some(1), at(22, 14, 5)).unwrap();
        assert_eq!(export.file_name, "Janner 2026-12-22.md");
        assert_eq!(
            export.text,
            "# Janner

In Work · exported Tue 22 Dec 2026 14:05

The planner.

3 tasks: 1 to do, 1 in progress, 1 dropped · 1 subtask · 45m spent

- [ ] Write the release notes
  In progress · due Thu 24 Dec 2026 15:00 · estimate 1h · @writing · 45m spent · added Tue 1 Dec 2026

  What changed.

  - [ ] the *list*

  - [x] Draft it
    45m spent · added Tue 1 Dec 2026 · done Sun 20 Dec 2026

    **Worked**

    - Sun 20 Dec 2026 14:02–14:47 · 45m · focus good

  **Booked**

  - Mon 21 Dec 2026 14:00, 45m

  **Notes**

  *Sun 20 Dec 2026 14:02*

  Half done.
  More tomorrow.

- ~~Old \\*idea\\*~~
  Added Tue 1 Dec 2026 · dropped Thu 10 Dec 2026

## Docs

- [ ] Write the manual
  Added Tue 1 Dec 2026

## Later

*No tasks.*
"
        );
    }

    #[test]
    fn the_inbox_and_a_project_that_isnt_there() {
        let tasks = [
            Task {
                project_id: None,
                ..task(1, "Sort me", Status::Todo)
            },
            // Given a day, it's out of the Inbox.
            Task {
                project_id: None,
                due: NaiveDate::from_ymd_opt(2026, 12, 24),
                ..task(2, "Dated", Status::Todo)
            },
        ];
        let records = Records {
            areas: &[],
            projects: &[],
            sections: &[],
            tasks: &tasks,
            notes: &[],
            bookings: &[],
            sessions: &[],
        };
        let export = project(&records, None, at(22, 14, 5)).unwrap();
        assert!(export.text.starts_with("# Inbox\n"));
        assert!(export.text.contains("- [ ] Sort me"));
        assert!(!export.text.contains("Dated"));
        assert_eq!(project(&records, Some(9), at(22, 14, 5)), None);
    }

    #[test]
    fn an_area_is_its_projects_a_level_down() {
        let areas = [Area {
            id: 1,
            name: "Home".to_string(),
            description: None,
            position: 0,
            created_at: at(1, 9, 0),
        }];
        let project = |id, name: &str, position, area_id, archived_at| Project {
            id,
            name: name.to_string(),
            description: None,
            target: None,
            activity: None,
            area_id,
            position,
            created_at: at(1, 9, 0),
            archived_at,
            color: None,
        };
        let projects = [
            project(1, "Garden", 1, Some(1), None),
            project(2, "Old flat", 0, Some(1), Some(at(5, 9, 0))),
            project(3, "Kitchen", 2, Some(1), None),
            project(4, "Work", 0, None, None),
        ];
        let sections = [Section {
            id: 1,
            project_id: 1,
            name: "Spring".to_string(),
            position: 0,
            folded: false,
            created_at: at(1, 9, 0),
        }];
        let tasks = [
            Task {
                section_id: Some(1),
                ..task(1, "Plant bulbs", Status::Todo)
            },
            Task {
                project_id: Some(2),
                done_at: Some(at(4, 9, 0)),
                ..task(2, "Hand back keys", Status::Done)
            },
            Task {
                project_id: Some(4),
                ..task(3, "Not home", Status::Todo)
            },
        ];
        let records = Records {
            areas: &areas,
            projects: &projects,
            sections: &sections,
            tasks: &tasks,
            notes: &[],
            bookings: &[],
            sessions: &[],
        };
        let export = area(&records, 1, at(22, 14, 5)).unwrap();
        assert_eq!(export.file_name, "Home 2026-12-22.md");
        assert_eq!(
            export.text,
            "# Home

Exported Tue 22 Dec 2026 14:05

3 projects (1 archived) · 2 tasks: 1 to do, 1 done

## Garden

1 task: 1 to do

### Spring

- [ ] Plant bulbs
  Added Tue 1 Dec 2026

## Kitchen

No tasks.

## Old flat

Archived Sat 5 Dec 2026

1 task: 1 done

- [x] Hand back keys
  Added Tue 1 Dec 2026 · done Fri 4 Dec 2026
"
        );
        assert_eq!(area(&records, 9, at(22, 14, 5)), None);
    }

    #[test]
    fn descriptions_targets_and_notes_of_projects_and_areas() {
        let areas = [Area {
            id: 1,
            name: "Home".to_string(),
            description: Some("Where I live.".to_string()),
            position: 0,
            created_at: at(1, 9, 0),
        }];
        let projects = [Project {
            id: 1,
            name: "Garden".to_string(),
            description: Some("Grow things.".to_string()),
            target: NaiveDate::from_ymd_opt(2027, 3, 1),
            activity: None,
            area_id: Some(1),
            position: 0,
            created_at: at(1, 9, 0),
            archived_at: None,
            color: None,
        }];
        let notes = [
            Note {
                id: 1,
                on: NoteOn::Area(1),
                created_at: at(2, 9, 0),
                text: "Moving in May.".to_string(),
            },
            Note {
                id: 2,
                on: NoteOn::Project(1),
                created_at: at(3, 9, 0),
                text: "Seeds ordered.".to_string(),
            },
        ];
        let records = Records {
            areas: &areas,
            projects: &projects,
            sections: &[],
            tasks: &[],
            notes: &notes,
            bookings: &[],
            sessions: &[],
        };
        let alone = project(&records, Some(1), at(22, 14, 5)).unwrap().text;
        assert_eq!(
            alone,
            "# Garden

In Home · target Mon 1 Mar 2027 · exported Tue 22 Dec 2026 14:05

Grow things.

**Notes**

*Thu 3 Dec 2026 09:00*

Seeds ordered.

No tasks.
"
        );
        let text = area(&records, 1, at(22, 14, 5)).unwrap().text;
        assert!(
            text.starts_with(
                "# Home

Exported Tue 22 Dec 2026 14:05

Where I live.

**Notes**

*Wed 2 Dec 2026 09:00*

Moving in May.

1 project, no tasks.

## Garden

Target Mon 1 Mar 2027

Grow things.
"
            ),
            "{text}"
        );
    }

    #[test]
    fn saving_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("janner-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let export = Export {
            file_name: "A/B: plan 2026-12-22.md".replace(['/', ':'], "-"),
            text: "# A\n".to_string(),
        };
        let first = save(&dir, &export).unwrap();
        let second = save(&dir, &export).unwrap();
        assert_eq!(first.file_name().unwrap(), "A-B- plan 2026-12-22.md");
        assert_eq!(second.file_name().unwrap(), "A-B- plan 2026-12-22 2.md");
        assert_eq!(std::fs::read_to_string(second).unwrap(), "# A\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn names_are_safe_and_text_literal() {
        assert_eq!(file_safe("a/b: c?"), "a-b- c-");
        assert_eq!(file_safe(".."), "Project");
        assert_eq!(escape("fix *this* [now]"), "fix \\*this\\* \\[now\\]");
    }
}
