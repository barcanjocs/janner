//! Settings kept between runs, in `settings.conf` in the data dir (see
//! files.rs): how wide the sidebar and the details are, and (the GUI's)
//! the theme, whether it's light or dark, and when to ask about time
//! away. The TUI keeps the last three as they are.
//!
//! Jiary's format: `key=value` lines. Unknown keys and bad values are
//! ignored, so an old or hand-edited file never stops Janner starting.

use crate::pomodoro::{self, Mode, Pomodoro};
use std::collections::BTreeSet;
use std::io;
use std::path::Path;

/// The sidebar's share of the width, in percent, and its limits.
pub const SIDEBAR_DEFAULT: u16 = 20;
pub const SIDEBAR_RANGE: (u16, u16) = (10, 40);
/// The details' share, and theirs.
pub const DETAILS_DEFAULT: u16 = 30;
pub const DETAILS_RANGE: (u16, u16) = (15, 50);
/// What the list keeps at least; when the two sides would take more, the
/// one that didn't move gives way.
pub const LIST_MIN: u16 = 30;

/// Light or dark: as the system is, or always one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub fn as_str(self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "system" => Appearance::System,
            "light" => Appearance::Light,
            "dark" => Appearance::Dark,
            _ => return None,
        })
    }

    /// The next, round: system, light, dark.
    pub fn next(self) -> Self {
        match self {
            Appearance::System => Appearance::Light,
            Appearance::Light => Appearance::Dark,
            Appearance::Dark => Appearance::System,
        }
    }
}

/// How long without touching the computer, while a task runs, before
/// the desktop app asks what that time was (`away_minutes`; 0 never).
pub const AWAY_DEFAULT: u32 = 10;
pub const AWAY_MOST: u32 = 240;

/// The capture box's shortcut, from any app, unless set: one macOS and
/// the usual launchers (⌘Space, ⌥Space) leave free.
pub const CAPTURE_SHORTCUT: &str = "ctrl+alt+space";

/// The theme a fresh Janner has.
pub const THEME_DEFAULT: &str = "Default";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub sidebar_percent: u16,
    pub details_percent: u16,
    /// The explanations: key hints, what headings mean (`H`).
    pub hints: bool,
    /// The GUI's theme, by name, and light or dark.
    pub theme: String,
    pub appearance: Appearance,
    /// The desktop app's away question: after how many minutes, 0 off.
    pub away_minutes: u32,
    /// The projects shown as boards (`v`), by id; 0 is the Inbox.
    pub boards: BTreeSet<i64>,
    /// The area in focus (`F`), by id.
    pub focus_area: Option<i64>,
    /// Pomodoros: off, hard or soft, and how long work and breaks are.
    pub pomodoro: Pomodoro,
    /// The desktop app's shortcut from any app to the capture box
    /// (`ctrl+alt+space`); empty, none.
    pub capture_shortcut: String,
    /// The calendars read (calendar.rs): ICS links, space separated.
    pub calendars: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sidebar_percent: SIDEBAR_DEFAULT,
            details_percent: DETAILS_DEFAULT,
            hints: true,
            theme: THEME_DEFAULT.to_string(),
            appearance: Appearance::System,
            away_minutes: AWAY_DEFAULT,
            boards: BTreeSet::new(),
            focus_area: None,
            pomodoro: Pomodoro::default(),
            capture_shortcut: CAPTURE_SHORTCUT.to_string(),
            calendars: String::new(),
        }
    }
}

/// Which divider moved: the sidebar's (on its right) or the details'
/// (on their left).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Divider {
    Sidebar,
    Details,
}

impl Settings {
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        let percent = |value: &str, (low, high): (u16, u16)| {
            value
                .parse::<u16>()
                .ok()
                .filter(|p| (low..=high).contains(p))
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "sidebar_width" => {
                    if let Some(p) = percent(value, SIDEBAR_RANGE) {
                        settings.sidebar_percent = p;
                    }
                }
                "details_width" => {
                    if let Some(p) = percent(value, DETAILS_RANGE) {
                        settings.details_percent = p;
                    }
                }
                "hints" => match value {
                    "on" => settings.hints = true,
                    "off" => settings.hints = false,
                    _ => {}
                },
                "theme" if !value.is_empty() => settings.theme = value.to_string(),
                "appearance" => {
                    if let Some(appearance) = Appearance::parse(value) {
                        settings.appearance = appearance;
                    }
                }
                "boards" => {
                    settings.boards = value
                        .split(',')
                        .filter_map(|id| id.trim().parse::<i64>().ok())
                        .filter(|&id| id >= 0)
                        .collect();
                }
                "pomodoro" => {
                    if let Some(mode) = Mode::parse(value) {
                        settings.pomodoro.mode = mode;
                    }
                }
                "pomodoro_work" | "pomodoro_break" => {
                    if let Ok(minutes) = value.parse::<u32>()
                        && (1..=pomodoro::MOST).contains(&minutes)
                    {
                        match key.trim() {
                            "pomodoro_work" => settings.pomodoro.work = minutes,
                            _ => settings.pomodoro.rest = minutes,
                        }
                    }
                }
                "capture_shortcut" => settings.capture_shortcut = value.to_string(),
                "calendars" => settings.calendars = value.to_string(),
                "pomodoro_sound" => match value {
                    "on" => settings.pomodoro.sound = true,
                    "off" => settings.pomodoro.sound = false,
                    _ => {}
                },
                "pomodoro_since" => {
                    settings.pomodoro.since = chrono::DateTime::parse_from_rfc3339(value)
                        .ok()
                        .map(|at| at.with_timezone(&chrono::Utc));
                }
                "focus_area" => {
                    settings.focus_area = value.parse::<i64>().ok().filter(|&id| id > 0);
                }
                "away_minutes" => {
                    if let Ok(minutes) = value.parse::<u32>()
                        && minutes <= AWAY_MOST
                    {
                        settings.away_minutes = minutes;
                    }
                }
                _ => {}
            }
        }
        settings.fit(Divider::Sidebar);
        settings
    }

    pub fn to_file_contents(&self) -> String {
        format!(
            "# janner settings; written automatically\n\
             # pane widths, in percent of the screen\n\
             sidebar_width={}\n\
             details_width={}\n\
             # key hints and what headings mean: on or off (H)\n\
             hints={}\n\
             # the desktop app's theme, and light, dark or as the system is\n\
             theme={}\n\
             appearance={}\n\
             # minutes away from the computer, with a task running, before\n\
             # the desktop app asks what that time was; 0 never asks\n\
             away_minutes={}\n\
             # the projects shown as boards (v), by id; 0 is the Inbox\n\
             boards={}\n\
             # the area in focus (F), by id; 0 is none\n\
             focus_area={}\n\
             # pomodoros (:pomodoro): off, hard (work stops for a break) or\n\
             # soft (a break shows as earned); work and break, in minutes\n\
             pomodoro={}\n\
             pomodoro_work={}\n\
             pomodoro_break={}\n\
             # when they were turned on: work from before isn't theirs\n\
             pomodoro_since={}\n\
             # the desktop app's notifications of them: with a sound, on or off\n\
             pomodoro_sound={}\n\
             # the desktop app's shortcut from any app to the capture box, as\n\
             # ctrl+alt+space or cmd+shift+k; empty for none\n\
             capture_shortcut={}\n\
             # calendars shown as busy time: their ICS (iCal) links, space\n\
             # separated; :calendars sets them\n\
             calendars={}\n",
            self.sidebar_percent,
            self.details_percent,
            if self.hints { "on" } else { "off" },
            self.theme,
            self.appearance.as_str(),
            self.away_minutes,
            self.boards
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(","),
            self.focus_area.unwrap_or(0),
            self.pomodoro.mode.as_str(),
            self.pomodoro.work,
            self.pomodoro.rest,
            self.pomodoro
                .since
                .map_or(String::new(), |at| at.to_rfc3339()),
            if self.pomodoro.sound { "on" } else { "off" },
            self.capture_shortcut,
            self.calendars,
        )
    }

    /// Sets `divider`'s pane to `percent`, within its limits; see `fit`.
    pub fn set_width(&mut self, divider: Divider, percent: i32) {
        let clamp = |(low, high): (u16, u16)| percent.clamp(i32::from(low), i32::from(high)) as u16;
        match divider {
            Divider::Sidebar => self.sidebar_percent = clamp(SIDEBAR_RANGE),
            Divider::Details => self.details_percent = clamp(DETAILS_RANGE),
        }
        self.fit(divider);
    }

    /// Keeps the list its `LIST_MIN`: the side that didn't move gives way
    /// first, then the one that did.
    fn fit(&mut self, moved: Divider) {
        let room = 100 - LIST_MIN;
        let over = (self.sidebar_percent + self.details_percent).saturating_sub(room);
        if over == 0 {
            return;
        }
        let (other, mine) = match moved {
            Divider::Sidebar => (&mut self.details_percent, &mut self.sidebar_percent),
            Divider::Details => (&mut self.sidebar_percent, &mut self.details_percent),
        };
        let low = match moved {
            Divider::Sidebar => DETAILS_RANGE.0,
            Divider::Details => SIDEBAR_RANGE.0,
        };
        let give = over.min(other.saturating_sub(low));
        *other -= give;
        *mine -= over - give;
    }

    /// The projects shown as boards, as a cursor keeps them (`None`, the
    /// Inbox).
    pub fn board_views(&self) -> BTreeSet<Option<i64>> {
        self.boards
            .iter()
            .map(|&id| (id > 0).then_some(id))
            .collect()
    }

    /// Takes the cursor's boards back, to save.
    pub fn set_boards(&mut self, boards: &BTreeSet<Option<i64>>) {
        self.boards = boards.iter().map(|id| id.unwrap_or(0)).collect();
    }

    /// Reads the settings file; a missing file means defaults.
    pub fn load(path: &Path) -> io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(Self::parse(&text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    /// Writes the settings file via a temp file and rename, so it's never
    /// half written.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, self.to_file_contents())?;
        std::fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_round_trips_and_tolerates_junk() {
        let changed = Settings {
            sidebar_percent: 15,
            details_percent: 40,
            hints: false,
            away_minutes: 0,
            boards: [0, 3, 7].into(),
            focus_area: Some(2),
            pomodoro: Pomodoro {
                mode: Mode::Soft,
                work: 50,
                rest: 10,
                since: chrono::DateTime::from_timestamp(1_800_000_000, 0),
                sound: false,
            },
            ..Settings::default()
        };
        assert_eq!(Settings::parse(&changed.to_file_contents()), changed);
        assert_eq!(
            Settings::parse("away_minutes=999").away_minutes,
            AWAY_DEFAULT
        );
        // Settings Janner no longer has (the working day) are passed over.
        let junk = "sidebar_width=90\ndetails_width=wide\nnonsense\ncolour=blue\nday_start=9\n";
        assert_eq!(Settings::parse(junk), Settings::default());
    }

    #[test]
    fn widths_stay_in_range_and_leave_the_list_room() {
        let mut settings = Settings::default();
        settings.set_width(Divider::Sidebar, 5);
        assert_eq!(settings.sidebar_percent, 10);
        settings.set_width(Divider::Details, 50);
        settings.set_width(Divider::Sidebar, 40);
        // 40 + 50 would leave the list 10: the details give way.
        assert_eq!(
            (settings.sidebar_percent, settings.details_percent),
            (40, 30)
        );
        settings.set_width(Divider::Details, 50);
        assert_eq!(
            (settings.sidebar_percent, settings.details_percent),
            (20, 50)
        );
    }

    #[test]
    fn a_missing_file_is_defaults_and_save_load_round_trips() {
        let dir = std::env::temp_dir().join(format!("janner-settings-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.conf");
        let _ = std::fs::remove_file(&path);
        assert_eq!(Settings::load(&path).unwrap(), Settings::default());
        let wide = Settings {
            sidebar_percent: 25,
            ..Settings::default()
        };
        wide.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), wide);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod theme_tests {
    use super::*;

    #[test]
    fn the_theme_and_appearance_round_trip() {
        let fresh = Settings::default();
        assert_eq!(
            (fresh.theme.as_str(), fresh.appearance),
            (THEME_DEFAULT, Appearance::System)
        );
        let settings = Settings {
            theme: "Arcanjo".to_string(),
            appearance: Appearance::Dark,
            ..Settings::default()
        };
        assert_eq!(Settings::parse(&settings.to_file_contents()), settings);
        // A bad appearance is ignored; an empty theme keeps the default.
        let read = Settings::parse("theme=\nappearance=sepia\n");
        assert_eq!(
            (read.theme.as_str(), read.appearance),
            (THEME_DEFAULT, Appearance::System)
        );
        assert_eq!(Appearance::System.next().next().next(), Appearance::System);
    }
}
