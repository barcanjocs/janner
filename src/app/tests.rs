//! The UI's tests: key handling against a throwaway db, and rendering into
//! a `TestBackend` buffer.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::{Position, Rect};
use ratatui::text::Line;

use std::time::{Duration, Instant};

use super::*;
use chrono::{Datelike, Local, Utc};
use janner_core::db::Db;
use janner_core::details::{self, Item, PageField};
use janner_core::task::{NoteOn, Status};
use janner_core::views::week_start;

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
        let mut app = App::new(Planner::new(db).unwrap());
        // Closed tasks hidden, as `.` leaves them: the tests of done and
        // dropped tasks check what hides them.
        app.cursor.show_closed = false;
        // Most tests are about tasks, added plain: the Inbox has them (a
        // project's in Projects, a day's in the Overview; `select` looks
        // there too). The views' own tests switch to theirs.
        app.show_view(View::INBOX);
        Self { app, dir }
    }

    /// After writing to the db directly, as a change would.
    fn reload(&mut self) {
        self.app.planner.reload().unwrap();
        self.app.rebuild(true);
    }

    /// On a fresh app's own first view.
    fn on_today() -> Self {
        let mut t = Self::new();
        t.app.show_view(View::Today);
        t
    }

    /// `days` after today, as quick add writes it.
    fn day(&self, days: u64) -> String {
        (self.app.planner.today() + chrono::Days::new(days)).to_string()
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

    /// Adds a task with quick add, the line exactly as given (what `a`
    /// filled in cleared first).
    fn add(&mut self, line: &str) -> &mut Self {
        self.keys("a").ctrl_u().keys(line).key(KeyCode::Enter)
    }

    /// `a`, keeping what it fills in, then `text`.
    fn add_here(&mut self, text: &str) -> &mut Self {
        self.keys("a")
            .key(KeyCode::Home)
            .keys(text)
            .key(KeyCode::Enter)
    }

    /// A command by name, from the palette (`/`): for those with no key.
    fn command(&mut self, name: &str) -> &mut Self {
        self.keys(":").keys(name).key(KeyCode::Enter)
    }

    fn ctrl_u(&mut self) -> &mut Self {
        self.app
            .handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        self
    }

    /// Selects the first row containing `text`: in the view shown, or,
    /// from the Inbox or Projects, in Projects (projects' tasks), the
    /// Overview, or the days (those with a day and no project).
    fn select(&mut self, text: &str) -> &mut Self {
        let find = |t: &Self| {
            (0..t.app.cursor.rows.len()).find(|&i| line_text(&t.app.list_line(i)).contains(text))
        };
        // The week and the month: a task in a day's column, by its title.
        let in_columns = |t: &mut Self| {
            let found = t
                .app
                .cursor
                .columns
                .iter()
                .enumerate()
                .find_map(|(day, column)| {
                    column
                        .iter()
                        .position(|row| match row {
                            Row::Task(id) => t
                                .app
                                .planner
                                .task(*id)
                                .is_some_and(|x| x.title.contains(text)),
                            _ => false,
                        })
                        .map(|i| (day, i))
                });
            found.map(|(day, i)| {
                t.app.cursor.week_day = day;
                i
            })
        };
        let index = match find(self) {
            Some(index) => index,
            None if matches!(self.app.cursor.view, View::Projects | View::INBOX) => [
                View::Projects,
                View::Overview,
                View::Today,
                View::Tomorrow,
                View::Week,
                View::Month,
            ]
            .into_iter()
            .find_map(|view| {
                self.app.show_view(view);
                find(self).or_else(|| in_columns(self))
            })
            .unwrap_or_else(|| panic!("no row with {text:?} in\n{}", self.screen())),
            None => in_columns(self)
                .unwrap_or_else(|| panic!("no row with {text:?} in\n{}", self.screen())),
        };
        self.app.cursor.select_at(index);
        self
    }

    fn screen(&self) -> String {
        self.screen_at(80, 12)
    }

    fn screen_at(&self, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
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
        (0..self.app.cursor.rows.len())
            .map(|i| line_text(&self.app.list_line(i)))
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
    let t = TestApp::on_today();
    let screen = t.screen_at(80, 16);
    assert!(screen.contains("Janner"), "{screen}");
    for view in ["Today", "Tomorrow", "Week", "Month", "Projects"] {
        assert!(screen.contains(view), "{screen}");
    }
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
    // The Inbox has what has no project; Projects the projects alone.
    assert_eq!(t.rows(), ["  [ ] buy milk"]);
    t.app.show_view(View::Projects);
    assert_eq!(
        t.rows(),
        ["● jiary  1 open", "  [ ] write release notes  1h30",]
    );
    // Added from the Inbox, it says where it went.
    assert_eq!(
        t.status(),
        "Added write release notes. It's with no day, in jiary. u undoes."
    );
}

#[test]
fn adding_from_a_project_starts_in_it() {
    let mut t = TestApp::new();
    t.add("first p:\"side project\"").select("first").keys("a");
    let input = t.app.input.as_ref().unwrap();
    assert_eq!(input.text, " p:\"side project\"");
    assert_eq!(input.cursor, 0);
    t.keys("second").key(KeyCode::Enter);
    assert_eq!(t.rows()[0], "● side project  2 open");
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
    assert!(t.app.planner.tasks().is_empty());
    // Fixed, it saves.
    for _ in 0.."someday".len() {
        t.key(KeyCode::Backspace);
    }
    t.keys("2026-12-01").key(KeyCode::Enter);
    assert!(t.app.input.is_none());
    assert_eq!(t.app.planner.tasks().len(), 1);
}

#[test]
fn editing_opens_the_task_as_a_line() {
    let mut t = TestApp::new();
    // A booking ahead: the line leaves out the ones before today.
    let line = format!("plan p:home on:{} every:week", t.day(3));
    t.add(&line).select("plan").keys("e");
    let input = t.app.input.as_ref().unwrap();
    assert_eq!(input.text, line);
    // Clearing a field is deleting its word.
    t.app
        .handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    t.keys("plan the week p:home").key(KeyCode::Enter);
    let task = &t.app.planner.tasks()[0];
    assert_eq!(task.title, "plan the week");
    assert_eq!(task.repeat, None);
    assert!(t.app.planner.bookings().is_empty());
}

#[test]
fn closed_tasks_show_by_default() {
    let dir = std::env::temp_dir().join(format!(
        "janner-app-test-{}-{}",
        std::process::id(),
        TEST_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let db = Db::open_at(&dir.join("janner.db")).unwrap();
    let app = App::new(Planner::new(db).unwrap());
    assert!(app.cursor.show_closed);
    drop(app);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn done_tasks_hide_until_shown_and_undo_brings_them_back() {
    let mut t = TestApp::new();
    t.add("a").add("b").select("a").keys("x");
    assert_eq!(t.status(), "Finished a. u undoes.");
    assert_eq!(t.rows(), ["  [ ] b"]);
    t.keys(".");
    assert_eq!(t.rows(), ["  [ ] b", "  [x] a"]);
    t.keys(".u");
    assert_eq!(
        t.status(),
        "Undid: Finished a. u again for the one before (2 left)."
    );
    assert_eq!(t.rows().len(), 2);
    // And on back, one change at a time, to before there was any.
    t.keys("u");
    assert_eq!(
        t.status(),
        "Undid: Added b. u again for the one before (1 left)."
    );
    t.keys("u");
    assert_eq!(t.status(), "Undid: Added a.");
    assert!(t.rows().is_empty());
    t.keys("u");
    assert_eq!(t.status(), "Nothing to undo.");
    // U puts them back, in the order they were made.
    t.keys("U");
    assert_eq!(t.status(), "Redid: Added a. U again for the next (2 left).");
    t.keys("UU");
    assert_eq!(t.status(), "Redid: Finished a.");
    // a's done again, and closed tasks are hidden (.): b alone.
    assert_eq!(t.rows(), ["  [ ] b"]);
    t.keys("U");
    assert_eq!(t.status(), "Nothing to redo.");
}

#[test]
fn working_marks_doing_and_dropping_toggles_back() {
    let mut t = TestApp::new();
    t.add("a").select("a").keys("w");
    assert_eq!(t.rows()[0], "  [●] a  0m");
    // Stopped, it's still being done.
    t.keys("s");
    assert_eq!(t.rows()[0], "  [~] a");
    t.keys(".-");
    assert_eq!(t.rows()[0], "  [-] a");
    t.keys("-");
    assert_eq!(t.rows()[0], "  [ ] a");
}

#[test]
fn tilde_marks_in_progress_without_working() {
    let mut t = TestApp::new();
    t.add("a").select("a").keys("~");
    assert_eq!(t.rows()[0], "  [~] a");
    assert!(t.app.planner.running().is_none());
    t.keys("~");
    assert_eq!(t.rows()[0], "  [ ] a");
}

#[test]
fn finishing_a_repeating_task_says_when_the_next_is() {
    let mut t = TestApp::new();
    let tomorrow = t.app.planner.today() + chrono::Days::new(1);
    t.add(&format!(
        "water plants on:{} every:day",
        t.app.planner.today()
    ))
    .select("water")
    .keys("x");
    assert_eq!(
        t.status(),
        "Finished water plants. Next: tomorrow. u undoes."
    );
    let next = t.app.planner.tasks()[1].id;
    let days = t
        .app
        .planner
        .bookings_of(next)
        .map(|b| b.day)
        .collect::<Vec<_>>();
    assert_eq!(days, [tomorrow]);
    // Its next one is on tomorrow's list.
    t.keys("4");
    assert!(
        t.rows().iter().any(|r| r.starts_with("  [ ] water plants")),
        "{:?}",
        t.rows()
    );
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
            "● jiary  1 open",
            "  [ ] release  1/2",
            "  └ [x] notes",
            "  └ [ ] tag",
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
    assert_eq!(t.rows()[0], "● Jiary  1 open");

    t.keys("z");
    assert!(t.rows().is_empty());
    assert_eq!(
        t.status(),
        "Archived Jiary; . shows archived projects. u undoes."
    );
    t.keys(".");
    assert_eq!(t.rows()[0], "● Jiary  1 open  archived");
    t.select("Jiary").keys("z");
    assert_eq!(t.rows()[0], "● Jiary  1 open");

    // Deleted, its task goes to the Inbox, not a project.
    t.select("Jiary").keys("d");
    assert!(t.rows().is_empty());
    assert_eq!(t.app.planner.tasks()[0].project_id, None);
    t.keys("u");
    assert_eq!(t.rows()[0], "● Jiary  1 open");
}

#[test]
fn the_cursor_sits_in_the_input_line() {
    let mut t = TestApp::new();
    let area = Rect::new(0, 0, 80, 12);
    assert_eq!(t.app.cursor_position(area), None);
    t.keys("aab");
    // In the box, after the prompt and what's typed; moving it moves it.
    assert_eq!(t.app.cursor_position(area), Some(Position::new(22, 3)));
    t.key(KeyCode::Left);
    assert_eq!(t.app.cursor_position(area), Some(Position::new(21, 3)));
    let screen = t.screen();
    assert!(screen.contains("Add a task"), "{screen}");
    assert!(screen.contains("› ab"), "{screen}");
}

#[test]
fn a_fresh_app_opens_on_the_overview() {
    let dir = std::env::temp_dir().join(format!("janner-app-fresh-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let app = App::new(Planner::new(Db::open_at(&dir.join("janner.db")).unwrap()).unwrap());
    assert_eq!(app.cursor.view, View::Overview);
    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_overview_has_what_needs_a_decision_and_today_only_today() {
    let mut t = TestApp::on_today();
    let yesterday = (t.app.planner.today() - chrono::Days::new(1)).to_string();
    t.add("water plants on:today")
        .add(&format!("pay rent due:{yesterday} p:home"))
        .add("someday");
    t.add(&format!("later on:{}", t.day(9)));
    t.app.show_view(View::Projects);
    t.select("someday").keys("ws");
    t.app.show_view(View::Today);
    assert_eq!(
        t.rows(),
        [
            &format!("Today  {}", t.app.planner.today().format("%a %-d %b")),
            "  [ ] water plants",
        ]
    );
    // What needs a decision elsewhere isn't Today's: the Overview has it.
    let screen = t.screen_at(120, 20);
    assert!(!screen.contains("overdue"), "{screen}");
    // (The ws above opened a focus question; 1 would rate it.)
    t.app.rating = None;
    t.keys("1");
    assert_eq!(
        t.rows(),
        [
            "Overdue",
            "  [ ] pay rent  home · due yesterday",
            "In progress",
            "  [~] someday",
            // Only what's not filed: the two on a day are out of it.
            "Inbox  1 open",
            "  [~] someday",
        ]
    );
    // The groups say it; no count line repeating them over them.
    let screen = t.screen_at(120, 20);
    assert!(!screen.contains("1 overdue ·"), "{screen}");
    // With nothing to decide, that's said.
    let mut fresh = TestApp::on_today();
    fresh.keys("1");
    assert!(
        fresh
            .screen_at(120, 20)
            .contains("Nothing needs a decision."),
        "{}",
        fresh.screen_at(120, 20)
    );
}

#[test]
fn adding_under_a_day_schedules_it_there() {
    let mut t = TestApp::on_today();
    t.keys("a");
    assert_eq!(t.app.input.as_ref().unwrap().text, " on:today");
    t.key(KeyCode::Esc);

    // Under Tomorrow, what's added is for then.
    t.keys("4");
    assert_eq!(t.app.cursor.view, View::Tomorrow);
    assert_eq!(
        t.rows()[0],
        format!(
            "Tomorrow  {}",
            (t.app.planner.today() + chrono::Days::new(1)).format("%a %-d %b")
        )
    );
    t.keys("a");
    assert_eq!(t.app.input.as_ref().unwrap().text, " on:tomorrow");
    t.keys("call mum").key(KeyCode::Enter);
    assert_eq!(t.rows()[1], "  [ ] call mum");
    assert_eq!(t.app.cursor.selected(), Some(1));
}

#[test]
fn headings_arent_picked() {
    let mut t = TestApp::new();
    t.add("a p:home").add("b p:home").add("c p:work");
    // Projects: home, a, b, work, c.
    t.app.show_view(View::Projects);
    t.keys("g");
    assert_eq!(t.app.selected_task().unwrap().title, "a");
    t.keys("j");
    assert_eq!(t.app.selected_task().unwrap().title, "b");
    t.keys("k");
    assert_eq!(t.app.selected_task().unwrap().title, "a");
    t.keys("G");
    assert_eq!(t.app.selected_task().unwrap().title, "c");
    // Past the ends, it stays.
    t.keys("j");
    assert_eq!(t.app.selected_task().unwrap().title, "c");
}

#[test]
fn adding_something_the_view_doesnt_list_says_where_it_went() {
    let mut t = TestApp::on_today();
    t.keys("a")
        .key(KeyCode::Home)
        .keys("tidy up")
        .key(KeyCode::Enter);
    // " on:today" was there: it's listed.
    assert_eq!(t.status(), "Added tidy up. u undoes.");
    t.keys("a").ctrl_u();
    t.keys("someday").key(KeyCode::Enter);
    assert_eq!(t.status(), "Added someday. It's in the Inbox. u undoes.");
    t.keys("a").ctrl_u();
    t.keys("pack on:tomorrow").key(KeyCode::Enter);
    assert_eq!(t.status(), "Added pack. It's for tomorrow. u undoes.");
}

#[test]
fn the_week_is_a_column_a_day() {
    let mut t = TestApp::new();
    let monday = week_start(t.app.planner.today(), 0);
    t.add(&format!("plan on:{monday}"))
        .add(&format!("review on:{}", monday + chrono::Days::new(4)));
    t.keys("5");
    assert_eq!(t.app.cursor.view, View::Week);
    // A task picked in it is on its day; opened fresh, it's on today's.
    t.select("review");
    assert_eq!(t.app.cursor.week_day, 4);
    let mut fresh = TestApp::on_today();
    fresh.keys("5");
    assert_eq!(
        fresh.app.cursor.week_day,
        (fresh.app.planner.today() - monday).num_days() as usize
    );
    assert_eq!(t.app.cursor.columns.len(), 7);
    assert_eq!(t.app.cursor.columns[0].len(), 2);
    assert_eq!(t.app.cursor.columns[4].len(), 2);

    // h and l move between days; a adds on the selected one.
    t.key(KeyCode::Home);
    for _ in 0..4 {
        t.keys("h");
    }
    assert_eq!(t.app.cursor.week_day, 0);
    t.keys("lllljx");
    assert!(t.status().starts_with("Finished review."), "{}", t.status());
    t.keys("a");
    // Said as the box says it: today and tomorrow by name.
    let friday = monday + chrono::Days::new(4);
    let on = match (friday - t.app.planner.today()).num_days() {
        0 => "today".to_string(),
        1 => "tomorrow".to_string(),
        _ => friday.to_string(),
    };
    assert_eq!(t.app.input.as_ref().unwrap().text, format!(" on:{on}"));
    t.key(KeyCode::Esc);

    // ] and [ move by weeks.
    t.keys("]");
    assert!(t.screen().contains("next week"), "{}", t.screen());
    assert_eq!(t.app.cursor.columns[0].len(), 1);
    t.keys("[[");
    assert!(t.screen().contains("last week"), "{}", t.screen());
}

#[test]
fn the_sidebar_picks_what_the_list_shows() {
    let mut t = TestApp::on_today();
    t.add("water plants on:today")
        .add("release p:jiary")
        .add("tidy p:home")
        .add("someday");
    let names = |t: &TestApp| -> Vec<String> {
        t.app
            .cursor
            .sidebar
            .iter()
            .map(|e| format!("{} {}", t.app.planner.view_name(e.view), e.open))
            .collect()
    };
    assert_eq!(
        names(&t),
        [
            "Dailies 0",
            // The one on today is out of the Inbox.
            "Overview 1",
            "Inbox 1",
            "Today 1",
            "Tomorrow 1",
            "Week 1",
            "Month 1",
            // Projects' tasks alone.
            "Projects 2",
            "jiary 1",
            "home 1",
        ]
    );
    // Shift+Tab focuses the sidebar; moving in it shows each entry as it
    // goes.
    t.key(KeyCode::BackTab);
    assert_eq!(t.app.focus, Pane::Sidebar);
    t.keys("jjjj");
    assert_eq!(t.app.cursor.view, View::Projects);
    t.keys("j");
    assert_eq!(t.rows(), ["  [ ] release"]);
    t.keys("G");
    assert_eq!(t.rows(), ["  [ ] tidy"]);
    // a adds in the project shown; Enter goes to its tasks.
    t.keys("a");
    assert_eq!(t.app.input.as_ref().unwrap().text, " p:home");
    t.key(KeyCode::Esc).key(KeyCode::Enter);
    assert_eq!(t.app.focus, Pane::List);
    // A project opens on itself: no task, till j picks one.
    assert!(t.app.selected_task().is_none());
    t.keys("j");
    assert_eq!(t.app.selected_task().unwrap().title, "tidy");
    // In a project's list, a adds there too; Backspace goes back.
    t.keys("a");
    assert_eq!(t.app.input.as_ref().unwrap().text, " p:home");
    t.key(KeyCode::Esc).key(KeyCode::Backspace);
    assert_eq!(t.app.focus, Pane::Sidebar);
    // Ctrl+l and Ctrl+h move between the panes, as in Neovim.
    let ctrl = |t: &mut TestApp, c| {
        t.app
            .handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
    };
    ctrl(&mut t, 'l');
    assert_eq!(t.app.focus, Pane::List);
    ctrl(&mut t, 'h');
    assert_eq!(t.app.focus, Pane::Sidebar);
    // The number keys still jump to the fixed views; 2 is the Inbox,
    // the tasks not filed yet: no project, no day.
    t.keys("2");
    assert_eq!(t.app.cursor.view, View::INBOX);
    assert_eq!(t.rows(), ["  [ ] someday"]);
    // Projects has the projects alone; the one on a day with no project
    // is in the Overview, under No project.
    t.keys("7");
    assert!(
        !t.rows().iter().any(|r| r.contains("water")),
        "{:?}",
        t.rows()
    );
    // On a day, it's filed by it: its day shows it, project or not.
    t.keys("3");
    assert_eq!(t.app.cursor.view, View::Today);
    assert!(
        t.rows().iter().any(|r| r.contains("water plants")),
        "{:?}",
        t.rows()
    );
}

#[test]
fn the_sidebar_renames_archives_and_deletes_projects() {
    let mut t = TestApp::new();
    t.add("a p:jiary").add("b p:home");
    t.key(KeyCode::BackTab).keys("3jjjjj");
    assert_eq!(t.app.planner.view_name(t.app.cursor.view), "jiary");
    // Task keys do nothing from here.
    t.keys("x");
    assert!(t.app.planner.tasks().iter().all(|t| !t.status.is_closed()));
    t.keys("e").ctrl_u().keys("Jiary").key(KeyCode::Enter);
    assert_eq!(t.app.planner.view_name(t.app.cursor.view), "Jiary");
    t.keys("z");
    assert_eq!(
        t.status(),
        "Archived Jiary; . shows archived projects. u undoes."
    );
    // Gone from the sidebar, it gives way to what's in its place.
    assert_eq!(t.app.planner.view_name(t.app.cursor.view), "home");
    t.keys("u").keys("k");
    assert_eq!(t.app.planner.view_name(t.app.cursor.view), "Jiary");
    t.keys("d");
    assert!(
        t.status().starts_with("Deleted project Jiary"),
        "{}",
        t.status()
    );
    assert!(
        t.app
            .cursor
            .sidebar
            .iter()
            .all(|e| t.app.planner.view_name(e.view) != "Jiary")
    );
}

#[test]
fn switching_views_keeps_the_task() {
    let mut t = TestApp::on_today();
    t.add("water plants on:today p:home");
    t.select("water");
    t.keys("7");
    assert_eq!(t.app.cursor.view, View::Projects);
    assert_eq!(t.app.selected_task().unwrap().title, "water plants");
    // Through a view that doesn't list it, and back.
    t.keys("4");
    t.keys("3");
    assert_eq!(t.app.selected_task().unwrap().title, "water plants");
}

#[test]
fn n_writes_a_note() {
    let mut t = TestApp::new();
    t.add("call the bank").select("call").keys("n");
    assert_eq!(t.app.input.as_ref().unwrap().text, "");
    t.keys("ask about the fee").key(KeyCode::Enter);
    assert_eq!(t.status(), "Noted on call the bank. u undoes.");
    // n again writes another, starting empty.
    t.keys("n");
    assert_eq!(t.app.input.as_ref().unwrap().text, "");
    t.keys("they said Monday").key(KeyCode::Enter);
    let notes = t
        .app
        .planner
        .notes()
        .iter()
        .map(|n| n.text.as_str())
        .collect::<Vec<_>>();
    assert_eq!(notes, ["ask about the fee", "they said Monday"]);
    // Under today, each beside its time.
    let wide = t.screen_at(120, 24);
    assert!(wide.contains("Notes  2"), "{wide}");
    assert!(wide.contains("Today"), "{wide}");
    let time = t.app.planner.notes()[0]
        .created_at
        .with_timezone(&Local)
        .format("%H:%M");
    assert!(
        wide.contains(&format!("{time}  ask about the fee")),
        "{wide}"
    );
}

#[test]
fn the_details_show_the_selected_task_on_a_wide_screen() {
    let mut t = TestApp::new();
    t.add("release p:jiary due:tomorrow est:2h")
        .select("release")
        .keys("A")
        .keys("changelog")
        .key(KeyCode::Enter);
    t.select("release")
        .keys("n")
        .keys("mention the week")
        .key(KeyCode::Enter);
    let wide = t.screen_at(120, 24);
    assert!(wide.contains("Details"), "{wide}");
    assert!(wide.contains("project   jiary"), "{wide}");
    assert!(wide.contains("due       tomorrow"), "{wide}");
    assert!(wide.contains("Subtasks  0/1"), "{wide}");
    assert!(wide.contains("mention the week"), "{wide}");
    // From the sidebar, a summary of the view.
    t.key(KeyCode::BackTab);
    let wide = t.screen_at(120, 20);
    assert!(wide.contains("1 task open"), "{wide}");
    assert!(wide.contains("2h estimated, for 1 of them"), "{wide}");
    // Narrow, the list gets their room.
    assert!(!t.screen().contains("Details"), "{}", t.screen());
}

#[test]
fn the_palette_runs_commands_by_name() {
    let mut t = TestApp::on_today();
    t.keys(":");
    assert!(
        t.screen_at(80, 24).contains("53 commands"),
        "{}",
        t.screen_at(80, 24)
    );
    assert!(t.app.cursor_position(Rect::new(0, 0, 80, 24)).is_some());
    t.keys("proj").key(KeyCode::Enter);
    assert_eq!(t.app.cursor.view, View::Projects);
    assert!(t.app.overlay.is_none());
    // Esc closes it without running anything.
    t.keys(":up").key(KeyCode::Esc);
    assert_eq!(t.app.cursor.view, View::Projects);
    assert!(t.app.overlay.is_none());
    // Backspace on the bare : closes it too.
    t.keys(":").key(KeyCode::Backspace);
    assert!(t.app.overlay.is_none());
}

#[test]
fn help_shows_every_key_and_any_key_closes_it() {
    let mut t = TestApp::on_today();
    t.keys("?");
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| t.app.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    let screen = (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(screen.contains("Keys"), "{screen}");
    assert!(screen.contains("command palette"), "{screen}");
    // The key that closes it does nothing else.
    t.keys("q");
    assert!(t.app.overlay.is_none());
    assert_eq!(t.app.cursor.view, View::Today);
}

#[test]
fn pomodoros_are_set_by_a_line_and_show_on_the_strip() {
    let mut t = TestApp::new();
    t.add("write notes");
    t.command("pomodoro");
    // The line opens on what's set.
    assert_eq!(t.app.input.as_ref().unwrap().text, "off 25/5");
    t.ctrl_u().keys("sometimes").key(KeyCode::Enter);
    // A mistake keeps it open.
    assert!(t.app.input.is_some());
    t.ctrl_u().keys("soft 50/10").key(KeyCode::Enter);
    assert!(t.app.input.is_none());
    assert_eq!(t.status(), "Pomodoros soft: 50m work, 10m break.");
    t.select("write").keys("w");
    let strip = t.app.strip_line().to_string();
    // An empty bar, the time left, what it is.
    assert!(
        strip.contains("▱▱▱▱▱▱▱▱ 49:5") || strip.contains("▱▱▱▱▱▱▱▱ 50:00"),
        "{strip}"
    );
    assert!(strip.ends_with(" left"), "{strip}");
}

#[test]
fn w_works_switches_and_stops() {
    let mut t = TestApp::new();
    t.add("write notes").add("review");
    assert!(t.app.strip_line().to_string().contains("Not working."));
    t.select("write").keys("w");
    assert_eq!(t.status(), "Working on write notes. u undoes.");
    let strip = t.app.strip_line().to_string();
    assert!(strip.contains("● 00:00:0"), "{strip}");
    assert!(strip.contains("write notes"), "{strip}");
    // w on another task switches; the one ended gets the focus question.
    t.select("review").keys("w");
    assert_eq!(
        t.app.planner.running().unwrap().task_id,
        t.app.planner.tasks().get(1).map(|t| t.id)
    );
    assert!(
        t.app
            .strip_line()
            .to_string()
            .contains("How focused was write notes?")
    );
    // 1–5 rate it rather than pick a view, then pick views again.
    t.keys("4");
    assert_eq!(t.status(), "Rated your focus: good. u undoes.");
    assert_eq!(t.app.cursor.view, View::INBOX);
    assert_eq!(t.app.planner.sessions()[0].focus, Some(4));
    // w on the task that runs stops it.
    t.keys("w");
    assert!(t.app.planner.running().is_none());
    t.app.rating.as_mut().unwrap().until = Instant::now();
    t.keys("3");
    assert_eq!(t.app.cursor.view, View::Today);
}

#[test]
fn a_rating_undoes_with_what_ended_the_work() {
    let mut t = TestApp::new();
    t.add("a").select("a").keys("w").keys("s").keys("2");
    t.keys("u");
    let running = t.app.planner.running().unwrap();
    assert_eq!(running.focus, None);
    assert_eq!(t.app.planner.sessions().len(), 1);
}

#[test]
fn capital_w_works_on_something_new() {
    let mut t = TestApp::on_today();
    t.keys("W");
    assert_eq!(t.app.input.as_ref().unwrap().text, " on:today");
    t.ctrl_u()
        .keys("fix the printer p:home @admin")
        .key(KeyCode::Enter);
    assert!(
        t.status().starts_with("Working on fix the printer."),
        "{}",
        t.status()
    );
    let task = &t.app.planner.tasks()[0];
    assert_eq!(task.activity.as_deref(), Some("admin"));
    assert_eq!(
        t.app.planner.running().unwrap().activity.as_deref(),
        Some("admin")
    );
    // One undo takes the task and its session.
    t.keys("u");
    assert!(t.app.planner.tasks().is_empty());
    assert!(t.app.planner.sessions().is_empty());
}

#[test]
fn detours_and_back() {
    let mut t = TestApp::new();
    t.add("deep work").select("deep").keys("w");
    t.keys("i");
    assert_eq!(
        t.status(),
        "Interruption. r goes back to deep work. u undoes."
    );
    // The work it ended asks about focus first.
    assert!(t.app.strip_line().to_string().contains("deep work?"));
    t.app.rating = None;
    let strip = t.app.strip_line().to_string();
    assert!(
        strip.contains("Interruption · r goes back to deep work"),
        "{strip}"
    );
    // An interruption or a break isn't focused work: no question when
    // it ends.
    t.keys("b");
    assert!(t.app.rating.is_none());
    t.keys("r");
    assert_eq!(t.status(), "Back to deep work. u undoes.");
    assert!(t.app.rating.is_none());
    t.keys("r");
    assert_eq!(t.status(), "Already working on deep work.");
}

#[test]
fn done_stops_the_work_and_time_is_kept() {
    let mut t = TestApp::new();
    t.add("a est:1h").select("a").keys("w");
    assert_eq!(t.rows()[0], "  [●] a  0m/1h");
    t.keys("x");
    assert!(t.app.planner.running().is_none());
    assert!(t.app.rating.is_some());
    t.keys(".").select("a").keys("d");
    assert_eq!(t.status(), "a has time tracked on it; drop it (-) instead.");
}

#[test]
fn a_projects_line_sets_its_activity() {
    let mut t = TestApp::new();
    t.add("a p:janner");
    t.select("janner").keys("e");
    assert_eq!(t.app.input.as_ref().unwrap().text, "janner");
    t.keys(" @programming").key(KeyCode::Enter);
    assert_eq!(
        t.app.planner.projects()[0].activity.as_deref(),
        Some("programming")
    );
    t.select("janner").keys("e");
    assert_eq!(t.app.input.as_ref().unwrap().text, "janner @programming");
    t.key(KeyCode::Esc);
    t.select("[ ] a").keys("w");
    assert_eq!(
        t.app.planner.running().unwrap().activity.as_deref(),
        Some("programming")
    );
}

#[test]
fn tab_completes_activities_used_before() {
    let mut t = TestApp::new();
    t.add("a @writing")
        .add("b @\"deep work\"")
        .add("c @Reading");
    t.keys("a").ctrl_u().keys("notes @wr").key(KeyCode::Tab);
    assert_eq!(t.app.input.as_ref().unwrap().text, "notes @writing");
    // The only match stays.
    t.key(KeyCode::Tab);
    assert_eq!(t.app.input.as_ref().unwrap().text, "notes @writing");
    // Those that start with it come first, then those that contain it.
    t.ctrl_u().keys("@r").key(KeyCode::Tab);
    assert_eq!(t.app.input.as_ref().unwrap().text, "@Reading");
    t.key(KeyCode::Tab);
    assert_eq!(t.app.input.as_ref().unwrap().text, "@\"deep work\"");
    t.ctrl_u().keys("@").key(KeyCode::Tab);
    // The most recent first.
    assert_eq!(t.app.input.as_ref().unwrap().text, "@Reading");
    t.key(KeyCode::Tab);
    assert_eq!(t.app.input.as_ref().unwrap().text, "@\"deep work\"");
    assert_eq!(t.app.input.as_ref().unwrap().cursor, 12);
    // Typing starts over from what's there.
    t.keys(" x @de").key(KeyCode::Tab);
    assert_eq!(
        t.app.input.as_ref().unwrap().text,
        "@\"deep work\" x @\"deep work\""
    );
    t.ctrl_u().keys("@zz").key(KeyCode::Tab);
    assert_eq!(t.status(), "No activity used yet matches @zz.");
    assert_eq!(t.app.input.as_ref().unwrap().text, "@zz");
}

#[test]
fn the_details_edit_a_tasks_fields() {
    let mut t = TestApp::new();
    t.add("release p:jiary est:2h @writing").select("release");
    // Tab goes on from the list to the details; Esc comes back.
    t.key(KeyCode::Tab);
    assert_eq!(t.app.focus, Pane::Details);
    t.key(KeyCode::Esc);
    assert_eq!(t.app.focus, Pane::List);
    let ctrl = |t: &mut TestApp, c| {
        t.app
            .handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
    };
    ctrl(&mut t, 'l');
    assert_eq!(t.app.focus, Pane::Details);
    assert_eq!(t.app.selected_item(), Some(Item::Field(Field::Title)));

    // j past the description and to due, e opens it alone.
    t.keys("jjjje");
    let input = t.app.input.as_ref().unwrap();
    assert_eq!(
        (input.purpose.title(), input.text.as_str()),
        ("Due date".to_string(), "")
    );
    t.keys("fri").key(KeyCode::Enter);
    assert_eq!(t.status(), "Saved release. u undoes.");
    assert!(t.app.planner.tasks()[0].due.is_some());
    // The rest is as it was.
    assert_eq!(t.app.planner.tasks()[0].estimate_minutes, Some(120));
    assert_eq!(
        t.app.planner.tasks()[0].activity.as_deref(),
        Some("writing")
    );
    // Empty clears; a mistake keeps the line open.
    t.keys("j").key(KeyCode::Enter);
    assert_eq!(t.app.input.as_ref().unwrap().text, "2h");
    t.ctrl_u().keys("lots").key(KeyCode::Enter);
    assert!(
        t.status().starts_with("lots isn't an estimate"),
        "{}",
        t.status()
    );
    t.ctrl_u().key(KeyCode::Enter);
    assert_eq!(t.app.planner.tasks()[0].estimate_minutes, None);

    // The activity completes whole, without its @.
    t.keys("jj").keys("e");
    assert_eq!(t.app.input.as_ref().unwrap().text, "writing");
    t.ctrl_u().keys("wr").key(KeyCode::Tab).key(KeyCode::Enter);
    assert_eq!(
        t.app.planner.tasks()[0].activity.as_deref(),
        Some("writing")
    );
    t.keys("e")
        .ctrl_u()
        .keys("@\"deep work\"")
        .key(KeyCode::Enter);
    assert_eq!(
        t.app.planner.tasks()[0].activity.as_deref(),
        Some("deep work")
    );

    // Notes come after the fields: n writes one, and it's selected.
    t.keys("n").keys("tag it").key(KeyCode::Enter);
    let note = t.app.planner.notes()[0].id;
    assert_eq!(t.app.selected_item(), Some(Item::Note(note)));
    t.keys("g").keys("G");
    assert_eq!(t.app.selected_item(), Some(Item::Note(note)));
    // e rewrites it; empty deletes it.
    t.keys("e");
    assert_eq!(t.app.input.as_ref().unwrap().text, "tag it");
    t.ctrl_u().keys("tag v1").key(KeyCode::Enter);
    assert_eq!(t.app.planner.notes()[0].text, "tag v1");
    t.keys("e").ctrl_u().key(KeyCode::Enter);
    assert_eq!(t.status(), "Deleted the note. u undoes.");
    assert!(t.app.planner.notes().is_empty());
    t.keys("u");
    assert_eq!(t.app.planner.notes()[0].text, "tag v1");
    // Task keys still work here.
    t.keys("x");
    assert!(t.app.planner.tasks()[0].status.is_closed());
}

#[test]
fn a_subtask_shows_its_tasks_project_and_has_no_repeat() {
    let mut t = TestApp::new();
    t.add("release p:jiary")
        .select("release")
        .keys("A")
        .keys("notes")
        .key(KeyCode::Enter);
    let sub = t.app.selected_task().unwrap();
    let sub = sub.clone();
    let fields = details::fields(&sub);
    assert!(!fields.contains(&Field::Repeat));
    // Its task, the parent, then its project: its task's.
    assert_eq!(fields[1..3], [Field::Parent, Field::Project]);
    assert_eq!(fields.len(), 7);
    assert_eq!(
        t.app.planner.field_value(&sub, Field::Project).as_deref(),
        Some("jiary")
    );
    // Opened, it goes to the project, on the subtask; nothing to edit.
    t.app.show_view(View::Today);
    assert!(t.app.cursor.go_to(&t.app.planner, sub.id));
    t.key(KeyCode::Tab);
    for _ in 0..10 {
        if t.app.selected_item() == Some(Item::Field(Field::Project)) {
            break;
        }
        t.keys("j");
    }
    t.keys("e");
    assert!(t.app.input.is_none());
    assert!(matches!(t.app.cursor.view, View::Project(Some(_))));
    assert_eq!(t.app.selected_task().map(|t| t.id), Some(sub.id));
}

#[test]
fn hidden_details_cant_be_focused() {
    let mut t = TestApp::new();
    t.add("a").select("a");
    t.screen();
    t.key(KeyCode::Tab);
    assert_eq!(t.app.focus, Pane::Sidebar);
    // Focused, then the screen narrows: back to the list.
    t.screen_at(120, 20);
    t.key(KeyCode::Tab).key(KeyCode::Tab);
    assert_eq!(t.app.focus, Pane::Details);
    t.screen();
    t.keys("j");
    assert_eq!(t.app.focus, Pane::List);
}

#[test]
fn ctrl_d_and_ctrl_u_scroll_the_details() {
    let mut t = TestApp::new();
    t.add("long").select("long");
    for i in 0..30 {
        t.keys("n").keys(&format!("note {i}")).key(KeyCode::Enter);
    }
    let ctrl = |t: &mut TestApp, c| {
        t.app
            .handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
    };
    // The list focused: the top shows, then half a page at a time.
    let top = t.screen_at(120, 24);
    assert!(top.contains("added"), "{top}");
    ctrl(&mut t, 'd');
    ctrl(&mut t, 'd');
    let down = t.screen_at(120, 24);
    assert!(!down.contains("added"), "{down}");
    ctrl(&mut t, 'u');
    ctrl(&mut t, 'u');
    assert!(t.screen_at(120, 24).contains("added"));
    // Newest first; focused, G goes to the oldest and scrolls to it.
    let newest = top.find("note 29");
    assert!(newest.is_some_and(|at| top.find("note 28").is_none_or(|next| at < next)));
    t.key(KeyCode::Tab).keys("G");
    let last = t.screen_at(120, 24);
    assert!(last.contains("note 0"), "{last}");
}

#[test]
fn the_focus_view_shows_the_session_alone() {
    let mut t = TestApp::new();
    // Nothing running: nothing to show.
    t.keys("f");
    assert!(!t.app.focus_shown());
    assert_eq!(
        t.status(),
        "Nothing is being worked on: w works on the selected task."
    );
    t.add("write the release notes p:janner est:2h @writing")
        .add("other")
        .select("[ ] write")
        .keys("w");
    t.keys("n").keys("asked about the date").key(KeyCode::Enter);
    t.select("other").keys("f");
    let screen = t.screen_at(120, 30);
    assert!(screen.contains("Focus"), "{screen}");
    assert!(screen.contains("janner · writing"), "{screen}");
    assert!(screen.contains("███"), "{screen}");
    assert!(screen.contains("0m of 2h"), "{screen}");
    assert!(screen.contains("asked about the date"), "{screen}");
    // Janner behind it is dimmed.
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    terminal.draw(|frame| t.app.draw(frame)).unwrap();
    let corner = &terminal.backend().buffer()[(0, 2)];
    assert_eq!(corner.fg, ratatui::style::Color::DarkGray);

    // Its keys are the session's, on the task being worked on (not the
    // one selected): n notes it, x finishes it.
    t.keys("n").keys("second").key(KeyCode::Enter);
    let write = t.app.planner.tasks()[0].id;
    assert!(
        t.app
            .planner
            .notes()
            .iter()
            .all(|n| n.task_id() == Some(write))
    );
    // List keys do nothing here.
    t.keys("jd");
    assert_eq!(t.app.planner.tasks().len(), 2);
    t.keys("x");
    assert!(t.app.planner.tasks()[0].status.is_closed());
    assert!(t.app.planner.running().is_none());
    // The rating shows in the panel.
    assert!(t.screen_at(120, 30).contains("How focused was"));
    t.keys("4");
    assert_eq!(t.app.planner.sessions()[0].focus, Some(4));
    // Rated, with nothing running, it has closed by itself.
    assert!(!t.app.focus_shown());
    assert!(!t.screen_at(120, 30).contains("Focus "));
}

#[test]
fn the_focus_view_closes_when_the_session_stops() {
    let mut t = TestApp::new();
    t.add("a").select("[ ] a").keys("w").keys("f");
    assert!(t.app.focus_shown());
    // A detour is still a session: it stays.
    t.keys("b");
    t.app.rating = None;
    assert!(t.app.focus_shown());
    t.keys("r");
    t.app.rating = None;
    // Stopped: the focus question shows in it, then it's gone, unrated.
    t.keys("s");
    assert!(t.app.focus_shown());
    t.app.rating.as_mut().unwrap().until = Instant::now();
    assert!(!t.app.focus_shown());
    t.keys("j");
    assert!(!t.app.focus_view);
    // Opened again only by f, with something running.
    t.keys("w");
    assert!(!t.app.focus_shown());
}

#[test]
fn the_input_box_says_whats_wrong_in_it() {
    let mut t = TestApp::new();
    t.keys("a")
        .ctrl_u()
        .keys("pay rent due:someday")
        .key(KeyCode::Enter);
    let screen = t.screen_at(100, 24);
    assert!(screen.contains("› pay rent due:someday"), "{screen}");
    assert!(screen.contains("someday isn't a date"), "{screen}");
    // The status line at the bottom is empty while the box is open.
    assert_eq!(screen.split('\n').next_back(), Some(""));
}

#[test]
fn new_tasks_go_to_the_inbox() {
    let mut t = TestApp::new();
    t.add("an idea").add("tidy p:home");
    let inbox = t.app.cursor.sidebar[2];
    assert_eq!((inbox.view, inbox.open), (View::INBOX, 1));
    t.keys("2");
    assert_eq!(t.rows(), ["  [ ] an idea"]);
    // Given a project, it leaves.
    t.select("an idea")
        .keys("e")
        .keys(" p:home")
        .key(KeyCode::Enter);
    assert!(t.rows().is_empty());
    assert_eq!(t.app.cursor.sidebar[1].open, 0);
}

#[test]
fn t_and_capital_t_schedule_and_unschedule() {
    let mut t = TestApp::new();
    let tomorrow = t.app.planner.today() + chrono::Days::new(1);
    let days = |t: &TestApp| {
        t.app
            .planner
            .bookings()
            .iter()
            .map(|b| b.day)
            .collect::<Vec<_>>()
    };
    t.add("an idea").select("an idea").keys("t");
    assert_eq!(t.status(), "an idea is booked for today. u undoes.");
    assert_eq!(days(&t), [t.app.planner.today()]);
    // Booked, it left the Inbox: picked again where it is now.
    t.select("an idea");
    // T books tomorrow too: a task can be booked for many days.
    t.command("schedule-tomorrow");
    assert_eq!(days(&t), [t.app.planner.today(), tomorrow]);
    // Again, it takes that day off.
    t.command("schedule-tomorrow");
    assert_eq!(
        t.status(),
        "an idea isn't booked for tomorrow any more. u undoes."
    );
    assert_eq!(days(&t), [t.app.planner.today()]);
}

#[test]
fn p_moves_a_task_to_a_project() {
    let mut t = TestApp::new();
    t.add("tidy p:home").add("an idea");
    t.keys("2").select("an idea").keys("p");
    let screen = t.screen_at(100, 30);
    assert!(screen.contains("Move to"), "{screen}");
    assert!(screen.contains("Inbox  (here now)"), "{screen}");
    // Fuzzy: hm finds home.
    t.keys("hm").key(KeyCode::Enter);
    assert_eq!(t.status(), "Moved an idea to home. u undoes.");
    assert!(t.app.overlay.is_none());
    // Out of the Inbox, which is now empty.
    assert!(t.rows().is_empty());
    // A name no project has makes one.
    t.keys("7")
        .select("an idea")
        .keys("p")
        .keys("garden")
        .key(KeyCode::Enter);
    assert_eq!(
        t.status(),
        "Moved an idea to garden, a new project. u undoes."
    );
    assert!(t.app.planner.projects().iter().any(|p| p.name == "garden"));
    // And back to the Inbox.
    t.select("an idea")
        .keys("p")
        .keys("inb")
        .key(KeyCode::Enter);
    assert_eq!(t.app.planner.tasks()[1].project_id, None);
    // Esc closes it, moving nothing.
    t.select("tidy").keys("p").key(KeyCode::Esc);
    assert!(t.app.overlay.is_none());
}

#[test]
fn a_subtask_moves_with_its_task() {
    let mut t = TestApp::new();
    t.add("release")
        .select("release")
        .keys("A")
        .keys("notes")
        .key(KeyCode::Enter);
    t.keys("p");
    assert!(
        t.status().starts_with("A subtask is in its task's project"),
        "{}",
        t.status()
    );
}

#[test]
fn the_focus_view_shows_every_rating_choice() {
    let mut t = TestApp::new();
    t.add("write the release notes")
        .select("[ ] write")
        .keys("w")
        .keys("f")
        .keys("s");
    for (width, height) in [(130, 30), (80, 24), (60, 20)] {
        let screen = t.screen_at(width, height);
        // Below the strip, in the panel.
        let panel = screen.lines().skip(1).collect::<Vec<_>>().join("\n");
        for choice in ["1 bad", "2 poor", "3 ok", "4 good", "5 great"] {
            assert!(
                panel.contains(choice),
                "{width}x{height}: {choice}\n{screen}"
            );
        }
    }
}

/// A left click at (`x`, `y`) on a 120×30 screen, drawn first so the
/// click finds what's there.
fn click(t: &mut TestApp, x: u16, y: u16, at: Instant) {
    t.screen_at(120, 30);
    let mouse = crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    };
    t.app.handle_mouse(mouse, at);
}

fn wheel(t: &mut TestApp, x: u16, y: u16, down: bool) {
    t.screen_at(120, 30);
    let kind = match down {
        true => crossterm::event::MouseEventKind::ScrollDown,
        false => crossterm::event::MouseEventKind::ScrollUp,
    };
    let mouse = crossterm::event::MouseEvent {
        kind,
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    };
    t.app.handle_mouse(mouse, Instant::now());
}

/// Where `text` first shows on a 120×30 screen, as (x, y).
fn find(t: &TestApp, text: &str) -> (u16, u16) {
    let screen = t.screen_at(120, 30);
    for (y, line) in screen.lines().enumerate() {
        if let Some(at) = line.find(text) {
            return (line[..at].chars().count() as u16, y as u16);
        }
    }
    panic!("no {text:?} in\n{screen}");
}

#[test]
fn a_click_selects_and_a_double_click_opens() {
    let mut t = TestApp::new();
    t.add("first").add("second p:home").keys("2");
    let now = Instant::now();
    // The sidebar: a click shows its entry, focused.
    let (x, y) = find(&t, "home");
    click(&mut t, x, y, now);
    assert_eq!(t.app.focus, Pane::Sidebar);
    assert_eq!(t.app.planner.view_name(t.app.cursor.view), "home");
    // The list: a click selects the row; twice quickly, it opens.
    t.keys("2");
    let (x, y) = find(&t, "[ ] first");
    click(&mut t, x, y, now);
    assert_eq!(t.app.focus, Pane::List);
    assert_eq!(t.app.selected_task().unwrap().title, "first");
    click(&mut t, x, y, now + Duration::from_millis(200));
    assert_eq!(t.app.input.as_ref().unwrap().text, "first");
    // While the box is open, the mouse does nothing.
    click(&mut t, 2, 2, now + Duration::from_secs(1));
    assert!(t.app.input.is_some());
    t.key(KeyCode::Esc);
    // Slow clicks are two clicks.
    click(&mut t, x, y, now + Duration::from_secs(2));
    click(&mut t, x, y, now + Duration::from_secs(3));
    assert!(t.app.input.is_none());

    // The details (every field shows once they're focused): a click
    // picks a field, a double click edits it.
    t.key(KeyCode::Tab);
    let (x, y) = find(&t, "est ");
    click(&mut t, x, y, now + Duration::from_secs(4));
    assert_eq!(t.app.focus, Pane::Details);
    assert_eq!(t.app.selected_item(), Some(Item::Field(Field::Estimate)));
    click(&mut t, x, y, now + Duration::from_millis(4100));
    assert_eq!(t.app.input.as_ref().unwrap().purpose.title(), "Estimate");
}

#[test]
fn the_wheel_moves_through_what_its_over() {
    let mut t = TestApp::new();
    t.add("a").add("b").add("c");
    let (x, y) = find(&t, "[ ] a");
    t.select("[ ] a");
    wheel(&mut t, x, y, true);
    assert_eq!(t.app.selected_task().unwrap().title, "b");
    wheel(&mut t, x, y, false);
    assert_eq!(t.app.selected_task().unwrap().title, "a");
    // Over the sidebar, it moves through the entries (focus stays).
    let (x, y) = find(&t, "Tomorrow");
    wheel(&mut t, x, y, true);
    assert_eq!(t.app.focus, Pane::List);
    assert_eq!(t.app.cursor.view, View::Today);
}

#[test]
fn clicking_the_strip_opens_the_focus_view() {
    let mut t = TestApp::new();
    t.add("a").select("[ ] a");
    click(&mut t, 3, 0, Instant::now());
    assert!(!t.app.focus_view);
    t.keys("w");
    click(&mut t, 3, 0, Instant::now());
    assert!(t.app.focus_view);
}

fn mouse(t: &mut TestApp, kind: crossterm::event::MouseEventKind, x: u16, y: u16) {
    t.screen_at(120, 30);
    let event = crossterm::event::MouseEvent {
        kind,
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    };
    t.app.handle_mouse(event, Instant::now());
}

#[test]
fn the_angle_brackets_move_the_focused_panes_divider() {
    let mut t = TestApp::new();
    let widths = |t: &TestApp| {
        (
            t.app.settings.sidebar_percent,
            t.app.settings.details_percent,
        )
    };
    assert_eq!(widths(&t), (20, 30));
    // From the list: its right divider, so > narrows the details.
    t.keys(">");
    assert_eq!(widths(&t), (20, 28));
    t.keys("<<");
    assert_eq!(widths(&t), (20, 32));
    // From the sidebar: its own.
    t.key(KeyCode::BackTab).keys(">");
    assert_eq!(widths(&t), (22, 32));
    // Within limits.
    for _ in 0..30 {
        t.keys("<");
    }
    assert_eq!(widths(&t).0, 10);
}

#[test]
fn dragging_a_border_resizes_and_is_remembered() {
    use crossterm::event::{MouseButton, MouseEventKind};
    let dir = std::env::temp_dir().join(format!("janner-settings-app-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.conf");
    let _ = std::fs::remove_file(&path);
    let mut t = TestApp::new();
    t.app.use_settings(path.clone());
    // On 120 columns the sidebar is 24 wide: its border is column 23.
    mouse(&mut t, MouseEventKind::Down(MouseButton::Left), 23, 5);
    mouse(&mut t, MouseEventKind::Drag(MouseButton::Left), 35, 5);
    mouse(&mut t, MouseEventKind::Up(MouseButton::Left), 35, 5);
    assert_eq!(t.app.settings.sidebar_percent, 30);
    // A drag without a border under it does nothing.
    mouse(&mut t, MouseEventKind::Drag(MouseButton::Left), 50, 5);
    assert_eq!(t.app.settings.sidebar_percent, 30);
    // Kept for next time.
    assert_eq!(
        janner_core::settings::Settings::load(&path)
            .unwrap()
            .sidebar_percent,
        30
    );
    let mut next = TestApp::new();
    next.app.use_settings(path);
    assert_eq!(next.app.settings.sidebar_percent, 30);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_month_is_a_box_a_day() {
    let mut t = TestApp::on_today();
    let today = t.app.planner.today();
    t.add("water plants on:today").add("plan on:today");
    t.keys("6");
    assert_eq!(t.app.cursor.view, View::Month);
    // A whole number of weeks, Monday first, with today's month in it.
    let (first, start, weeks) = janner_core::views::month_grid(today, 0);
    assert_eq!(t.app.cursor.columns.len(), weeks * 7);
    assert_eq!(start, week_start(first, 0));
    // On today's box: its tasks, and a adds there.
    assert_eq!(t.app.cursor.columns[t.app.cursor.week_day].len(), 3);
    // It opened with no day picked; j picks today, then its first task.
    assert!(t.app.cursor.unselected());
    t.keys("jj");
    assert_eq!(t.app.selected_task().unwrap().title, "water plants");
    t.keys("a");
    assert_eq!(t.app.input.as_ref().unwrap().text, " on:today");
    t.key(KeyCode::Esc);
    // j past a day's last task: the same day the week below; k back.
    let day = t.app.cursor.week_day;
    t.keys("j").keys("j");
    if day + 7 < t.app.cursor.columns.len() {
        assert_eq!(
            (t.app.cursor.week_day, t.app.cursor.selected()),
            (day + 7, Some(0))
        );
        t.keys("k");
        assert_eq!(t.app.cursor.week_day, day);
        assert_eq!(t.app.selected_task().unwrap().title, "plan");
    }
    // ] and [: the months after and before, on their first day.
    t.keys("]");
    let (next, start, _) = janner_core::views::month_grid(today, 1);
    assert_eq!(
        start + chrono::Days::new(t.app.cursor.week_day as u64),
        next
    );
    assert!(t.screen_at(120, 30).contains("next month"));
    t.keys("[[");
    assert!(t.screen_at(120, 30).contains("last month"));
    // Every box drawn, its day in its title.
    let screen = t.screen_at(140, 40);
    assert!(screen.contains("Mon") && screen.contains("Sun"), "{screen}");
}

/// 9:00 local `days` before today, for sessions in the past.
fn morning(t: &TestApp, days: u64) -> chrono::DateTime<chrono::Utc> {
    let day = t.app.planner.today() - chrono::Days::new(days);
    day.and_hms_opt(9, 0, 0)
        .unwrap()
        .and_local_timezone(Local)
        .unwrap()
        .with_timezone(&chrono::Utc)
}

#[test]
fn a_booking_with_no_work_that_day_is_missed() {
    let mut t = TestApp::on_today();
    let yesterday = (t.app.planner.today() - chrono::Days::new(1)).to_string();
    let before = (t.app.planner.today() - chrono::Days::new(2)).to_string();
    t.add(&format!("skipped on:{yesterday} 14:00 1h p:work"))
        .add(&format!("partly on:{yesterday} 14:00 1h p:work"))
        .add(&format!("long ago on:{before} p:work"));
    // Some work on one of them, that day: short, not missed.
    let partly = t.app.planner.tasks()[1].id;
    t.app.planner.db.start_work(partly, morning(&t, 1)).unwrap();
    t.app
        .planner
        .db
        .stop(morning(&t, 1) + chrono::TimeDelta::minutes(25))
        .unwrap();
    t.reload();
    // The Overview has what needs a decision.
    t.keys("1");
    let rows = t.rows();
    let missed = rows.iter().position(|r| r.starts_with("Missed")).unwrap();
    // The Missed group: to the next heading.
    let end = rows[missed + 1..]
        .iter()
        .position(|r| !r.starts_with("  "))
        .map_or(rows.len(), |n| missed + 1 + n);
    let group = &rows[missed..end];
    let skipped = "  [ ] skipped  work · missed yesterday".to_string();
    assert!(group.contains(&skipped), "{rows:?}");
    // Worked on, it's being done: not missed.
    assert!(!group.iter().any(|r| r.contains("partly")), "{rows:?}");
    // The details say how each went.
    t.select("partly");
    let wide = t.screen_at(200, 40);
    assert!(wide.contains("short: 25m of 1h"), "{wide}");
    // t books it again (and it leaves Missed); v lets it go.
    t.select("skipped").keys("t");
    assert!(!t.rows().iter().any(|r| r.contains("missed yesterday")));
    // z archives projects alone: on a task, it doesn't let go.
    t.select("long ago").keys("z");
    assert!(t.rows().iter().any(|r| r.starts_with("Missed")));
    t.select("long ago").keys("v");
    assert!(
        t.status()
            .starts_with("Let go of long ago's missed booking."),
        "{}",
        t.status()
    );
    assert!(
        !t.rows().iter().any(|r| r.starts_with("Missed")),
        "{:?}",
        t.rows()
    );
}

#[test]
fn a_task_due_with_too_little_booked_needs_booking() {
    let mut t = TestApp::on_today();
    // Due after tomorrow, whatever today is, so said by its weekday.
    let due = t.app.planner.today() + chrono::Days::new(3);
    t.add(&format!(
        "report due:{due} est:3h on:tomorrow 14:00 1h p:work"
    ))
    .add(&format!("covered due:{due} est:30m on:tomorrow 30m p:work"));
    // The Overview has what needs a decision.
    t.keys("1");
    let rows = t.rows();
    let needs = rows
        .iter()
        .position(|r| r.starts_with("Needs booking"))
        .unwrap();
    assert_eq!(
        rows[needs + 1].split("  ").nth(2),
        Some(format!("work · 2h to book · due {} · 3h", due.format("%a")).as_str()),
        "{rows:?}"
    );
    assert!(!rows[needs..].iter().any(|r| r.contains("covered")));
}

#[test]
fn a_due_time_makes_it_overdue_once_it_passes() {
    let mut t = TestApp::on_today();
    // Booked and in a project, so they're nowhere else in the Overview.
    t.add("past due:today 00:00 p:work est:30m on:today 30m")
        .add("later due:today 23:59 p:work est:30m on:today 30m");
    // Passed: overdue, in the Overview; the other not.
    t.keys("1");
    let rows = t.rows();
    assert_eq!(rows[0], "Overdue");
    assert_eq!(
        rows[1],
        "  [ ] past  work · on today 30m · due today 00:00 · 30m"
    );
    assert!(!rows.iter().any(|r| r.contains("later")), "{rows:?}");
    // Both still today's.
    t.keys("3");
    assert!(
        t.rows()
            .iter()
            .any(|r| r.contains("later  work · 30m · due today 23:59"))
    );
}

#[test]
fn the_days_booked_time_shows_under_its_tasks() {
    // Tomorrow's: Today's opens an hour before now, whenever the test
    // runs; Tomorrow's in the morning.
    let mut t = TestApp::new();
    t.add("review on:tomorrow 9:00 1h")
        .add("write on:tomorrow 14:00 2h")
        .add("tidy on:tomorrow 30m")
        .keys("4");
    let screen = t.screen_at(140, 40);
    assert!(screen.contains("Booked  3h30"), "{screen}");
    // A row a half hour, top to bottom: the hours on theirs, the worked
    // strip (nothing worked yet), filled where booked, the task's name
    // where a booking starts.
    let on_row = |hour: &str, name: &str| {
        [" ", "▶"]
            .iter()
            .any(|mark| screen.contains(&format!("{hour}{mark} █ {name}")))
    };
    assert!(on_row("09", "review"), "{screen}");
    assert!(on_row("14", "write"), "{screen}");
    assert!(screen.contains("+30m untimed"), "{screen}");
    // Timed ones first, in order.
    assert_eq!(t.rows()[1], "  [ ] review  09:00–10:00");
    // The week: each day's timeline under its tasks, its total by it
    // (the next week's, when tomorrow's a Monday).
    t.keys("5");
    let tomorrow = t.app.planner.today() + chrono::Days::new(1);
    if tomorrow.weekday() == chrono::Weekday::Mon {
        t.keys("]");
    }
    let week = t.screen_at(240, 30);
    assert!(week.contains("3h30"), "{week}");
    assert!(week.contains('█'), "{week}");
}

#[test]
fn the_bookings_field_edits_those_ahead() {
    let mut t = TestApp::new();
    t.add("review on:tomorrow 9:00").select("review");
    t.key(KeyCode::Tab).keys("jjj").key(KeyCode::Enter);
    let input = t.app.input.as_ref().unwrap();
    let tomorrow = t.app.planner.today() + chrono::Days::new(1);
    assert_eq!(input.text, format!("{tomorrow} 09:00"));
    t.keys(", fri 1h").key(KeyCode::Enter);
    assert_eq!(t.app.planner.bookings().len(), 2);
    assert_eq!(t.app.planner.bookings()[1].minutes, 60);
    // e on the task writes them on its line.
    t.key(KeyCode::Esc).keys("e");
    assert!(
        t.app
            .input
            .as_ref()
            .unwrap()
            .text
            .contains(&format!("on:{tomorrow} 09:00")),
        "{}",
        t.app.input.as_ref().unwrap().text
    );
}

#[test]
fn the_sidebar_marks_the_view_the_list_shows() {
    let mut t = TestApp::new();
    t.add("a p:home");
    t.keys("3");
    // With the list focused, Today's entry has the bar; no other does.
    let screen = t.screen_at(120, 20);
    let marked = screen
        .lines()
        .filter(|l| l.contains("│ ▌"))
        .collect::<Vec<_>>();
    assert_eq!(marked.len(), 1, "{screen}");
    assert!(marked[0].contains("Today"), "{screen}");
    // It follows the view.
    t.keys("7");
    let screen = t.screen_at(120, 20);
    let marked = screen
        .lines()
        .filter(|l| l.contains("│ ▌"))
        .collect::<Vec<_>>();
    assert!(
        marked.len() == 1 && marked[0].contains("Projects"),
        "{screen}"
    );
}

#[test]
fn the_current_view_is_a_band_in_the_sidebar() {
    let mut t = TestApp::new();
    t.keys("3");
    let mut terminal = Terminal::new(TestBackend::new(120, 20)).unwrap();
    terminal.draw(|frame| t.app.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    // Today's row (the sixth in the sidebar, after the Dailies, a gap,
    // the Overview, the Inbox and a gap), all across: dark grey behind it
    // while the list is focused.
    let row = 7;
    for x in 2..20 {
        assert_eq!(
            buffer[(x, row)].bg,
            ratatui::style::Color::DarkGray,
            "column {x}"
        );
    }
    assert_ne!(buffer[(2, 2)].bg, ratatui::style::Color::DarkGray);
}

/// The picker's slot, as (day, start, minutes).
fn slot(t: &TestApp) -> (chrono::NaiveDate, i64, i64) {
    match &t.app.overlay {
        Some(Overlay::Book(b)) => (b.day, b.start, b.minutes),
        _ => panic!("the picker isn't open"),
    }
}

#[test]
fn o_picks_a_slot_on_the_days_timeline() {
    let mut t = TestApp::new();
    let tomorrow = t.app.planner.today() + chrono::Days::new(1);
    // Tomorrow 9:00–10:00 is taken.
    t.add("standup on:tomorrow 9:00 1h");
    t.add("report est:2h30 due:fri").select("report").keys("o");
    // As long as it still needs, at most two hours.
    assert_eq!(slot(&t).2, 120);
    // To tomorrow, where nothing's passed yet: the first free time that
    // fits is after the standup.
    if slot(&t).0 != tomorrow {
        t.keys("l");
    }
    t.keys("g");
    let (day, start, _) = slot(&t);
    assert_eq!((day, start), (tomorrow, 10 * 60));
    // j k by 15 minutes, J K longer and shorter.
    t.keys("jjK");
    assert_eq!(slot(&t), (tomorrow, 10 * 60 + 30, 105));
    // Over the standup: it says so, and still books.
    for _ in 0..6 {
        t.keys("k");
    }
    let screen = t.screen_at(120, 40);
    assert!(screen.contains("overlaps another booking"), "{screen}");
    t.keys("jjjjjj").key(KeyCode::Enter);
    assert!(t.app.overlay.is_none());
    assert_eq!(
        t.status(),
        "Booked report for tomorrow 10:30–12:15. u undoes."
    );
    let report = t.app.planner.tasks()[1].id;
    let booked = t
        .app
        .planner
        .bookings_of(report)
        .map(|b| b.slot())
        .collect::<Vec<_>>();
    assert_eq!(booked.len(), 1);
    assert_eq!(booked[0].minutes, 105);
    // Esc books nothing.
    t.keys("o").key(KeyCode::Esc);
    assert_eq!(t.app.planner.bookings_of(report).count(), 1);
}

#[test]
fn the_timeline_shows_the_whole_day_from_the_morning() {
    let mut t = TestApp::new();
    // Once out of an 8 to 20 day: one early, one late.
    t.add("swim on:tomorrow 6:30 1h")
        .add("call home on:tomorrow 21:00 30m")
        .keys("4");
    let screen = t.screen_at(120, 40);
    // It opens on the early one, and runs on to the late one.
    assert!(screen.contains("06"), "{screen}");
    assert!(!screen.contains("05"), "{screen}");
    assert!(screen.contains("21  █ call home"), "{screen}");
}

#[test]
fn capital_o_books_the_soonest_free_time_today() {
    let mut t = TestApp::new();
    t.add("a").select("[ ] a").command("book-next");
    let status = t.status();
    // Before the working day's over: booked today; after, it says so.
    match t.app.planner.bookings().first() {
        Some(booking) => {
            assert_eq!(booking.day, t.app.planner.today());
            assert_eq!(booking.minutes, 30);
            assert!(status.starts_with("Booked a for today"), "{status}");
        }
        None => assert!(status.starts_with("No free 30m left today"), "{status}"),
    }
}

#[test]
fn dragging_on_a_timeline_books_the_selected_task() {
    use crossterm::event::{MouseButton, MouseEventKind};
    let mut t = TestApp::new();
    t.add("review on:tomorrow").keys("5");
    // Tomorrow is in this week unless today is Sunday; then next week's.
    let tomorrow = t.app.planner.today() + chrono::Days::new(1);
    if week_start(tomorrow, 0) != week_start(t.app.planner.today(), 0) {
        t.keys("]");
    }
    // On tomorrow's column, its task.
    t.app.cursor.week_day = (tomorrow - week_start(tomorrow, 0)).num_days() as usize;
    t.app.cursor.select_at(1);
    assert_eq!(t.app.selected_task().unwrap().title, "review");
    // The size `mouse` draws at, so the rows are where it clicks.
    t.screen_at(120, 30);
    let (area, rows) = {
        let hits = t.app.hits.borrow();
        let (area, _, rows) = hits
            .timelines
            .iter()
            .find(|(_, day, _)| *day == tomorrow)
            .expect("tomorrow's timeline")
            .clone();
        (area, rows)
    };
    let line = |minute: i64| {
        let at = rows
            .iter()
            .position(|r| r.is_some_and(|(a, _)| a == minute))
            .unwrap();
        area.y + at as u16
    };
    let x = area.x + 3;
    mouse(
        &mut t,
        MouseEventKind::Down(MouseButton::Left),
        x,
        line(9 * 60),
    );
    mouse(
        &mut t,
        MouseEventKind::Drag(MouseButton::Left),
        x,
        line(10 * 60),
    );
    mouse(
        &mut t,
        MouseEventKind::Up(MouseButton::Left),
        x,
        line(10 * 60),
    );
    // What goes in it? The selected task is first.
    assert!(matches!(t.app.overlay, Some(Overlay::Slot(_))));
    t.key(KeyCode::Enter);
    let id = t.app.planner.tasks()[0].id;
    let timed = t
        .app
        .planner
        .bookings_of(id)
        .filter(|b| b.start.is_some())
        .map(|b| (b.day, b.minutes))
        .collect::<Vec<_>>();
    assert_eq!(timed, [(tomorrow, 120)]);
}

#[test]
fn each_step_moves_the_slot_a_row_in_the_picker() {
    let mut t = TestApp::new();
    t.add("a").select("[ ] a").keys("o");
    let tomorrow = t.app.planner.today() + chrono::Days::new(1);
    if slot(&t).0 != tomorrow {
        t.keys("l");
    }
    t.keys("g");
    // The screen row the slot's shading starts on.
    let top = |t: &TestApp| {
        let screen = t.screen_at(120, 50);
        screen.lines().position(|l| l.contains('▒')).unwrap()
    };
    let at = top(&t);
    t.keys("j");
    assert_eq!(top(&t), at + 1);
    t.keys("j");
    assert_eq!(top(&t), at + 2);
    t.keys("kk");
    assert_eq!(top(&t), at);
}

#[test]
fn typing_a_time_in_the_picker_jumps_there() {
    let mut t = TestApp::new();
    t.add("a").select("[ ] a").keys("o");
    t.keys("14");
    assert_eq!(slot(&t).1, 14 * 60);
    // On the way to 9:30, 93 doesn't jump to 3:00.
    t.key(KeyCode::Esc).keys("o").keys("93");
    assert_eq!(slot(&t).1, 9 * 60);
    t.keys("0");
    assert_eq!(slot(&t).1, 9 * 60 + 30);
    assert!(t.screen_at(120, 40).contains("typed 930"));
    // Another key clears it: then 1 starts afresh.
    t.keys("j").keys("1");
    assert_eq!(slot(&t).1, 60);
    t.keys("6:45").key(KeyCode::Enter);
    let start = t.app.planner.bookings()[0].start.unwrap();
    assert_eq!(start.format("%H:%M").to_string(), "16:45");
}

#[test]
fn the_picker_opens_on_half_past_seven() {
    let mut t = TestApp::new();
    t.add("a").select("[ ] a").keys("o");
    let first_row = |t: &mut TestApp, start: i64| {
        if let Some(Overlay::Book(b)) = &mut t.app.overlay {
            (b.day, b.start) = (t.app.planner.today() + chrono::Days::new(1), start);
            b.scroll.set(usize::MAX);
        }
        t.screen_at(120, 40);
        let hits = t.app.hits.borrow();
        let (_, rows) = hits.booker.as_ref().unwrap();
        rows[0].unwrap()
    };
    // A morning slot: the rows start at 07:30.
    assert_eq!(first_row(&mut t, 9 * 60), 7 * 60 + 30);
    // A late one: scrolled just enough to show it.
    let late = first_row(&mut t, 19 * 60);
    assert!(late > 7 * 60 + 30);
    let hits = t.app.hits.borrow();
    let (_, rows) = hits.booker.as_ref().unwrap();
    assert!(rows.contains(&Some(19 * 60)));
}

#[test]
fn behind_a_box_or_a_picker_it_fades() {
    let mut t = TestApp::new();
    t.add("a").select("[ ] a");
    // The sidebar's "Inbox", drawn normally, then faded behind each.
    let inbox_fg = |t: &TestApp| {
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        terminal.draw(|frame| t.app.draw(frame)).unwrap();
        terminal.backend().buffer()[(3, 2)].fg
    };
    let faded = ratatui::style::Color::DarkGray;
    assert_ne!(inbox_fg(&t), faded);
    t.keys("a");
    assert_eq!(inbox_fg(&t), faded);
    t.key(KeyCode::Esc).keys(":");
    assert_eq!(inbox_fg(&t), faded);
    t.key(KeyCode::Esc).keys("o");
    assert_eq!(inbox_fg(&t), faded);
    t.key(KeyCode::Esc);
    assert_ne!(inbox_fg(&t), faded);
}

#[test]
fn tomorrow_plans_the_next_day() {
    let mut t = TestApp::on_today();
    let tomorrow = t.app.planner.today() + chrono::Days::new(1);
    // Due after tomorrow, whatever today is.
    let due = t.day(3);
    t.add("standup on:tomorrow 9:00")
        .add("unfinished on:today")
        .add("carried on:today on:tomorrow")
        .add(&format!("report due:{due} est:2h"));
    t.keys("4");
    assert_eq!(t.app.cursor.view, View::Tomorrow);
    let rows = t.rows();
    assert_eq!(
        rows[0],
        format!("Tomorrow  {}", tomorrow.format("%a %-d %b"))
    );
    // Tomorrow's, timed first; then what today left; then what needs
    // booking.
    assert_eq!(rows[1], "  [ ] standup  09:00");
    assert_eq!(rows[2], "  [ ] carried");
    let left = rows
        .iter()
        .position(|r| r.starts_with("Left from today"))
        .unwrap();
    assert_eq!(rows[left + 1], "  [ ] unfinished  on today");
    assert!(
        !rows[left..].iter().any(|r| r.contains("carried")),
        "{rows:?}"
    );
    assert!(
        rows.iter().any(|r| r.starts_with("Needs booking")),
        "{rows:?}"
    );
    // Tomorrow's timeline beside it.
    let screen = t.screen_at(140, 40);
    assert!(screen.contains("09  █ standup"), "{screen}");
    // a adds for tomorrow; o and O book tomorrow.
    t.keys("a");
    assert_eq!(t.app.input.as_ref().unwrap().text, " on:tomorrow");
    t.key(KeyCode::Esc).select("unfinished").keys("o");
    assert_eq!(slot(&t).0, tomorrow);
    t.key(KeyCode::Esc).command("book-next");
    assert!(
        t.status().starts_with("Booked unfinished for tomorrow"),
        "{}",
        t.status()
    );
}

#[test]
fn the_list_sets_details_right_and_groups_apart() {
    let mut t = TestApp::new();
    t.add("loose p:work")
        .add("a short one p:home est:1h")
        .add("a much longer title here p:home est:30m");
    t.app.show_view(View::Projects);
    let screen = t.screen_at(140, 20);
    // The details end at the same column, whatever the title.
    let ends = screen
        .lines()
        .filter(|l| l.contains("est") || l.contains("1h ") || l.contains("30m"))
        .filter(|l| l.contains("[ ]"))
        .map(|l| {
            let list = l.split('┃').nth(1).unwrap_or("");
            list.trim_end().chars().count()
        })
        .collect::<Vec<_>>();
    assert!(ends.len() == 2 && ends[0] == ends[1], "{ends:?}\n{screen}");
    // A blank line before each group but the first, and a rule after its
    // heading.
    let list = screen
        .lines()
        .map(|l| l.split('┃').nth(1).unwrap_or("").trim().to_string())
        .collect::<Vec<_>>();
    let home = list.iter().position(|l| l.starts_with("● home")).unwrap();
    assert_eq!(list[home - 1], "");
    assert!(list[home].contains('─'), "{screen}");
}

#[test]
fn h_turns_the_hints_off_and_on() {
    let mut t = TestApp::on_today();
    t.add(&format!(
        "x on:{}",
        t.app.planner.today() - chrono::Days::new(1)
    ));
    t.keys("1");
    assert!(t.rows().iter().any(|r| r.contains("booked, not worked on")));
    t.command("hints");
    assert_eq!(
        t.status(),
        "Hints off. :hints shows them; ? shows every key."
    );
    t.keys("j");
    assert_eq!(t.status(), "? keys");
    assert!(!t.rows().iter().any(|r| r.contains("booked, not worked on")));
    t.command("hints");
    assert!(t.app.settings.hints);
}

#[test]
fn the_details_show_whats_set_until_focused() {
    let mut t = TestApp::new();
    t.add("report est:2h").select("report");
    let screen = t.screen_at(120, 30);
    assert!(screen.contains("est       2h"), "{screen}");
    assert!(!screen.contains("every     —"), "{screen}");
    // Focused, every field, to edit.
    t.key(KeyCode::Tab);
    let screen = t.screen_at(120, 30);
    assert!(screen.contains("every     —"), "{screen}");
    // Sections are headed with a rule.
    t.keys("n").keys("hello").key(KeyCode::Enter);
    let screen = t.screen_at(120, 30);
    assert!(screen.contains("Notes  1 ──"), "{screen}");
}

#[test]
fn today_shows_how_the_day_is_going() {
    let mut t = TestApp::on_today();
    t.add("review on:today 9:00 1h p:work")
        .add("unplanned p:work");
    let (review, unplanned) = (t.app.planner.tasks()[0].id, t.app.planner.tasks()[1].id);
    // Work today: 45m on the booked one, 15m unplanned.
    let nine = morning(&t, 0);
    let minutes = chrono::TimeDelta::minutes;
    t.app.planner.db.start_work(review, nine).unwrap();
    t.app
        .planner
        .db
        .start_work(unplanned, nine + minutes(45))
        .unwrap();
    t.app.planner.db.stop(nine + minutes(60)).unwrap();
    t.reload();
    t.app.rating = None;
    let screen = t.screen_at(220, 64);
    if Local::now() > nine.with_timezone(&Local) + minutes(60) {
        assert!(
            screen.contains("worked 1h of 1h booked · 15m unplanned"),
            "{screen}"
        );
        // The worked strip beside the bookings, unplanned work shaded,
        // planned solid (drawn from 08:00: on screen it opens an hour
        // before now); no Worked lane.
        let today = t.app.planner.today();
        let (lines, _) = t.app.timeline(today, 80, 60, true, 8 * 60);
        let text = lines.iter().map(line_text).collect::<Vec<_>>().join("\n");
        assert!(text.contains("09 ██ review"), "{text}");
        assert!(text.contains('▓'), "{text}");
        assert!(!text.contains("Worked"), "{text}");
    }
}

#[test]
fn today_scrolls_its_tasks_above_the_timeline() {
    let mut t = TestApp::on_today();
    for i in 0..30 {
        t.add(&format!("task {i:02} on:today"));
    }
    t.add("review on:today 9:00 1h");
    t.keys("G");
    let screen = t.screen_at(160, 40);
    // The last task is in view, the first scrolled away; the timeline's
    // under them.
    let review = screen
        .lines()
        .position(|l| l.contains("[ ] review") || l.contains("[ ] task 29"));
    let timeline = screen.lines().position(|l| l.contains("Booked"));
    assert!(screen.contains("task 29"), "{screen}");
    assert!(!screen.contains("task 00"), "{screen}");
    assert!(review.unwrap() < timeline.unwrap(), "{screen}");
}

#[test]
fn the_timeline_is_centred_under_the_tasks() {
    let mut t = TestApp::on_today();
    t.add("review on:today 9:00 1h");
    t.screen_at(200, 40);
    let hits = t.app.hits.borrow();
    let (area, ..) = &hits.timelines[0];
    let list = hits.list;
    // Centred, one lane (the worked strip in it), all of it the mouse's.
    let left = area.x - list.x;
    let right = list.right() - area.right();
    assert!(left.abs_diff(right) <= 1, "{left} {right}");
    assert_eq!(area.width, 40);
}

#[test]
fn a_dragged_slot_takes_a_task_or_makes_one() {
    let mut t = TestApp::new();
    let tomorrow = t.app.planner.today() + chrono::Days::new(1);
    t.add("review p:work").add("write");
    // As a drag ending would open it.
    t.app.open_slot_picker(tomorrow, 14 * 60, 90);
    let screen = t.screen_at(120, 30);
    assert!(screen.contains("tomorrow 14:00–15:30"), "{screen}");
    assert!(screen.contains("What goes in these 1h30?"), "{screen}");
    // Typing finds a task.
    t.keys("rev").key(KeyCode::Enter);
    assert_eq!(
        t.status(),
        "Booked review for tomorrow 14:00–15:30. u undoes."
    );
    // Or names a new one, quick add's way.
    t.app.open_slot_picker(tomorrow, 16 * 60, 30);
    t.keys("call mum p:home").key(KeyCode::Enter);
    assert_eq!(
        t.status(),
        "Added call mum, booked tomorrow 16:00–16:30. u undoes."
    );
    let mum = t
        .app
        .planner
        .tasks()
        .iter()
        .find(|t| t.title == "call mum")
        .unwrap();
    assert!(
        t.app
            .planner
            .project(mum.project_id)
            .is_some_and(|p| p.name == "home")
    );
    let booked = t
        .app
        .planner
        .bookings_of(mum.id)
        .map(|b| b.slot())
        .collect::<Vec<_>>();
    assert_eq!(booked.len(), 1);
    assert_eq!((booked[0].day, booked[0].minutes), (tomorrow, 30));
    // Esc puts nothing there.
    t.app.open_slot_picker(tomorrow, 18 * 60, 30);
    t.key(KeyCode::Esc);
    assert!(t.app.overlay.is_none());
}

#[test]
fn the_calendars_details_are_the_task_or_the_day() {
    let mut t = TestApp::new();
    t.add("review on:today 9:00 1h est:1h").select("review");
    t.keys("5");
    // The week: on the task, its details (focusable, to edit).
    t.app.cursor.week_day =
        (t.app.planner.today() - week_start(t.app.planner.today(), 0)).num_days() as usize;
    t.app.cursor.select_at(1);
    let screen = t.screen_at(160, 40);
    assert!(screen.contains("Details"), "{screen}");
    assert!(screen.contains("est       1h"), "{screen}");
    t.key(KeyCode::Tab);
    t.screen_at(160, 40);
    assert_eq!(t.app.focus, Pane::Details);
    // On the day itself: the day and its timeline.
    t.key(KeyCode::Esc);
    t.app.cursor.select_at(0);
    let screen = t.screen_at(160, 40);
    assert!(screen.contains("1 task"), "{screen}");
    // The month opens with no day picked; then as the week: on a task,
    // the task; on the day, the day.
    t.keys("6");
    assert!(t.app.cursor.unselected());
    t.keys("jj");
    let screen = t.screen_at(160, 40);
    assert!(screen.contains("est       1h"), "{screen}");
    t.app.cursor.select_at(0);
    let screen = t.screen_at(160, 40);
    assert!(screen.contains("Booked"), "{screen}");
    let hits = t.app.hits.borrow();
    assert!(
        hits.timelines
            .iter()
            .any(|(_, day, _)| *day == t.app.planner.today())
    );
}

#[test]
fn the_weeks_hours_line_up() {
    let mut t = TestApp::new();
    let monday = week_start(t.app.planner.today(), 0);
    for i in 0..4 {
        t.add(&format!("busy {i} on:{monday}"));
    }
    // On a task, so the details are it, not a day with its timeline.
    t.select("busy 0").keys("5");
    t.screen_at(160, 40);
    let hits = t.app.hits.borrow();
    let tops = hits
        .timelines
        .iter()
        .map(|(area, ..)| area.y)
        .collect::<Vec<_>>();
    assert_eq!(tops.len(), 7);
    assert!(tops.iter().all(|&y| y == tops[0]), "{tops:?}");
}

#[test]
fn c_captures_to_the_inbox_where_you_are() {
    let mut t = TestApp::new();
    t.add("release p:janner").keys("7");
    t.select("release");
    let (view, selected) = (t.app.cursor.view, t.app.selected_task().map(|t| t.id));
    t.keys("c");
    assert_eq!(t.app.input.as_ref().unwrap().text, "");
    assert!(t.screen_at(120, 30).contains("Capture to the Inbox"));
    t.keys("call the plumber").key(KeyCode::Enter);
    assert_eq!(
        t.status(),
        "Captured call the plumber to the Inbox. u undoes."
    );
    // In the Inbox, with no day; the view and selection unmoved.
    let caught = t
        .app
        .planner
        .tasks()
        .iter()
        .find(|t| t.title == "call the plumber")
        .unwrap();
    assert_eq!(caught.project_id, None);
    assert!(t.app.planner.bookings_of(caught.id).next().is_none());
    assert_eq!(t.app.cursor.view, view);
    assert_eq!(t.app.selected_task().map(|t| t.id), selected);
    // From the focus view too.
    t.keys("w")
        .keys("f")
        .keys("c")
        .keys("an idea")
        .key(KeyCode::Enter);
    assert!(t.app.focus_shown());
    assert!(t.app.planner.tasks().iter().any(|t| t.title == "an idea"));
}

#[test]
fn writes_from_outside_show_on_the_next_tick() {
    let mut t = TestApp::new();
    t.add("call the bank");
    let id = t.app.selected_task().unwrap().id;
    // Its own writes don't count as outside ones: undo stays.
    t.app.catch_up();
    assert!(t.app.planner.can_undo());

    // What `janner note` and `janner add` do, from another connection.
    let mut other = Db::open_at(&t.dir.join("janner.db")).unwrap();
    other
        .add_note(id, "line one\nline two", Utc::now())
        .unwrap();
    let draft = janner_core::quick_add::parse("ask about the fee", t.app.planner.today()).unwrap();
    other
        .add_task(&draft, Some(id), t.app.planner.today())
        .unwrap();
    assert!(t.app.planner.notes().is_empty());

    t.app.catch_up();
    assert_eq!(t.app.planner.notes().len(), 1);
    assert!(t.rows().iter().any(|r| r.contains("ask about the fee")));
    // Undoing the add now could take what was written since with it.
    assert!(!t.app.planner.can_undo());
    t.keys("u");
    assert_eq!(t.status(), "Nothing to undo.");

    // A note's single line breaks join, as Markdown's do in the desktop.
    t.select("call the bank");
    let wide = t.screen_at(120, 24);
    let time = t.app.planner.notes()[0]
        .created_at
        .with_timezone(&Local)
        .format("%H:%M");
    assert!(
        wide.contains(&format!("{time}  line one line two")),
        "{wide}"
    );
}

impl TestApp {
    fn key_with(&mut self, code: KeyCode, modifiers: KeyModifiers) -> &mut Self {
        self.app.handle_key(KeyEvent::new(code, modifiers));
        self
    }

    fn input_text(&self) -> String {
        self.app.input.as_ref().unwrap().text.clone()
    }

    fn input_cursor(&self) -> usize {
        self.app.input.as_ref().unwrap().cursor
    }
}

#[test]
fn shift_enter_breaks_a_notes_line() {
    let mut t = TestApp::new();
    t.add("call the bank").select("call").keys("n");
    t.keys("asked about the fee")
        .key_with(KeyCode::Enter, KeyModifiers::SHIFT)
        .keys("- they said Monday")
        // Alt+Enter too, for terminals that can't tell Shift+Enter.
        .key_with(KeyCode::Enter, KeyModifiers::ALT)
        .keys("- call back");
    // The box shows the lines as lines.
    let screen = t.screen_at(120, 30);
    assert!(screen.contains("› asked about the fee"), "{screen}");
    assert!(screen.contains("  - they said Monday"), "{screen}");
    assert!(screen.contains("Shift+Enter new line"), "{screen}");
    t.key(KeyCode::Enter);
    assert_eq!(
        t.app.planner.notes()[0].text,
        "asked about the fee\n- they said Monday\n- call back"
    );
    // Editing it opens it with its lines.
    t.key(KeyCode::Tab).keys("G").keys("e");
    assert_eq!(t.input_text(), t.app.planner.notes()[0].text);
}

#[test]
fn shift_enter_saves_a_one_line_box() {
    let mut t = TestApp::new();
    t.keys("a").ctrl_u().keys("call the bank");
    t.key_with(KeyCode::Enter, KeyModifiers::SHIFT);
    assert!(t.app.input.is_none());
    assert_eq!(t.app.planner.tasks()[0].title, "call the bank");
}

#[test]
fn up_down_home_end_move_by_rows_in_a_note() {
    let mut t = TestApp::new();
    t.add("call the bank").select("call").keys("n");
    t.app.paste("first\nsecond line");
    let _ = t.screen_at(120, 30);
    assert_eq!(t.input_cursor(), 17);
    t.key(KeyCode::Up);
    // Its column kept, as far as the row goes.
    assert_eq!(t.input_cursor(), 5);
    t.key(KeyCode::Home);
    assert_eq!(t.input_cursor(), 0);
    t.key(KeyCode::Up);
    assert_eq!(t.input_cursor(), 0);
    t.key(KeyCode::Right).key(KeyCode::Right).key(KeyCode::Down);
    assert_eq!(t.input_cursor(), 8);
    t.key(KeyCode::End);
    assert_eq!(t.input_cursor(), 17);
    t.key(KeyCode::Home).key(KeyCode::Down);
    assert_eq!(t.input_cursor(), 17);
}

#[test]
fn a_paste_goes_in_whole() {
    let mut t = TestApp::new();
    t.add("call the bank").select("call");
    // Nothing open: nothing happens, rather than its letters running as
    // keys (x would mark the task done).
    t.app.paste("x\r\nd");
    assert_eq!(
        t.status(),
        "Nothing to paste into: open a box first (a, n, e)."
    );
    assert_eq!(t.app.planner.tasks().len(), 1);
    assert_eq!(t.app.planner.tasks()[0].status, Status::Todo);

    // In a note, its line breaks stay, whatever the terminal sent.
    t.keys("n").keys("Notes: ");
    t.app.paste("one\r\ntwo\rthree");
    assert_eq!(t.input_text(), "Notes: one\ntwo\nthree");
    t.key(KeyCode::Esc);

    // In a one-line box, they're spaces, and the box stays open.
    t.keys("a").ctrl_u();
    t.app.paste("pay\nthe\tbill");
    assert_eq!(t.input_text(), "pay the bill");
    t.key(KeyCode::Esc);

    // The palette takes it as typed.
    t.keys(":");
    t.app.paste("hel\np");
    let Some(Overlay::Palette(form)) = &t.app.overlay else {
        panic!("no palette");
    };
    assert_eq!(form.input, ":hel p");
}

#[test]
fn a_selected_days_tasks_show_under_its_schedule() {
    let mut t = TestApp::new();
    // Due today, not booked: not on the timeline, so listed under it.
    t.add("pay rent due:today");
    t.keys("6");
    assert_eq!(t.app.cursor.view, View::Month);
    // On the day, not the task.
    t.app.cursor.select_at(0);
    let screen = t.screen_at(160, 48);
    assert!(screen.contains("Tasks"), "{screen}");
    // Cut short in the day's box (as short as its column, which
    // depends on the weekday), whole under the day's schedule.
    assert!(
        screen
            .lines()
            .any(|l| l.contains("pay r") && l.contains('…')),
        "{screen}"
    );
    assert!(screen.contains("[ ] pay rent"), "{screen}");
}

#[test]
fn dailies_are_added_and_rated_one_to_five_a_day() {
    let mut t = TestApp::new();
    t.keys("8");
    assert_eq!(t.app.cursor.view, View::Dailies);
    assert!(t.screen_at(120, 16).contains("No dailies yet"));
    for name in ["Gym", "Mood", "Productivity"] {
        t.keys("a").keys(name).key(KeyCode::Enter);
    }
    // The new one is selected; back to the first.
    assert_eq!(t.app.cursor.selected(), Some(2));
    t.keys("g");
    // 4 rates Gym and moves on to Mood; 3 rates Mood.
    t.keys("43");
    let today = t.app.planner.today();
    let ids = t.app.planner.dailies().map(|d| d.id).collect::<Vec<_>>();
    assert_eq!(t.app.planner.daily_rating(ids[0], today), Some(4));
    assert_eq!(t.app.planner.daily_rating(ids[1], today), Some(3));
    assert_eq!(t.app.cursor.selected(), Some(2));
    let rows = t.rows();
    assert!(
        rows[0].starts_with(" Gym") && rows[0].ends_with("●●●●○ 4"),
        "{rows:?}"
    );
    assert!(rows[2].ends_with("○○○○○ –"), "{rows:?}");
    // The sidebar counts what's left to rate today.
    let entry = t
        .app
        .cursor
        .sidebar
        .iter()
        .find(|e| e.view == View::Dailies)
        .unwrap();
    assert_eq!(entry.open, 1);

    // Yesterday is its own; never past today.
    t.keys("h");
    let screen = t.screen_at(120, 16);
    assert!(screen.contains("· yesterday"), "{screen}");
    t.keys("g5");
    assert_eq!(
        t.app
            .planner
            .daily_rating(ids[0], today - chrono::Days::new(1)),
        Some(5)
    );
    t.keys("ll");
    assert_eq!(t.app.cursor.daily_offset, 0);

    // The same rating again clears it; u puts it back.
    t.keys("g4");
    assert_eq!(t.app.planner.daily_rating(ids[0], today), None);
    t.keys("u");
    assert_eq!(t.app.planner.daily_rating(ids[0], today), Some(4));

    // Renamed, moved down, removed.
    t.keys("g")
        .key(KeyCode::Char('e'))
        .ctrl_u()
        .keys("Lifting")
        .key(KeyCode::Enter);
    t.keys("J");
    let names = t
        .app
        .planner
        .dailies()
        .map(|d| d.name.clone())
        .collect::<Vec<_>>();
    assert_eq!(names, ["Mood", "Lifting", "Productivity"]);
    assert_eq!(t.app.cursor.selected_daily(), Some(ids[0]));
    t.keys("d");
    assert_eq!(t.app.planner.dailies().count(), 2);

    // The details: a daily's last two weeks.
    t.keys("g");
    let screen = t.screen_at(140, 30);
    assert!(screen.contains("3 of 5 today"), "{screen}");
    assert!(
        screen.contains("1 of 14 days, average 3.0 · 13 unrated"),
        "{screen}"
    );
    // 0: not done today, apart from not rated.
    t.keys("j0");
    assert!(t.rows()[1].ends_with("  ✕   ✕"), "{:?}", t.rows());
    let screen = t.screen_at(140, 30);
    assert!(screen.contains("not done today"), "{screen}");

    // From the sidebar, 1–5 still pick views.
    t.key(KeyCode::Backspace).keys("1");
    assert_eq!(t.app.cursor.view, View::Overview);
}

#[test]
fn sections_split_a_project_and_j_k_put_tasks_in_order() {
    let mut t = TestApp::new();
    t.add("a p:janner")
        .add("b p:janner")
        .add("intro p:janner/docs");
    let janner = t.app.planner.projects()[0].id;
    t.app.show_view(View::Project(Some(janner)));
    assert_eq!(
        t.rows(),
        ["  [ ] a", "  [ ] b", "▾ docs  1 open", "  [ ] intro"]
    );

    // S adds a section, its heading selected; a under it adds there.
    t.keys("S").keys("release").key(KeyCode::Enter);
    assert_eq!(t.rows().last().unwrap(), "▾ release  0 open");
    assert_eq!(t.app.cursor.selected(), Some(4));
    t.add_here("cut it");
    assert_eq!(t.rows().last().unwrap(), "  [ ] cut it");

    // K past the top of release goes into docs, last.
    t.select("cut it").keys("K");
    assert_eq!(
        t.rows(),
        [
            "  [ ] a",
            "  [ ] b",
            "▾ docs  2 open",
            "  [ ] intro",
            "  [ ] cut it",
            "▾ release  0 open"
        ]
    );
    // K again swaps it with intro; the selection follows it.
    t.keys("K");
    assert_eq!(t.rows()[3], "  [ ] cut it");
    assert!(line_text(&t.app.list_line(t.app.cursor.selected().unwrap())).contains("cut it"));

    // Enter folds a section; e renames it; J moves it down.
    t.select("docs").key(KeyCode::Enter);
    assert_eq!(t.rows()[2..], ["▸ docs  2 open", "▾ release  0 open"]);
    assert!(
        t.screen_at(120, 20)
            .contains("folded: Enter shows its tasks")
    );
    t.key(KeyCode::Char('e'))
        .ctrl_u()
        .keys("guide")
        .key(KeyCode::Enter);
    t.keys("J");
    assert_eq!(t.rows()[2..], ["▾ release  0 open", "▸ guide  2 open"]);

    // d deletes it; its tasks stay, after the project's own.
    t.select("guide").keys("d");
    assert_eq!(
        t.rows(),
        [
            "  [ ] a",
            "  [ ] b",
            "  [ ] cut it",
            "  [ ] intro",
            "▾ release  0 open"
        ]
    );
    t.keys("u");
    assert!(t.rows().contains(&"▸ guide  2 open".to_string()));
}

#[test]
fn v_shows_a_project_as_a_board_and_h_l_move_cards_along() {
    let mut t = TestApp::new();
    t.add("a p:janner")
        .add("b p:janner")
        .add("intro p:janner/docs");
    let janner = t.app.planner.projects()[0].id;
    t.app.show_view(View::Project(Some(janner)));
    t.command("board");
    assert!(t.app.cursor.is_board());
    let screen = t.screen_at(120, 16);
    assert!(screen.contains("To do  3"), "{screen}");
    assert!(screen.contains("Doing  0"), "{screen}");
    assert!(screen.contains("[ ] intro"), "{screen}");
    // L moves a card along: its status follows; the selection with it.
    t.keys("g").keys("L");
    let a = t
        .app
        .planner
        .tasks()
        .iter()
        .find(|t| t.title == "a")
        .unwrap();
    assert_eq!(a.status, Status::Doing);
    assert_eq!(t.app.cursor.week_day, 1);
    t.keys("L");
    assert_eq!(
        t.app
            .planner
            .tasks()
            .iter()
            .find(|t| t.title == "a")
            .unwrap()
            .status,
        Status::Done
    );
    assert!(t.screen_at(120, 16).contains("Done  1"));
    // h back to To do, in the same band.
    t.keys("h");
    assert_eq!(t.app.cursor.week_day, 1);
    // v again: the list; and it's remembered for the project.
    t.command("board");
    assert!(!t.app.cursor.is_board());
    t.command("board");
    t.app.show_view(View::Overview);
    t.app.show_view(View::Project(Some(janner)));
    assert!(t.app.cursor.is_board());
    // Elsewhere there's no board.
    t.app.show_view(View::Today);
    t.command("board");
    assert!(!t.app.cursor.is_board());
}

#[test]
fn areas_group_projects_in_the_sidebar_and_f_focuses_one() {
    let mut t = TestApp::on_today();
    t.add("fix it p:janner on:today")
        .add("buy milk p:home on:today");
    let janner = t
        .app
        .planner
        .projects()
        .iter()
        .find(|p| p.name == "janner")
        .unwrap()
        .id;
    // a: on the project's line (e from its sidebar entry) puts it in Work.
    t.app.show_view(View::Project(Some(janner)));
    t.app.focus = Pane::Sidebar;
    t.keys("e")
        .key(KeyCode::End)
        .keys(" a:Work")
        .key(KeyCode::Enter);
    let screen = t.screen_at(120, 24);
    assert!(screen.contains("Work"), "{screen}");

    // F focuses the area: Today shows its tasks alone, and says so.
    t.app.focus = Pane::List;
    t.app.show_view(View::Today);
    t.keys("F");
    let today = t.rows().join("\n");
    assert!(
        today.contains("fix it") && !today.contains("buy milk"),
        "{today}"
    );
    let screen = t.screen_at(120, 24);
    assert!(screen.contains("Today · Work"), "{screen}");
    assert!(screen.contains("Work ◉"), "{screen}");
    // F again, past the last area: no focus.
    t.keys("F");
    assert!(t.rows().join("\n").contains("buy milk"));

    // The area's own view: its projects' tasks, by project.
    let work = t.app.planner.areas()[0].id;
    t.app.show_view(View::Area(work));
    assert!(t.rows().iter().any(|r| r.contains("fix it")));
    assert!(!t.rows().iter().any(|r| r.contains("buy milk")));
}

#[test]
fn p_adds_a_project_and_a_in_the_sidebar_an_area() {
    let mut t = TestApp::new();
    t.command("new-project")
        .keys("garden @outdoors a:Home")
        .key(KeyCode::Enter);
    let garden = t
        .app
        .planner
        .projects()
        .iter()
        .find(|p| p.name == "garden")
        .unwrap()
        .clone();
    assert_eq!(t.app.cursor.view, View::Project(Some(garden.id)));
    assert_eq!(t.app.focus, Pane::Sidebar);
    assert_eq!(t.app.planner.area(garden.area_id).unwrap().name, "Home");
    // P from a project in an area starts the line with it.
    t.command("new-project");
    assert_eq!(t.app.input.as_ref().unwrap().text, " a:Home");
    t.key(KeyCode::Esc);
    // A in the sidebar: a new area, shown.
    t.command("new-area").keys("Work").key(KeyCode::Enter);
    let work = t
        .app
        .planner
        .areas()
        .iter()
        .find(|a| a.name == "Work")
        .unwrap()
        .id;
    assert_eq!(t.app.cursor.view, View::Area(work));
    // Taken names are refused, the line kept open to fix.
    t.command("new-project").keys("garden").key(KeyCode::Enter);
    assert!(t.app.input.is_some());
}

#[test]
fn meetings_show_in_the_months_boxes() {
    use chrono::TimeZone;
    use janner_core::calendar::{Event, When};
    let mut t = TestApp::on_today();
    let today = t.app.planner.today();
    let at = |h| {
        chrono::Local
            .from_local_datetime(&today.and_hms_opt(h, 0, 0).unwrap())
            .single()
            .unwrap()
            .with_timezone(&chrono::Utc)
    };
    t.app.planner.set_events(vec![Event {
        title: "Design review".to_string(),
        when: When::Timed {
            start: at(15),
            end: at(16),
        },
        busy: true,
        location: None,
        description: None,
        url: None,
        calendar: None,
    }]);
    t.keys("6");
    let screen = t.screen_at(160, 50);
    // Today's column may be too narrow for any of the title.
    assert!(screen.contains("▌15:00"), "{screen}");
}

#[test]
fn slash_searches_and_enter_goes_to_the_task() {
    let mut t = TestApp::on_today();
    t.add("write the release notes p:janner");
    t.add("call the bank");
    t.keys("/release");
    let screen = t.screen_at(120, 30);
    assert!(screen.contains("1 task"), "{screen}");
    assert!(
        screen.contains("write the release notes  janner"),
        "{screen}"
    );
    t.key(KeyCode::Enter);
    assert!(t.app.overlay.is_none());
    let picked = t.app.selected_task().map(|task| task.title.clone());
    assert_eq!(picked.as_deref(), Some("write the release notes"));
    // Esc closes it; nothing found says so.
    t.keys("/zebra");
    assert!(t.screen_at(120, 30).contains("nothing found"));
    t.key(KeyCode::Esc);
    assert!(t.app.overlay.is_none());
}

#[test]
fn capital_d_writes_a_description_under_the_title() {
    let mut t = TestApp::new();
    t.add("review the budget").select("review the budget");
    t.keys("D");
    assert_eq!(t.app.input.as_ref().unwrap().purpose.title(), "Description");
    t.keys("Rent, bills and savings.").key(KeyCode::Enter);
    let task = t.app.selected_task().unwrap();
    assert_eq!(
        task.description.as_deref(),
        Some("Rent, bills and savings.")
    );
    let screen = t.screen_at(140, 30);
    assert!(screen.contains("Rent, bills and savings."), "{screen}");
    // In the details, it's the item after the title; e edits it.
    t.key(KeyCode::Tab).keys("je");
    let input = t.app.input.as_ref().unwrap();
    assert_eq!(input.text, "Rent, bills and savings.");
}

#[test]
fn a_click_on_a_box_in_a_description_or_a_note_ticks_it() {
    let mut t = TestApp::new();
    t.add("pay the bills").select("pay the bills");
    let id = t.app.selected_task().unwrap().id;
    t.app
        .planner
        .describe(id, "- [ ] phone the bank\n- [x] pay rent")
        .unwrap();
    t.app.planner.note(id, "- [ ] ask about fees").unwrap();
    t.reload();
    t.select("pay the bills");

    // The box is drawn in place of the bullet; a click on it ticks it.
    let (x, y) = find(&t, "phone the bank");
    click(&mut t, x - 4, y, Instant::now());
    let description = |t: &TestApp| t.app.selected_task().unwrap().description.clone();
    assert_eq!(
        description(&t).as_deref(),
        Some("- [x] phone the bank\n- [x] pay rent")
    );
    // A click on its text doesn't.
    let (x, y) = find(&t, "pay rent");
    click(&mut t, x + 1, y, Instant::now() + Duration::from_secs(1));
    assert_eq!(
        description(&t).as_deref(),
        Some("- [x] phone the bank\n- [x] pay rent")
    );
    // Unticking, and in a note.
    click(&mut t, x - 4, y, Instant::now() + Duration::from_secs(2));
    assert_eq!(
        description(&t).as_deref(),
        Some("- [x] phone the bank\n- [ ] pay rent")
    );
    let (x, y) = find(&t, "ask about fees");
    click(&mut t, x - 4, y, Instant::now() + Duration::from_secs(3));
    assert_eq!(t.app.planner.notes()[0].text, "- [x] ask about fees");
    // Undone like any edit.
    t.keys("u");
    assert_eq!(t.app.planner.notes()[0].text, "- [ ] ask about fees");
}

#[test]
fn a_note_shows_as_it_will_under_its_box() {
    let mut t = TestApp::new();
    t.add("plan the trip").select("plan the trip");
    t.keys("n");
    let screen = t.screen_at(120, 30);
    assert!(!screen.contains("As it will show"), "{screen}");
    t.keys("**pack** - [ ] passport");
    let screen = t.screen_at(120, 30);
    assert!(screen.contains("As it will show"), "{screen}");
    assert!(screen.contains("pack - [ ] passport"), "{screen}");
    // A description too; a single line box doesn't.
    t.key(KeyCode::Esc).keys("D# Trip");
    let screen = t.screen_at(120, 30);
    let below = screen.split("As it will show").nth(1).unwrap();
    assert!(below.lines().nth(1).unwrap().contains("Trip"), "{screen}");
    assert!(!below.contains("# Trip"), "{screen}");
}

#[test]
fn export_saves_the_project_shown_in_the_export_folder() {
    let mut t = TestApp::new();
    t.add("write the notes p:janner").add("plan p:garden");
    // Nowhere set (as in tests): it says so, and saves nothing.
    t.select("write the notes")
        .keys(":export")
        .key(KeyCode::Enter);
    assert!(t.status().contains("no Downloads"), "{}", t.status());

    let dir = t.dir.join("exports");
    std::fs::create_dir_all(&dir).unwrap();
    t.app.export_dir = Some(dir.clone());
    // On a list of many projects, the selected task's.
    t.select("write the notes")
        .keys(":export")
        .key(KeyCode::Enter);
    let files = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect::<Vec<_>>();
    let [file] = files.as_slice() else {
        panic!("{files:?}");
    };
    let name = file.file_name().unwrap().to_string_lossy().to_string();
    assert!(
        name.starts_with("janner ") && name.ends_with(".md"),
        "{name}"
    );
    assert!(t.status().starts_with("Exported to "), "{}", t.status());
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.contains("- [ ] write the notes"), "{text}");
    assert!(!text.contains("plan"), "{text}");
    std::fs::remove_file(file).unwrap();

    // An area's view: its projects.
    let janner = t
        .app
        .planner
        .projects()
        .iter()
        .find(|p| p.name == "janner")
        .unwrap()
        .id;
    t.app.show_view(View::Project(Some(janner)));
    t.app.focus = Pane::Sidebar;
    t.keys("e")
        .key(KeyCode::End)
        .keys(" a:Work")
        .key(KeyCode::Enter);
    let work = t.app.planner.areas()[0].id;
    t.app.show_view(View::Area(work));
    t.keys(":export").key(KeyCode::Enter);
    let file = dir.join(format!(
        "Work {}.md",
        t.app.planner.today().format("%Y-%m-%d")
    ));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("# Work\n"), "{text}");
    assert!(
        text.contains("## janner") && !text.contains("garden"),
        "{text}"
    );
}

#[test]
fn a_projects_page_has_its_description_due_date_and_notes() {
    let mut t = TestApp::new();
    t.add("plant bulbs p:garden");
    let garden = t.app.planner.projects()[0].id;
    t.app.show_view(View::Project(Some(garden)));
    t.app.focus = Pane::Sidebar;
    // The page, before there's anything on it.
    let screen = t.screen_at(140, 30);
    assert!(screen.contains("Add a description (D)"), "{screen}");

    // D and n from the sidebar write on the project.
    t.keys("D");
    assert_eq!(
        t.app.input.as_ref().unwrap().purpose.title(),
        "Description of the project"
    );
    t.keys("Grow **food**.")
        .key_with(KeyCode::Enter, KeyModifiers::SHIFT)
        .key_with(KeyCode::Enter, KeyModifiers::SHIFT)
        .keys("- [ ] order seeds")
        .key(KeyCode::Enter);
    t.keys("n").keys("Beds dug.").key(KeyCode::Enter);
    let project = t.app.planner.projects()[0].clone();
    assert_eq!(
        project.description.as_deref(),
        Some("Grow **food**.\n\n- [ ] order seeds")
    );
    assert_eq!(t.app.planner.notes_on(NoteOn::Project(garden)).count(), 1);
    // A due date from its line.
    t.keys("e")
        .key(KeyCode::End)
        .keys(" due:2027-03-01")
        .key(KeyCode::Enter);
    let screen = t.screen_at(140, 30);
    assert!(screen.contains("Grow food."), "{screen}");
    assert!(screen.contains("[ ] order seeds"), "{screen}");
    assert!(screen.contains("Beds dug."), "{screen}");
    // Its fields as a task's: due among them, said as a task's is.
    assert!(screen.contains("due       1 Mar 2027"), "{screen}");

    // Shift+Tab: the page focused, on the note just written; its items
    // picked as a task's are, in the order they're shown: the name, the
    // description, each field, the notes. e on the note opens it.
    t.key(KeyCode::BackTab);
    assert_eq!(t.app.focus, Pane::Details);
    assert!(matches!(t.app.selected_item(), Some(Item::Note(_))));
    let up = [
        Item::Page(PageField::Activity),
        Item::Page(PageField::Due),
        Item::Page(PageField::Area),
        Item::Description,
        Item::Page(PageField::Name),
    ];
    for item in up {
        t.keys("k");
        assert_eq!(t.app.selected_item(), Some(item));
    }
    // A field opens on its own, as a task's: its value alone.
    t.keys("jj").keys("e");
    let input = t.app.input.as_ref().unwrap();
    assert_eq!(input.purpose.title(), "Area of the project");
    assert_eq!(input.text, "");
    t.keys("Home").key(KeyCode::Enter);
    assert!(t.app.planner.projects()[0].area_id.is_some());
    t.keys("j").keys("e");
    assert_eq!(t.app.input.as_ref().unwrap().text, "2027-03-01");
    t.key(KeyCode::Esc);
    t.keys("jj").keys("e");
    assert_eq!(t.app.input.as_ref().unwrap().text, "Beds dug.");
    t.key(KeyCode::Esc);
    // Still the page, not the list's task.
    assert!(t.screen_at(140, 30).contains("Beds dug."));

    // Its box ticks with a click, and undoes.
    let (x, y) = find(&t, "order seeds");
    click(&mut t, x - 4, y, Instant::now());
    let description = |t: &TestApp| t.app.planner.projects()[0].description.clone().unwrap();
    assert!(
        description(&t).ends_with("- [x] order seeds"),
        "{}",
        description(&t)
    );
    t.keys("u");
    assert!(description(&t).ends_with("- [ ] order seeds"));

    // In the list, with no task picked yet, still the page; j picks a
    // task, and the details are its.
    t.key(KeyCode::Esc);
    assert_eq!(t.app.focus, Pane::List);
    assert!(t.screen_at(140, 30).contains("Beds dug."));
    t.keys("j");
    assert!(!t.screen_at(140, 30).contains("Beds dug."));
}

#[test]
fn a_project_opens_with_no_task_picked_and_esc_lets_go() {
    let mut t = TestApp::new();
    t.add("plant bulbs p:garden")
        .add("water p:garden")
        .add("someday");
    let garden = t.app.planner.projects()[0].id;
    t.app.focus = Pane::Sidebar;
    t.app.show_view(View::Project(Some(garden)));
    t.key(KeyCode::Enter);
    assert_eq!(t.app.focus, Pane::List);
    assert!(t.app.cursor.unselected());
    // The page, with no row drawn selected.
    let screen = t.screen_at(140, 30);
    assert!(screen.contains("Add a description (D)"), "{screen}");
    // A task's keys say to pick one; D and n write on the project.
    t.keys("x");
    assert!(t.screen_at(140, 30).contains("Pick a task first"));
    assert!(
        t.app
            .planner
            .tasks()
            .iter()
            .all(|t| t.status == Status::Todo)
    );
    t.keys("D");
    assert_eq!(
        t.app.input.as_ref().unwrap().purpose.title(),
        "Description of the project"
    );
    t.keys("Bulbs and beds.").key(KeyCode::Enter);
    assert!(t.app.cursor.unselected());
    t.keys("n").keys("Frost late.").key(KeyCode::Enter);
    assert_eq!(t.app.planner.notes_on(NoteOn::Project(garden)).count(), 1);
    // a adds a task to it, and that task is picked.
    t.keys("a").keys("rake").key(KeyCode::Enter);
    assert_eq!(t.app.selected_task().unwrap().title, "rake");
    // Esc lets go of it: the page again. k picks the last task.
    t.key(KeyCode::Esc);
    assert!(t.app.cursor.unselected());
    assert!(t.screen_at(140, 30).contains("Bulbs and beds."));
    t.keys("k");
    assert_eq!(t.app.selected_task().unwrap().title, "rake");
    t.key(KeyCode::Esc).keys("j");
    assert_eq!(t.app.selected_task().unwrap().title, "plant bulbs");
    // A click on the list's title (its name, in the border) shows the
    // page too, the description under the name and the open tasks.
    t.screen_at(140, 30);
    let list = t.app.hits.borrow().list;
    click(&mut t, list.x + 2, list.y - 1, Instant::now());
    assert!(t.app.cursor.unselected());
    assert_eq!(t.app.focus, Pane::List);
    let screen = t.screen_at(140, 30);
    let at = |text: &str| screen.lines().position(|l| l.contains(text)).unwrap();
    assert!(at("3 tasks open") < at("Bulbs and beds."), "{screen}");
    assert!(at("Bulbs and beds.") < at("added"), "{screen}");
    t.keys("j");
    // Elsewhere a row stays picked: Esc does nothing in the Inbox.
    t.app.show_view(View::Project(None));
    t.key(KeyCode::Esc);
    assert_eq!(t.app.selected_task().unwrap().title, "someday");
}

#[test]
fn an_areas_page_takes_a_description_and_notes() {
    let mut t = TestApp::new();
    t.add("fix the tap p:kitchen");
    let kitchen = t.app.planner.projects()[0].id;
    t.app.show_view(View::Project(Some(kitchen)));
    t.app.focus = Pane::Sidebar;
    t.keys("e")
        .key(KeyCode::End)
        .keys(" a:Home")
        .key(KeyCode::Enter);
    let home = t.app.planner.areas()[0].id;
    t.app.show_view(View::Area(home));
    t.app.focus = Pane::Sidebar;
    t.keys("D").keys("Where we live.").key(KeyCode::Enter);
    t.keys("n").keys("Moving in May.").key(KeyCode::Enter);
    assert_eq!(
        t.app.planner.areas()[0].description.as_deref(),
        Some("Where we live.")
    );
    let screen = t.screen_at(140, 30);
    assert!(
        screen.contains("Where we live.") && screen.contains("Moving in May."),
        "{screen}"
    );
    // On a view that isn't a project or an area, n is for tasks.
    t.app.show_view(View::Today);
    t.app.focus = Pane::Sidebar;
    t.keys("n");
    assert!(t.app.input.is_none());
}

#[test]
fn in_an_area_a_projects_heading_is_picked_with_its_page() {
    let mut t = TestApp::new();
    t.add("fix the tap p:kitchen").add("paint p:hall");
    let kitchen = t
        .app
        .planner
        .projects()
        .iter()
        .find(|p| p.name == "kitchen")
        .unwrap()
        .id;
    t.app.focus = Pane::Sidebar;
    t.app.show_view(View::Project(Some(kitchen)));
    t.keys("e")
        .key(KeyCode::End)
        .keys(" a:Home")
        .key(KeyCode::Enter);
    let hall = t
        .app
        .planner
        .projects()
        .iter()
        .find(|p| p.name == "hall")
        .unwrap()
        .id;
    t.app.show_view(View::Project(Some(hall)));
    t.keys("e")
        .key(KeyCode::End)
        .keys(" a:Home")
        .key(KeyCode::Enter);
    let home = t.app.planner.areas()[0].id;
    t.app.show_view(View::Area(home));
    t.key(KeyCode::Enter);
    assert_eq!(t.app.focus, Pane::List);
    // The area's page first; j picks the first project's heading, and
    // the details are that project's page.
    assert!(t.app.cursor.unselected());
    t.keys("j");
    let first = t.app.cursor.selected_project_heading().unwrap();
    assert!(t.screen_at(140, 30).contains("1 task open"));
    // Its tasks and the next project's heading, in turn.
    t.keys("j");
    assert!(t.app.selected_task().is_some());
    t.keys("j");
    let second = t.app.cursor.selected_project_heading().unwrap();
    assert_ne!(first, second);
    // D writes on that project; Enter opens it.
    t.keys("D").keys("Walls first.").key(KeyCode::Enter);
    let described = t.app.planner.project(Some(second)).unwrap();
    assert_eq!(described.description.as_deref(), Some("Walls first."));
    assert!(t.screen_at(140, 30).contains("Walls first."));
    t.key(KeyCode::Enter);
    assert_eq!(t.app.cursor.view, View::Project(Some(second)));
}

#[test]
fn an_empty_area_says_a_adds_a_project() {
    let mut t = TestApp::new();
    t.add("fix the tap p:kitchen");
    let done = t.app.planner.add_area("Garden").unwrap();
    t.app.planner.record(done.change).unwrap();
    t.app.cursor.rebuild(&t.app.planner, true);
    let garden = t.app.planner.areas()[0].id;
    t.app.show_view(View::Area(garden));
    let screen = t.screen_at(140, 30);
    assert!(screen.contains("No projects here. a adds one"), "{screen}");
    assert!(!screen.contains("a adds a task"), "{screen}");
}

#[test]
fn a_subtasks_task_is_its_parent_field_wrapped_and_opened_to_go_there() {
    let mut t = TestApp::new();
    t.add("write release notes for the preference learning experiments and the covariance model");
    let parent = t.app.planner.tasks()[0].id;
    let done = t
        .app
        .planner
        .add("try asking the covariance directly", Some(parent))
        .unwrap();
    t.app.planner.record(done.change).unwrap();
    let sub = done.task.unwrap();
    t.app.cursor.rebuild(&t.app.planner, true);
    assert!(t.app.cursor.go_to(&t.app.planner, sub));
    let screen = t.screen_at(140, 30);
    assert!(!screen.contains("subtask of"), "{screen}");
    assert!(screen.contains("parent    write release notes"), "{screen}");
    assert!(screen.contains("covariance model"), "{screen}");
    // e on it goes to the task.
    t.key(KeyCode::Tab);
    assert_eq!(t.app.focus, Pane::Details);
    for _ in 0..10 {
        if t.app.selected_item() == Some(Item::Field(Field::Parent)) {
            break;
        }
        t.keys("j");
    }
    assert_eq!(t.app.selected_item(), Some(Item::Field(Field::Parent)));
    t.keys("e");
    assert!(t.app.input.is_none());
    assert_eq!(t.app.selected_task().map(|t| t.id), Some(parent));
}

#[test]
fn the_weeks_details_list_its_tasks_day_by_day() {
    let mut t = TestApp::new();
    t.add("plan the garden p:home on:today");
    let parent = t.app.planner.tasks()[0].id;
    t.add("water the beds p:home");
    let water = t
        .app
        .planner
        .tasks()
        .iter()
        .find(|t| t.title == "water the beds")
        .unwrap()
        .id;
    // A subtask on its own day: listed on its own, marked.
    let today = t.app.planner.today().to_string();
    let done = t
        .app
        .planner
        .add(&format!("order seeds on:{today}"), Some(water))
        .unwrap();
    t.app.planner.record(done.change).unwrap();
    t.app.cursor.rebuild(&t.app.planner, true);
    t.app.show_view(View::Week);
    t.app.focus = Pane::Sidebar;
    let screen = t.screen_at(160, 40);
    let details = |line: &str| line.rsplit('│').nth(1).unwrap_or("").to_string();
    let lines = screen.lines().map(details).collect::<Vec<_>>();
    let at = |text: &str| lines.iter().position(|l| l.contains(text));
    let (heading, plan, seeds) = (at("Today"), at("plan the garden"), at("└[ ] order seeds"));
    assert!(
        heading.is_some() && plan.is_some() && seeds.is_some(),
        "{screen}"
    );
    assert!(heading < plan && plan < seeds, "{screen}");
    let _ = parent;
}
