//! Pomodoros: work in set stretches with a break after each (asked for
//! 2026-12-20). Off, work runs as long as it runs. Hard, work stops when
//! its stretch is up and a break starts, which ends when it's up too.
//! Soft, nothing stops: past its stretch, work shows a break was earned,
//! and a break taken then shows when it's over.
//!
//! It's read off the sessions, not kept: the work's stretch counts from
//! when its session began, and a break is the pomodoro's when it began as
//! a stretch of work ended (`w` on another task starts a new stretch).
//! Only work begun since they were turned on counts (`since`): turning
//! hard on doesn't cut short what's run longer already.
//! The front ends look each tick (`phase`, and `pomodoro_step` for hard).

use chrono::{DateTime, Local, TimeDelta, Utc};

use crate::actions::Done;
use crate::db::DbError;
use crate::planner::Planner;
use crate::quick_add;
use crate::session::{Detour, Session};

/// Off, hard or soft (`pomodoro` in settings.conf).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Off,
    Hard,
    Soft,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Hard => "hard",
            Mode::Soft => "soft",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Mode::Off, Mode::Hard, Mode::Soft]
            .into_iter()
            .find(|m| m.as_str() == text)
    }
}

/// The work's stretch and the break's, in minutes, unless set.
pub const WORK_DEFAULT: u32 = 25;
pub const BREAK_DEFAULT: u32 = 5;
/// The longest either can be.
pub const MOST: u32 = 240;

/// How pomodoros go: the mode, and how long work and a break last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pomodoro {
    pub mode: Mode,
    pub work: u32,
    pub rest: u32,
    /// When they were last turned on (or changed mode): work from before
    /// isn't theirs.
    pub since: Option<DateTime<Utc>>,
    /// Whether the desktop app's notifications of their turns sound
    /// (`silent` turns it off, `sound` on).
    pub sound: bool,
}

impl Default for Pomodoro {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            work: WORK_DEFAULT,
            rest: BREAK_DEFAULT,
            since: None,
            sound: true,
        }
    }
}

impl Pomodoro {
    /// As typed and shown: `soft 25/5`, `off`.
    pub fn line(&self) -> String {
        let silent = if self.sound { "" } else { " silent" };
        format!("{} {}/{}{silent}", self.mode.as_str(), self.work, self.rest)
    }

    /// In words, for the status line: `Pomodoros soft: 25m work, 5m
    /// break.`
    pub fn describe(&self) -> String {
        match self.mode {
            Mode::Off => "Pomodoros off.".to_string(),
            mode => format!(
                "Pomodoros {}: {} work, {} break{}.",
                mode.as_str(),
                quick_add::format_estimate(i64::from(self.work)),
                quick_add::format_estimate(i64::from(self.rest)),
                if self.sound { "" } else { ", silent" }
            ),
        }
    }

    /// `text` over this one: a mode (`off`, `hard`, `soft`), the
    /// lengths (`50/10`, or `45` for the work alone, minutes), or both,
    /// in either order; what isn't said stays.
    /// Turned on or switched at `now` (see `since`).
    pub fn parse(&self, text: &str, now: DateTime<Utc>) -> Result<Self, String> {
        let next = self.parse_line(text)?;
        Ok(Self {
            // In whole seconds, as sessions' times are kept: work
            // started the same second counts.
            since: match next.mode == self.mode {
                true => self.since,
                false => DateTime::from_timestamp(now.timestamp(), 0),
            },
            ..next
        })
    }

    fn parse_line(&self, text: &str) -> Result<Self, String> {
        let mut next = *self;
        let words = text.split_whitespace().collect::<Vec<_>>();
        if words.is_empty() {
            return Err("Type off, hard or soft, and the minutes: soft 25/5.".to_string());
        }
        let minutes = |m: &str| {
            m.trim_end_matches('m')
                .parse::<u32>()
                .ok()
                .filter(|m| (1..=MOST).contains(m))
                .ok_or(format!("{m}: minutes are 1 to {MOST}."))
        };
        for word in words {
            let word = word.to_lowercase();
            if let Some(mode) = Mode::parse(&word) {
                next.mode = mode;
                continue;
            }
            if matches!(word.as_str(), "silent" | "sound") {
                next.sound = word == "sound";
                continue;
            }
            match word.split_once('/') {
                Some((work, rest)) => {
                    next.work = minutes(work)?;
                    next.rest = minutes(rest)?;
                }
                None if word.chars().next().is_some_and(|c| c.is_ascii_digit()) => {
                    next.work = minutes(&word)?;
                }
                None => {
                    return Err(format!(
                        "{word}: off, hard or soft, minutes as 25/5, or silent or sound."
                    ));
                }
            }
        }
        Ok(next)
    }
}

/// Where a pomodoro is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Working, `left` of the stretch to go.
    Working { left: TimeDelta },
    /// Worked the stretch, `over` it since: a break earned (soft).
    Earned { over: TimeDelta },
    /// On the pomodoro's break, `left` of it to go.
    Resting { left: TimeDelta },
    /// The break's over, `over` since (soft).
    Rested { over: TimeDelta },
}

impl Planner {
    /// Where the pomodoro is at `now`: none while they're off, or
    /// nothing runs that's one's (no work, a break not after one).
    pub fn pomodoro(&self, pomodoro: &Pomodoro, now: DateTime<Utc>) -> Option<Phase> {
        if pomodoro.mode == Mode::Off {
            return None;
        }
        let running = self.running()?;
        let since = pomodoro.since.unwrap_or(DateTime::<Utc>::MIN_UTC);
        let work = TimeDelta::minutes(i64::from(pomodoro.work));
        let rest = TimeDelta::minutes(i64::from(pomodoro.rest));
        let elapsed = running.duration(now);
        if running.task_id.is_some() {
            if running.started_at < since {
                return None;
            }
            return Some(match elapsed < work {
                true => Phase::Working {
                    left: work - elapsed,
                },
                false => Phase::Earned {
                    over: elapsed - work,
                },
            });
        }
        if running.detour == Some(Detour::Break) && self.after_a_stretch(running, work, since) {
            return Some(match elapsed < rest {
                true => Phase::Resting {
                    left: rest - elapsed,
                },
                false => Phase::Rested {
                    over: elapsed - rest,
                },
            });
        }
        None
    }

    /// Whether break `rest` began as a stretch of work (`work` long or
    /// more) ended: the pomodoro's, not a lunch.
    fn after_a_stretch(&self, rest: &Session, work: TimeDelta, since: DateTime<Utc>) -> bool {
        self.sessions().iter().any(|s| {
            s.task_id.is_some()
                && s.started_at >= since
                && s.ended_at == Some(rest.started_at)
                && s.duration(rest.started_at) >= work - TimeDelta::minutes(1)
        })
    }

    /// Hard pomodoros' step, if one's due at `now`: work past its stretch
    /// stopped there for a break; a break past its length ended there.
    /// From where it was due, so a Janner closed meanwhile catches up.
    pub fn pomodoro_step(
        &mut self,
        pomodoro: &Pomodoro,
        now: DateTime<Utc>,
    ) -> Result<Option<Done>, DbError> {
        if pomodoro.mode != Mode::Hard {
            return Ok(None);
        }
        let Some(running) = self.running().cloned() else {
            return Ok(None);
        };
        let due = |minutes: u32| running.started_at + TimeDelta::minutes(i64::from(minutes));
        let done = match self.pomodoro(pomodoro, now) {
            Some(Phase::Earned { .. }) => {
                let at = due(pomodoro.work);
                let name = self.session_name(&running);
                let change = self.db.start_detour(Detour::Break, at)?;
                let until = at + TimeDelta::minutes(i64::from(pomodoro.rest));
                Done::new(
                    change,
                    format!(
                        "Pomodoro done: {} on {name}. Break till {}.",
                        quick_add::format_estimate(i64::from(pomodoro.work)),
                        until.with_timezone(&Local).format("%H:%M")
                    ),
                    None,
                )
            }
            Some(Phase::Rested { .. }) => {
                let change = self.db.stop(due(pomodoro.rest))?;
                Done::new(
                    change,
                    "Break's over: r gets back to it, w on something else.".to_string(),
                    None,
                )
            }
            _ => return Ok(None),
        };
        Ok(Some(done))
    }
}

impl Phase {
    /// As the bars say it: `pomodoro 18:32 left`, `break earned · 02:10
    /// over`, `break 03:00 left`, `break's over · 01:05`.
    pub fn label(&self) -> String {
        match *self {
            Phase::Working { left } => format!("pomodoro {} left", mmss(left)),
            Phase::Earned { over } => format!("break earned · {} over", mmss(over)),
            Phase::Resting { left } => format!("break {} left", mmss(left)),
            Phase::Rested { over } => format!("break's over · {}", mmss(over)),
        }
    }

    /// Whether it's time to change what you're doing: a break earned, or
    /// one over.
    pub fn due(&self) -> bool {
        matches!(self, Phase::Earned { .. } | Phase::Rested { .. })
    }

    /// Whether it's the break's (else the work's).
    pub fn resting(&self) -> bool {
        matches!(self, Phase::Resting { .. } | Phase::Rested { .. })
    }

    /// How far through its stretch, 0 to 1 (1 once it's due).
    pub fn progress(&self, pomodoro: &Pomodoro) -> f32 {
        let (left, of) = match *self {
            Phase::Working { left } => (left, pomodoro.work),
            Phase::Resting { left } => (left, pomodoro.rest),
            Phase::Earned { .. } | Phase::Rested { .. } => return 1.,
        };
        let of = (i64::from(of) * 60).max(1) as f32;
        (1. - left.num_seconds() as f32 / of).clamp(0., 1.)
    }

    /// The time it shows: what's left, or `+02:10` past it.
    pub fn time(&self) -> String {
        match *self {
            Phase::Working { left } | Phase::Resting { left } => mmss(left),
            Phase::Earned { over } | Phase::Rested { over } => format!("+{}", mmss(over)),
        }
    }

    /// What the time is: `left`, `break`, `break earned`, `break's over`.
    pub fn word(&self) -> &'static str {
        match self {
            Phase::Working { .. } => "left",
            Phase::Resting { .. } => "of break left",
            Phase::Earned { .. } => "break earned",
            Phase::Rested { .. } => "break's over",
        }
    }
}

/// A pie for `progress` (0 to 1), by quarters: `◯ ◔ ◑ ◕ ●`, for the
/// menu bar, where only text goes.
pub fn pie(progress: f32) -> char {
    const PIES: [char; 5] = ['◯', '◔', '◑', '◕', '●'];
    PIES[((progress.clamp(0., 1.) * 4.).floor() as usize).min(4)]
}

impl Planner {
    /// The pomodoros done on `day`: its stretches of work as long as
    /// pomodoros' work, since they were turned on.
    pub fn pomodoros_on(
        &self,
        pomodoro: &Pomodoro,
        day: chrono::NaiveDate,
        now: DateTime<Utc>,
    ) -> usize {
        if pomodoro.mode == Mode::Off {
            return 0;
        }
        let since = pomodoro.since.unwrap_or(DateTime::<Utc>::MIN_UTC);
        let work = TimeDelta::minutes(i64::from(pomodoro.work));
        self.sessions()
            .iter()
            .filter(|s| s.task_id.is_some() && s.ended_at.is_some())
            .filter(|s| s.started_at >= since)
            .filter(|s| s.started_at.with_timezone(&Local).date_naive() == day)
            .filter(|s| s.duration(now) >= work - TimeDelta::minutes(1))
            .count()
    }
}

/// A countdown or overrun as the bars show it: `18:32`.
/// An hour or more as hours and minutes: `2h05`.
pub fn mmss(delta: TimeDelta) -> String {
    let seconds = delta.num_seconds().max(0);
    match seconds < 3600 {
        true => format!("{:02}:{:02}", seconds / 60, seconds % 60),
        false => quick_add::format_estimate(seconds / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_sets_what_it_says() {
        let p = Pomodoro::default();
        let now = DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap();
        let later = now + TimeDelta::hours(1);
        assert_eq!(p.line(), "off 25/5");
        let soft = p.parse("soft", now).unwrap();
        assert_eq!((soft.mode, soft.work, soft.rest), (Mode::Soft, 25, 5));
        // Turned on now; the minutes alone keep that.
        assert_eq!(soft.since, Some(now));
        assert_eq!(soft.parse("50/10", later).unwrap().since, Some(now));
        let hard = soft.parse("50/10 hard", later).unwrap();
        assert_eq!(
            (hard.line(), hard.since),
            ("hard 50/10".to_string(), Some(later))
        );
        assert_eq!(hard.parse("45m", later).unwrap().line(), "hard 45/10");
        assert!(p.parse("", now).is_err());
        assert!(p.parse("0/5", now).is_err());
        assert!(p.parse("sometimes", now).is_err());
        // Silent, and back.
        let quiet = hard.parse("silent", later).unwrap();
        assert_eq!(
            (quiet.line(), quiet.sound),
            ("hard 50/10 silent".to_string(), false)
        );
        assert!(quiet.parse("sound", later).unwrap().sound);
        assert_eq!(hard.describe(), "Pomodoros hard: 50m work, 10m break.");
        // Half through 50 minutes: half a pie.
        let half = Phase::Working {
            left: TimeDelta::minutes(25),
        };
        assert_eq!(
            (half.progress(&hard), pie(half.progress(&hard))),
            (0.5, '◑')
        );
        assert_eq!(half.time(), "25:00");
        let over = Phase::Earned {
            over: TimeDelta::seconds(130),
        };
        assert_eq!(
            (over.progress(&hard), over.time()),
            (1., "+02:10".to_string())
        );
        assert_eq!(pie(0.), '◯');
    }
}
