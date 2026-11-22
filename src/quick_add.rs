//! Quick add: a task as one line of text, in the style of Jiary's
//! `/rewind` search. Words with a prefix set fields, the rest is the
//! title: `write release notes p:jiary due:fri on:mon est:1h every:week`.
//!
//! - `p:` project, `due:` due date, `on:` scheduled day, `est:` estimate,
//!   `every:` repeat rule (see repeat.rs), and `@` the activity
//!   (`@writing`, `@"deep work"`).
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
use crate::task::{Draft, Task};

const PREFIXES: [&str; 5] = ["p", "due", "on", "est", "every"];

pub fn parse(input: &str, today: NaiveDate) -> Result<Draft, String> {
    let mut draft = Draft::default();
    let mut title = Vec::new();
    let mut seen = Vec::new();
    for word in words(input) {
        if let Some(activity) = activity(&word) {
            if draft.activity.is_some() {
                return Err("@ is there twice.".to_string());
            }
            draft.activity = Some(activity.to_string());
            continue;
        }
        let Some((prefix, value)) = prefixed(&word) else {
            title.push(word.text);
            continue;
        };
        if seen.contains(&prefix) {
            return Err(format!("{prefix}: is there twice."));
        }
        seen.push(prefix);
        if value.trim().is_empty() {
            return Err(format!("{prefix}: needs a value."));
        }
        match prefix {
            "p" => draft.project = Some(value.trim().to_string()),
            "due" => draft.due = Some(parse_date(value, today)?),
            "on" => draft.scheduled = Some(parse_date(value, today)?),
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

/// A project's line, as `e` opens it: its name and `@activity`, the
/// activity its tasks' work has unless they say.
pub fn parse_project(input: &str) -> Result<(String, Option<String>), String> {
    let mut name = Vec::new();
    let mut found = None;
    for word in words(input) {
        match activity(&word) {
            Some(_) if found.is_some() => return Err("@ is there twice.".to_string()),
            Some(activity) => found = Some(activity.to_string()),
            None => name.push(word.text),
        }
    }
    Ok((name.join(" "), found))
}

/// A project's line for `parse_project`.
pub fn format_project(name: &str, activity: Option<&str>) -> String {
    let mut words = title_words(name);
    words.extend(activity.map(format_activity));
    words.join(" ")
}

/// `task` as a line `parse` reads back to the same fields, its project
/// named `project`.
pub fn format(task: &Task, project: Option<&str>) -> String {
    let mut words = title_words(&task.title);
    if let Some(project) = project {
        words.push(match project.contains(' ') {
            true => format!("p:\"{project}\""),
            false => format!("p:{project}"),
        });
    }
    if let Some(day) = task.scheduled {
        words.push(format!("on:{day}"));
    }
    if let Some(day) = task.due {
        words.push(format!("due:{day}"));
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
    fn prefixes_set_fields_and_the_rest_is_the_title() {
        let draft = ok("write release notes p:jiary due:fri on:mon est:1h every:week @writing");
        assert_eq!(
            draft,
            Draft {
                title: "write release notes".to_string(),
                project: Some("jiary".to_string()),
                due: Some(date("2026-11-27")),
                scheduled: Some(date("2026-11-23")),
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
        assert_eq!(draft.scheduled, None);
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
            ("x on:mon on:tue", "on: is there twice."),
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
            parent_id: None,
            notes: None,
            status: Status::Todo,
            due: Some(date("2026-12-01")),
            scheduled: Some(date("2026-11-30")),
            estimate_minutes: Some(90),
            repeat: Repeat::parse("mon,thu"),
            created_at: Utc::now(),
            done_at: None,
            series_id: None,
            activity: Some("deep work".to_string()),
        };
        let line = format(&task, Some("side project"));
        assert_eq!(
            line,
            "be \"on:call\" for \"p:x\" \"@home\" p:\"side project\" on:2026-11-30 \
             due:2026-12-01 est:1h30 every:mon,thu @\"deep work\""
        );
        let draft = ok(&line);
        assert_eq!(draft.title, task.title);
        assert_eq!(draft.project.as_deref(), Some("side project"));
        assert_eq!(draft.scheduled, task.scheduled);
        assert_eq!(draft.due, task.due);
        assert_eq!(draft.estimate_minutes, task.estimate_minutes);
        assert_eq!(draft.repeat, task.repeat);
        assert_eq!(draft.activity, task.activity);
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
    fn a_projects_line_is_its_name_and_activity() {
        assert_eq!(
            parse_project("side project @programming"),
            Ok(("side project".to_string(), Some("programming".to_string())))
        );
        assert_eq!(parse_project("home"), Ok(("home".to_string(), None)));
        let line = format_project("@work", Some("deep work"));
        assert_eq!(line, "\"@work\" @\"deep work\"");
        assert_eq!(
            parse_project(&line),
            Ok(("@work".to_string(), Some("deep work".to_string())))
        );
    }
}
