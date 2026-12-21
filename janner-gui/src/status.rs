//! What the menu bar item (menubar.rs) says, and what its panel
//! (panel.rs) can do: the clock and the running task beside the logo; the
//! session's moves, starting what's booked, Janner itself.

use chrono::{DateTime, Utc};
use gpui_kit::*;
use janner_core::planner::Planner;
use janner_core::pomodoro::{self, Phase, Pomodoro};
use janner_core::session::{Detour, fmt_clock};

use crate::app::{Janner, Purpose};
use crate::away::Answer;
use crate::menubar;

/// What the panel's buttons do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuAction {
    Stop,
    StepAway(Detour),
    Resume,
    Start(i64),
    Note(i64),
    /// What time away was.
    Away(Answer),
    Open,
    Quit,
}

/// The longest a task's name runs in the bar.
pub const BAR_NAME: usize = 24;

pub fn cut(text: &str, most: usize) -> String {
    match text.chars().count() > most {
        true => format!("{}…", text.chars().take(most - 1).collect::<String>()),
        false => text.to_string(),
    }
}

/// What the menu bar says after the logo: ` 00:42:07 write the release
/// notes` while working, ` ◌ 00:05:12 Break` stepped away, ` ?` before
/// either while time away waits to be told; nothing with nothing running
/// (the logo alone).
fn title(planner: &Planner, pomodoro: &Pomodoro, now: DateTime<Utc>, asking: bool) -> String {
    let Some(running) = planner.running() else {
        return String::new();
    };
    let name = cut(&planner.session_name(running), BAR_NAME);
    // A pomodoro: its time left after a pie that fills as it goes, or
    // past it after `✓` (a break earned) or `!` (one over).
    if let Some(phase) = planner.pomodoro(pomodoro, now).filter(|_| !asking) {
        let mark = match phase {
            Phase::Earned { .. } => '✓',
            Phase::Rested { .. } => '!',
            _ => pomodoro::pie(phase.progress(pomodoro)),
        };
        return format!(" {mark} {} {name}", phase.time());
    }
    let mark = match running.detour {
        _ if asking => "? ",
        Some(_) => "◌ ",
        None => "",
    };
    format!(" {mark}{} {name}", fmt_clock(running.duration(now)))
}

impl Janner {
    /// The bar's title as things are now; AppKit's only when it differs.
    pub fn refresh_menu_bar(&mut self) {
        let title = title(
            &self.planner,
            &self.settings.pomodoro,
            self.planner.now(),
            self.away.is_some(),
        );
        if let Some(bar) = self.menu_bar.as_mut() {
            bar.set_title(&title);
        }
    }

    /// A panel button pressed.
    pub fn menu_run(&mut self, action: MenuAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            MenuAction::Stop => self.run_command(janner_core::control::Command::Stop, window, cx),
            MenuAction::StepAway(detour) => {
                self.run_command(janner_core::control::Command::Detour(detour), window, cx)
            }
            MenuAction::Resume => {
                self.run_command(janner_core::control::Command::Resume, window, cx)
            }
            MenuAction::Start(id) => {
                let result = self.planner.work_on(id);
                self.act(result, window, cx);
            }
            MenuAction::Note(id) => {
                self.show_window(window, cx);
                self.open(Purpose::Note(id), String::new(), 0, window, cx);
            }
            MenuAction::Away(answer) => self.answer_away(answer, window, cx),
            MenuAction::Open => self.show_window(window, cx),
            MenuAction::Quit => cx.quit(),
        }
        self.refresh_menu_bar();
        cx.notify();
    }

    /// Janner's main window in front.
    pub fn show_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        menubar::show_main_window();
        cx.activate(true);
        window.activate_window();
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use chrono::Utc;
    use janner_core::actions::Done;
    use janner_core::db::{Db, DbError};
    use janner_core::planner::Planner;
    use janner_core::session::Detour;

    // Not `super::*`: through gpui_kit's glob, GPUI's `test` attribute
    // would stand in for Rust's.
    use super::{BAR_NAME, Pomodoro, title};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    /// A planner on a throwaway db; `planner` first, so it closes before
    /// the dir goes.
    struct Tmp {
        planner: Planner,
        dir: PathBuf,
    }

    impl Tmp {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "janner-status-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let db = Db::open_at(&dir.join("janner.db")).unwrap();
            Self {
                planner: Planner::new(db).unwrap(),
                dir,
            }
        }

        /// An action, recorded; the task it was on.
        fn act(&mut self, f: impl FnOnce(&mut Planner) -> Result<Done, DbError>) -> Option<i64> {
            let done = f(&mut self.planner).unwrap();
            let task = done.task;
            self.planner.record(done.change).unwrap();
            task
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn the_bar_follows_the_session() {
        let mut t = Tmp::new();
        // Nothing yet: the logo alone.
        assert_eq!(
            title(&t.planner, &Pomodoro::default(), Utc::now(), false),
            ""
        );
        let notes = t.act(|p| p.add("write notes", None)).unwrap();
        t.act(|p| p.work_on(notes));
        let shown = title(&t.planner, &Pomodoro::default(), Utc::now(), false);
        assert!(shown.starts_with(" 00:00:0"), "{shown}");
        assert!(shown.ends_with(" write notes"), "{shown}");
        assert!(
            title(&t.planner, &Pomodoro::default(), Utc::now(), true).starts_with(" ? 00:00:0")
        );
        t.act(|p| p.step_away(Detour::Break));
        let shown = title(&t.planner, &Pomodoro::default(), Utc::now(), false);
        assert!(shown.starts_with(" ◌ 00:00:0"), "{shown}");
        assert!(shown.ends_with(" Break"), "{shown}");
    }

    #[test]
    fn a_pomodoro_shows_its_time_left_after_a_pie() {
        use janner_core::pomodoro::Mode;
        let mut t = Tmp::new();
        let notes = t.act(|p| p.add("write notes", None)).unwrap();
        t.act(|p| p.work_on(notes));
        let soft = Pomodoro {
            mode: Mode::Soft,
            ..Pomodoro::default()
        };
        let now = Utc::now();
        // Just begun: an empty pie, 25 minutes (or a second less) left.
        let shown = title(&t.planner, &soft, now, false);
        assert!(shown.starts_with(" ◯ 2"), "{shown}");
        assert!(shown.ends_with(" write notes"), "{shown}");
        // Halfway, a half; past it, a break earned and how long over.
        let later = |m| now + chrono::TimeDelta::minutes(m);
        assert!(title(&t.planner, &soft, later(13), false).starts_with(" ◑ 1"));
        let earned = title(&t.planner, &soft, later(27), false);
        assert!(earned.starts_with(" ✓ +0"), "{earned}");
    }

    #[test]
    fn long_names_are_cut() {
        let mut t = Tmp::new();
        let long = "a very long task name that would crowd the menu bar out";
        let id = t.act(|p| p.add(long, None)).unwrap();
        t.act(|p| p.work_on(id));
        let shown = title(&t.planner, &Pomodoro::default(), Utc::now(), false);
        // ` 00:00:01 name`: after the clock.
        let name = shown.trim_start().split_once(' ').unwrap().1;
        assert_eq!(name.chars().count(), BAR_NAME);
        assert!(name.ends_with('…'));
    }
}
