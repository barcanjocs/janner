//! What the menu bar item (menubar.rs) says and offers: the clock and the
//! running task in the bar; in its menu, what's running and the session's
//! moves (stop, step away, come back, note it), what's booked now to
//! start, and Janner itself.

use chrono::{DateTime, Local, NaiveTime, Utc};
use gpui_kit::*;
use janner_core::describe::fmt_slot;
use janner_core::planner::Planner;
use janner_core::quick_add;
use janner_core::session::{Detour, fmt_clock};

use crate::app::{Janner, Purpose};
use crate::away::{Answer, Away, hm};
use crate::menubar::{self, Entry};

/// What a menu item does; its tag is its index in `Janner::menu_actions`.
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

/// The longest a task's name runs in the bar, and in the menu.
const BAR_NAME: usize = 24;
const MENU_NAME: usize = 48;

fn cut(text: &str, most: usize) -> String {
    match text.chars().count() > most {
        true => format!("{}…", text.chars().take(most - 1).collect::<String>()),
        false => text.to_string(),
    }
}

/// The entries and, alongside, what each tag does.
#[derive(Default)]
struct Menu {
    entries: Vec<Entry>,
    actions: Vec<MenuAction>,
}

impl Menu {
    fn action(&mut self, text: impl Into<String>, action: MenuAction) -> Entry {
        self.actions.push(action);
        Entry::Action(text.into(), self.actions.len() as isize - 1)
    }

    fn push_action(&mut self, text: impl Into<String>, action: MenuAction) {
        let entry = self.action(text, action);
        self.entries.push(entry);
    }

    fn push(&mut self, entry: Entry) {
        self.entries.push(entry);
    }
}

/// What the menu bar says after the logo: ` 00:42:07 write the release
/// notes` while working, ` ◌ 00:05:12 Break` stepped away, ` ?` before
/// either while time away waits to be told; nothing with nothing running
/// (the logo alone).
fn title(planner: &Planner, now: DateTime<Utc>, asking: bool) -> String {
    let Some(running) = planner.running() else {
        return String::new();
    };
    let mark = match running.detour {
        _ if asking => "? ",
        Some(_) => "◌ ",
        None => "",
    };
    format!(
        " {mark}{} {}",
        fmt_clock(running.duration(now)),
        cut(&planner.session_name(running), BAR_NAME)
    )
}

fn menu(planner: &Planner, now: DateTime<Utc>, clock: NaiveTime, away: Option<&Away>) -> Menu {
    let mut menu = Menu::default();
    // The question first: it's what's waiting.
    if let Some(away) = away {
        menu.push(Entry::Label(format!("Away {}", away.span())));
        menu.push_action(
            "It was a break",
            MenuAction::Away(Answer::Was(Detour::Break)),
        );
        menu.push_action(
            "It was a meeting",
            MenuAction::Away(Answer::Was(Detour::Meeting)),
        );
        menu.push_action("It was work", MenuAction::Away(Answer::Work));
        menu.push_action(
            format!("I'd stopped at {}", hm(away.since)),
            MenuAction::Away(Answer::Stopped),
        );
        menu.push(Entry::Separator);
    }
    let running = planner.running();
    let running_task = running.and_then(|s| s.task_id);
    let last = planner.last_work_task();
    match running {
        Some(session) if session.detour.is_none() => {
            if let Some(task) = running_task.and_then(|id| planner.task(id)) {
                menu.push(Entry::Label(cut(&task.title, MENU_NAME)));
                let spent = quick_add::format_estimate(planner.spent(task.id, now).num_minutes());
                let against = match task.estimate_minutes {
                    Some(estimate) => {
                        format!("{spent} of {}", quick_add::format_estimate(estimate))
                    }
                    None => format!("{spent} on it"),
                };
                let line = match planner.project(task.project_id) {
                    Some(project) => format!("{} · {against}", project.name),
                    None => against,
                };
                menu.push(Entry::Label(line));
                menu.push(Entry::Separator);
                menu.push_action("Stop", MenuAction::Stop);
                let away = [Detour::Interruption, Detour::Break, Detour::Meeting]
                    .map(|detour| menu.action(detour.name(), MenuAction::StepAway(detour)));
                menu.push(Entry::Sub("Step away".to_string(), away.to_vec()));
                menu.push_action("Write a note…", MenuAction::Note(task.id));
            }
        }
        Some(session) => {
            let since = session.started_at.with_timezone(&Local).format("%H:%M");
            menu.push(Entry::Label(format!(
                "{} since {since}",
                planner.session_name(session)
            )));
            menu.push(Entry::Separator);
            if let Some(task) = last {
                menu.push_action(
                    format!("Back to {}", cut(&task.title, MENU_NAME)),
                    MenuAction::Resume,
                );
            }
            menu.push_action("Stop", MenuAction::Stop);
        }
        None => {
            menu.push(Entry::Label("Not working".to_string()));
            if let Some(task) = last.filter(|t| !t.status.is_closed()) {
                menu.push(Entry::Separator);
                menu.push_action(
                    format!("Resume {}", cut(&task.title, MENU_NAME)),
                    MenuAction::Resume,
                );
            }
        }
    }

    // What's booked now, but not what's running.
    let booked = planner
        .booked_now(clock)
        .into_iter()
        .filter(|(task, _)| Some(task.id) != running_task)
        .collect::<Vec<_>>();
    if !booked.is_empty() {
        menu.push(Entry::Separator);
        menu.push(Entry::Label("Booked now".to_string()));
        for (task, booking) in booked {
            menu.push_action(
                format!(
                    "Start {} · {}",
                    cut(&task.title, MENU_NAME),
                    fmt_slot(booking.slot())
                ),
                MenuAction::Start(task.id),
            );
        }
    }

    menu.push(Entry::Separator);
    menu.push_action("Open Janner", MenuAction::Open);
    menu.push_action("Quit Janner", MenuAction::Quit);
    menu
}

impl Janner {
    /// The bar's title and menu as things are now; each changes in
    /// AppKit only when it differs.
    pub fn refresh_menu_bar(&mut self) {
        if self.menu_bar.is_none() {
            return;
        }
        let title = title(&self.planner, Utc::now(), self.away.is_some());
        let menu = menu(
            &self.planner,
            Utc::now(),
            Local::now().time(),
            self.away.as_ref(),
        );
        let Some(bar) = self.menu_bar.as_mut() else {
            return;
        };
        bar.set_title(&title);
        // The tags' meanings change with the menu, never apart from it.
        if bar.set_menu(menu.entries) {
            self.menu_actions = menu.actions;
        }
    }

    /// A menu item picked, by its tag.
    pub fn menu_pick(&mut self, tag: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = usize::try_from(tag)
            .ok()
            .and_then(|i| self.menu_actions.get(i))
            .copied()
        else {
            return;
        };
        match action {
            MenuAction::Stop => self.stop(window, cx),
            MenuAction::StepAway(detour) => self.detour(detour, window, cx),
            MenuAction::Resume => self.resume(window, cx),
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

    /// Janner in front: unhidden, its window raised.
    fn show_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        menubar::unhide();
        cx.activate(true);
        window.activate_window();
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use chrono::{NaiveTime, Utc};
    use janner_core::actions::Done;
    use janner_core::db::{Db, DbError};
    use janner_core::planner::Planner;
    use janner_core::session::Detour;

    // Not `super::*`: through gpui_kit's glob, GPUI's `test` attribute
    // would stand in for Rust's.
    use super::{BAR_NAME, Menu, MenuAction, menu, title};
    use crate::away::{Answer, Away};
    use crate::menubar::Entry;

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

        fn menu(&self, clock: NaiveTime) -> Menu {
            menu(&self.planner, Utc::now(), clock, None)
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// The menu as lines: `—` a separator, `>` a submenu's entries.
    fn lines(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .flat_map(|entry| match entry {
                Entry::Action(text, _) | Entry::Label(text) => vec![text.clone()],
                Entry::Separator => vec!["—".to_string()],
                Entry::Sub(text, entries) => std::iter::once(text.clone())
                    .chain(lines(entries).into_iter().map(|l| format!("> {l}")))
                    .collect(),
            })
            .collect()
    }

    /// What picking the entry titled `text` does.
    fn picks(menu: &Menu, text: &str) -> MenuAction {
        fn find(entries: &[Entry], text: &str) -> Option<isize> {
            entries.iter().find_map(|entry| match entry {
                Entry::Action(t, tag) if t == text => Some(*tag),
                Entry::Sub(_, entries) => find(entries, text),
                _ => None,
            })
        }
        let tag = find(&menu.entries, text).unwrap_or_else(|| panic!("no {text}"));
        menu.actions[tag as usize]
    }

    fn at(hour: u32, minute: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(hour, minute, 0).unwrap()
    }

    #[test]
    fn the_menu_follows_the_session() {
        let mut t = Tmp::new();
        let noon = at(12, 0);
        // Nothing yet.
        assert_eq!(title(&t.planner, Utc::now(), false), "");
        assert_eq!(
            lines(&t.menu(noon).entries),
            ["Not working", "—", "Open Janner", "Quit Janner"]
        );

        // Working: the task, its time, the session's moves.
        let notes = t
            .act(|p| p.add("write notes p:janner est:1h", None))
            .unwrap();
        t.act(|p| p.work_on(notes));
        let shown = title(&t.planner, Utc::now(), false);
        assert!(shown.starts_with(" 00:00:0"), "{shown}");
        assert!(shown.ends_with(" write notes"), "{shown}");
        let menu = t.menu(noon);
        assert_eq!(
            lines(&menu.entries),
            [
                "write notes",
                "janner · 0m of 1h",
                "—",
                "Stop",
                "Step away",
                "> Interruption",
                "> Break",
                "> Meeting",
                "Write a note…",
                "—",
                "Open Janner",
                "Quit Janner",
            ]
        );
        assert_eq!(picks(&menu, "Stop"), MenuAction::Stop);
        assert_eq!(picks(&menu, "Break"), MenuAction::StepAway(Detour::Break));
        assert_eq!(picks(&menu, "Write a note…"), MenuAction::Note(notes));
        assert_eq!(picks(&menu, "Quit Janner"), MenuAction::Quit);

        // Stepped away: back to the task, or stop.
        t.act(|p| p.step_away(Detour::Break));
        assert!(title(&t.planner, Utc::now(), false).starts_with(" ◌ 00:00:0"));
        assert!(title(&t.planner, Utc::now(), false).ends_with(" Break"));
        let menu = t.menu(noon);
        let shown = lines(&menu.entries);
        assert!(shown[0].starts_with("Break since "), "{shown:?}");
        assert_eq!(shown[1..4], ["—", "Back to write notes", "Stop"]);
        assert_eq!(picks(&menu, "Back to write notes"), MenuAction::Resume);

        // Stopped: resume the last task.
        t.act(|p| p.stop());
        let menu = t.menu(noon);
        assert_eq!(
            lines(&menu.entries)[..3],
            ["Not working", "—", "Resume write notes"]
        );
        assert_eq!(picks(&menu, "Resume write notes"), MenuAction::Resume);
    }

    #[test]
    fn what_is_booked_now_can_be_started_but_not_what_runs() {
        let mut t = Tmp::new();
        let today = t.planner.today();
        let bank = t.act(|p| p.add("call the bank", None)).unwrap();
        let rent = t.act(|p| p.add("pay rent", None)).unwrap();
        t.act(|p| p.book(bank, today, 9 * 60, 60));
        t.act(|p| p.book(rent, today, 9 * 60, 30));
        let menu = t.menu(at(9, 15));
        assert_eq!(
            picks(&menu, "Start call the bank · 09:00–10:00"),
            MenuAction::Start(bank)
        );
        assert_eq!(
            picks(&menu, "Start pay rent · 09:00–09:30"),
            MenuAction::Start(rent)
        );
        // Outside the slots, nothing's offered.
        assert!(!lines(&t.menu(at(10, 0)).entries).contains(&"Booked now".to_string()));
        // The one running isn't offered again.
        t.act(|p| p.work_on(bank));
        let shown = lines(&t.menu(at(9, 15)).entries);
        assert!(!shown.iter().any(|l| l.starts_with("Start call the bank")));
        assert!(shown.contains(&"Start pay rent · 09:00–09:30".to_string()));
    }

    #[test]
    fn time_away_is_asked_about_first() {
        let mut t = Tmp::new();
        let id = t.act(|p| p.add("write", None)).unwrap();
        t.act(|p| p.work_on(id));
        let session = t.planner.running().unwrap().id;
        let since = "2026-12-19T12:03:00Z".parse().unwrap();
        let back = since + chrono::TimeDelta::minutes(62);
        let away = Away {
            session,
            since,
            back,
        };
        assert!(title(&t.planner, Utc::now(), true).starts_with(" ? 00:00:0"));
        let menu = menu(&t.planner, Utc::now(), at(12, 0), Some(&away));
        let shown = lines(&menu.entries);
        assert!(
            shown[0].starts_with("Away ") && shown[0].ends_with(" · 1h02"),
            "{shown:?}"
        );
        assert_eq!(
            shown[1..4],
            ["It was a break", "It was a meeting", "It was work"]
        );
        assert!(shown[4].starts_with("I'd stopped at "), "{shown:?}");
        assert_eq!((shown[5].as_str(), shown[6].as_str()), ("—", "write"));
        assert_eq!(
            picks(&menu, "It was a break"),
            MenuAction::Away(Answer::Was(Detour::Break))
        );
        assert_eq!(picks(&menu, "It was work"), MenuAction::Away(Answer::Work));
        assert_eq!(picks(&menu, &shown[4]), MenuAction::Away(Answer::Stopped));
    }

    #[test]
    fn long_names_are_cut() {
        let mut t = Tmp::new();
        let long = "a very long task name that would crowd the menu bar out";
        let id = t.act(|p| p.add(long, None)).unwrap();
        t.act(|p| p.work_on(id));
        let shown = title(&t.planner, Utc::now(), false);
        // ` 00:00:01 name`: after the clock.
        let name = shown.trim_start().split_once(' ').unwrap().1;
        assert_eq!(name.chars().count(), BAR_NAME);
        assert!(name.ends_with('…'));
    }
}
