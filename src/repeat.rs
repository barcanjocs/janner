//! Repeat rules, quick add's `every:`: `day`, `weekday` (Mon–Fri), `week`,
//! `month`, `year`, weekdays (`mon,thu`), or a count (`2d`, `3w`, `6m`,
//! `1y`). Stored in the db as their text, normalized (`every:1w` is
//! stored as `week`). Pure: no db, no UI.

use chrono::{Datelike, Days, Months, NaiveDate, Weekday};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    Days(u32),
    Weeks(u32),
    Months(u32),
    Years(u32),
    /// On these weekdays: bit 0 is Monday, bit 6 Sunday.
    Weekdays(u8),
}

/// Monday to Friday, as `Repeat::Weekdays` bits.
const WORKDAYS: u8 = 0b001_1111;

impl Repeat {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.to_lowercase();
        match text.as_str() {
            "day" | "daily" => return Some(Repeat::Days(1)),
            "weekday" | "weekdays" => return Some(Repeat::Weekdays(WORKDAYS)),
            "week" | "weekly" => return Some(Repeat::Weeks(1)),
            "month" | "monthly" => return Some(Repeat::Months(1)),
            "year" | "yearly" => return Some(Repeat::Years(1)),
            _ => {}
        }
        if let Some(split) = text.find(|c: char| !c.is_ascii_digit())
            && split > 0
        {
            let count = text[..split].parse::<u32>().ok().filter(|&n| n > 0)?;
            return match &text[split..] {
                "d" => Some(Repeat::Days(count)),
                "w" => Some(Repeat::Weeks(count)),
                "m" => Some(Repeat::Months(count)),
                "y" => Some(Repeat::Years(count)),
                _ => None,
            };
        }
        let mut bits = 0;
        for name in text.split(',') {
            bits |= 1 << parse_weekday(name)?.num_days_from_monday();
        }
        Some(Repeat::Weekdays(bits))
    }

    /// The rule's first day on or after `day`: `day` itself for counted
    /// rules, the first matching weekday for weekday rules.
    pub fn first_from(self, day: NaiveDate) -> NaiveDate {
        match self {
            Repeat::Weekdays(_) if !self.falls_on(day) => self.next(day),
            _ => day,
        }
    }

    /// The occurrence after one on `anchor` that is also after `today`, so
    /// finishing late doesn't leave past occurrences to work through.
    pub fn roll(self, anchor: NaiveDate, today: NaiveDate) -> NaiveDate {
        let mut day = self.next(anchor);
        while day <= today {
            day = self.next(day);
        }
        day
    }

    /// The occurrence after one on `day`. Months and years land on the
    /// same day of the month, or the month's last day when it's shorter.
    fn next(self, day: NaiveDate) -> NaiveDate {
        let next = match self {
            Repeat::Days(n) => day.checked_add_days(Days::new(n.into())),
            Repeat::Weeks(n) => day.checked_add_days(Days::new(7 * u64::from(n))),
            Repeat::Months(n) => day.checked_add_months(Months::new(n)),
            Repeat::Years(n) => day.checked_add_months(Months::new(12 * n)),
            Repeat::Weekdays(_) => (1..=7)
                .filter_map(|n| day.checked_add_days(Days::new(n)))
                .find(|&d| self.falls_on(d)),
        };
        // Only past the year 262143, or for a weekday rule without days
        // (which parse never makes).
        next.unwrap_or(NaiveDate::MAX)
    }

    fn falls_on(self, day: NaiveDate) -> bool {
        match self {
            Repeat::Weekdays(bits) => bits & (1 << day.weekday().num_days_from_monday()) != 0,
            _ => true,
        }
    }
}

impl std::fmt::Display for Repeat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Repeat::Days(1) => write!(f, "day"),
            Repeat::Weeks(1) => write!(f, "week"),
            Repeat::Months(1) => write!(f, "month"),
            Repeat::Years(1) => write!(f, "year"),
            Repeat::Days(n) => write!(f, "{n}d"),
            Repeat::Weeks(n) => write!(f, "{n}w"),
            Repeat::Months(n) => write!(f, "{n}m"),
            Repeat::Years(n) => write!(f, "{n}y"),
            Repeat::Weekdays(WORKDAYS) => write!(f, "weekday"),
            Repeat::Weekdays(bits) => {
                let names = WEEK
                    .iter()
                    .filter(|(day, _, _)| bits & (1 << day.num_days_from_monday()) != 0)
                    .map(|(_, short, _)| *short)
                    .collect::<Vec<_>>();
                write!(f, "{}", names.join(","))
            }
        }
    }
}

/// Each weekday with its short and long name, Monday first.
const WEEK: [(Weekday, &str, &str); 7] = [
    (Weekday::Mon, "mon", "monday"),
    (Weekday::Tue, "tue", "tuesday"),
    (Weekday::Wed, "wed", "wednesday"),
    (Weekday::Thu, "thu", "thursday"),
    (Weekday::Fri, "fri", "friday"),
    (Weekday::Sat, "sat", "saturday"),
    (Weekday::Sun, "sun", "sunday"),
];

/// `mon` or `monday`, any case.
pub fn parse_weekday(name: &str) -> Option<Weekday> {
    let name = name.to_lowercase();
    WEEK.iter()
        .find(|(_, short, long)| name == *short || name == *long)
        .map(|(day, _, _)| *day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    #[test]
    fn parses_and_normalizes() {
        for (text, stored) in [
            ("day", "day"),
            ("Daily", "day"),
            ("1d", "day"),
            ("3d", "3d"),
            ("week", "week"),
            ("2w", "2w"),
            ("month", "month"),
            ("6m", "6m"),
            ("year", "year"),
            ("weekday", "weekday"),
            ("mon,tue,wed,thu,fri", "weekday"),
            ("thu,mon", "mon,thu"),
            ("Sunday", "sun"),
        ] {
            let repeat = Repeat::parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(repeat.to_string(), stored, "{text}");
            assert_eq!(Repeat::parse(stored), Some(repeat));
        }
        for bad in ["", "0d", "2x", "mon,", "fortnight", "d"] {
            assert_eq!(Repeat::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn weekday_names() {
        assert_eq!(parse_weekday("wed"), Some(Weekday::Wed));
        assert_eq!(parse_weekday("Wednesday"), Some(Weekday::Wed));
        assert_eq!(parse_weekday("thursday"), Some(Weekday::Thu));
        assert_eq!(parse_weekday("saturday"), Some(Weekday::Sat));
        assert_eq!(parse_weekday("wednes"), None);
    }

    #[test]
    fn first_day_from_a_start() {
        // 2026-11-22 is a Sunday.
        let sunday = date("2026-11-22");
        assert_eq!(Repeat::Weeks(1).first_from(sunday), sunday);
        assert_eq!(
            Repeat::Weekdays(WORKDAYS).first_from(sunday),
            date("2026-11-23")
        );
        let mondays = Repeat::parse("mon").unwrap();
        assert_eq!(mondays.first_from(date("2026-11-23")), date("2026-11-23"));
    }

    #[test]
    fn rolls_past_today() {
        let week = Repeat::Weeks(1);
        // Done on time, or early: the next one after the anchor.
        assert_eq!(
            week.roll(date("2026-11-23"), date("2026-11-23")),
            date("2026-11-30")
        );
        assert_eq!(
            week.roll(date("2026-11-23"), date("2026-11-20")),
            date("2026-11-30")
        );
        // Three weeks late: the next one still to come, not the missed ones.
        assert_eq!(
            week.roll(date("2026-11-02"), date("2026-11-22")),
            date("2026-11-23")
        );
        // Mondays and Thursdays, finished on a Tuesday: Thursday.
        let rule = Repeat::parse("mon,thu").unwrap();
        assert_eq!(
            rule.roll(date("2026-11-23"), date("2026-11-24")),
            date("2026-11-26")
        );
        // Weekdays skip the weekend.
        assert_eq!(
            Repeat::Weekdays(WORKDAYS).roll(date("2026-11-27"), date("2026-11-27")),
            date("2026-11-30")
        );
    }

    #[test]
    fn months_fall_back_to_the_last_day() {
        let month = Repeat::Months(1);
        assert_eq!(
            month.roll(date("2026-01-31"), date("2026-01-31")),
            date("2026-02-28")
        );
        assert_eq!(
            Repeat::Years(1).roll(date("2028-02-29"), date("2028-02-29")),
            date("2029-02-28")
        );
    }
}
