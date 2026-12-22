//! Commands for scripts and agents (`janner add …`, `janner note …`), run
//! without the TUI, while it's open or not. Each writes in one
//! transaction of its own and doesn't take `janner.lock`: a running
//! Janner sees the change on its next tick (`App::catch_up`). The user
//! and an agent take turns, never editing at the same moment, so a
//! command doesn't guard against an edit open in the TUI. Adding,
//! renaming, noting (and rewriting a note), finishing, booking and
//! tracking time; nothing moves or deletes.
//!
//! Tasks print as one line, `12  [~] write the notes p:janner due:…`:
//! the id, the status as the manual writes it, and the task as quick add
//! would take it (`quick_add::format`). See docs/user/cli.md.

use std::io::{Read, Write};

use chrono::{DateTime, Local, NaiveDate, Utc};

use janner_core::db::Db;
use janner_core::quick_add;
use janner_core::task::{Booking, Note, Project, Section, Status, Task};

/// The commands, as `main` tells them from the TUI's arguments.
pub const COMMANDS: [&str; 12] = [
    "current", "find", "show", "export", "add", "rename", "describe", "note", "done", "book",
    "work", "stop",
];

pub const USAGE: &str = "Commands, for scripts and agents (they work while Janner is open):
  janner agent                     how an AI agent should use these commands
  janner current                   the task being worked on
  janner find [--all] <words>      tasks whose title or project has every word
                                   (open ones; --all: done and dropped too)
  janner show <id>                 a task, its subtasks and its notes
  janner export [--area] <name>    a project, or an area's projects, all of
                                   it, as Markdown (> a file to keep it)
  janner add [--under <id>] <line>...
                                   a task per line, in quick add's syntax;
                                   --under makes them subtasks. Prints the ids.
  janner rename <id> <title>       a task's new title, nothing else changed
  janner describe <id> <text>      a task's description (Markdown, kept on
                                   top of its notes); - reads stdin
  janner note [<id>] <text>        a note on the task (else the current one);
                                   text - reads it from stdin
  janner note --edit <note> <text> rewrite a note (its id from show), keeping
                                   its date; text - reads it from stdin
  janner done [<id>]...            mark tasks done (else the current one)
  janner book <id> <when>          book time for a task, as on: takes it
                                   (mon 14:00 45m; several with commas)
  janner work <id>                 start tracking time on a task
  janner stop                      stop tracking time";

/// `janner agent`: what an agent needs to work in Janner for the user,
/// so a project's CLAUDE.md can say just "run `janner agent`". Printed
/// as is; nothing is read from the db.
pub const AGENT_GUIDE: &str = r#"Janner is the user's task planner (a terminal app). These commands let you
add tasks, subtasks and notes, finish tasks, book time for them, track the
time worked, rename tasks, rewrite notes, and look tasks up. They work
while Janner is open: it shows your changes within a moment. Nothing here
moves or deletes a task or a note, so don't promise to.

COMMANDS
  janner current                     the task the user is working on now
  janner find [--all] <words>        open tasks whose title or project has
                                     every word (--all: done/dropped too)
  janner show <id>                   a task, its subtasks and its notes
  janner export "<project or area>"  a whole project, or an area's
                                     projects, as Markdown: every task
                                     (done and dropped too), with
                                     descriptions, notes, bookings and time
  janner add [--under <id>] "<line>" ...
                                     one task per argument; prints the new
                                     ids, one per line. --under <id> makes
                                     them subtasks of that task.
  janner rename <id> "<title>"       a task's new title; its project, dates
                                     and the rest stay as they are
  janner describe <id> "<text>"      set a task's description: what it is,
                                     what done looks like (Markdown; - reads
                                     stdin). It replaces the one there:
                                     show it first. For progress, use note.
  janner note [<id>] "<text>"        a note on task <id>, else on the
                                     current task; prints the note's id and
                                     the task it went on
  janner note [<id>] -               the note's text from stdin (use this
                                     for anything longer than a line)
  janner note --edit <note> "<text>" rewrite note <note> (show prints each
                                     note's id), keeping its date; - reads
                                     the text from stdin. Only when the
                                     user asks: notes are their log.
  janner done [<id>] ...             mark tasks done (else the current one);
                                     stops work on them, and a repeating
                                     task's next one is made and printed
  janner book <id> <when>            book time to work on a task, as quick
                                     add's on: takes it: mon, mon 14:00,
                                     mon 14:00 45m, 14:00 (today); several
                                     with commas
  janner work <id>                   start tracking time on a task (ends
                                     what runs)
  janner stop                        stop tracking time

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
    2. printf '%s\n' "<summary>" | janner note -
       A few plain lines: what was done, what's left, decisions made.
       No headings; short "- " lists are fine.
  Split a task into subtasks:
    1. janner show <id>   (see what subtasks it already has)
    2. janner add --under <id> "<step>" "<step>" ...
       Short, concrete steps, in order; skip ones that already exist.
  Add tasks:
    janner add "<line>" ...
  Finish a task: janner done <id>, or janner done for the current one.
  Plan time for a task: janner book <id> "<when>".
  Track the time worked: janner work <id> when the user starts on a
  task, janner stop when they stop. Only when the user asks: the time
  is their record of their day.
  Which task is meant? Use janner current or janner find; if more than
  one could be it, ask the user rather than guessing. Mark a task done
  only when the user says it is.
  Afterwards, tell the user what you changed, with the ids."#;

/// What a run read from the db, for a command to look things up in.
struct Data {
    projects: Vec<Project>,
    sections: Vec<Section>,
    tasks: Vec<Task>,
    bookings: Vec<Booking>,
    notes: Vec<Note>,
}

impl Data {
    fn load(db: &Db) -> Result<Self, String> {
        let load = || {
            Ok::<_, janner_core::db::DbError>(Data {
                projects: db.projects()?,
                sections: db.sections()?,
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
        // `janner/docs` when it's in a section.
        let project = match task.parent_id {
            Some(_) => None,
            None => self.project(task.project_id).map(|name| {
                match self.sections.iter().find(|s| Some(s.id) == task.section_id) {
                    Some(section) => format!("{name}/{}", section.name),
                    None => name.to_string(),
                }
            }),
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
        let text = quick_add::format(task, project.as_deref(), &slots);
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
        "export" => export(db, rest, now)?,
        "add" => add(db, rest, today)?,
        "rename" => rename(db, rest, today)?,
        "describe" => describe(db, rest, input, today)?,
        "note" => note(db, rest, input, now, today)?,
        "done" => done(db, rest, today)?,
        "book" => book(db, rest, today)?,
        "work" => work(db, rest, now, today)?,
        "stop" => stop(db, rest, now, today)?,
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
    if let Some(description) = &task.description {
        lines.push("Description:".to_string());
        lines.extend(description.lines().map(|l| match l {
            "" => String::new(),
            l => format!("  {l}"),
        }));
    }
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
            lines.push(format!(
                "  note {} · {}",
                note.id,
                written.format("%Y-%m-%d %H:%M")
            ));
            lines.extend(note.text.lines().map(|l| match l {
                "" => String::new(),
                l => format!("    {l}"),
            }));
        }
    }
    Ok(lines)
}

/// `janner export [--area] <name>`: the project or area named (any case;
/// or the Inbox) as the apps' `:export` writes it. A project's name
/// wins over an area's; `--area` looks among areas alone.
fn export(db: &Db, args: &[String], now: DateTime<Utc>) -> Result<Vec<String>, String> {
    enum Target {
        Project(Option<i64>),
        Area(i64),
    }
    let (areas_only, args) = match args {
        [flag, rest @ ..] if flag == "--area" => (true, rest),
        _ => (false, args),
    };
    let name = args.join(" ");
    let name = name.trim();
    if name.is_empty() {
        return Err(match areas_only {
            true => "export --area takes an area's name.".to_string(),
            false => "export takes a project's or an area's name (or inbox).".to_string(),
        });
    }
    let projects = db.projects().map_err(|e| e.to_string())?;
    let areas = db.areas().map_err(|e| e.to_string())?;
    // Each it could be, with its name.
    let mut candidates = areas
        .iter()
        .map(|a| {
            (
                format!("{} (area)", a.name),
                a.name.as_str(),
                Target::Area(a.id),
            )
        })
        .collect::<Vec<_>>();
    if !areas_only {
        let projects = projects
            .iter()
            .map(|p| (p.name.clone(), p.name.as_str(), Target::Project(Some(p.id))));
        candidates.splice(0..0, projects);
    }
    let exact = candidates
        .iter()
        .position(|(_, n, _)| n.eq_ignore_ascii_case(name));
    let target = match exact {
        Some(i) => candidates.swap_remove(i).2,
        None if !areas_only && name.eq_ignore_ascii_case("inbox") => Target::Project(None),
        None => {
            // Else the one whose name has it, if only one does.
            let lower = name.to_lowercase();
            let mut like = candidates
                .into_iter()
                .filter(|(_, n, _)| n.to_lowercase().contains(&lower))
                .collect::<Vec<_>>();
            match like.len() {
                1 => like.remove(0).2,
                0 if areas_only => return Err(format!("There's no area '{name}'.")),
                0 => return Err(format!("There's no project or area '{name}'.")),
                _ => {
                    let names = like.iter().map(|(n, _, _)| n.as_str()).collect::<Vec<_>>();
                    return Err(format!(
                        "'{name}' could be {}: give its whole name.",
                        names.join(", ")
                    ));
                }
            }
        }
    };
    let load = || {
        Ok::<_, janner_core::db::DbError>((
            db.sections()?,
            db.tasks()?,
            db.notes()?,
            db.bookings()?,
            db.sessions()?,
        ))
    };
    let (sections, tasks, notes, bookings, sessions) = load().map_err(|e| e.to_string())?;
    let records = janner_core::export::Records {
        areas: &areas,
        projects: &projects,
        sections: &sections,
        tasks: &tasks,
        notes: &notes,
        bookings: &bookings,
        sessions: &sessions,
    };
    let export = match target {
        Target::Project(id) => janner_core::export::project(&records, id, now),
        Target::Area(id) => janner_core::export::area(&records, id, now),
    }
    .ok_or_else(|| format!("There's no '{name}'."))?;
    Ok(vec![export.text.trim_end_matches('\n').to_string()])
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
    if let [flag, rest @ ..] = args
        && flag == "--edit"
    {
        return edit_note(db, rest, input, today);
    }
    let (id, text) = match args {
        [text] => (current_task(db)?, text),
        [id, text] => (parse_id(id)?, text),
        _ => {
            return Err(
                "note takes the text, maybe after a task's id; quote the text.".to_string(),
            );
        }
    };
    let text = note_text(text, input)?;
    let (note, _) = db.add_note(id, &text, now).map_err(|e| e.to_string())?;
    let data = Data::load(db)?;
    Ok(vec![format!(
        "Noted (note {note}) on {}",
        data.line(data.task(id)?, today)
    )])
}

/// A note's text as given: `-` reads it from stdin.
fn note_text(text: &str, input: &mut dyn Read) -> Result<String, String> {
    match text {
        "-" => {
            let mut read = String::new();
            input
                .read_to_string(&mut read)
                .map_err(|e| format!("Couldn't read stdin: {e}"))?;
            Ok(read)
        }
        _ => Ok(text.to_string()),
    }
}

/// `note --edit <note> <text>`: the note rewritten, its date kept. Not
/// to nothing: deleting is the apps' (an empty edit there).
fn edit_note(
    db: &mut Db,
    args: &[String],
    input: &mut dyn Read,
    today: NaiveDate,
) -> Result<Vec<String>, String> {
    let [note, text] = args else {
        return Err("note --edit takes a note's id (show prints them) and the text.".to_string());
    };
    let note = parse_id(note)?;
    let text = note_text(text, input)?;
    if text.trim().is_empty() {
        return Err("A note can't be emptied here; delete it in the planner.".to_string());
    }
    let data = Data::load(db)?;
    let task = data
        .notes
        .iter()
        .find(|n| n.id == note)
        .map(|n| n.task_id)
        .ok_or_else(|| format!("There's no note {note}."))?;
    db.edit_note(note, &text).map_err(|e| e.to_string())?;
    Ok(vec![format!(
        "Rewrote note {note} on {}",
        data.line(data.task(task)?, today)
    )])
}

/// `describe <id> <text>`: the task's description, replaced; `-` reads
/// it from stdin. Not emptied here (deleting is the apps').
fn describe(
    db: &mut Db,
    args: &[String],
    input: &mut dyn Read,
    today: NaiveDate,
) -> Result<Vec<String>, String> {
    let [id, text] = args else {
        return Err("describe takes a task's id and the text; quote the text.".to_string());
    };
    let id = parse_id(id)?;
    let text = note_text(text, input)?;
    if text.trim().is_empty() {
        return Err("A description can't be emptied here; do it in the planner.".to_string());
    }
    Data::load(db)?.task(id)?;
    db.set_description(id, &text).map_err(|e| e.to_string())?;
    let data = Data::load(db)?;
    Ok(vec![format!(
        "Described {}",
        data.line(data.task(id)?, today)
    )])
}

/// `rename <id> <title>`: the title alone; the words are joined, so it
/// needn't be quoted. Taken as it is, not as quick add would read it.
fn rename(db: &mut Db, args: &[String], today: NaiveDate) -> Result<Vec<String>, String> {
    let [id, words @ ..] = args else {
        return Err("rename takes a task's id and its new title.".to_string());
    };
    let title = words.join(" ");
    if title.trim().is_empty() {
        return Err("rename needs the new title.".to_string());
    }
    let id = parse_id(id)?;
    let before = Data::load(db)?.task(id)?.title.clone();
    db.rename_task(id, &title).map_err(|e| e.to_string())?;
    let data = Data::load(db)?;
    Ok(vec![
        format!("Renamed from: {before}"),
        data.line(data.task(id)?, today),
    ])
}

/// Marks tasks done (no id: the current one), each in a transaction of
/// its own; every id is checked first, so a typo changes none. Prints
/// each, and a repeating one's next occurrence.
fn done(db: &mut Db, args: &[String], today: NaiveDate) -> Result<Vec<String>, String> {
    let ids = match args {
        [] => vec![current_task(db)?],
        ids => ids
            .iter()
            .map(|id| parse_id(id))
            .collect::<Result<_, _>>()?,
    };
    let data = Data::load(db)?;
    for &id in &ids {
        data.task(id)?;
    }
    let mut made = Vec::new();
    for &id in &ids {
        let change = db
            .set_status(id, Status::Done, today)
            .map_err(|e| e.to_string())?;
        made.extend_from_slice(change.created_tasks());
    }
    let data = Data::load(db)?;
    let mut lines = Vec::new();
    for &id in &ids {
        lines.push(format!("Done: {}", data.line(data.task(id)?, today)));
    }
    // Only the next task itself: its subtasks' copies come with it.
    for &id in &made {
        let task = data.task(id)?;
        if task.parent_id.is_none_or(|p| !made.contains(&p)) {
            lines.push(format!("Next: {}", data.line(task, today)));
        }
    }
    Ok(lines)
}

/// Books time on a task, written as quick add's `on:` takes it, several
/// with commas; the words may come as one argument or many.
fn book(db: &mut Db, args: &[String], today: NaiveDate) -> Result<Vec<String>, String> {
    let [id, when @ ..] = args else {
        return Err("book takes a task's id and when, like: book 12 mon 14:00 45m".to_string());
    };
    let id = parse_id(id)?;
    if when.is_empty() {
        return Err("book needs when: mon, mon 14:00, mon 14:00 45m, 14:00.".to_string());
    }
    let slots = quick_add::parse_slots(&when.join(" "), today)?;
    Data::load(db)?.task(id)?;
    for slot in slots {
        db.add_booking(id, slot).map_err(|e| e.to_string())?;
    }
    let data = Data::load(db)?;
    Ok(vec![format!(
        "Booked: {}",
        data.line(data.task(id)?, today)
    )])
}

/// Starts work on a task; on the one already running, leaves it be.
fn work(
    db: &mut Db,
    args: &[String],
    now: DateTime<Utc>,
    today: NaiveDate,
) -> Result<Vec<String>, String> {
    let [id] = args else {
        return Err("work takes a task's id.".to_string());
    };
    let id = parse_id(id)?;
    let running = db.sessions().map_err(|e| e.to_string())?;
    let running = running.iter().find(|s| s.ended_at.is_none());
    let already = running.is_some_and(|s| s.task_id == Some(id));
    if !already {
        db.start_work(id, now).map_err(|e| e.to_string())?;
    }
    let data = Data::load(db)?;
    let what = match already {
        true => "Already working on",
        false => "Working on",
    };
    Ok(vec![format!("{what} {}", data.line(data.task(id)?, today))])
}

/// Stops what runs: work on a task, or a detour.
fn stop(
    db: &mut Db,
    args: &[String],
    now: DateTime<Utc>,
    today: NaiveDate,
) -> Result<Vec<String>, String> {
    if !args.is_empty() {
        return Err("stop takes no arguments.".to_string());
    }
    let sessions = db.sessions().map_err(|e| e.to_string())?;
    let running = sessions.into_iter().find(|s| s.ended_at.is_none());
    db.stop(now).map_err(|e| e.to_string())?;
    let data = Data::load(db)?;
    let what = match running {
        Some(s) => match (s.task_id, s.detour) {
            (Some(id), _) => data.line(data.task(id)?, today),
            (None, Some(detour)) => detour.name().to_lowercase(),
            (None, None) => "work".to_string(),
        },
        None => "nothing".to_string(),
    };
    Ok(vec![format!("Stopped: {what}")])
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
