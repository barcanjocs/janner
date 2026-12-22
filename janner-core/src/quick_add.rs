//! Quick add: a task as one line of text, in the style of Jiary's
//! `/rewind` search. Words with a prefix set fields, the rest is the
//! title: `write release notes p:jiary due:fri on:mon est:1h every:week`.
//!
//! - `p:` project, `due:` due date (and maybe a time after it, `due:fri
//!   17:00`), `on:` a booking (`on:mon`, `on:mon 14:00`, `on:mon 14:00
//!   45m`, `on:14:00` for today; as many as wanted), `est:` estimate,
//!   `every:` repeat rule (see repeat.rs), and `@` the activity
//!   (`@writing`, `@"deep work"`).
//! - A booking is `NO_LENGTH` long unless it says, in steps of
//!   `BOOKING_STEP`.
//! - Dates: `today`, `tomorrow`, a weekday (the next one, never today),
//!   `YYYY-MM-DD`. Estimates: `30m`, `1h`, `1h30`.
//! - Quotes make a phrase (`p:"side project"`); a word that starts with a
//!   quote is title text even when it looks like a prefix (`"on:call"`).
//! - Case never matters in prefixes and values (the title and project
//!   names keep theirs).
//!
//! `format` writes a task back as a line that parses to the same fields,
//! for editing. Pure: no db, no UI.

use chrono::{Datelike, Days, NaiveDate};

use crate::repeat::{Repeat, parse_weekday};
use chrono::NaiveTime;

use crate::task::{BOOKING_STEP, Draft, NO_LENGTH, Slot, Task};

const PREFIXES: [&str; 5] = ["p", "due", "on", "est", "every"];

pub fn parse(input: &str, today: NaiveDate) -> Result<Draft, String> {
    let mut draft = Draft::default();
    let mut title = Vec::new();
    let mut seen = Vec::new();
    let words = words(input);
    let mut next = 0;
    while let Some(word) = words.get(next) {
        next += 1;
        if let Some(activity) = activity(word) {
            if draft.activity.is_some() {
                return Err("@ is there twice.".to_string());
            }
            draft.activity = Some(activity.to_string());
            continue;
        }
        let Some((prefix, value)) = prefixed(word) else {
            title.push(word.text.clone());
            continue;
        };
        // Bookings can be as many as wanted.
        if seen.contains(&prefix) && prefix != "on" {
            return Err(format!("{prefix}: is there twice."));
        }
        seen.push(prefix);
        if value.trim().is_empty() {
            return Err(format!("{prefix}: needs a value."));
        }
        match prefix {
            "p" => (draft.project, draft.section) = split_place(value),
            "due" => {
                draft.due = Some(parse_date(value, today)?);
                if let Some(time) = words.get(next).and_then(time_word) {
                    draft.due_time = Some(time);
                    next += 1;
                }
            }
            "on" => draft.bookings.push(slot(value, &words, &mut next, today)?),
            "est" => draft.estimate_minutes = Some(parse_estimate(value)?),
            _ => draft.repeat = Some(Repeat::parse(value).ok_or_else(|| {
                format!(
                    "every:{value} isn't a repeat; try day, weekday, week, month, mon,thu or 2w."
                )
            })?),
        }
    }
    draft.title = title.join(" ");
    if draft.title.is_empty() {
        return Err("A task needs a title.".to_string());
    }
    Ok(draft)
}

/// A booking from `on:`'s `value` (a day, or a time for today) and the
/// time and length that may follow it in `words` from `next`, which it
/// moves past them.
fn slot(value: &str, words: &[Word], next: &mut usize, today: NaiveDate) -> Result<Slot, String> {
    let mut slot = match parse_time(value) {
        Some(time) => Slot {
            day: today,
            start: Some(time),
            minutes: NO_LENGTH,
        },
        None => Slot {
            day: parse_date(value, today)?,
            start: None,
            minutes: NO_LENGTH,
        },
    };
    if slot.start.is_none()
        && let Some(time) = words.get(*next).and_then(time_word)
    {
        slot.start = Some(time);
        *next += 1;
    }
    if let Some(word) = words.get(*next)
        && !word.quoted
        && looks_like_length(&word.text)
    {
        slot.minutes = parse_length(&word.text)?;
        *next += 1;
    }
    Ok(slot)
}

/// Bookings as the details' field writes them: comma-separated, each a
/// day (or a time for today), then maybe a time and a length:
/// `mon 14:00 45m, wed, 16:00`. Empty is none.
pub fn parse_slots(input: &str, today: NaiveDate) -> Result<Vec<Slot>, String> {
    input
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let words = words(part);
            let mut next = 1;
            let slot = slot(&words[0].text, &words, &mut next, today)?;
            match words.get(next) {
                Some(extra) => Err(format!("{} isn't a time or a length.", extra.text)),
                None => Ok(slot),
            }
        })
        .collect()
}

/// Bookings as `parse_slots` reads them.
pub fn format_slots(slots: &[Slot]) -> String {
    slots
        .iter()
        .map(|slot| format_slot(*slot))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `2026-11-23 14:00 45m`: a booking's day, its time when it has one, and
/// its length when it has one.
fn format_slot(slot: Slot) -> String {
    let mut text = slot.day.to_string();
    if let Some(start) = slot.start {
        text.push_str(&format!(" {}", start.format("%H:%M")));
    }
    if slot.minutes != NO_LENGTH {
        text.push_str(&format!(" {}", format_estimate(slot.minutes)));
    }
    text
}

/// `14:00`, `9:30`: a time of day.
pub fn parse_time(value: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(value, "%H:%M").ok()
}

fn time_word(word: &Word) -> Option<NaiveTime> {
    match word.quoted {
        true => None,
        false => parse_time(&word.text),
    }
}

/// `45m`, `1h`, `1h15`: shaped like a length, right or wrong.
fn looks_like_length(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.starts_with(|c: char| c.is_ascii_digit())
        && (lower.ends_with('m') || lower.contains('h'))
        && lower
            .chars()
            .all(|c| c.is_ascii_digit() || c == 'h' || c == 'm')
}

/// A booking's length: an estimate in steps of `BOOKING_STEP`.
pub fn parse_length(value: &str) -> Result<i64, String> {
    let minutes = parse_estimate(value)?;
    match minutes % BOOKING_STEP {
        0 => Ok(minutes),
        over => {
            let down = (minutes - over).max(BOOKING_STEP);
            let up = minutes - over + BOOKING_STEP;
            Err(format!(
                "Bookings go in {BOOKING_STEP}-minute steps; try {} or {}.",
                format_estimate(down),
                format_estimate(up)
            ))
        }
    }
}

/// `janner/docs` as its project and section; `janner` as a project
/// alone. A section is made where it's named, like a project.
pub fn split_place(value: &str) -> (Option<String>, Option<String>) {
    match value.trim().split_once('/') {
        Some((project, section)) => (
            Some(project.trim().to_string()),
            Some(section.trim().to_string()).filter(|s| !s.is_empty()),
        ),
        None => (Some(value.trim().to_string()), None),
    }
}

/// A project's line, as `e` opens it: its name, its `@activity`, its
/// area (`a:work`, made if there's none by that name), its colour
/// (`c:pink`) and its target date (`due:2027-01-31`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectLine {
    pub name: String,
    pub activity: Option<String>,
    pub area: Option<String>,
    /// `c:pink`; `c:none`, or none said, no colour.
    pub color: Option<crate::color::ProjectColor>,
    /// `due:` a day, as a task's due date is written; none said, none.
    pub target: Option<NaiveDate>,
}

/// A project's line, its days (`due:fri`) read from `today`.
pub fn parse_project(input: &str, today: NaiveDate) -> Result<ProjectLine, String> {
    let mut line = ProjectLine::default();
    let mut name = Vec::new();
    for word in words(input) {
        let prefixed = |letter: &str| {
            (!word.quoted)
                .then(|| word.text.split_once(':'))
                .flatten()
                .filter(|(prefix, _)| prefix.eq_ignore_ascii_case(letter))
                .map(|(_, value)| value.trim().to_string())
        };
        if let Some(day) = prefixed("due") {
            if line.target.is_some() {
                return Err("due: is there twice.".to_string());
            }
            line.target = match day.as_str() {
                "" => return Err("due: needs a day.".to_string()),
                "none" => None,
                day => Some(parse_date(day, today)?),
            };
            continue;
        }
        if let Some(color) = prefixed("c") {
            line.color = match color.as_str() {
                "none" | "" => None,
                named => Some(crate::color::ProjectColor::parse(named).ok_or(format!(
                    "{named} isn't a colour: red, orange, yellow, green, teal, blue, indigo, purple, pink, grey or none."
                ))?),
            };
            continue;
        }
        let area = prefixed("a");
        match (activity(&word), area) {
            (Some(_), _) if line.activity.is_some() => return Err("@ is there twice.".to_string()),
            (Some(activity), _) => line.activity = Some(activity.to_string()),
            (None, Some(_)) if line.area.is_some() => return Err("a: is there twice.".to_string()),
            (None, Some(area)) if area.is_empty() => return Err("a: needs an area.".to_string()),
            (None, Some(area)) => line.area = Some(area),
            (None, None) => name.push(word.text),
        }
    }
    line.name = name.join(" ");
    Ok(line)
}

/// A project's line for `parse_project`.
pub fn format_project(
    name: &str,
    activity: Option<&str>,
    area: Option<&str>,
    color: Option<crate::color::ProjectColor>,
    target: Option<NaiveDate>,
) -> String {
    let mut words = title_words(name);
    words.extend(activity.map(format_activity));
    words.extend(area.map(|area| match area.contains(' ') {
        true => format!("a:\"{area}\""),
        false => format!("a:{area}"),
    }));
    words.extend(color.map(|c| format!("c:{}", c.as_str())));
    words.extend(target.map(|day| format!("due:{day}")));
    words.join(" ")
}

/// `task` as a line `parse` reads back to the same fields, its project
/// named `project` and its bookings from today on `bookings`.
pub fn format(task: &Task, project: Option<&str>, bookings: &[Slot]) -> String {
    let mut words = title_words(&task.title);
    if let Some(project) = project {
        words.push(match project.contains(' ') {
            true => format!("p:\"{project}\""),
            false => format!("p:{project}"),
        });
    }
    for slot in bookings {
        words.push(format!("on:{}", format_slot(*slot)));
    }
    if let Some(day) = task.due {
        words.push(match task.due_time {
            Some(time) => format!("due:{day} {}", time.format("%H:%M")),
            None => format!("due:{day}"),
        });
    }
    if let Some(minutes) = task.estimate_minutes {
        words.push(format!("est:{}", format_estimate(minutes)));
    }
    if let Some(rule) = task.repeat {
        words.push(format!("every:{rule}"));
    }
    words.extend(task.activity.as_deref().map(format_activity));
    words.join(" ")
}

/// A title's words, those that would read as a field quoted.
fn title_words(title: &str) -> Vec<String> {
    title
        .split(' ')
        .map(|word| {
            let plain = Word::plain(word);
            match prefixed(&plain).is_some() || activity(&plain).is_some() {
                true => format!("\"{word}\""),
                false => word.to_string(),
            }
        })
        .collect()
}

/// The `@` word the cursor (in chars) ends: where its `@` is, and what's
/// typed after it (a leading quote left out), for Tab to complete.
pub fn activity_at(text: &str, cursor: usize) -> Option<(usize, String)> {
    let before = text.chars().take(cursor).collect::<Vec<_>>();
    let at = before
        .iter()
        .enumerate()
        .rev()
        .find(|&(i, &c)| c == '@' && (i == 0 || before[i - 1] == ' '))?
        .0;
    let typed = before[at + 1..].iter().collect::<String>();
    match typed.strip_prefix('"') {
        // In quotes, until they close.
        Some(quoted) if !quoted.contains('"') => Some((at, quoted.to_string())),
        Some(_) => None,
        None if typed.contains([' ', '"']) => None,
        None => Some((at, typed)),
    }
}

/// An activity as quick add writes it: `@writing`, `@"deep work"`.
pub fn format_activity(activity: &str) -> String {
    match activity.contains(' ') {
        true => format!("@\"{activity}\""),
        false => format!("@{activity}"),
    }
}

/// "30m", "1h", "1h30": quick add's way of writing an estimate.
pub fn format_estimate(minutes: i64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h{m:02}"),
    }
}

struct Word {
    /// Without its quotes.
    text: String,
    /// It started with a quote, so it's title text whatever it says.
    quoted: bool,
}

impl Word {
    fn plain(text: &str) -> Self {
        Self {
            text: text.to_string(),
            quoted: false,
        }
    }
}

/// Splits on spaces outside quotes. An unclosed quote runs to the end.
fn words(input: &str) -> Vec<Word> {
    let mut words = Vec::new();
    let mut current: Option<Word> = None;
    let mut in_quotes = false;
    for c in input.chars() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                current.get_or_insert(Word {
                    text: String::new(),
                    quoted: true,
                });
            }
            ' ' if !in_quotes => words.extend(current.take()),
            _ => current.get_or_insert(Word::plain("")).text.push(c),
        }
    }
    words.extend(current);
    words
}

/// A word's prefix (lowercased) and value, when it has a known prefix.
fn prefixed(word: &Word) -> Option<(&'static str, &str)> {
    if word.quoted {
        return None;
    }
    let (prefix, value) = word.text.split_once(':')?;
    let prefix = PREFIXES
        .into_iter()
        .find(|known| known.eq_ignore_ascii_case(prefix))?;
    Some((prefix, value))
}

/// A word's activity, when it's `@` and one.
fn activity(word: &Word) -> Option<&str> {
    if word.quoted {
        return None;
    }
    word.text.strip_prefix('@').filter(|a| !a.trim().is_empty())
}

pub fn parse_date(value: &str, today: NaiveDate) -> Result<NaiveDate, String> {
    let lower = value.to_lowercase();
    let day = match lower.as_str() {
        "today" => Some(today),
        "tomorrow" => today.checked_add_days(Days::new(1)),
        _ => match parse_weekday(&lower) {
            Some(weekday) => {
                let ahead = (weekday.num_days_from_monday() + 7
                    - today.weekday().num_days_from_monday())
                    % 7;
                let ahead = if ahead == 0 { 7 } else { ahead };
                today.checked_add_days(Days::new(ahead.into()))
            }
            None => NaiveDate::parse_from_str(value, "%Y-%m-%d").ok(),
        },
    };
    day.ok_or_else(|| {
        format!(
            "{value} isn't a date; try today, tomorrow, fri or {}.",
            today
        )
    })
}

pub fn parse_estimate(value: &str) -> Result<i64, String> {
    let lower = value.to_lowercase();
    let number = |text: &str| text.parse::<i64>().ok();
    let minutes = match lower.split_once('h') {
        Some((hours, rest)) => {
            let rest = rest.strip_suffix('m').unwrap_or(rest);
            let minutes = match rest {
                "" => Some(0),
                rest => number(rest).filter(|&m| m < 60),
            };
            number(hours).zip(minutes).map(|(h, m)| h * 60 + m)
        }
        None => lower.strip_suffix('m').and_then(number),
    };
    minutes
        .filter(|&m| m > 0)
        .ok_or_else(|| format!("{value} isn't an estimate; try 30m, 1h or 1h30."))
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;
    use crate::task::Status;

    /// A Sunday.
    fn today() -> NaiveDate {
        date("2026-11-22")
    }

    fn date(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn ok(input: &str) -> Draft {
        parse(input, today()).unwrap_or_else(|e| panic!("{input}: {e}"))
    }

    #[test]
    fn a_slash_names_the_section() {
        let draft = ok("write the intro p:janner/docs");
        assert_eq!(draft.project.as_deref(), Some("janner"));
        assert_eq!(draft.section.as_deref(), Some("docs"));
        let draft = ok("plan p:\"side project/first steps\"");
        assert_eq!(draft.project.as_deref(), Some("side project"));
        assert_eq!(draft.section.as_deref(), Some("first steps"));
        assert_eq!(ok("a p:janner").section, None);
    }

    #[test]
    fn prefixes_set_fields_and_the_rest_is_the_title() {
        let draft = ok("write release notes p:jiary due:fri on:mon est:1h every:week @writing");
        assert_eq!(
            draft,
            Draft {
                title: "write release notes".to_string(),
                project: Some("jiary".to_string()),
                section: None,
                due: Some(date("2026-11-27")),
                due_time: None,
                bookings: vec![Slot {
                    day: date("2026-11-23"),
                    start: None,
                    minutes: NO_LENGTH,
                }],
                estimate_minutes: Some(60),
                repeat: Repeat::parse("week"),
                activity: Some("writing".to_string()),
            }
        );
        // Anywhere in the line, any case, spaces collapsed.
        let draft = ok("DUE:Tomorrow  call   the bank P:Home");
        assert_eq!(draft.title, "call the bank");
        assert_eq!(draft.due, Some(date("2026-11-23")));
        assert_eq!(draft.project.as_deref(), Some("Home"));
    }

    #[test]
    fn quotes() {
        let draft = ok("tidy up p:\"side project\"");
        assert_eq!(draft.project.as_deref(), Some("side project"));
        // A quoted word is title text, even when it looks like a prefix.
        let draft = ok("be \"on:call\" this week");
        assert_eq!(draft.title, "be on:call this week");
        assert!(draft.bookings.is_empty());
        assert_eq!(
            ok("plan @\"deep work\"").activity.as_deref(),
            Some("deep work")
        );
        let draft = ok("email \"@team\"");
        assert_eq!(
            (draft.title.as_str(), draft.activity),
            ("email @team", None)
        );
        // A lone @ is title text.
        assert_eq!(ok("meet @ 3").title, "meet @ 3");
        // Unknown prefixes are title text too, so links survive.
        assert_eq!(
            ok("read https://example.com").title,
            "read https://example.com"
        );
    }

    #[test]
    fn dates() {
        let day = |value: &str| parse_date(value, today());
        assert_eq!(day("today"), Ok(today()));
        assert_eq!(day("tomorrow"), Ok(date("2026-11-23")));
        // The next one, never today (a Sunday).
        assert_eq!(day("sun"), Ok(date("2026-11-29")));
        assert_eq!(day("Saturday"), Ok(date("2026-11-28")));
        assert_eq!(day("2027-01-05"), Ok(date("2027-01-05")));
        assert!(day("someday").is_err());
        assert!(day("2027-02-30").is_err());
    }

    #[test]
    fn estimates() {
        for (value, minutes) in [("30m", 30), ("1h", 60), ("1h30", 90), ("2H05m", 125)] {
            assert_eq!(parse_estimate(value), Ok(minutes), "{value}");
        }
        for bad in ["30", "0m", "1h75", "h", "1.5h", "abc"] {
            assert!(parse_estimate(bad).is_err(), "{bad}");
        }
        assert_eq!(format_estimate(45), "45m");
        assert_eq!(format_estimate(120), "2h");
        assert_eq!(format_estimate(65), "1h05");
    }

    #[test]
    fn mistakes_are_errors_not_title_text() {
        for (input, error) in [
            ("", "A task needs a title."),
            ("p:jiary", "A task needs a title."),
            ("x due:", "due: needs a value."),
            ("x due:mon due:tue", "due: is there twice."),
            (
                "x due:someday",
                "someday isn't a date; try today, tomorrow, fri or 2026-11-22.",
            ),
            ("x est:lots", "lots isn't an estimate; try 30m, 1h or 1h30."),
            ("x @a @b", "@ is there twice."),
        ] {
            assert_eq!(parse(input, today()), Err(error.to_string()), "{input}");
        }
        assert!(parse("x every:fortnight", today()).is_err());
    }

    #[test]
    fn format_reads_back_to_the_same_fields() {
        let task = Task {
            id: 1,
            title: "be on:call for p:x @home".to_string(),
            project_id: Some(1),
            section_id: None,
            position: 1,
            parent_id: None,
            status: Status::Todo,
            due: Some(date("2026-12-01")),
            due_time: parse_time("17:00"),
            estimate_minutes: Some(90),
            repeat: Repeat::parse("mon,thu"),
            created_at: Utc::now(),
            done_at: None,
            series_id: None,
            activity: Some("deep work".to_string()),
            description: None,
        };
        let slots = [
            Slot {
                day: date("2026-11-30"),
                start: parse_time("14:00"),
                minutes: 45,
            },
            Slot {
                day: date("2026-12-01"),
                start: None,
                minutes: NO_LENGTH,
            },
        ];
        let line = format(&task, Some("side project"), &slots);
        assert_eq!(
            line,
            "be \"on:call\" for \"p:x\" \"@home\" p:\"side project\" on:2026-11-30 14:00 45m \
             on:2026-12-01 due:2026-12-01 17:00 est:1h30 every:mon,thu @\"deep work\""
        );
        let draft = ok(&line);
        assert_eq!(draft.title, task.title);
        assert_eq!(draft.project.as_deref(), Some("side project"));
        assert_eq!(draft.bookings, slots);
        assert_eq!((draft.due, draft.due_time), (task.due, task.due_time));
        assert_eq!(draft.estimate_minutes, task.estimate_minutes);
        assert_eq!(draft.repeat, task.repeat);
        assert_eq!(draft.activity, task.activity);
    }

    #[test]
    fn bookings_take_a_time_and_a_length() {
        let at = |t: &str| parse_time(t);
        let draft = ok("review on:mon 14:00 45m on:wed on:16:00 1h");
        assert_eq!(draft.title, "review");
        assert_eq!(
            draft.bookings,
            [
                Slot {
                    day: date("2026-11-23"),
                    start: at("14:00"),
                    minutes: 45
                },
                // No length given: none.
                Slot {
                    day: date("2026-11-25"),
                    start: None,
                    minutes: NO_LENGTH
                },
                Slot {
                    day: today(),
                    start: at("16:00"),
                    minutes: 60
                },
            ]
        );
        // A time or length only right after on:; elsewhere they're words.
        assert_eq!(ok("meet at 14:00").title, "meet at 14:00");
        assert_eq!(
            parse("x on:mon 20m", today()),
            Err("Bookings go in 15-minute steps; try 15m or 30m.".to_string())
        );
        // A due time after due:.
        let draft = ok("file taxes due:fri 17:00");
        assert_eq!(draft.due_time, at("17:00"));
        // The details' field: comma-separated.
        assert_eq!(
            parse_slots("mon 14:00 45m, wed", today()).unwrap(),
            draft_slots(&[
                ("2026-11-23", Some("14:00"), 45),
                ("2026-11-25", None, NO_LENGTH)
            ])
        );
        assert!(parse_slots("", today()).unwrap().is_empty());
        assert!(parse_slots("mon soon", today()).is_err());
        let slots = parse_slots("mon 14:00 45m, wed", today()).unwrap();
        assert_eq!(parse_slots(&format_slots(&slots), today()).unwrap(), slots);
    }

    fn draft_slots(slots: &[(&str, Option<&str>, i64)]) -> Vec<Slot> {
        slots
            .iter()
            .map(|&(day, start, minutes)| Slot {
                day: date(day),
                start: start.and_then(parse_time),
                minutes,
            })
            .collect()
    }

    #[test]
    fn the_activity_being_typed() {
        assert_eq!(activity_at("plan @wri", 9), Some((5, "wri".to_string())));
        assert_eq!(activity_at("@", 1), Some((0, String::new())));
        assert_eq!(
            activity_at("plan @\"deep w", 13),
            Some((5, "deep w".to_string()))
        );
        // The cursor past the word, or an @ inside one: nothing.
        assert_eq!(activity_at("plan @wri p:x", 13), None);
        assert_eq!(activity_at("mail a@b", 8), None);
        assert_eq!(activity_at("plan @\"deep\" x", 14), None);
        // Only what's before the cursor counts.
        assert_eq!(activity_at("plan @wri p:x", 7), Some((5, "w".to_string())));
    }

    #[test]
    fn a_projects_line_is_its_name_activity_and_area() {
        let line = |name: &str, activity: Option<&str>, area: Option<&str>| ProjectLine {
            name: name.to_string(),
            activity: activity.map(str::to_string),
            area: area.map(str::to_string),
            color: None,
            target: None,
        };
        assert_eq!(
            parse_project("side project @programming a:work", today()),
            Ok(line("side project", Some("programming"), Some("work")))
        );
        assert_eq!(parse_project("home", today()), Ok(line("home", None, None)));
        let text = format_project("@work", Some("deep work"), Some("day job"), None, None);
        assert_eq!(text, "\"@work\" @\"deep work\" a:\"day job\"");
        assert_eq!(
            parse_project(&text, today()),
            Ok(line("@work", Some("deep work"), Some("day job")))
        );
        assert!(parse_project("x a:one a:two", today()).is_err());
        // A colour, written back; none, cleared; not one, said.
        use crate::color::ProjectColor;
        let colored = parse_project("garden c:pink", today()).unwrap();
        assert_eq!(colored.color, Some(ProjectColor::Pink));
        assert_eq!(
            format_project("garden", None, None, colored.color, None),
            "garden c:pink"
        );
        assert_eq!(parse_project("garden c:none", today()).unwrap().color, None);
        assert!(parse_project("garden c:mauve", today()).is_err());
        // A target date: as a due date is written, back as a date.
        let aimed = parse_project("garden due:fri", today()).unwrap();
        assert_eq!(aimed.target, Some(date("2026-11-27")));
        assert_eq!(aimed.name, "garden");
        assert_eq!(
            format_project("garden", None, None, None, aimed.target),
            "garden due:2026-11-27"
        );
        assert_eq!(
            parse_project("garden due:none", today()).unwrap().target,
            None
        );
        assert!(parse_project("garden due:someday", today()).is_err());
        assert!(parse_project("garden due:fri due:mon", today()).is_err());
    }
}
