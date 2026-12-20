//! Time away while a task runs: lunch with the clock still going, the
//! laptop shut on a session. Janner watches for the computer going
//! untouched (or asleep) for `away_minutes` while there's work running,
//! and when you're back asks what that time was: work after all, a
//! break, a meeting, or the end of the work (core's `count_away`).
//!
//! The question waits, in the window and atop the menu bar item's menu,
//! until it's answered or the work it's about has ended.
//!
//! Janner closed, it can't watch: so while work runs it notes the last
//! use of the computer (`last_active`, files.rs), and on opening, with
//! the work still running long after that, asks the same about the time
//! since (a timer left going overnight).

use chrono::{DateTime, Local, TimeDelta, Utc};
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _};
use gpui_kit::*;
use janner_core::session::{Detour, Session};
use janner_core::{files, quick_add};

use crate::app::Janner;

/// Input within this long means someone's at the computer.
const PRESENT: TimeDelta = TimeDelta::seconds(5);
/// How often the last use is noted, while work runs.
const NOTE_EVERY: TimeDelta = TimeDelta::minutes(1);

/// A stretch away from a running task, to ask about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Away {
    /// The work session it happened in.
    pub session: i64,
    pub since: DateTime<Utc>,
    pub back: DateTime<Utc>,
}

/// What the time away was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    /// Work after all (thinking, on paper): it stays as it is.
    Work,
    /// A break or a meeting, and the work going on after it.
    Was(Detour),
    /// The work ended on leaving.
    Stopped,
}

/// Watches for time away: fed a look at each tick, it gives the stretch
/// once you're back.
#[derive(Default)]
pub struct Watch {
    /// Since when nothing's been touched, while that's been long enough.
    since: Option<DateTime<Utc>>,
    /// The tick before: a long gap since means the computer slept.
    last: Option<DateTime<Utc>>,
}

impl Watch {
    /// A look at `now`: `idle`, how long since the last input (`None`
    /// where that isn't known), and when the work running began, if any.
    /// The stretch away, from when it began to the first input after,
    /// once there's input again and it lasted `threshold` (0: never).
    pub fn look(
        &mut self,
        now: DateTime<Utc>,
        idle: Option<TimeDelta>,
        working_since: Option<DateTime<Utc>>,
        threshold: TimeDelta,
    ) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
        let last = self.last.replace(now);
        let Some(start) = working_since.filter(|_| threshold > TimeDelta::zero()) else {
            self.since = None;
            return None;
        };
        let mut earliest = |at: DateTime<Utc>| {
            self.since = Some(self.since.map_or(at, |since| since.min(at)));
        };
        if let Some(last) = last
            && now - last >= threshold
        {
            earliest(last);
        }
        let idle = idle.unwrap_or_default().max(TimeDelta::zero());
        if idle >= threshold {
            earliest(now - idle);
        }
        if idle >= PRESENT {
            return None;
        }
        let since = self.since.take()?.max(start);
        let back = (now - idle).max(since);
        (back - since >= threshold).then_some((since, back))
    }
}

/// How long since the last key, click or mouse move, anywhere.
#[cfg(target_os = "macos")]
pub fn idle() -> Option<TimeDelta> {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
    }
    /// kCGEventSourceStateCombinedSessionState, kCGAnyInputEventType.
    const COMBINED: i32 = 0;
    const ANY_INPUT: u32 = u32::MAX;
    // SAFETY: a plain query, with no pointers.
    let seconds = unsafe { CGEventSourceSecondsSinceLastEventType(COMBINED, ANY_INPUT) };
    seconds
        .is_finite()
        .then(|| TimeDelta::milliseconds((seconds * 1000.) as i64))
}

#[cfg(not(target_os = "macos"))]
pub fn idle() -> Option<TimeDelta> {
    None
}

/// The work an away question can be about: a task, not a detour.
fn working(session: &Session) -> bool {
    session.task_id.is_some() && session.detour.is_none()
}

pub fn hm(at: DateTime<Utc>) -> String {
    at.with_timezone(&Local).format("%H:%M").to_string()
}

impl Away {
    /// `12:03–13:05 · 1h02`
    pub fn span(&self) -> String {
        format!(
            "{}–{} · {}",
            hm(self.since),
            hm(self.back),
            quick_add::format_estimate((self.back - self.since).num_minutes())
        )
    }
}

impl Janner {
    /// One tick's look for time away; a question already waiting grows to
    /// take a later stretch in, and goes once its work has ended.
    pub fn watch_away(&mut self) {
        let working = self.planner.running().filter(|s| working(s)).cloned();
        if self
            .away
            .is_some_and(|away| working.as_ref().is_none_or(|s| s.id != away.session))
        {
            self.away = None;
        }
        let threshold = TimeDelta::minutes(i64::from(self.settings.away_minutes));
        let (now, idle) = (Utc::now(), idle());
        // Someone's here, with work running: noted, for after a close.
        if working.is_some()
            && idle.is_none_or(|idle| idle < PRESENT)
            && self.noted_active.is_none_or(|at| now - at >= NOTE_EVERY)
            && let Some(dir) = self.data_dir()
        {
            self.noted_active = Some(now);
            let _ = files::note_active(&dir, now);
        }
        let seen =
            self.away_watch
                .look(now, idle, working.as_ref().map(|s| s.started_at), threshold);
        if let (Some((since, back)), Some(session)) = (seen, working) {
            match &mut self.away {
                Some(away) => away.back = back,
                None => {
                    self.away = Some(Away {
                        session: session.id,
                        since,
                        back,
                    })
                }
            }
        }
    }

    /// On opening: work still running from before Janner closed, and
    /// the computer last used (with it running) long enough ago to ask
    /// about the time since.
    pub fn ask_about_left_running(&mut self) {
        let threshold = TimeDelta::minutes(i64::from(self.settings.away_minutes));
        let Some(session) = self.planner.running().filter(|s| working(s)) else {
            return;
        };
        let Some(since) = self
            .data_dir()
            .and_then(|dir| files::last_active(&dir))
            .filter(|&at| at > session.started_at)
        else {
            return;
        };
        let back = Utc::now();
        if threshold > TimeDelta::zero() && back - since >= threshold {
            self.away = Some(Away {
                session: session.id,
                since,
                back,
            });
        }
    }

    pub fn answer_away(&mut self, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        let Some(away) = self.away.take() else {
            return;
        };
        let result = match answer {
            Answer::Work => {
                self.notice(format!("Kept {} as work.", away.span()), window, cx);
                return cx.notify();
            }
            Answer::Was(detour) => self.planner.count_away(away.since, away.back, Some(detour)),
            Answer::Stopped => self.planner.count_away(away.since, away.back, None),
        };
        self.act(result, window, cx);
        cx.notify();
    }

    /// A key while the question shows: it takes them all.
    pub fn away_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let answer = match keystroke.key.as_str() {
            "k" | "escape" => Answer::Work,
            "b" => Answer::Was(Detour::Break),
            "m" => Answer::Was(Detour::Meeting),
            "s" => Answer::Stopped,
            _ => return,
        };
        self.answer_away(answer, window, cx);
    }

    pub fn render_away(&self, away: &Away, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let task = self
            .planner
            .running()
            .and_then(|s| self.planner.task(s.task_id?))
            .map_or(String::new(), |t| t.title.clone());
        let minutes = (away.back - away.since).num_minutes();
        let choice = |id: &'static str, label: String, answer: Answer| {
            Button::new(id).small().outline().label(label).on_click(
                cx.listener(move |this, _, window, cx| this.answer_away(answer, window, cx)),
            )
        };
        let content = div()
            .v_flex()
            .gap_3()
            .child(div().text_lg().font_semibold().child(format!(
                "You were away {}",
                quick_add::format_estimate(minutes)
            )))
            .child(div().child(format!(
                "From {} to {}, with {task} running. What was that time?",
                hm(away.since),
                hm(away.back)
            )))
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(choice("away-work", "k  Work".into(), Answer::Work))
                    .child(choice(
                        "away-break",
                        "b  A break".into(),
                        Answer::Was(Detour::Break),
                    ))
                    .child(choice(
                        "away-meeting",
                        "m  A meeting".into(),
                        Answer::Was(Detour::Meeting),
                    ))
                    .child(choice(
                        "away-stopped",
                        format!("s  Stopped at {}", hm(away.since)),
                        Answer::Stopped,
                    )),
            )
            .child(div().text_xs().text_color(theme.muted_foreground).child(
                "A break or a meeting goes in its place, the work carrying on after · \
                 Esc keeps it as work · u undoes",
            ));
        self.panel(560., content, cx)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, TimeDelta, Utc};

    // Not `super::*`: through gpui_kit's glob, GPUI's `test` attribute
    // would stand in for Rust's.
    use super::Watch;

    fn at(minutes: i64) -> DateTime<Utc> {
        "2026-12-19T12:00:00Z".parse::<DateTime<Utc>>().unwrap() + TimeDelta::minutes(minutes)
    }

    fn m(minutes: i64) -> Option<TimeDelta> {
        Some(TimeDelta::minutes(minutes))
    }

    const TEN: TimeDelta = TimeDelta::minutes(10);

    #[test]
    fn away_is_seen_once_back_and_only_when_long_enough() {
        let mut watch = Watch::default();
        let start = Some(at(0));
        assert_eq!(watch.look(at(5), m(0), start, TEN), None);
        // Gone at 10: nothing while away (a look a minute).
        for minute in 11..75 {
            assert_eq!(watch.look(at(minute), m(minute - 10), start, TEN), None);
        }
        // Back at 75, seen a bit later: away from 10 to 75.
        let seen = watch.look(
            at(75) + TimeDelta::seconds(1),
            Some(TimeDelta::seconds(1)),
            start,
            TEN,
        );
        assert_eq!(seen, Some((at(10), at(75))));
        // Once.
        assert_eq!(watch.look(at(76), m(0), start, TEN), None);

        // Five minutes away isn't asked about.
        assert_eq!(watch.look(at(80), m(4), start, TEN), None);
        assert_eq!(watch.look(at(81), m(0), start, TEN), None);
        // Nor with the question off.
        assert_eq!(watch.look(at(120), m(30), start, TimeDelta::zero()), None);
        assert_eq!(watch.look(at(121), m(0), start, TimeDelta::zero()), None);
    }

    #[test]
    fn asleep_counts_from_the_last_tick_and_not_before_the_work() {
        let mut watch = Watch::default();
        assert_eq!(watch.look(at(0), m(0), Some(at(0)), TEN), None);
        // The computer slept from 0 to 50; nothing to say how idle it is.
        assert_eq!(
            watch.look(at(50), None, Some(at(0)), TEN),
            Some((at(0), at(50)))
        );

        // Away since before the work began: from its start.
        let mut watch = Watch::default();
        assert_eq!(watch.look(at(30), m(30), Some(at(20)), TEN), None);
        assert_eq!(
            watch.look(at(60), m(0), Some(at(20)), TEN),
            Some((at(20), at(60)))
        );
        // With no work running, nothing's kept.
        assert_eq!(watch.look(at(100), m(30), None, TEN), None);
        assert_eq!(watch.look(at(101), m(0), Some(at(20)), TEN), None);
    }
}
