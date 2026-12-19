use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::TimeDelta;

use super::*;
use crate::session::Detour;

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A db in a throwaway dir, for commands to run against. `db` is declared
/// first so its connection closes before the dir is removed.
struct Cli {
    db: Db,
    dir: PathBuf,
}

impl Cli {
    fn new() -> Self {
        // Distinct from the db's and the app's test dirs.
        let dir = std::env::temp_dir().join(format!(
            "janner-cli-test-{}-{}",
            std::process::id(),
            TEST_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open_at(&dir.join("janner.db")).unwrap();
        Self { db, dir }
    }

    /// Runs `args` with `stdin`, its output or its error.
    fn run_with(&mut self, args: &[&str], stdin: &str) -> Result<String, String> {
        let args = args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let mut out = Vec::new();
        run(
            &mut self.db,
            &args,
            &mut stdin.as_bytes(),
            &mut out,
            now(),
            today(),
        )?;
        Ok(String::from_utf8(out).unwrap())
    }

    fn ok(&mut self, args: &[&str]) -> String {
        self.run_with(args, "").unwrap()
    }

    fn err(&mut self, args: &[&str]) -> String {
        self.run_with(args, "").unwrap_err()
    }

    /// Adds `line` (and its subtasks) through the command; its id.
    fn add(&mut self, line: &str) -> i64 {
        self.ok(&["add", line]).trim().parse().unwrap()
    }

    fn task(&self, id: i64) -> Task {
        self.db
            .tasks()
            .unwrap()
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
    }

    fn notes(&self, id: i64) -> Vec<String> {
        let notes = self.db.notes().unwrap().into_iter();
        notes.filter(|n| n.task_id == id).map(|n| n.text).collect()
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 16).unwrap()
}

fn now() -> DateTime<Utc> {
    today().and_hms_opt(12, 0, 0).unwrap().and_utc()
}

#[test]
fn add_takes_quick_add_lines_and_prints_ids() {
    let mut cli = Cli::new();
    let out = cli.ok(&["add", "write the notes p:janner est:1h", "tidy up"]);
    let ids = out
        .lines()
        .map(|l| l.parse().unwrap())
        .collect::<Vec<i64>>();
    assert_eq!(ids.len(), 2);
    let task = cli.task(ids[0]);
    assert_eq!(task.title, "write the notes");
    assert_eq!(task.estimate_minutes, Some(60));
    assert!(task.project_id.is_some());
    assert_eq!(cli.task(ids[1]).title, "tidy up");
}

#[test]
fn add_under_makes_subtasks() {
    let mut cli = Cli::new();
    let parent = cli.add("ship it p:janner");
    let under = parent.to_string();
    let out = cli.ok(&["add", "--under", &under, "step one", "step two"]);
    for id in out.lines().map(|l| l.parse().unwrap()) {
        let task = cli.task(id);
        assert_eq!(task.parent_id, Some(parent));
        assert_eq!(task.project_id, cli.task(parent).project_id);
    }
    let shown = cli.ok(&["show", &under]);
    assert!(shown.contains("Subtasks:\n"), "{shown}");
    assert!(shown.contains("[ ] step one\n"), "{shown}");
    assert!(shown.contains("[ ] step two\n"), "{shown}");
}

#[test]
fn add_adds_none_when_a_line_is_wrong() {
    let mut cli = Cli::new();
    let err = cli.err(&["add", "fine", "bad est:soon"]);
    assert!(err.starts_with("'bad est:soon': "), "{err}");
    assert!(cli.db.tasks().unwrap().is_empty());
}

#[test]
fn add_says_what_the_db_refused() {
    let mut cli = Cli::new();
    let parent = cli.add("parent");
    let sub = cli.ok(&["add", "--under", &parent.to_string(), "sub"]);
    let err = cli.err(&["add", "--under", sub.trim(), "subsub"]);
    assert!(err.contains("can't have subtasks"), "{err}");
    assert!(
        cli.err(&["add", "--under", "99", "x"])
            .contains("no task #99")
    );
    assert!(cli.err(&["add", "--under"]).contains("needs a task's id"));
    assert!(cli.err(&["add"]).contains("needs a task"));
}

#[test]
fn note_goes_on_the_task_given() {
    let mut cli = Cli::new();
    let id = cli.add("write the notes");
    let out = cli.ok(&["note", &format!("#{id}"), "  halfway there "]);
    assert_eq!(out, format!("Noted on {id}  [ ] write the notes\n"));
    assert_eq!(cli.notes(id), ["halfway there"]);
}

#[test]
fn note_reads_stdin_for_a_dash() {
    let mut cli = Cli::new();
    let id = cli.add("write the notes");
    let summary = "Did the parser.\n\n- tests pass\n- docs next\n";
    cli.run_with(&["note", &id.to_string(), "-"], summary)
        .unwrap();
    assert_eq!(cli.notes(id), [summary.trim()]);
    let shown = cli.ok(&["show", &id.to_string()]);
    assert!(
        shown.contains("    Did the parser.\n\n    - tests pass\n    - docs next\n"),
        "{shown}"
    );
}

#[test]
fn note_without_an_id_goes_on_the_current_task() {
    let mut cli = Cli::new();
    assert!(
        cli.err(&["note", "hi"])
            .contains("Nothing is being worked on")
    );
    let id = cli.add("write the notes");
    cli.db.start_work(id, now() - TimeDelta::hours(1)).unwrap();
    cli.ok(&["note", "first"]);
    assert_eq!(cli.notes(id), ["first"]);
    assert!(
        cli.ok(&["current"])
            .starts_with(&format!("{id}  [~] write the notes"))
    );
}

#[test]
fn current_during_a_detour_is_the_task_stepped_away_from() {
    let mut cli = Cli::new();
    let id = cli.add("write the notes");
    cli.db.start_work(id, now() - TimeDelta::hours(1)).unwrap();
    cli.db
        .start_detour(Detour::Interruption, now() - TimeDelta::minutes(5))
        .unwrap();
    assert!(cli.ok(&["current"]).starts_with(&format!("{id}  ")));

    // A break long after stopping isn't on a task.
    cli.db.stop(now() - TimeDelta::minutes(4)).unwrap();
    cli.db
        .start_detour(Detour::Break, now() - TimeDelta::minutes(1))
        .unwrap();
    assert!(cli.err(&["current"]).contains("On break, not a task"));
}

#[test]
fn find_matches_every_word_in_title_or_project() {
    let mut cli = Cli::new();
    let notes = cli.add("write the release notes p:janner");
    let other = cli.add("write a letter");
    let sub = cli.ok(&["add", "--under", &notes.to_string(), "proofread"]);
    let sub: i64 = sub.trim().parse().unwrap();

    let ids = |out: String| -> Vec<i64> {
        out.lines()
            .map(|l| l.split_whitespace().next().unwrap().parse().unwrap())
            .collect()
    };
    assert_eq!(ids(cli.ok(&["find", "WRITE"])), [notes, other]);
    assert_eq!(ids(cli.ok(&["find", "write", "janner"])), [notes]);
    // A subtask is found by its task's project.
    assert_eq!(ids(cli.ok(&["find", "janner proof"])), [sub]);

    cli.db.set_status(other, Status::Done, today()).unwrap();
    assert_eq!(ids(cli.ok(&["find", "letter"])), Vec::<i64>::new());
    assert_eq!(ids(cli.ok(&["find", "--all", "letter"])), [other]);
    assert!(cli.err(&["find"]).contains("needs words"));
}

#[test]
fn show_names_a_subtasks_task_and_project() {
    let mut cli = Cli::new();
    let parent = cli.add("ship it p:janner");
    let sub = cli.ok(&["add", "--under", &parent.to_string(), "step one"]);
    let shown = cli.ok(&["show", sub.trim()]);
    let lines = shown.lines().collect::<Vec<_>>();
    assert_eq!(lines[0], format!("{}  [ ] step one", sub.trim()));
    assert_eq!(lines[1], format!("Under: {parent}  [ ] ship it p:janner"));
    assert_eq!(lines[2], "Project: janner");
    assert!(cli.err(&["show", "x"]).contains("isn't a task's id"));
    assert!(cli.err(&["show", "42"]).contains("no task #42"));
}

#[test]
fn the_agent_guide_covers_every_command() {
    for command in COMMANDS {
        assert!(
            AGENT_GUIDE.contains(&format!("janner {command} ")),
            "{command}"
        );
    }
    // Every quick add prefix too.
    for prefix in ["p:", "due:", "on:", "est:", "every:", "@"] {
        assert!(AGENT_GUIDE.contains(&format!("    {prefix}")), "{prefix}");
    }
}
