//! Plain text helpers: days.

use chrono::{Datelike, NaiveDate};

/// A day as near as it reads: "today", "tomorrow", "yesterday", "Fri"
/// within the week ahead, "24 Nov" this year, "5 Jan 2027" otherwise.
pub(super) fn fmt_day(day: NaiveDate, today: NaiveDate) -> String {
    match (day - today).num_days() {
        0 => "today".to_string(),
        1 => "tomorrow".to_string(),
        -1 => "yesterday".to_string(),
        2..=6 => day.format("%a").to_string(),
        _ if day.year() == today.year() => day.format("%-d %b").to_string(),
        _ => day.format("%-d %b %Y").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_read_as_near_as_they_are() {
        let today: NaiveDate = "2026-11-22".parse().unwrap();
        let day = |text: &str| fmt_day(text.parse().unwrap(), today);
        assert_eq!(day("2026-11-22"), "today");
        assert_eq!(day("2026-11-23"), "tomorrow");
        assert_eq!(day("2026-11-21"), "yesterday");
        assert_eq!(day("2026-11-27"), "Fri");
        assert_eq!(day("2026-11-29"), "29 Nov");
        assert_eq!(day("2026-11-01"), "1 Nov");
        assert_eq!(day("2027-01-05"), "5 Jan 2027");
    }
}
