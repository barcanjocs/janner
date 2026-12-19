//! Time tracked: sessions of work on a task, and detours from it (see
//! DEVELOPMENT.md, *Time tracking*).

use chrono::{DateTime, TimeDelta, Utc};

/// A step away from work: `i`, `b` and `m` start one, `r` goes back to the
/// task before. A meeting counts as work time; the others don't.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detour {
    Interruption,
    Break,
    Meeting,
}

impl Detour {
    pub fn as_str(self) -> &'static str {
        match self {
            Detour::Interruption => "interruption",
            Detour::Break => "break",
            Detour::Meeting => "meeting",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Detour::Interruption, Detour::Break, Detour::Meeting]
            .into_iter()
            .find(|d| d.as_str() == text)
    }

    pub fn name(self) -> &'static str {
        match self {
            Detour::Interruption => "Interruption",
            Detour::Break => "Break",
            Detour::Meeting => "Meeting",
        }
    }
}

/// Work on a task (`task_id`, with the activity it had when it started),
/// or a detour (no task, no activity): never both, which the db checks.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub id: i64,
    pub started_at: DateTime<Utc>,
    /// `None` while it runs; at most one runs.
    pub ended_at: Option<DateTime<Utc>>,
    pub task_id: Option<i64>,
    pub activity: Option<String>,
    pub detour: Option<Detour>,
    /// 1 to 5 (see `FOCUS`): rated just after it ends.
    pub focus: Option<u8>,
}

impl Session {
    /// How long it ran, or has run by `now`.
    pub fn duration(&self, now: DateTime<Utc>) -> TimeDelta {
        (self.ended_at.unwrap_or(now) - self.started_at).max(TimeDelta::zero())
    }

    /// Counts as work time: work on a task, or a meeting.
    pub fn is_work(&self) -> bool {
        matches!(self.detour, None | Some(Detour::Meeting))
    }

    /// Ending it asks how focused it was: work does, and meetings, but
    /// not breaks or interruptions.
    pub fn asks_focus(&self) -> bool {
        self.is_work()
    }
}

/// What each focus rating means, 1 first: from fragmented, many
/// switches, to deep flow.
pub const FOCUS: [&str; 5] = ["bad", "poor", "ok", "good", "great"];

/// "00:42:07": a running clock, hours always two digits.
pub fn fmt_clock(time: TimeDelta) -> String {
    let seconds = time.num_seconds().max(0);
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_counts_seconds() {
        assert_eq!(fmt_clock(TimeDelta::seconds(2527)), "00:42:07");
        assert_eq!(fmt_clock(TimeDelta::seconds(36_000)), "10:00:00");
    }

    #[test]
    fn detours_read_back() {
        for detour in [Detour::Interruption, Detour::Break, Detour::Meeting] {
            assert_eq!(Detour::parse(detour.as_str()), Some(detour));
        }
        assert_eq!(Detour::parse("Disruption"), None);
    }
}
