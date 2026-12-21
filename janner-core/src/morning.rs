//! The Overview's morning header: how yesterday went, how full today is,
//! what's due soon and the dailies left to rate. A line each, left out
//! when it has nothing to say; the groups under it are what to act on.

use chrono::{Days, Local, NaiveDate, Timelike};

use crate::booking::{NIGHT_ENDS, NIGHT_STARTS};
use crate::days::fmt_day;
use crate::describe::{Said, Tone};
use crate::quick_add::format_estimate;
use crate::views::Views;

/// How many tasks due soon are named before "+N more".
const SOON_NAMED: usize = 3;
/// How far ahead "Soon" looks, in days after today.
const SOON_DAYS: i64 = 3;

/// One line of the header: its label (`Yesterday`) and what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MorningLine {
    pub label: &'static str,
    pub said: Said,
}

impl Views<'_> {
    /// The header's lines, those with something to say.
    pub fn morning(&self) -> Vec<MorningLine> {
        let today = self.planner.today();
        let yesterday = today - Days::new(1);
        [
            ("Yesterday", self.yesterday(yesterday)),
            ("Today", Some(self.today_load(today))),
            ("Soon", self.due_soon(today)),
            ("Dailies", self.unrated(yesterday)),
        ]
        .into_iter()
        .filter_map(|(label, said)| said.map(|said| MorningLine { label, said }))
        .collect()
    }

    /// `worked 5h20 of 6h booked · 3 done · 1 missed`; none on a day with
    /// nothing worked, booked or done.
    fn yesterday(&self, day: NaiveDate) -> Option<Said> {
        let planner = self.planner;
        // Each session's part on that day: one left running counts to
        // midnight, not on into today.
        let bound = |day: NaiveDate| {
            day.and_hms_opt(0, 0, 0)
                .and_then(|t| t.and_local_timezone(Local).earliest())
                .map(|t| t.with_timezone(&chrono::Utc))
        };
        let (Some(from), Some(to)) = (bound(day), bound(day + Days::new(1))) else {
            return None;
        };
        let worked: i64 = planner
            .sessions()
            .iter()
            .filter(|s| s.is_work())
            .map(|s| {
                let end = s.ended_at.unwrap_or(self.now()).min(to);
                (end - s.started_at.max(from)).num_minutes().max(0)
            })
            .sum();
        let bookings = self.day_bookings(day);
        let booked: i64 = bookings.iter().map(|b| b.minutes).sum();
        let done = planner
            .tasks()
            .iter()
            .filter(|t| self.shown(t) && t.parent_id.is_none())
            .filter(|t| {
                t.done_at
                    .is_some_and(|at| at.with_timezone(&Local).date_naive() == day)
            })
            .count();
        let missed = bookings
            .iter()
            .filter(|b| !b.dismissed && planner.worked_on(b.task_id, day).is_zero())
            .count();
        if worked == 0 && booked == 0 && done == 0 {
            return None;
        }
        let mut parts = vec![match (worked, booked) {
            (_, 0) => format!("worked {}", format_estimate(worked)),
            (0, _) => format!("nothing worked of {} booked", format_estimate(booked)),
            _ => format!(
                "worked {} of {} booked",
                format_estimate(worked),
                format_estimate(booked)
            ),
        }];
        if done > 0 {
            parts.push(format!("{done} done"));
        }
        if missed > 0 {
            parts.push(format!("{missed} missed"));
        }
        Some(Said::new(parts.join(" · "), Tone::Detail))
    }

    /// `4h30 booked · 6h free till 22:00 · next 14:00 release notes · 2
    /// due`; a warning when what's booked and left won't fit before the
    /// evening.
    fn today_load(&self, today: NaiveDate) -> Said {
        let planner = self.planner;
        let now = self.local_now();
        // Free time counts from now, or from the morning before then.
        let now_minutes = i64::from(now.hour() * 60 + now.minute()).max(NIGHT_ENDS);
        let bookings = self.day_bookings(today);
        let open = |id: i64| planner.task(id).is_some_and(|t| !t.status.is_closed());
        let booked: i64 = bookings.iter().map(|b| b.minutes).sum();
        // What's booked and still ahead: a timed booking's part after now,
        // an untimed one whole while its task's open.
        let ahead: i64 = bookings
            .iter()
            .filter(|b| open(b.task_id))
            .map(|b| match b.start {
                Some(start) => {
                    let from = i64::from(start.hour() * 60 + start.minute());
                    let to = (from + b.minutes).min(NIGHT_STARTS);
                    (to - from.max(now_minutes)).max(0)
                }
                None => b.minutes,
            })
            .sum();
        // The calendars' meetings today, and their part still ahead.
        let meetings = planner
            .events_on(today)
            .into_iter()
            .filter(|(e, _)| e.busy)
            .filter_map(|(e, m)| m.map(|m| (e, m)))
            .collect::<Vec<_>>();
        let in_meetings: i64 = meetings.iter().map(|(_, (from, to))| to - from).sum();
        let ahead = ahead
            + meetings
                .iter()
                .map(|(_, (from, to))| ((*to).min(NIGHT_STARTS) - (*from).max(now_minutes)).max(0))
                .sum::<i64>();
        let left = (NIGHT_STARTS - now_minutes).max(0);
        let mut parts = vec![match booked {
            0 => "nothing booked".to_string(),
            _ => format!("{} booked", format_estimate(booked)),
        }];
        if in_meetings > 0 {
            parts.push(format!("{} in meetings", format_estimate(in_meetings)));
        }
        let over = ahead > left;
        if left > 0 {
            parts.push(match over {
                true => format!(
                    "{} more than fits before {}",
                    format_estimate(ahead - left),
                    hm(NIGHT_STARTS)
                ),
                false if left == ahead => format!("full till {}", hm(NIGHT_STARTS)),
                false => format!(
                    "{} free till {}",
                    format_estimate(left - ahead),
                    hm(NIGHT_STARTS)
                ),
            });
        }
        // The next booking or meeting, whichever's sooner.
        let booking_next = bookings.iter().filter(|b| open(b.task_id)).filter_map(|b| {
            let start = b.start?;
            let at = i64::from(start.hour() * 60 + start.minute());
            Some((at, planner.task(b.task_id)?.title.as_str()))
        });
        let meeting_next = meetings
            .iter()
            .map(|(e, (from, _))| (*from, e.title.as_str()));
        let next = booking_next
            .chain(meeting_next)
            .filter(|(at, _)| *at >= now_minutes)
            .min_by_key(|(at, _)| *at);
        if let Some((at, title)) = next {
            parts.push(format!("next {} {title}", hm(at)));
        }
        let due = planner
            .tasks()
            .iter()
            .filter(|t| self.shown(t) && !t.status.is_closed() && t.due == Some(today))
            .count();
        if due > 0 {
            parts.push(format!("{due} due"));
        }
        Said::new(
            parts.join(" · "),
            if over { Tone::Warn } else { Tone::Plain },
        )
    }

    /// `release notes due Thu · lamp due tomorrow · +2 more`: open tasks
    /// due in the next few days, soonest first.
    fn due_soon(&self, today: NaiveDate) -> Option<Said> {
        let mut soon = self
            .planner
            .tasks()
            .iter()
            .filter(|t| self.shown(t) && t.parent_id.is_none() && !t.status.is_closed())
            .filter_map(|t| {
                let due = t.due?;
                (1..=SOON_DAYS)
                    .contains(&(due - today).num_days())
                    .then_some((due, t))
            })
            .collect::<Vec<_>>();
        if soon.is_empty() {
            return None;
        }
        soon.sort_by_key(|(due, t)| (*due, t.due_time, t.id));
        let mut parts = soon
            .iter()
            .take(SOON_NAMED)
            .map(|(due, t)| format!("{} due {}", t.title, fmt_day(*due, today)))
            .collect::<Vec<_>>();
        if soon.len() > SOON_NAMED {
            parts.push(format!("+{} more", soon.len() - SOON_NAMED));
        }
        Some(Said::new(parts.join(" · "), Tone::Detail))
    }

    /// `yesterday's not rated: 3`, while some aren't.
    fn unrated(&self, yesterday: NaiveDate) -> Option<Said> {
        let planner = self.planner;
        let unrated = planner
            .dailies()
            .filter(|d| d.created_at.with_timezone(&Local).date_naive() <= yesterday)
            .filter(|d| planner.daily_rating(d.id, yesterday).is_none())
            .count();
        (unrated > 0).then(|| Said::new(format!("yesterday's not rated: {unrated}"), Tone::Warn))
    }
}

/// Minutes from midnight as `22:00`.
fn hm(minutes: i64) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}
