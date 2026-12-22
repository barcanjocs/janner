use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::TimeDelta;

use super::*;
use janner_core::session::Detour;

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
        notes
            .filter(|n| n.task_id() == Some(id))
            .map(|n| n.text)
            .collect()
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
    assert_eq!(
        out,
        format!("Noted (note 1) on {id}  [ ] write the notes\n")
    );
    assert_eq!(cli.notes(id), ["halfway there"]);
}

#[test]
fn a_note_is_rewritten_by_its_id_keeping_its_date() {
    let mut cli = Cli::new();
    let id = cli.add("write the notes");
    cli.ok(&["note", &id.to_string(), "halfway"]);
    let shown = cli.ok(&["show", &id.to_string()]);
    assert!(shown.contains("  note 1 · "), "{shown}");
    let out = cli.ok(&["note", "--edit", "1", "all done"]);
    assert_eq!(
        out,
        format!("Rewrote note 1 on {id}  [ ] write the notes\n")
    );
    assert_eq!(cli.notes(id), ["all done"]);
    // From stdin too.
    cli.run_with(&["note", "--edit", "#1", "-"], "line one\nline two\n")
        .unwrap();
    assert_eq!(cli.notes(id), ["line one\nline two"]);
    assert!(
        cli.err(&["note", "--edit", "1", "  "])
            .contains("can't be emptied")
    );
    assert!(cli.err(&["note", "--edit", "9", "x"]).contains("no note 9"));
    assert!(cli.err(&["note", "--edit", "1"]).contains("note's id"));
}

#[test]
fn rename_changes_the_title_alone() {
    let mut cli = Cli::new();
    let id = cli.add("write teh notes p:janner due:2026-12-22 est:1h");
    let before = cli.task(id);
    let out = cli.ok(&["rename", &id.to_string(), "write", "the", "notes"]);
    assert!(out.starts_with("Renamed from: write teh notes\n"), "{out}");
    let after = cli.task(id);
    assert_eq!(after.title, "write the notes");
    assert_eq!(
        (after.project_id, after.due, after.estimate_minutes),
        (before.project_id, before.due, before.estimate_minutes)
    );
    // Taken as written: p: here is part of the title, not a move.
    cli.ok(&["rename", &id.to_string(), "see p:home"]);
    assert_eq!(cli.task(id).title, "see p:home");
    assert_eq!(cli.task(id).project_id, before.project_id);
    assert!(cli.err(&["rename", &id.to_string()]).contains("new title"));
    assert!(cli.err(&["rename", "99", "x"]).contains("no task #99"));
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

#[test]
fn the_agent_guide_keeps_its_escapes_and_fits_80_columns() {
    assert!(AGENT_GUIDE.contains(r#"printf '%s\n' "<summary>" | janner note -"#));
    for line in AGENT_GUIDE.lines() {
        assert!(line.chars().count() <= 80, "{line}");
    }
}

#[test]
fn done_finishes_tasks_and_stops_their_work() {
    let mut cli = Cli::new();
    let a = cli.add("write the notes");
    let b = cli.add("tidy up");
    cli.db.start_work(a, now() - TimeDelta::hours(1)).unwrap();
    // No id: the current task.
    let out = cli.ok(&["done"]);
    assert_eq!(out, format!("Done: {a}  [x] write the notes\n"));
    assert!(
        cli.db
            .sessions()
            .unwrap()
            .iter()
            .all(|s| s.ended_at.is_some())
    );
    // A typo among the ids changes none.
    assert!(
        cli.err(&["done", &b.to_string(), "99"])
            .contains("no task #99")
    );
    assert_eq!(cli.task(b).status, Status::Todo);
    cli.ok(&["done", &format!("#{b}")]);
    assert_eq!(cli.task(b).status, Status::Done);
}

#[test]
fn done_on_a_repeating_task_prints_the_next_one() {
    let mut cli = Cli::new();
    let id = cli.add("water plants due:2026-12-16 every:week");
    cli.ok(&["add", "--under", &id.to_string(), "fill the can"]);
    let out = cli.ok(&["done", &id.to_string()]);
    let lines = out.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 3, "{out}");
    assert!(lines[0].starts_with(&format!("Done: {id}  [x] water plants")));
    // Its open subtask, done with it; the next one's is open.
    assert!(lines[1].starts_with("  with it: "), "{out}");
    assert!(lines[1].contains("[x] fill the can"), "{out}");
    assert!(
        lines[2].contains("[ ] water plants due:2026-12-23 every:week"),
        "{out}"
    );
}

#[test]
fn book_takes_what_on_takes() {
    let mut cli = Cli::new();
    let id = cli.add("write the notes").to_string();
    // As one argument or as words, several with commas.
    let out = cli.ok(&["book", &id, "2026-12-18 14:00 45m,", "2026-12-19"]);
    assert!(
        out.contains("on:2026-12-18 14:00 45m on:2026-12-19"),
        "{out}"
    );
    assert_eq!(cli.db.bookings().unwrap().len(), 2);
    assert!(cli.err(&["book", &id, "someday"]).contains("someday"));
    assert!(cli.err(&["book", &id]).contains("needs when"));
    assert!(cli.err(&["book", "99", "today"]).contains("no task #99"));
    assert_eq!(cli.db.bookings().unwrap().len(), 2);
}

#[test]
fn work_and_stop_track_time() {
    let mut cli = Cli::new();
    assert_eq!(cli.err(&["stop"]), "Nothing is being worked on.");
    let a = cli.add("write the notes");
    let b = cli.add("tidy up");
    let out = cli.ok(&["work", &a.to_string()]);
    assert_eq!(out, format!("Working on {a}  [~] write the notes\n"));
    // Again on the same task: nothing new.
    let out = cli.ok(&["work", &a.to_string()]);
    assert!(out.starts_with("Already working on"), "{out}");
    assert_eq!(cli.db.sessions().unwrap().len(), 1);
    // Another task: the first ends there.
    cli.ok(&["work", &b.to_string()]);
    let sessions = cli.db.sessions().unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions.iter().filter(|s| s.ended_at.is_none()).count(), 1);
    assert_eq!(cli.ok(&["stop"]), format!("Stopped: {b}  [~] tidy up\n"));
    assert!(cli.err(&["work"]).contains("takes a task's id"));
}

#[test]
fn describe_sets_a_description_show_prints() {
    let mut cli = Cli::new();
    let id = cli.add("review the budget");
    let out = cli.ok(&["describe", &id.to_string(), "Rent and bills."]);
    assert_eq!(out, format!("Described {id}  [ ] review the budget\n"));
    cli.run_with(
        &["describe", &id.to_string(), "-"],
        "Line one.\n\n- [ ] two\n",
    )
    .unwrap();
    let shown = cli.ok(&["show", &id.to_string()]);
    assert!(
        shown.contains("Description:\n  Line one.\n\n  - [ ] two\n"),
        "{shown}"
    );
    assert!(
        cli.err(&["describe", &id.to_string(), " "])
            .contains("can't be emptied")
    );
    assert!(cli.err(&["describe", "99", "x"]).contains("no task #99"));
}

#[test]
fn export_prints_a_project_as_markdown() {
    let mut cli = Cli::new();
    let id = cli.add("write the notes p:\"Home office\"");
    cli.add("buy a lamp p:\"Home office\"");
    cli.add("elsewhere p:garden");
    cli.ok(&["done", &id.to_string()]);
    cli.ok(&["note", &id.to_string(), "all *done*"]);
    // Its whole name in any case, or a part only it has.
    let text = cli.ok(&["export", "home", "OFFICE"]);
    assert_eq!(cli.ok(&["export", "offi"]), text);
    assert!(text.starts_with("# Home office\n"), "{text}");
    assert!(text.contains("2 tasks: 1 to do, 1 done"), "{text}");
    assert!(text.contains("- [ ] buy a lamp"), "{text}");
    assert!(text.contains("- [x] write the notes"), "{text}");
    assert!(text.contains("  all *done*"), "{text}");
    assert!(!text.contains("elsewhere"), "{text}");
    assert!(text.ends_with("\n") && !text.ends_with("\n\n"), "{text:?}");

    cli.add("unfiled");
    assert!(cli.ok(&["export", "inbox"]).contains("- [ ] unfiled"));
    assert_eq!(
        cli.err(&["export"]),
        "export takes a project's or an area's name (or inbox)."
    );
    assert_eq!(
        cli.err(&["export", "nope"]),
        "There's no project or area 'nope'."
    );
    cli.add("x p:\"Office party\"");
    assert_eq!(
        cli.err(&["export", "office"]),
        "'office' could be Home office, Office party: give its whole name."
    );
}

#[test]
fn export_takes_an_area_too() {
    let mut cli = Cli::new();
    cli.db.add_area("Home").unwrap();
    cli.add("plant bulbs p:garden");
    cli.add("fix the tap p:kitchen");
    cli.add("elsewhere p:work");
    for name in ["garden", "kitchen"] {
        let projects = cli.db.projects().unwrap();
        let id = projects.iter().find(|p| p.name == name).unwrap().id;
        cli.db
            .edit_project(id, name, None, Some("Home"), None, None)
            .unwrap();
    }
    let text = cli.ok(&["export", "home"]);
    assert!(text.starts_with("# Home\n"), "{text}");
    assert!(
        text.contains("## garden") && text.contains("## kitchen"),
        "{text}"
    );
    assert!(text.contains("- [ ] plant bulbs"), "{text}");
    assert!(!text.contains("elsewhere"), "{text}");
    // A project of the same name wins; --area looks among areas alone.
    cli.add("x p:Home");
    assert!(cli.ok(&["export", "home"]).contains("- [ ] x"));
    assert_eq!(cli.ok(&["export", "--area", "home"]), text);
    assert_eq!(
        cli.err(&["export", "--area", "garden"]),
        "There's no area 'garden'."
    );
    // Parts of names: an area is said to be one.
    assert_eq!(
        cli.err(&["export", "o"]),
        "'o' could be work, Home, Home (area): give its whole name."
    );
}

#[test]
fn projects_and_areas_take_descriptions_notes_and_a_due_date() {
    let mut cli = Cli::new();
    cli.add("plant bulbs p:garden");
    cli.db.add_area("Home").unwrap();
    assert_eq!(
        cli.ok(&["describe", "--project", "gard", "Grow **things**."]),
        "Described project garden\n"
    );
    assert_eq!(
        cli.run_with(&["describe", "--area", "home", "-"], "Where I live.\n")
            .unwrap(),
        "Described area Home\n"
    );
    assert_eq!(
        cli.ok(&["note", "--project", "garden", "seeds ordered"]),
        "Noted (note 1) on project garden\n"
    );
    assert_eq!(
        cli.ok(&["note", "--area", "Home", "moving in May"]),
        "Noted (note 2) on area Home\n"
    );
    assert_eq!(
        cli.ok(&["note", "--edit", "2", "moving in June"]),
        "Rewrote note 2 on area Home\n"
    );
    assert_eq!(
        cli.ok(&["due", "garden", "2027-03-01"]),
        "garden is due 2027-03-01\n"
    );

    let shown = cli.ok(&["show", "--project", "garden"]);
    assert!(
        shown.starts_with("project garden\n  due 2027-03-01\n  1 open tasks\n"),
        "{shown}"
    );
    assert!(
        shown.contains("Description:\n  Grow **things**.\nNotes:\n  note 1 · "),
        "{shown}"
    );
    assert!(shown.contains("    seeds ordered"), "{shown}");
    let shown = cli.ok(&["show", "--area", "home"]);
    assert!(
        shown.contains("Description:\n  Where I live.") && shown.contains("moving in June"),
        "{shown}"
    );

    assert_eq!(
        // Its old name, target, still works.
        cli.ok(&["target", "garden", "none"]),
        "No due date for garden now\n"
    );
    assert_eq!(cli.db.projects().unwrap()[0].target, None);
    assert_eq!(
        cli.err(&["note", "--project", "nope", "x"]),
        "There's no project 'nope'."
    );
    assert_eq!(
        cli.err(&["note", "--area"]),
        "--area needs a name; quote it if it has spaces."
    );
    assert_eq!(
        cli.err(&["due", "garden"]),
        "due takes a project's name and a day (or none)."
    );
}
