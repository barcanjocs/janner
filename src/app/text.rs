//! Plain text helpers: wrapping, plurals and days.

use chrono::{Datelike, NaiveDate};

/// Splits `text` into rows of at most `width` chars, breaking after the last
/// space that fits, or mid-word when a word is longer than a row. Every char
/// is kept, so the rows concatenate back to `text`. A trailing empty row is
/// added when the last one is full, so the cursor after it has a place to go.
/// Copied from Jiary.
pub(super) fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let chars = text.chars().collect::<Vec<_>>();
    let mut rows = Vec::new();
    let mut start = 0;
    while chars.len() - start > width {
        let window = &chars[start..start + width];
        let fits_exactly = chars[start + width] == ' ';
        let end = match window.iter().rposition(|&c| c == ' ') {
            Some(space) if !fits_exactly => start + space + 1,
            _ => start + width,
        };
        rows.push(chars[start..end].iter().collect());
        start = end;
    }
    let last = chars[start..].iter().collect::<String>();
    let full = chars.len() - start == width;
    rows.push(last);
    if full {
        rows.push(String::new());
    }
    rows
}

/// "1 command", "3 commands".
pub(super) fn plural(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

/// Cuts `text` to `width` chars, with `…` in the last one when it's cut.
pub(super) fn truncate(text: &str, width: usize) -> String {
    match text.chars().count() <= width {
        true => text.to_string(),
        false if width == 0 => String::new(),
        false => {
            let mut cut = text.chars().take(width - 1).collect::<String>();
            cut.push('…');
            cut
        }
    }
}

/// A day heading: "Today", "Tomorrow", or "Wed 25 Nov".
pub(super) fn day_heading(day: NaiveDate, today: NaiveDate) -> String {
    match (day - today).num_days() {
        0 => "Today".to_string(),
        1 => "Tomorrow".to_string(),
        _ if day.year() == today.year() => day.format("%a %-d %b").to_string(),
        _ => day.format("%a %-d %b %Y").to_string(),
    }
}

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

    #[test]
    fn day_headings_and_truncation() {
        let today: NaiveDate = "2026-11-22".parse().unwrap();
        let heading = |text: &str| day_heading(text.parse().unwrap(), today);
        assert_eq!(heading("2026-11-22"), "Today");
        assert_eq!(heading("2026-11-23"), "Tomorrow");
        assert_eq!(heading("2026-11-25"), "Wed 25 Nov");
        assert_eq!(heading("2027-01-05"), "Tue 5 Jan 2027");
        assert_eq!(truncate("release notes", 20), "release notes");
        assert_eq!(truncate("release notes", 8), "release…");
        assert_eq!(truncate("abc", 0), "");
    }
}
