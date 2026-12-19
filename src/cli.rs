//! Commands for scripts and agents (`janner add …`, `janner note …`), run
//! without the TUI, while it's open or not. Each writes in one
//! transaction of its own and doesn't take `janner.lock`: a running
//! Janner sees the change on its next tick (`App::catch_up`). Only adding
//! and reading: nothing here edits or deletes what's there, so it can't
//! clash with an edit in the TUI.
//!
//! Tasks print as one line, `12  [~] write the notes p:janner due:…`:
//! the id, the status as the manual writes it, and the task as quick add
//! would take it (`quick_add::format`). See docs/user/cli.md.

use std::io::{Read, Write};

use chrono::{DateTime, Local, NaiveDate, Utc};

use crate::db::Db;
use crate::quick_add;
use crate::task::{Booking, Note, Project, Status, Task};

/// The commands, as `main` tells them from the TUI's arguments.
pub const COMMANDS: [&str; 5] = ["current", "find", "show", "add", "note"];

pub const USAGE: &str = "Commands, for scripts and agents (they work while Janner is open):
  janner agent                     how an AI agent should use these commands
  janner current                   the task being worked on
  janner find [--all] <words>      tasks whose title or project has every word
                                   (open ones; --all: done and dropped too)
  janner show <id>                 a task, its subtasks and its notes
  janner add [--under <id>] <line>...
                                   a task per line, in quick add's syntax;
                                   --under makes them subtasks. Prints the ids.
  janner note [<id>] <text>        a note on the task (else the current one);
                                   text - reads it from stdin";

/// `janner agent`: what an agent needs to work in Janner for the user,
/// so a project's CLAUDE.md can say just "run `janner agent`". Printed
/// as is; nothing is read from the db.
pub const AGENT_GUIDE: &str = r#"Janner is the user's task planner (a terminal app). These commands let you
add tasks, subtasks and notes for them, and look tasks up. They work while
Janner is open: it shows your changes within a moment. They only add and
read; nothing edits, finishes or deletes a task, so don't promise to.

COMMANDS
  janner current                     the task the user is working on now
  janner find [--all] <words>        open tasks whose title or project has
                                     every word (--all: done/dropped too)
  janner show <id>                   a task, its subtasks and its notes
  janner add [--under <id>] "<line>" ...
                                     one task per argument; prints the new
                                     ids, one per line. --under <id> makes
                                     them subtasks of that task.
  janner note [<id>] "<text>"        a note on task <id>, else on the
                                     current task; prints the task it went on
  janner note [<id>] -               the note's text from stdin (use this
                                     for anything longer than a line)

OUTPUT
  A task prints as one line: id, status, then the task as quick add takes it.
    12  [~] write the release notes p:janner due:2026-12-22 est:1h
  Status: [ ] to do, [~] in progress, [x] done, [-] dropped.
  Ids can be written 12 or #12. On failure a command prints why on stderr,
  exits 1 and changes nothing (add names any tasks it added before failing).

TASK LINES (quick add)
  Words with a prefix set fields; the rest is the title.
    p:<project>       project, made if new (p:"two words" for spaces)
    due:<day> [HH:MM] due date: today, tomorrow, mon..sun (the next one,
                      never today), or YYYY-MM-DD
    on:<day> [HH:MM] [length]
                      time booked to work on it, e.g. on:mon 14:00 45m
    est:<length>      estimate: 30m, 1h, 1h30
    every:<rule>      repeat: day, weekday, week, month, mon,thu, 2w
    @<activity>       kind of work: @writing, @"deep work"
  Leave fields out unless the user gave them; without p: a task goes to
  the Inbox for the user to sort. Subtasks take no p: or every:, and a
  subtask can't have subtasks.

DOING WHAT THE USER ASKS
  Log progress / a summary of the work:
    1. janner current   (if it fails, nothing is running: ask which task,
       or find it with janner find)
    2. printf '%s
' "<summary>" | janner note -
       A few plain lines: what was done, what's left, decisions made.
       No headings; short "- " lists are fine.
  Split a task into subtasks:
    1. janner show <id>   (see what subtasks it already has)
    2. janner add --under <id> "<step>" "<step>" ...
       Short, concrete steps, in order; skip ones that already exist.
  Add tasks:
    janner add "<line>" ...
  Which task is meant? Use janner current or janner find; if more than
  one could be it, ask the user rather than guessing.
  Afterwards, tell the user what you added, with the ids."#;

/// What a run read from the db, for a command to look things up in.
struct Data {
    projects: Vec<Project>,
    tasks: Vec<Task>,
    bookings: Vec<Booking>,
    notes: Vec<Note>,
}

impl Data {
    fn load(db: &Db) -> Result<Self, String> {
        let load = || {
            Ok::<_, crate::db::DbError>(Data {
                projects: db.projects()?,
                tasks: db.tasks()?,
                bookings: db.bookings()?,
                notes: db.notes()?,
            })
        };
        load().map_err(|e| e.to_string())
    }

    fn task(&self, id: i64) -> Result<&Task, String> {
        self.tasks
            .iter()
            .find(|t| t.id == id)
            .ok_or_else(|| format!("There's no task #{id}."))
    }

    fn project(&self, id: Option<i64>) -> Option<&str> {
        let id = id?;
        let project = self.projects.iter().find(|p| p.id == id)?;
        Some(project.name.as_str())
    }

    /// `task` as one line: id, status, and the line quick add would take.
    /// A subtask's project is its task's, so it isn't repeated.
    fn line(&self, task: &Task, today: NaiveDate) -> String {
        let project = match task.parent_id {
            Some(_) => None,
            None => self.project(task.project_id),
        };
        let slots = self
            .bookings
            .iter()
            .filter(|b| b.task_id == task.id && b.day >= today)
            .map(Booking::slot)
            .collect::<Vec<_>>();
        let mark = match task.status {
            Status::Todo => "[ ]",
            Status::Doing => "[~]",
            Status::Done => "[x]",
            Status::Dropped => "[-]",
        };
        let text = quick_add::format(task, project, &slots);
        format!("{}  {mark} {text}", task.id)
    }
}

/// Runs command `args[0]` with the rest as its arguments; `input` is
/// stdin, for `note … -`. An error is the message to print.
pub fn run(
    db: &mut Db,
    args: &[String],
    input: &mut dyn Read,
    out: &mut dyn Write,
    now: DateTime<Utc>,
    today: NaiveDate,
) -> Result<(), String> {
    let (command, rest) = args.split_first().ok_or("No command.")?;
    let lines = match command.as_str() {
        "current" => current(db, rest, today)?,
        "find" => find(db, rest, today)?,
        "show" => show(db, rest, today)?,
        "add" => add(db, rest, today)?,
        "note" => note(db, rest, input, now, today)?,
        other => return Err(format!("unknown command '{other}'")),
    };
    for line in lines {
        writeln!(out, "{line}").map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn current(db: &Db, args: &[String], today: NaiveDate) -> Result<Vec<String>, String> {
    if !args.is_empty() {
        return Err("current takes no arguments.".to_string());
    }
    let id = current_task(db)?;
    let data = Data::load(db)?;
    Ok(vec![data.line(data.task(id)?, today)])
}

/// The task the running session works on; during a detour, the one it
/// stepped away from (worked on until the detour started).
fn current_task(db: &Db) -> Result<i64, String> {
    let sessions = db.sessions().map_err(|e| e.to_string())?;
    let Some(running) = sessions.iter().find(|s| s.ended_at.is_none()) else {
        return Err("Nothing is being worked on; give a task's id.".to_string());
    };
    if let Some(id) = running.task_id {
        return Ok(id);
    }
    sessions
        .iter()
        .filter(|s| s.task_id.is_some() && s.ended_at == Some(running.started_at))
        .find_map(|s| s.task_id)
        .ok_or_else(|| {
            let detour = running
                .detour
                .map_or("a detour".to_string(), |d| d.name().to_lowercase());
            format!("On {detour}, not a task; give a task's id.")
        })
}

fn find(db: &Db, args: &[String], today: NaiveDate) -> Result<Vec<String>, String> {
    let all = args.first().is_some_and(|a| a == "--all");
    let words = args[all as usize..]
        .iter()
        .flat_map(|a| a.split_whitespace())
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    if words.is_empty() {
        return Err("find needs words to look for.".to_string());
    }
    let data = Data::load(db)?;
    let found = data
        .tasks
        .iter()
        .filter(|t| all || !t.status.is_closed())
        .filter(|t| {
            let project = match t.parent_id {
                Some(parent) => data.task(parent).ok().and_then(|p| p.project_id),
                None => t.project_id,
            };
            let text = format!(
                "{} {}",
                t.title.to_lowercase(),
                data.project(project).unwrap_or("").to_lowercase()
            );
            words.iter().all(|w| text.contains(w.as_str()))
        })
        .map(|t| data.line(t, today))
        .collect::<Vec<_>>();
    if found.is_empty() {
        eprintln!("No task matches.");
    }
    Ok(found)
}

fn show(db: &Db, args: &[String], today: NaiveDate) -> Result<Vec<String>, String> {
    let [id] = args else {
        return Err("show takes a task's id.".to_string());
    };
    let id = parse_id(id)?;
    let data = Data::load(db)?;
    let task = data.task(id)?;
    let mut lines = vec![data.line(task, today)];
    if let Some(parent) = task.parent_id {
        lines.push(format!("Under: {}", data.line(data.task(parent)?, today)));
    }
    if let Some(project) = task.parent_id.and_then(|p| data.task(p).ok()?.project_id) {
        lines.push(format!(
            "Project: {}",
            data.project(Some(project)).unwrap_or("")
        ));
    }
    let subtasks = data
        .tasks
        .iter()
        .filter(|t| t.parent_id == Some(id))
        .collect::<Vec<_>>();
    if !subtasks.is_empty() {
        lines.push("Subtasks:".to_string());
        lines.extend(
            subtasks
                .iter()
                .map(|t| format!("  {}", data.line(t, today))),
        );
    }
    let notes = data
        .notes
        .iter()
        .filter(|n| n.task_id == id)
        .collect::<Vec<_>>();
    if !notes.is_empty() {
        lines.push("Notes:".to_string());
        for note in notes {
            let written = note.created_at.with_timezone(&Local);
            lines.push(format!("  {}", written.format("%Y-%m-%d %H:%M")));
            lines.extend(note.text.lines().map(|l| match l {
                "" => String::new(),
                l => format!("    {l}"),
            }));
        }
    }
    Ok(lines)
}

fn add(db: &mut Db, args: &[String], today: NaiveDate) -> Result<Vec<String>, String> {
    let (parent, texts) = match args {
        [flag, id, rest @ ..] if flag == "--under" => (Some(parse_id(id)?), rest),
        [flag] if flag == "--under" => return Err("--under needs a task's id.".to_string()),
        _ => (None, args),
    };
    if texts.is_empty() {
        return Err("add needs a task, in quick add's syntax.".to_string());
    }
    // All parsed before any is added: a typo adds none of them.
    let drafts = texts
        .iter()
        .map(|t| quick_add::parse(t, today).map_err(|e| format!("'{t}': {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    let mut ids = Vec::new();
    for (draft, text) in drafts.iter().zip(texts) {
        match db.add_task(draft, parent, today) {
            Ok((id, _)) => ids.push(id.to_string()),
            Err(e) => {
                let added = match ids.is_empty() {
                    true => String::new(),
                    false => format!(" (added before it: {})", ids.join(", ")),
                };
                return Err(format!("'{text}': {e}{added}"));
            }
        }
    }
    Ok(ids)
}

fn note(
    db: &mut Db,
    args: &[String],
    input: &mut dyn Read,
    now: DateTime<Utc>,
    today: NaiveDate,
) -> Result<Vec<String>, String> {
    let (id, text) = match args {
        [text] => (current_task(db)?, text),
        [id, text] => (parse_id(id)?, text),
        _ => {
            return Err(
                "note takes the text, maybe after a task's id; quote the text.".to_string(),
            );
        }
    };
    let text = match text.as_str() {
        "-" => {
            let mut read = String::new();
            input
                .read_to_string(&mut read)
                .map_err(|e| format!("Couldn't read stdin: {e}"))?;
            read
        }
        _ => text.clone(),
    };
    db.add_note(id, &text, now).map_err(|e| e.to_string())?;
    let data = Data::load(db)?;
    Ok(vec![format!(
        "Noted on {}",
        data.line(data.task(id)?, today)
    )])
}

/// A task's id, as printed (`12`) or with a `#`.
fn parse_id(text: &str) -> Result<i64, String> {
    text.strip_prefix('#')
        .unwrap_or(text)
        .parse()
        .map_err(|_| format!("'{text}' isn't a task's id."))
}

#[cfg(test)]
mod tests;
