//! The UI's tests: key handling against a throwaway db, and rendering into
//! a `TestBackend` buffer.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::*;

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// An [`App`] backed by a throwaway db. `app` is declared first so its
/// connection closes before the dir is removed.
struct TestApp {
    app: App,
    dir: PathBuf,
}

impl TestApp {
    fn new() -> Self {
        // Distinct from db.rs's test dirs: both counters start at 0.
        let dir = std::env::temp_dir().join(format!(
            "janner-app-test-{}-{}",
            std::process::id(),
            TEST_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open_at(&dir.join("janner.db")).unwrap();
        Self {
            app: App::new(db),
            dir,
        }
    }

    fn key(&mut self, code: KeyCode) -> &mut Self {
        self.app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
        self
    }

    fn keys(&mut self, keys: &str) -> &mut Self {
        for c in keys.chars() {
            self.key(KeyCode::Char(c));
        }
        self
    }

    /// Adds a task with quick add, as typed.
    fn add(&mut self, line: &str) -> &mut Self {
        self.keys("a")
            .key(KeyCode::Home)
            .keys(line)
            .key(KeyCode::Enter)
    }

    /// Selects the first row containing `text`.
    fn select(&mut self, text: &str) -> &mut Self {
        let index = (0..self.app.rows.len())
            .find(|&i| line_text(&self.app.row_line(self.app.rows[i])).contains(text))
            .unwrap_or_else(|| panic!("no row with {text:?} in\n{}", self.screen()));
        self.app.selected = index;
        self
    }

    fn screen(&self) -> String {
        let mut terminal = Terminal::new(TestBackend::new(80, 12)).unwrap();
        terminal.draw(|frame| self.app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The list's rows, as shown.
    fn rows(&self) -> Vec<String> {
        self.app
            .rows
            .iter()
            .map(|row| line_text(&self.app.row_line(*row)))
            .collect()
    }

    fn status(&self) -> String {
        line_text(&self.app.status_line())
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn line_text(line: &Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn an_empty_planner_says_how_to_start() {
    let t = TestApp::new();
    let screen = t.screen();
    assert!(screen.starts_with("Janner"), "{screen}");
    assert!(screen.contains("No tasks yet. a adds one"), "{screen}");
}

#[test]
fn q_quits() {
    let mut t = TestApp::new();
    let quit = |t: &mut TestApp, c| t.app.handle_key(KeyEvent::new(c, KeyModifiers::NONE));
    assert!(!quit(&mut t, KeyCode::Char('j')));
    assert!(quit(&mut t, KeyCode::Char('q')));
}

#[test]
fn quick_add_groups_tasks_by_project() {
    let mut t = TestApp::new();
    t.add("buy milk")
        .add("write release notes p:jiary est:1h30");
    assert_eq!(
        t.rows(),
        [
            "No project  1 open",
            "  [ ] buy milk",
            "jiary  1 open",
            "  [ ] write release notes  1h30",
        ]
    );
    assert_eq!(t.status(), "Added write release notes. u undoes.");
    // The new task is selected.
    assert_eq!(t.app.selected, 3);
}

#[test]
fn adding_from_a_project_starts_in_it() {
    let mut t = TestApp::new();
    t.add("first p:\"side project\"").select("first").keys("a");
    let input = t.app.input.as_ref().unwrap();
    assert_eq!(input.text, " p:\"side project\"");
    assert_eq!(input.cursor, 0);
    t.keys("second").key(KeyCode::Enter);
    assert_eq!(t.rows()[0], "side project  2 open");
}

#[test]
fn a_mistake_keeps_the_line_open() {
    let mut t = TestApp::new();
    t.add("pay rent due:someday");
    assert!(t.app.input.is_some());
    assert!(
        t.status().starts_with("someday isn't a date"),
        "{}",
        t.status()
    );
    assert!(t.app.tasks.is_empty());
    // Fixed, it saves.
    for _ in 0.."someday".len() {
        t.key(KeyCode::Backspace);
    }
    t.keys("2026-12-01").key(KeyCode::Enter);
    assert!(t.app.input.is_none());
    assert_eq!(t.app.tasks.len(), 1);
}

#[test]
fn editing_opens_the_task_as_a_line() {
    let mut t = TestApp::new();
    t.add("plan p:home on:2026-11-23 every:week")
        .select("plan")
        .keys("e");
    let input = t.app.input.as_ref().unwrap();
    assert_eq!(input.text, "plan p:home on:2026-11-23 every:week");
    // Clearing a field is deleting its word.
    t.app
        .handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    t.keys("plan the week p:home").key(KeyCode::Enter);
    let task = &t.app.tasks[0];
    assert_eq!(task.title, "plan the week");
    assert_eq!(task.repeat, None);
    assert_eq!(task.scheduled, None);
}

#[test]
fn done_tasks_hide_until_shown_and_undo_brings_them_back() {
    let mut t = TestApp::new();
    t.add("a").add("b").select("a").keys("x");
    assert_eq!(t.status(), "Done: a. u undoes.");
    assert_eq!(t.rows(), ["No project  1 open", "  [ ] b"]);
    t.keys(".");
    assert_eq!(t.rows(), ["No project  1 open", "  [ ] b", "  [x] a"]);
    t.keys(".u");
    assert_eq!(t.status(), "Undone.");
    assert_eq!(t.rows().len(), 3);
    t.keys("u");
    assert_eq!(t.status(), "Nothing to undo.");
}

#[test]
fn doing_and_dropped_toggle_back_to_todo() {
    let mut t = TestApp::new();
    t.add("a").select("a").keys("s");
    assert_eq!(t.rows()[1], "  [>] a");
    t.keys("s");
    assert_eq!(t.rows()[1], "  [ ] a");
    t.keys(".-");
    assert_eq!(t.rows()[1], "  [-] a");
}

#[test]
fn finishing_a_repeating_task_says_when_the_next_is() {
    let mut t = TestApp::new();
    let tomorrow = t.app.today + chrono::Days::new(1);
    t.add(&format!("water plants on:{} every:day", t.app.today))
        .select("water")
        .keys("x");
    assert_eq!(t.status(), "Done: water plants. Next: tomorrow. u undoes.");
    let next = &t.app.tasks[1];
    assert_eq!(next.scheduled, Some(tomorrow));
    assert_eq!(t.rows()[1], "  [ ] water plants  on tomorrow · every day");
}

#[test]
fn subtasks_sit_under_their_task() {
    let mut t = TestApp::new();
    t.add("release p:jiary")
        .select("release")
        .keys("A")
        .keys("notes")
        .key(KeyCode::Enter);
    // From a subtask, A adds another under the same task.
    t.keys("A").keys("tag").key(KeyCode::Enter);
    t.select("notes").keys("x.");
    assert_eq!(
        t.rows(),
        [
            "jiary  1 open",
            "  [ ] release  1/2",
            "    [x] notes",
            "    [ ] tag",
        ]
    );
    // A subtask edits without p:, its task's project being its own.
    t.select("tag").keys("e");
    assert_eq!(t.app.input.as_ref().unwrap().text, "tag");
    t.key(KeyCode::Esc);

    t.select("release").keys("d");
    assert_eq!(t.status(), "Deleted release and its 2 subtasks. u undoes.");
    t.keys("u");
    assert_eq!(t.rows().len(), 4);
}

#[test]
fn projects_rename_archive_and_delete() {
    let mut t = TestApp::new();
    t.add("a p:jiary");
    t.select("jiary").keys("e");
    assert_eq!(t.app.input.as_ref().unwrap().text, "jiary");
    t.app
        .handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    t.keys("Jiary").key(KeyCode::Enter);
    assert_eq!(t.rows()[0], "Jiary  1 open");

    t.keys("z");
    assert!(t.rows().is_empty());
    assert_eq!(
        t.status(),
        "Archived Jiary; . shows archived projects. u undoes."
    );
    t.keys(".");
    assert_eq!(t.rows()[0], "Jiary  1 open  archived");
    t.select("Jiary").keys("z");
    assert_eq!(t.rows()[0], "Jiary  1 open");

    t.select("Jiary").keys("d");
    assert_eq!(t.rows(), ["No project  1 open", "  [ ] a"]);
    t.keys("u");
    assert_eq!(t.rows()[0], "Jiary  1 open");
}

#[test]
fn the_cursor_sits_in_the_input_line() {
    let mut t = TestApp::new();
    let area = Rect::new(0, 0, 80, 12);
    assert_eq!(t.app.cursor_position(area), None);
    t.keys("aab");
    assert_eq!(t.app.cursor_position(area), Some(Position::new(7, 10)));
    let screen = t.screen();
    assert!(screen.contains("Add: ab"), "{screen}");
}
