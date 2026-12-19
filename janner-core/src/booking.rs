//! Booking time slots: how long a new slot for a task starts out, where a
//! day has room for it, and times as they're typed and shown. Times of
//! day are minutes from midnight, in steps of `BOOKING_STEP`.

use chrono::{Local, NaiveDate, NaiveTime, Timelike};

use crate::planner::Planner;
use crate::settings::Settings;
use crate::task::{BOOKING_DEFAULT, BOOKING_STEP, Slot};
use crate::views::Views;

/// The longest a slot starts out (the estimate may want more).
pub const LONGEST_START: i64 = 120;
pub const DAY_MINUTES: i64 = 24 * 60;

/// `minutes` (0 or more) rounded up to a multiple of `step`.
pub fn round_up(minutes: i64, step: i64) -> i64 {
    (minutes + step - 1).div_euclid(step) * step
}

/// A time being typed, as minutes from midnight: `9` and `14` are hours,
/// `930` and `1415` (or `14:15`) hours and minutes, the minutes rounded
/// down to the step. `None` when it can't be a time.
pub fn typed_time(typed: &str) -> Option<i64> {
    let digits = typed.replace(':', "");
    if digits.is_empty() || digits.len() > 4 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (hour, minute) = match (typed.split_once(':'), digits.len()) {
        (Some((h, m)), _) => (h.parse().ok()?, m.parse().unwrap_or(0)),
        (None, 1 | 2) => (digits.parse().ok()?, 0),
        (None, n) => (digits[..n - 2].parse().ok()?, digits[n - 2..].parse().ok()?),
    };
    let (hour, minute): (i64, i64) = (hour, minute);
    (hour < 24 && minute < 60).then(|| hour * 60 + minute / BOOKING_STEP * BOOKING_STEP)
}

/// `minutes` in quick add's way, as a clock: `09:30`.
pub fn clock(minutes: i64) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// The slot on `day` from `start` for `minutes`.
pub fn slot(day: NaiveDate, start: i64, minutes: i64) -> Slot {
    Slot {
        day,
        start: NaiveTime::from_hms_opt((start / 60) as u32, (start % 60) as u32, 0),
        minutes,
    }
}

impl Planner {
    /// How long a new slot for task `id` starts out: what it still needs
    /// (its estimate, less the work so far and what's booked from today),
    /// in steps, at most two hours; else the default.
    pub fn slot_length(&self, id: i64) -> i64 {
        let Some(task) = self.task(id) else {
            return BOOKING_DEFAULT;
        };
        let Some(estimate) = task.estimate_minutes else {
            return BOOKING_DEFAULT;
        };
        let booked: i64 = self
            .bookings_of(id)
            .filter(|b| b.day >= self.today())
            .map(|b| b.minutes)
            .sum();
        let spent = self.spent(id, chrono::Utc::now()).num_minutes();
        let left = estimate - spent - booked;
        match left <= 0 {
            true => BOOKING_DEFAULT,
            false => round_up(left, BOOKING_STEP).min(LONGEST_START),
        }
    }

    /// Where a day's free time starts: now, on today; else the working
    /// day's start.
    pub fn earliest(&self, day: NaiveDate, settings: &Settings) -> i64 {
        let start = i64::from(settings.day_start) * 60;
        match day == self.today() {
            true => {
                let now = Local::now().time();
                start.max(i64::from(now.hour() * 60 + now.minute()))
            }
            false => start,
        }
    }
}

impl<'a> Views<'a> {
    /// The timed bookings on `day` of the tasks shown, as minutes from
    /// midnight, with their task's title.
    pub fn taken(&self, day: NaiveDate) -> Vec<(i64, i64, &'a str)> {
        let planner = self.planner;
        let minutes = |t: NaiveTime| i64::from(t.hour() * 60 + t.minute());
        planner
            .bookings()
            .iter()
            .filter(|b| b.day == day)
            .filter_map(|b| {
                let task = planner.task(b.task_id).filter(|t| self.shown(t))?;
                let start = minutes(b.start?);
                Some((start, start + b.minutes, task.title.as_str()))
            })
            .collect()
    }

    /// The earliest time on `day`, from `from` on, where `minutes` fit
    /// before the working day ends without touching another booking.
    pub fn next_free(
        &self,
        day: NaiveDate,
        from: i64,
        minutes: i64,
        settings: &Settings,
    ) -> Option<i64> {
        let end = i64::from(settings.day_end) * 60;
        let taken = self.taken(day);
        let mut start = round_up(from, BOOKING_STEP);
        while start + minutes <= end {
            match taken
                .iter()
                .find(|&&(a, b, _)| a < start + minutes && b > start)
            {
                Some(&(_, b, _)) => start = round_up(b, BOOKING_STEP),
                None => return Some(start),
            }
        }
        None
    }

    /// The soonest free time on `day` for `minutes`: from now on today,
    /// else from the working day's start.
    pub fn first_free(&self, day: NaiveDate, minutes: i64, settings: &Settings) -> Option<i64> {
        let from = self.planner.earliest(day, settings);
        self.next_free(day, from, minutes, settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_times() {
        let at = |h: i64, m: i64| Some(h * 60 + m);
        assert_eq!(typed_time("9"), at(9, 0));
        assert_eq!(typed_time("14"), at(14, 0));
        assert_eq!(typed_time("930"), at(9, 30));
        assert_eq!(typed_time("1415"), at(14, 15));
        assert_eq!(typed_time("14:15"), at(14, 15));
        assert_eq!(typed_time("9:"), at(9, 0));
        // Down to the step.
        assert_eq!(typed_time("1410"), at(14, 0));
        // On the way to 930, 93 isn't a time yet.
        assert_eq!(typed_time("93"), None);
        for bad in ["25", "960", "12345", ":", ""] {
            assert_eq!(typed_time(bad), None, "{bad}");
        }
    }

    #[test]
    fn clocks_read_as_times() {
        assert_eq!(clock(9 * 60 + 5), "09:05");
        assert_eq!(clock(0), "00:00");
    }

    #[test]
    fn slots_are_made_from_minutes() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let made = slot(day, 14 * 60 + 15, 45);
        assert_eq!(made.start, NaiveTime::from_hms_opt(14, 15, 0));
        assert_eq!((made.day, made.minutes), (day, 45));
        assert_eq!(round_up(50, 15), 60);
        assert_eq!(round_up(45, 15), 45);
    }
}
