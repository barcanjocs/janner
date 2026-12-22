//! What runs on the window's tick: the planner caught up, pomodoros'
//! steps and their notifications, the calendars; rating focus after work,
//! the focus view, and starting and stopping work from the window.

use gpui_kit::*;
use janner_core::task::Status;
use std::time::Instant;

use crate::app::*;

pub struct Rating {
    pub session: i64,
    pub until: Instant,
}

impl Janner {
    /// What the CLI wrote; the clock and the rating's bar move on.
    pub(crate) fn tick(&mut self, cx: &mut Context<Self>) {
        match self.planner.catch_up() {
            Ok(true) => self.cursor.rebuild(&self.planner, true),
            Ok(false) => {}
            Err(e) => eprintln!("janner: {e}"),
        }
        if self
            .rating
            .as_ref()
            .is_some_and(|r| r.until <= Instant::now())
        {
            self.rating = None;
        }
        if self.focus_view && !self.focus_shown() {
            self.focus_view = false;
        }
        self.pomodoro_tick();
        self.calendars_tick();
        self.watch_away();
        // Open past midnight: the new day's backup (backup.rs; opening
        // made the first).
        let today = self.planner.local_now().date_naive();
        if self.backed_up != today {
            self.backed_up = today;
            if let Err(e) = self.planner.backup_daily() {
                eprintln!("janner: {e}");
            }
        }
        self.refresh_menu_bar();
        cx.notify();
    }

    /// Hard pomodoros' steps (work stopped for its break, the break
    /// ended), and each turn told by a notification: those, and soft
    /// ones' break earned and break over. Not on opening, nor for a step
    /// long past (a Janner closed meanwhile catching up).
    pub(crate) fn pomodoro_tick(&mut self) {
        use janner_core::pomodoro::Phase;
        let pomodoro = self.settings.pomodoro;
        let now = self.planner.now();
        let fresh = chrono::TimeDelta::minutes(2);
        let before = self.planner.pomodoro(&pomodoro, now);
        let name = self
            .planner
            .running()
            .map(|s| self.planner.session_name(s))
            .unwrap_or_default();
        match self.planner.pomodoro_step(&pomodoro, now) {
            Ok(Some(done)) => {
                if let Err(e) = self.planner.record(done.change) {
                    eprintln!("janner: {e}");
                }
                self.cursor.rebuild(&self.planner, true);
                let told = match before {
                    Some(Phase::Earned { over }) if over < fresh => Some((
                        "Pomodoro done: break time",
                        done.summary
                            .trim_start_matches("Pomodoro done: ")
                            .to_string(),
                    )),
                    Some(Phase::Rested { over }) if over < fresh => Some((
                        "Break's over",
                        match self.planner.last_work_task() {
                            Some(task) => format!(
                                "Back to {}? r gets back to it, w on something else.",
                                task.title
                            ),
                            None => "w starts on something.".to_string(),
                        },
                    )),
                    _ => None,
                };
                if let Some((title, body)) = told {
                    self.notify(title, &body);
                }
                self.to_say = Some(done.summary);
            }
            Ok(None) => {}
            Err(e) => eprintln!("janner: {e}"),
        }
        // Soft ones' turns: the phase changing under the same session.
        let after = self.planner.pomodoro(&pomodoro, now);
        let session = self.planner.running().map(|s| s.id);
        let seen = session
            .zip(after)
            .map(|(id, p)| (id, std::mem::discriminant(&p)));
        let last = std::mem::replace(&mut self.last_phase, seen);
        let same_session = last.zip(seen).is_some_and(|(a, b)| a.0 == b.0);
        if pomodoro.mode == janner_core::pomodoro::Mode::Soft && same_session && last != seen {
            match after {
                Some(Phase::Earned { .. }) => self.notify(
                    "Break earned",
                    &format!(
                        "{} on {name}. b takes the break.",
                        janner_core::quick_add::format_estimate(i64::from(pomodoro.work))
                    ),
                ),
                Some(Phase::Rested { .. }) => {
                    let body = match self.planner.last_work_task() {
                        Some(task) => {
                            format!(
                                "Back to {}? r gets back to it, w on something else.",
                                task.title
                            )
                        }
                        None => "w starts on something.".to_string(),
                    };
                    self.notify("Break's over", &body)
                }
                _ => {}
            }
        }
    }

    /// A notification, with the pomodoros' sound setting.
    pub(crate) fn notify(&self, title: &str, body: &str) {
        if let Some(notifier) = &self.notifier {
            notifier.send(title, body, self.settings.pomodoro.sound);
        }
    }

    /// The calendars' meetings read again when there's something new;
    /// what went wrong, said once.
    pub(crate) fn calendars_tick(&mut self) {
        if self.calendars.is_none() {
            self.calendars = self
                .data_dir()
                .map(|d| janner_core::calendar::Sync::new(&d));
        }
        let today = self.planner.today();
        let Some(fresh) = self
            .calendars
            .as_mut()
            .and_then(|sync| sync.tick(&self.settings.calendars, today))
        else {
            return;
        };
        self.planner.set_events(fresh.events);
        if let Some(error) = fresh.errors.first() {
            self.to_say = Some(format!("Calendars: {error}"));
        }
    }

    /// The running session's rating window, while it's open.
    pub fn rating_open(&self) -> Option<i64> {
        let rating = self.rating.as_ref()?;
        (rating.until > Instant::now()).then_some(rating.session)
    }

    /// The focus view shows while something runs, or while focus is asked.
    pub fn focus_shown(&self) -> bool {
        self.focus_view && (self.planner.running().is_some() || self.rating_open().is_some())
    }

    pub(crate) fn rate(
        &mut self,
        session: i64,
        focus: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rating = None;
        let done = match self.planner.rate(session, focus) {
            Ok(done) => done,
            Err(e) => return self.error(e.to_string(), window, cx),
        };
        if let Err(e) = self.planner.record_with_last(done.change) {
            self.error(e.to_string(), window, cx);
        }
        self.cursor.rebuild(&self.planner, true);
        self.notice(format!("{} u undoes.", done.summary), window, cx);
    }

    pub fn rate_now(&mut self, focus: u8, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.rating_open() {
            self.rate(session, focus, window, cx);
            cx.notify();
        }
    }

    /// `f`: the session alone, large; with nothing running, how to start.
    pub(crate) fn open_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.planner.running().is_none() {
            return self.notice(
                "Nothing is being worked on: w works on the selected task.",
                window,
                cx,
            );
        }
        self.focus_view = true;
    }
    /// Work on task `id`; on the one that runs, stop.
    pub fn toggle_work(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .planner
            .running()
            .is_some_and(|s| s.task_id == Some(id))
        {
            let result = self.planner.stop();
            return self.act(result, window, cx);
        }
        let result = self.planner.work_on(id);
        self.act(result, window, cx);
    }

    /// From the strip: the task being worked on, selected in a view that
    /// lists it, its details beside.
    pub fn go_to_running(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.planner.running().and_then(|s| s.task_id) {
            self.go_to_task(id, window, cx);
        }
    }

    /// A task's name, clicked (the strip's, a subtask's, a parent's):
    /// selects it in the list, in this view if it's there (`Cursor::go_to`).
    pub fn go_to_task(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self.cursor.go_to(&self.planner, id) {
            self.set_pane(Pane::List);
            self.detail_item = 0;
            self.scroll_to_selection();
        } else {
            self.notice("It's in no view shown; . shows closed tasks.", window, cx);
        }
        cx.notify();
    }

    pub fn toggle_status_of(
        &mut self,
        id: i64,
        status: Status,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.planner.toggle_status(id, status);
        self.act(result, window, cx);
    }
}
