//! Calendars, read only: the meetings in the ICS links in `calendars`
//! (settings.conf), shown on the timelines as busy time, so free time,
//! the booking picker and the morning header count them. Nothing is
//! written back.
//!
//! Each link is fetched with the system's `curl` (on every Mac and
//! nearly every Linux; no HTTP or TLS in Janner itself) and kept in
//! `calendars/` in the data dir, so the last copy shows at once on start
//! and offline. The front ends refresh them every `REFRESH_MINUTES`, off
//! the UI's thread.
//!
//! The reader takes what calendars publish: VEVENTs with their start,
//! end or duration, title, and repeats (RRULE, RDATE, EXDATE, expanded
//! by the `rrule` crate over the weeks around today), moved or cancelled
//! occurrences (RECURRENCE-ID), all-day events, and TRANSP:TRANSPARENT
//! ("free") ones, which show but don't take time.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::{
    DateTime, Days, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Timelike, Utc,
};

/// How often the links are fetched again.
pub const REFRESH_MINUTES: u64 = 10;
/// How far either side of today repeats are expanded.
const PAST_DAYS: u64 = 35;
const FUTURE_DAYS: u64 = 120;
/// The most occurrences one repeat gives in that window.
const MAX_OCCURRENCES: u16 = 1000;

/// One occurrence of a meeting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub title: String,
    pub when: When,
    /// Takes time: false for a "free" (transparent) event.
    pub busy: bool,
    /// Where, as the calendar says (a room, an address, a link).
    pub location: Option<String>,
    /// Its description, line breaks kept.
    pub description: Option<String>,
    /// Its own link (URL), if it gives one.
    pub url: Option<String>,
    /// The calendar it's from, by its name (X-WR-CALNAME).
    pub calendar: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Timed {
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    },
    /// Whole days, `first` to `last`, both in.
    AllDay { first: NaiveDate, last: NaiveDate },
}

impl Event {
    /// Its part of `day`, in minutes from midnight (to 1440 when it runs
    /// past), when it's timed and falls on it.
    pub fn minutes_on(&self, day: NaiveDate) -> Option<(i64, i64)> {
        let When::Timed { start, end } = self.when else {
            return None;
        };
        let (start, end) = (start.with_timezone(&Local), end.with_timezone(&Local));
        let at = |t: DateTime<Local>| match t.date_naive().cmp(&day) {
            std::cmp::Ordering::Less => 0,
            std::cmp::Ordering::Equal => i64::from(t.hour() * 60 + t.minute()),
            std::cmp::Ordering::Greater => crate::booking::DAY_MINUTES,
        };
        let (from, to) = (at(start), at(end));
        (to > from || (start.date_naive() == day && from == to)).then_some((from, to.max(from)))
    }

    /// The link to join it by: a video call's (Meet, Zoom, Teams, Webex,
    /// Whereby) in its link, location or description; else its own link.
    pub fn join_link(&self) -> Option<&str> {
        const CALLS: [&str; 6] = [
            "meet.google.com/",
            "zoom.us/",
            "teams.microsoft.com/",
            "teams.live.com/",
            "webex.com/",
            "whereby.com/",
        ];
        let texts = [&self.url, &self.location, &self.description];
        let links = texts.into_iter().flatten().flat_map(|t| {
            t.split(|c: char| c.is_whitespace() || "<>\"'()".contains(c))
                .filter(|w| w.starts_with("https://") || w.starts_with("http://"))
        });
        for link in links {
            let link = link.trim_end_matches(['.', ',', ';']);
            if CALLS.iter().any(|c| link.contains(c)) {
                return Some(link);
            }
        }
        self.url.as_deref()
    }

    /// Whether it's an all-day event on `day`.
    pub fn all_day_on(&self, day: NaiveDate) -> bool {
        matches!(self.when, When::AllDay { first, last } if first <= day && day <= last)
    }
}

/// The links in `calendars`: space or comma separated, `webcal://`
/// read as `https://`.
pub fn links(setting: &str) -> Vec<String> {
    setting
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|l| !l.is_empty())
        .map(|l| match l.strip_prefix("webcal://") {
            Some(rest) => format!("https://{rest}"),
            None => l.to_string(),
        })
        .collect()
}

/// Where link `url`'s last copy is kept.
pub fn cache_path(dir: &Path, url: &str) -> PathBuf {
    // FNV-1a: the same name from one run to the next.
    let hash = url.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    });
    dir.join("calendars").join(format!("{hash:016x}.ics"))
}

/// Fetches `url` with curl and keeps it; what went wrong, if anything.
pub fn fetch(dir: &Path, url: &str) -> Result<(), String> {
    let out = std::process::Command::new("curl")
        .args(["-fsSL", "--max-time", "30", url])
        .output()
        .map_err(|e| format!("couldn't run curl: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("couldn't fetch a calendar: {}", why.trim()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    if !text.contains("BEGIN:VCALENDAR") {
        return Err("a calendar link didn't give a calendar (is it the iCal/ICS link?)".into());
    }
    let path = cache_path(dir, url);
    let parent = path.parent().expect("in calendars/");
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let fresh = path.with_extension("new");
    std::fs::write(&fresh, text.as_bytes())
        .and_then(|_| std::fs::rename(&fresh, &path))
        .map_err(|e| e.to_string())
}

/// Every link's events, from their kept copies, around `today`.
pub fn load(dir: &Path, setting: &str, today: NaiveDate) -> Vec<Event> {
    let mut events = links(setting)
        .iter()
        .filter_map(|url| std::fs::read_to_string(cache_path(dir, url)).ok())
        .flat_map(|text| events(&text, today))
        .collect::<Vec<_>>();
    events.sort_by_key(|e| match e.when {
        When::Timed { start, .. } => (start.date_naive(), Some(start)),
        When::AllDay { first, .. } => (first, None),
    });
    events
}

/// The calendars kept up to date for a front end: their copies read at
/// once, fetched again every `REFRESH_MINUTES` on a thread of their own.
/// `tick` from the front end's own tick says when there's something new.
pub struct Sync {
    dir: PathBuf,
    /// The `calendars` setting and day the events were read for.
    read_for: Option<(String, NaiveDate)>,
    fetched_at: Option<std::time::Instant>,
    fetching: Option<std::sync::mpsc::Receiver<Vec<String>>>,
    /// The last errors said, so the same ones aren't said again.
    said: Vec<String>,
}

/// What `tick` brings: the events to show, and what went wrong (each
/// said once).
pub struct Fresh {
    pub events: Vec<Event>,
    pub errors: Vec<String>,
}

impl Sync {
    /// For the calendars kept in `dir` (the data dir).
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            read_for: None,
            fetched_at: None,
            fetching: None,
            said: Vec::new(),
        }
    }

    /// Fetched again at the next tick (the links just changed).
    pub fn refresh(&mut self) {
        self.fetched_at = None;
    }

    /// Starts a fetch when one's due; the events again when one finished,
    /// the links changed or the day did.
    pub fn tick(&mut self, setting: &str, today: NaiveDate) -> Option<Fresh> {
        let urls = links(setting);
        let mut errors = Vec::new();
        let mut fetched = false;
        if let Some(rx) = &self.fetching {
            match rx.try_recv() {
                Ok(found) => {
                    errors = found;
                    fetched = true;
                    self.fetching = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.fetching = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        let due = self
            .fetched_at
            .is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(REFRESH_MINUTES * 60));
        if due && self.fetching.is_none() && !urls.is_empty() {
            let (tx, rx) = std::sync::mpsc::channel();
            let dir = self.dir.clone();
            let urls = urls.clone();
            std::thread::spawn(move || {
                let errors = urls.iter().filter_map(|u| fetch(&dir, u).err()).collect();
                let _ = tx.send(errors);
            });
            self.fetching = Some(rx);
            self.fetched_at = Some(std::time::Instant::now());
        }
        let wanted = (setting.to_string(), today);
        if !fetched && self.read_for.as_ref() == Some(&wanted) {
            return None;
        }
        self.read_for = Some(wanted);
        // Said once: the same trouble again (still offline) stays quiet.
        errors.dedup();
        let new = match errors == self.said {
            true => Vec::new(),
            false => errors.clone(),
        };
        if fetched {
            self.said = errors;
        }
        Some(Fresh {
            events: load(&self.dir, setting, today),
            errors: new,
        })
    }
}

/// A property: its name, parameters and value, as written.
#[derive(Clone, Debug)]
struct Prop {
    name: String,
    params: Vec<(String, String)>,
    value: String,
    /// The whole line, for `rrule` to read.
    line: String,
}

impl Prop {
    fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// A VEVENT's properties (its alarms' left out).
#[derive(Default, Debug)]
struct Raw {
    props: Vec<Prop>,
}

impl Raw {
    fn get(&self, name: &str) -> Option<&Prop> {
        self.props.iter().find(|p| p.name == name)
    }

    fn all(&self, name: &str) -> impl Iterator<Item = &Prop> {
        self.props.iter().filter(move |p| p.name == name)
    }
}

/// The text's lines, folded ones joined.
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        match (
            line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')),
            lines.last_mut(),
        ) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => lines.push(line.to_string()),
        }
    }
    lines
}

fn prop(line: &str) -> Option<Prop> {
    // The value starts at the first colon outside quotes.
    let mut quoted = false;
    let colon = line.char_indices().find_map(|(i, c)| match c {
        '"' => {
            quoted = !quoted;
            None
        }
        ':' if !quoted => Some(i),
        _ => None,
    })?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.to_ascii_uppercase();
    let params = parts
        .filter_map(|p| p.split_once('='))
        .map(|(n, v)| (n.to_ascii_uppercase(), v.trim_matches('"').to_string()))
        .collect();
    Some(Prop {
        name,
        params,
        value: value.to_string(),
        line: line.to_string(),
    })
}

/// The VEVENTs in a calendar.
fn raws(text: &str) -> Vec<Raw> {
    let mut raws = Vec::new();
    let mut current: Option<Raw> = None;
    // Inside a VEVENT's own components (VALARM): skipped.
    let mut nested = 0;
    for line in unfold(text) {
        let Some(p) = prop(&line) else { continue };
        match (p.name.as_str(), p.value.to_ascii_uppercase().as_str()) {
            ("BEGIN", "VEVENT") => current = Some(Raw::default()),
            ("END", "VEVENT") => raws.extend(current.take()),
            ("BEGIN", _) if current.is_some() => nested += 1,
            ("END", _) if current.is_some() && nested > 0 => nested -= 1,
            _ if nested == 0 => {
                if let Some(raw) = current.as_mut() {
                    raw.props.push(p);
                }
            }
            _ => {}
        }
    }
    raws
}

/// A start or end: a day (all day) or an instant.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stamp {
    Day(NaiveDate),
    At(DateTime<Utc>),
}

fn stamp(p: &Prop) -> Option<Stamp> {
    let value = p.value.trim();
    if p.param("VALUE")
        .is_some_and(|v| v.eq_ignore_ascii_case("DATE"))
        || value.len() == 8
    {
        return NaiveDate::parse_from_str(value, "%Y%m%d")
            .ok()
            .map(Stamp::Day);
    }
    let (value, utc) = match value.strip_suffix('Z') {
        Some(v) => (v, true),
        None => (value, false),
    };
    let naive = NaiveDateTime::parse_from_str(value, "%Y%m%dT%H%M%S").ok()?;
    let at = match (utc, p.param("TZID").and_then(zone)) {
        (true, _) => Utc.from_utc_datetime(&naive),
        (false, Some(tz)) => tz
            .from_local_datetime(&naive)
            .earliest()?
            .with_timezone(&Utc),
        // Floating, or a zone not known by name: the Mac's own.
        (false, None) => Local
            .from_local_datetime(&naive)
            .earliest()?
            .with_timezone(&Utc),
    };
    Some(Stamp::At(at))
}

/// A TZID as a zone: by its IANA name (some calendars put a path before
/// it), or a few of Outlook's Windows names.
fn zone(tzid: &str) -> Option<chrono_tz::Tz> {
    let name = tzid.trim_start_matches('/');
    let name = name.rsplit_once("/zoneinfo/").map_or(name, |(_, n)| n);
    if let Ok(tz) = name.parse::<chrono_tz::Tz>() {
        return Some(tz);
    }
    let iana = match name {
        "GMT Standard Time" => "Europe/London",
        "W. Europe Standard Time" => "Europe/Berlin",
        "Romance Standard Time" => "Europe/Paris",
        "Central Europe Standard Time" => "Europe/Budapest",
        "GTB Standard Time" => "Europe/Athens",
        "Eastern Standard Time" => "America/New_York",
        "Central Standard Time" => "America/Chicago",
        "Mountain Standard Time" => "America/Denver",
        "Pacific Standard Time" => "America/Los_Angeles",
        "AUS Eastern Standard Time" => "Australia/Sydney",
        "Tokyo Standard Time" => "Asia/Tokyo",
        "India Standard Time" => "Asia/Kolkata",
        "UTC" | "Coordinated Universal Time" => "UTC",
        _ => return None,
    };
    iana.parse().ok()
}

/// `PT1H30M`, `P1D`, `P2W` as a span.
fn duration(text: &str) -> Option<TimeDelta> {
    let text = text.trim();
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let text = text.strip_prefix('P')?;
    let mut seconds = 0i64;
    let mut number = String::new();
    for c in text.chars() {
        match c {
            '0'..='9' => number.push(c),
            'T' => {}
            unit => {
                let n: i64 = number.parse().ok()?;
                number.clear();
                seconds += n * match unit {
                    'W' => 7 * 86400,
                    'D' => 86400,
                    'H' => 3600,
                    'M' => 60,
                    'S' => 1,
                    _ => return None,
                };
            }
        }
    }
    Some(TimeDelta::seconds(sign * seconds))
}

/// ICS text's escapes undone: `\,` `\;` `\\`, and `\n` as a space (a
/// title) or a line break (`breaks`, a description).
fn unescape(text: &str, breaks: bool) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (c, c == '\\') {
            (_, true) => match chars.next() {
                Some('n' | 'N') => out.push(if breaks { '\n' } else { ' ' }),
                Some(other) => out.push(other),
                None => {}
            },
            (c, false) => out.push(c),
        }
    }
    out
}

/// A VEVENT made an event at `start`: its length kept from its own start
/// and end (or duration).
fn event_at(raw: &Raw, start: Stamp, length: Length, calendar: Option<&str>) -> Event {
    let text = |name: &str, breaks: bool| {
        raw.get(name)
            .map(|p| unescape(&p.value, breaks).trim().to_string())
            .filter(|t| !t.is_empty())
    };
    let title = raw
        .get("SUMMARY")
        .map(|p| unescape(&p.value, false))
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| "Busy".to_string());
    let busy = raw
        .get("TRANSP")
        .is_none_or(|p| !p.value.eq_ignore_ascii_case("TRANSPARENT"));
    let when = match (start, length) {
        (Stamp::Day(first), Length::Days(days)) => When::AllDay {
            first,
            last: first + Days::new(days.saturating_sub(1).max(0) as u64),
        },
        (Stamp::Day(first), Length::Span(span)) => When::AllDay {
            first,
            last: first + Days::new((span.num_days() - 1).max(0) as u64),
        },
        (Stamp::At(start), Length::Span(span)) => When::Timed {
            start,
            end: start + span,
        },
        (Stamp::At(start), Length::Days(days)) => When::Timed {
            start,
            end: start + TimeDelta::days(days),
        },
    };
    Event {
        title,
        when,
        busy,
        location: text("LOCATION", false),
        description: text("DESCRIPTION", true),
        url: text("URL", false),
        calendar: calendar.map(str::to_string),
    }
}

#[derive(Clone, Copy, Debug)]
enum Length {
    /// All day: how many days.
    Days(i64),
    Span(TimeDelta),
}

fn length(raw: &Raw, start: Stamp) -> Length {
    let end = raw.get("DTEND").and_then(stamp);
    let span = raw.get("DURATION").and_then(|p| duration(&p.value));
    match (start, end, span) {
        (Stamp::Day(a), Some(Stamp::Day(b)), _) => Length::Days((b - a).num_days().max(1)),
        (Stamp::At(a), Some(Stamp::At(b)), _) => Length::Span(b - a),
        (Stamp::Day(_), _, Some(span)) => Length::Days((span.num_days()).max(1)),
        (_, _, Some(span)) => Length::Span(span),
        (Stamp::Day(_), _, None) => Length::Days(1),
        (Stamp::At(_), _, None) => Length::Span(TimeDelta::zero()),
    }
}

/// The occurrences of a repeating VEVENT in the window, by `rrule`
/// reading its own lines; none when it can't.
fn repeats(raw: &Raw, from: DateTime<Utc>, to: DateTime<Utc>) -> Option<Vec<Stamp>> {
    let start = raw.get("DTSTART")?;
    let all_day = matches!(stamp(start)?, Stamp::Day(_));
    // rrule reads TZIDs by IANA name: a Windows one, or a path, is put
    // as UTC instead (the same instants).
    let utc_line = |p: &Prop| match (stamp(p), p.param("TZID")) {
        (Some(Stamp::At(at)), Some(tzid)) if tzid.parse::<chrono_tz::Tz>().is_err() => {
            format!("{}:{}", p.name, at.format("%Y%m%dT%H%M%SZ"))
        }
        _ => p.line.clone(),
    };
    let mut text = utc_line(start);
    for p in raw
        .all("RRULE")
        .chain(raw.all("RDATE"))
        .chain(raw.all("EXDATE"))
    {
        text.push('\n');
        text.push_str(&match p.name.as_str() {
            "RRULE" => p.line.clone(),
            _ => utc_line(p),
        });
    }
    let set: rrule::RRuleSet = text.parse().ok()?;
    let utc = rrule::Tz::Tz(chrono_tz::UTC);
    let result = set
        .after(from.with_timezone(&utc))
        .before(to.with_timezone(&utc))
        .all(MAX_OCCURRENCES);
    Some(
        result
            .dates
            .into_iter()
            .map(|d| match all_day {
                true => Stamp::Day(d.date_naive()),
                false => Stamp::At(d.with_timezone(&Utc)),
            })
            .collect(),
    )
}

/// A calendar's events around `today`: each occurrence of a repeat, moved
/// ones where they went, cancelled ones gone.
pub fn events(text: &str, today: NaiveDate) -> Vec<Event> {
    let raws = raws(text);
    // The calendar's name, before its first event.
    let calendar = unfold(text)
        .iter()
        .take_while(|l| !l.eq_ignore_ascii_case("BEGIN:VEVENT"))
        .filter_map(|l| prop(l))
        .find(|p| p.name == "X-WR-CALNAME")
        .map(|p| unescape(&p.value, false));
    let calendar = calendar.as_deref();
    let midnight = |day: NaiveDate| {
        Local
            .from_local_datetime(&day.and_time(NaiveTime::MIN))
            .earliest()
            .map(|t| t.with_timezone(&Utc))
    };
    let (Some(from), Some(to)) = (
        midnight(today - Days::new(PAST_DAYS)),
        midnight(today + Days::new(FUTURE_DAYS)),
    ) else {
        return Vec::new();
    };
    let cancelled = |raw: &Raw| {
        raw.get("STATUS")
            .is_some_and(|p| p.value.eq_ignore_ascii_case("CANCELLED"))
    };
    // Moved or cancelled occurrences, by their series and original time.
    let mut overridden: HashMap<String, Vec<Stamp>> = HashMap::new();
    for raw in &raws {
        if let (Some(uid), Some(id)) = (raw.get("UID"), raw.get("RECURRENCE-ID").and_then(stamp)) {
            overridden.entry(uid.value.clone()).or_default().push(id);
        }
    }
    let in_window = |s: Stamp| match s {
        Stamp::At(at) => at >= from - TimeDelta::days(1) && at < to,
        Stamp::Day(day) => {
            day >= today - Days::new(PAST_DAYS) && day < today + Days::new(FUTURE_DAYS)
        }
    };
    let mut events = Vec::new();
    for raw in &raws {
        let Some(start) = raw.get("DTSTART").and_then(stamp) else {
            continue;
        };
        let length = length(raw, start);
        let repeating = raw.get("RRULE").is_some() || raw.get("RDATE").is_some();
        if cancelled(raw) {
            continue;
        }
        if !repeating || raw.get("RECURRENCE-ID").is_some() {
            if in_window(start) {
                events.push(event_at(raw, start, length, calendar));
            }
            continue;
        }
        let moved = raw
            .get("UID")
            .and_then(|uid| overridden.get(&uid.value))
            .cloned()
            .unwrap_or_default();
        let starts = repeats(raw, from - TimeDelta::days(1), to).unwrap_or_else(|| vec![start]);
        for at in starts.into_iter().filter(|s| !moved.contains(s)) {
            if in_window(at) {
                events.push(event_at(raw, at, length, calendar));
            }
        }
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;

    /// A day as ICS writes it, for building calendars around today.
    fn ics_day(day: NaiveDate) -> String {
        format!("{:04}{:02}{:02}", day.year(), day.month(), day.day())
    }

    fn cal(body: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{body}END:VCALENDAR\r\n")
    }

    fn timed(e: &Event) -> (DateTime<Utc>, DateTime<Utc>) {
        match e.when {
            When::Timed { start, end } => (start, end),
            When::AllDay { .. } => panic!("all day: {e:?}"),
        }
    }

    #[test]
    fn a_plain_meeting_folded_and_escaped() {
        let today = Local::now().date_naive();
        let d = ics_day(today);
        let text = cal(&format!(
            "BEGIN:VEVENT\r\nUID:a\r\nDTSTART:{d}T140000Z\r\nDTEND:{d}T150000Z\r\n\
             SUMMARY:Design review\\, with\r\n  the team\r\nBEGIN:VALARM\r\nSUMMARY:nope\r\n\
             END:VALARM\r\nEND:VEVENT\r\n"
        ));
        let events = events(&text, today);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].title, "Design review, with the team");
        let (start, end) = timed(&events[0]);
        assert_eq!(end - start, TimeDelta::hours(1));
        assert!(events[0].busy);
    }

    #[test]
    fn a_weekly_repeat_with_an_exception_and_a_moved_one() {
        let today = Local::now().date_naive();
        let monday = today - Days::new(u64::from(today.weekday().num_days_from_monday()));
        let (m, next, after) = (
            ics_day(monday),
            ics_day(monday + Days::new(7)),
            ics_day(monday + Days::new(14)),
        );
        let text = cal(&format!(
            "BEGIN:VEVENT\r\nUID:s\r\nDTSTART;TZID=Europe/London:{m}T100000\r\n\
             DURATION:PT30M\r\nRRULE:FREQ=WEEKLY;COUNT=4\r\n\
             EXDATE;TZID=Europe/London:{next}T100000\r\nSUMMARY:Standup\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:s\r\nRECURRENCE-ID;TZID=Europe/London:{after}T100000\r\n\
             DTSTART;TZID=Europe/London:{after}T150000\r\nDTEND;TZID=Europe/London:{after}T153000\r\n\
             SUMMARY:Standup (moved)\r\nEND:VEVENT\r\n"
        ));
        let events = events(&text, today);
        let titles = events.iter().map(|e| e.title.as_str()).collect::<Vec<_>>();
        // Four, one taken out, one moved: three, the moved one once.
        assert_eq!(titles.len(), 3, "{events:?}");
        assert_eq!(
            titles.iter().filter(|t| **t == "Standup (moved)").count(),
            1
        );
        let london = chrono_tz::Europe::London;
        let first = timed(&events[0]).0.with_timezone(&london);
        assert_eq!((first.hour(), first.minute()), (10, 0));
    }

    #[test]
    fn all_day_free_and_cancelled() {
        let today = Local::now().date_naive();
        let (d, d2) = (ics_day(today), ics_day(today + Days::new(2)));
        let text = cal(&format!(
            "BEGIN:VEVENT\r\nUID:h\r\nDTSTART;VALUE=DATE:{d}\r\nDTEND;VALUE=DATE:{d2}\r\n\
             SUMMARY:Holiday\r\nTRANSP:TRANSPARENT\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:c\r\nDTSTART:{d}T090000Z\r\nDTEND:{d}T100000Z\r\n\
             STATUS:CANCELLED\r\nSUMMARY:Gone\r\nEND:VEVENT\r\n"
        ));
        let events = events(&text, today);
        assert_eq!(events.len(), 1);
        assert!(events[0].all_day_on(today) && events[0].all_day_on(today + Days::new(1)));
        assert!(!events[0].all_day_on(today + Days::new(2)));
        assert!(!events[0].busy);
    }

    #[test]
    fn windows_zone_names_and_minutes_on_a_day() {
        let today = Local::now().date_naive();
        let d = ics_day(today);
        let text = cal(&format!(
            "BEGIN:VEVENT\r\nUID:w\r\nDTSTART;TZID=\"GMT Standard Time\":{d}T090000\r\n\
             DTEND;TZID=\"GMT Standard Time\":{d}T091500\r\nRRULE:FREQ=DAILY;COUNT=2\r\n\
             SUMMARY:Sync\r\nEND:VEVENT\r\n"
        ));
        let events = events(&text, today);
        assert_eq!(events.len(), 2, "{events:?}");
        let (start, end) = timed(&events[0]);
        assert_eq!(end - start, TimeDelta::minutes(15));
        let local = start.with_timezone(&Local);
        let from = i64::from(local.hour() * 60 + local.minute());
        assert_eq!(
            events[0].minutes_on(local.date_naive()),
            Some((from, from + 15))
        );
    }

    #[test]
    fn a_meetings_details_and_its_join_link() {
        let today = Local::now().date_naive();
        let d = ics_day(today);
        let text = cal(&format!(
            "X-WR-CALNAME:Work\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART:{d}T140000Z\r\n\
             DTEND:{d}T150000Z\r\nSUMMARY:Review\r\nLOCATION:Room 4\\, floor 2\r\n\
             DESCRIPTION:Agenda:\\n- numbers\\nJoin: https://meet.google.com/abc-defg-hij\r\n\
             END:VEVENT\r\n"
        ));
        let event = &events(&text, today)[0];
        assert_eq!(event.calendar.as_deref(), Some("Work"));
        assert_eq!(event.location.as_deref(), Some("Room 4, floor 2"));
        assert_eq!(
            event.description.as_deref(),
            Some("Agenda:\n- numbers\nJoin: https://meet.google.com/abc-defg-hij")
        );
        assert_eq!(
            event.join_link(),
            Some("https://meet.google.com/abc-defg-hij")
        );
    }

    #[test]
    fn links_are_split_and_webcal_read_as_https() {
        assert_eq!(
            links("webcal://a.example/x.ics, https://b.example/y.ics"),
            ["https://a.example/x.ics", "https://b.example/y.ics"]
        );
        assert_eq!(duration("PT1H30M"), Some(TimeDelta::minutes(90)));
        assert_eq!(duration("P1W"), Some(TimeDelta::days(7)));
    }
}
