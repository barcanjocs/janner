//! The window's state and what it does: the TUI's, key for key. Where it
//! is and what's selected is core's `Cursor`, every change one of core's
//! actions; this holds what only a window has (which pane has the keys,
//! the box or picker open, the focus rating's few seconds) and turns keys
//! and clicks into them.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::*;

use janner_core::actions::Done;
use janner_core::booking::{DAY_MINUTES, typed_time};
use janner_core::choices::{ProjectChoice, SlotChoice};
use janner_core::commands::{COMMANDS, palette_matches};
use janner_core::cursor::Cursor;
use janner_core::db::{DbError, SHIFT_MINUTES};
use janner_core::details::{Field, Item};
use janner_core::planner::Planner;
use janner_core::quick_add;
use janner_core::session::Detour;
use janner_core::settings::{Appearance, Divider, Settings};

use crate::away::{Away, Watch};
use crate::menubar::MenuBar;
use crate::themes::Family;
use janner_core::task::{BOOKING_STEP, Status, Task};
use janner_core::views::{Heading, Row, View, Views};

actions!(janner, [NextPane, PreviousPane, Quit]);

/// The key context the window's keys work in: Tab and Shift+Tab are
/// bound in it, over GPUI Kit's moving focus, so they go round the panes
/// (and complete in a box) as in the TUI.
pub const CONTEXT: &str = "Janner";

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", NextPane, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousPane, Some(CONTEXT)),
        KeyBinding::new("cmd-q", Quit, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
}

/// What a palette entry does: a key's work (the TUI's commands), or one of
/// the window's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    Key(char),
    /// One with no key, by name (see `run_named`).
    Named(&'static str),
    /// Pick a theme.
    Theme,
    /// Light, dark, or as the system is, round.
    Appearance,
    /// Quit: ⌘Q here, not the TUI's `q`, which the window leaves alone.
    Quit,
}

pub struct PaletteEntry {
    pub name: &'static str,
    pub description: &'static str,
    pub run: Run,
}

/// The window's own commands, after the TUI's.
const WINDOW_COMMANDS: [(&str, &str, Run); 2] = [
    ("theme", "pick a theme", Run::Theme),
    (
        "appearance",
        "light, dark, or as the system is",
        Run::Appearance,
    ),
];

/// How many commands the palette has in all.
pub const PALETTE_TOTAL: usize = COMMANDS.len() + WINDOW_COMMANDS.len();

/// Whether `query`'s letters are in `name`, in order (any case).
pub fn subsequence(name: &str, query: &str) -> bool {
    let mut chars = name.chars().flat_map(char::to_lowercase);
    query
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !c.is_whitespace())
        .all(|q| chars.any(|c| c == q))
}

/// The palette's entries for `query`: the TUI's commands that match, best
/// first, then the window's own.
pub fn palette_entries(query: &str) -> Vec<PaletteEntry> {
    let mut entries = palette_matches(query)
        .into_iter()
        .map(|c| PaletteEntry {
            name: c.name,
            description: c.description,
            run: match c.key {
                _ if c.name == "quit" => Run::Quit,
                Some(key) => Run::Key(key),
                None => Run::Named(c.name),
            },
        })
        .collect::<Vec<_>>();
    entries.extend(
        WINDOW_COMMANDS
            .iter()
            .filter(|(name, ..)| subsequence(name, query.trim()))
            .map(|&(name, description, run)| PaletteEntry {
                name,
                description,
                run,
            }),
    );
    entries
}

/// How long the focus rating waits after work ends: short on purpose, so
/// the rating is the one you'd give right away (the TUI's).
const FOCUS_WINDOW: Duration = Duration::from_secs(5);

/// How often the window looks for what the CLI wrote, and moves its
/// clock on.
const TICK: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Sidebar,
    List,
    Details,
}

/// What the open box is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Add {
        parent: Option<i64>,
    },
    /// A new task, worked on at once.
    Work,
    /// A task caught on the way: into the Inbox, the view left as it is.
    Capture,
    Edit(i64),
    Note(i64),
    EditNote(i64),
    Field(i64, Field),
    Rename(i64),
    /// A new daily (in the Dailies).
    AddDaily,
    RenameDaily(i64),
    /// A new section, in a project.
    AddSection(i64),
    RenameSection(i64),
    RenameArea(i64),
    AddProject,
    AddArea,
    /// The pomodoro settings, as a line (`soft 25/5`).
    Pomodoro,
}

impl Purpose {
    pub fn title(self) -> String {
        match self {
            Purpose::Add { parent: None } => "Add a task".to_string(),
            Purpose::Add { parent: Some(_) } => "Add a subtask".to_string(),
            Purpose::Work => "Work on something new".to_string(),
            Purpose::Capture => "Capture to the Inbox".to_string(),
            Purpose::Edit(_) => "Edit the task".to_string(),
            Purpose::Note(_) => "New note".to_string(),
            Purpose::EditNote(_) => "Edit the note".to_string(),
            Purpose::Field(_, field) => field.title().to_string(),
            Purpose::Rename(_) => "Edit the project".to_string(),
            Purpose::AddDaily => "Add a daily".to_string(),
            Purpose::RenameDaily(_) => "Rename the daily".to_string(),
            Purpose::AddSection(_) => "Add a section".to_string(),
            Purpose::RenameSection(_) => "Rename the section".to_string(),
            Purpose::RenameArea(_) => "Rename the area".to_string(),
            Purpose::AddProject => "New project".to_string(),
            Purpose::AddArea => "New area".to_string(),
            Purpose::Pomodoro => "Pomodoros".to_string(),
        }
    }

    /// A note: Enter saves, Shift+Enter breaks the line.
    pub fn multiline(self) -> bool {
        matches!(self, Purpose::Note(_) | Purpose::EditNote(_))
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            Purpose::Add { .. } | Purpose::Work => "plan the week p:home on:mon est:1h @writing",
            Purpose::Capture => "what came up; sort it later",
            Purpose::AddDaily => "Gym, Mood, Sleep, Productivity…",
            Purpose::AddSection(_) => "v1.0, Docs, Backlog…",
            Purpose::AddProject => "garden @outdoors a:Home",
            Purpose::AddArea => "Work, Home, Health…",
            Purpose::Pomodoro => "off, hard 25/5, soft 50/10",
            Purpose::Note(_) => "what you did, tried, or learned",
            Purpose::Field(_, Field::Booked) => "mon 14:00 45m, wed, 16:00",
            Purpose::Field(_, Field::Due) => "fri, fri 17:00, 2026-12-01",
            Purpose::Field(_, Field::Estimate) => "30m, 1h, 1h30",
            Purpose::Field(_, Field::Repeat) => "day, weekday, week, month, mon,thu, 2w",
            _ => "",
        }
    }

    /// What the box's foot says.
    pub fn hint(self) -> &'static str {
        match self {
            Purpose::Add { .. } | Purpose::Work | Purpose::Capture | Purpose::Edit(_) => {
                "Enter saves · Esc cancels · p: on: due: est: every: @ · Tab completes"
            }
            Purpose::Rename(_) => {
                "Enter saves · Esc cancels · @ sets its tasks' activity · Tab completes @"
            }
            Purpose::Note(_) => "Enter saves · Shift+Enter new line · Esc cancels",
            Purpose::EditNote(_) => {
                "Enter saves · Shift+Enter new line · Esc cancels · empty deletes it"
            }
            Purpose::Field(_, Field::Activity) => {
                "Enter saves · Esc cancels · empty clears · Tab completes"
            }
            Purpose::Field(_, Field::Booked) => {
                "Enter saves · Esc cancels · empty clears · a day, a time, a length, commas between"
            }
            Purpose::Field(_, Field::Due) => {
                "Enter saves · Esc cancels · empty clears · a day, and a time if it has one"
            }
            Purpose::Field(..) => "Enter saves · Esc cancels · empty clears",
            Purpose::AddDaily
            | Purpose::RenameDaily(_)
            | Purpose::AddSection(_)
            | Purpose::RenameSection(_)
            | Purpose::RenameArea(_)
            | Purpose::AddArea => "Enter saves · Esc cancels",
            Purpose::AddProject => {
                "Enter saves · Esc cancels · @ its tasks' activity · a: its area"
            }
            Purpose::Pomodoro => {
                "off, hard (work stops for the break) or soft (it shows the break's earned), \
                 then work/break minutes · Enter saves · Esc cancels"
            }
        }
    }
}

/// The text of the open box: a line, or a note's text.
pub enum Editor {
    Line(Entity<InputState>),
    Text(Entity<TextareaState>),
}

pub struct LineBox {
    pub purpose: Purpose,
    pub editor: Editor,
    /// What was wrong with the last try; the box stays open.
    pub error: Option<String>,
    /// The `@` word Tab last completed, so the next Tab cycles on.
    completion: Option<Completion>,
}

struct Completion {
    /// Where its `@` is, in chars.
    start: usize,
    typed: String,
    next: usize,
    /// Where the cursor was left, in chars: a Tab anywhere else starts over.
    end: usize,
}

/// The booking picker: which task, and the slot as it stands.
/// A booking grabbed on a timeline: where it is as it's dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moving {
    pub booking: i64,
    pub day: NaiveDate,
    /// Minutes from midnight, and how long.
    pub start: i64,
    pub minutes: i64,
    /// Where in it it was grabbed (minutes from its start), to move it by
    /// that point; or, `resize`, its end follows the mouse.
    grab: i64,
    resize: bool,
    /// Where it was pressed, down the window: it moves once the pointer
    /// has, a few points (a shaky click doesn't).
    pressed_y: f32,
    /// Whether it's left where it was (else a click: its task's picked).
    moved: bool,
}

pub struct Booker {
    pub task: i64,
    pub day: NaiveDate,
    /// Minutes from midnight, in steps of `BOOKING_STEP`.
    pub start: i64,
    pub minutes: i64,
    /// The time being typed, digits (and a colon) so far.
    pub typed: String,
}

pub enum Overlay {
    Help,
    Palette {
        input: Entity<InputState>,
        selection: usize,
    },
    Projects {
        task: i64,
        input: Entity<InputState>,
        selection: usize,
    },
    Book(Booker),
    /// The theme picker.
    Themes {
        input: Entity<InputState>,
        selection: usize,
    },
    /// What goes in a slot dragged out on a timeline.
    Slot {
        day: NaiveDate,
        start: i64,
        minutes: i64,
        input: Entity<InputState>,
        selection: usize,
    },
}

pub struct Rating {
    pub session: i64,
    pub until: Instant,
}

/// A key as the window takes it, whatever produced it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Esc,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Tab,
    BackTab,
    Backspace,
    CtrlH,
    CtrlL,
    CtrlD,
    CtrlU,
    CtrlC,
}

impl Key {
    /// The window's key for `keystroke`, if it has one: with Cmd or Alt
    /// held, none (those are the system's and the inputs').
    pub fn from(keystroke: &Keystroke) -> Option<Key> {
        let m = keystroke.modifiers;
        if m.platform || m.alt || m.function {
            return None;
        }
        if m.control {
            return match keystroke.key.as_str() {
                "h" => Some(Key::CtrlH),
                "l" => Some(Key::CtrlL),
                "d" => Some(Key::CtrlD),
                "u" => Some(Key::CtrlU),
                "c" => Some(Key::CtrlC),
                _ => None,
            };
        }
        Some(match keystroke.key.as_str() {
            "enter" => Key::Enter,
            "escape" => Key::Esc,
            "up" => Key::Up,
            "down" => Key::Down,
            "left" => Key::Left,
            "right" => Key::Right,
            "home" => Key::Home,
            "end" => Key::End,
            "tab" if m.shift => Key::BackTab,
            "tab" => Key::Tab,
            "backspace" => Key::Backspace,
            _ => {
                let typed = keystroke.key_char.as_deref()?;
                let mut chars = typed.chars();
                let c = chars.next()?;
                if chars.next().is_some() {
                    return None;
                }
                Key::Char(c)
            }
        })
    }
}

pub struct Janner {
    pub planner: Planner,
    pub cursor: Cursor,
    pub settings: Settings,
    settings_path: Option<PathBuf>,
    /// When the last use with work running was noted (away.rs).
    pub noted_active: Option<chrono::DateTime<chrono::Utc>>,
    /// What a hard pomodoro's step did, to say once there's a window to
    /// say it in (the tick has none).
    pub pomodoro_said: Option<String>,
    /// The system's notifications (notify.rs): none outside an app bundle.
    notifier: Option<crate::notify::Notifier>,
    /// The pomodoro's phase at the last tick, with its session: a turn is
    /// told when it changes, not on opening.
    last_phase: Option<(i64, std::mem::Discriminant<janner_core::pomodoro::Phase>)>,
    /// The day the planner was last backed up (opening backs it up).
    backed_up: NaiveDate,
    pub pane: Pane,
    /// The details' selected item, an index into the task's items.
    pub detail_item: usize,
    pub line: Option<LineBox>,
    pub overlay: Option<Overlay>,
    pub rating: Option<Rating>,
    /// The focus view was opened; it shows while something runs, or work
    /// just ended and asks about focus.
    pub focus_view: bool,
    /// A slot being dragged out on a timeline: its day and first and last
    /// rows' start and end (minutes from midnight).
    pub drag: Option<(NaiveDate, i64, i64)>,
    /// A booking being moved, or made longer or shorter, on a timeline.
    pub moving: Option<Moving>,
    /// A pane border being dragged.
    pub dragging: Option<Divider>,
    pub focus: FocusHandle,
    /// The themes there are (`themes.rs`).
    pub families: Vec<Family>,
    pub list_scroll: ScrollHandle,
    pub details_scroll: ScrollHandle,
    /// An overlay's panel's, as the help's keys scroll it.
    pub panel_scroll: ScrollHandle,
    /// The timelines' scrolling: Today's, Tomorrow's or the week's; the
    /// day the details show (Month); the booking picker's.
    pub list_timeline: crate::calendar::TimelineScroll,
    pub details_timeline: crate::calendar::TimelineScroll,
    pub booker_timeline: crate::calendar::TimelineScroll,
    _subscriptions: Vec<Subscription>,
    /// Follows the system between light and dark, when the settings say.
    _appearance: Subscription,
    _tick: gpui_kit::Task<()>,
    /// The menu bar item (macOS; status.rs), the task its clicks come in
    /// by, and the panel a click opens (panel.rs), while it's open.
    pub menu_bar: Option<MenuBar>,
    _menu_clicks: Option<gpui_kit::Task<()>>,
    pub panel: Option<AnyWindowHandle>,
    /// Time away from the running task, asked about (away.rs), and what
    /// watches for it.
    pub away: Option<Away>,
    /// The areas folded in the sidebar.
    pub folded_areas: crate::sidebar::Folded,
    pub away_watch: Watch,
}

impl Janner {
    pub fn new(
        planner: Planner,
        settings: Settings,
        settings_path: Option<PathBuf>,
        themes_dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (families, errors) = crate::themes::families(&themes_dir, cx);
        for error in errors {
            eprintln!("janner: theme: {error}");
        }
        let appearance = cx.observe_window_appearance(window, |this, window, cx| {
            if this.settings.appearance == Appearance::System {
                this.apply_theme(window, cx);
            }
        });
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let ticked = this.update(cx, |this, cx| this.tick(cx));
                if ticked.is_err() {
                    break;
                }
            }
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut cursor = Cursor::new(&planner);
        cursor.boards = settings.board_views();
        cursor.focus = settings.focus_area;
        cursor.rebuild(&planner, true);
        let (menu_bar, clicks) = match MenuBar::new() {
            Some((bar, clicks)) => (Some(bar), Some(clicks)),
            None => (None, None),
        };
        let menu_clicks = clicks.map(|clicks| {
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(click) = clicks.recv().await {
                    let clicked =
                        this.update_in(cx, |this, window, cx| this.toggle_panel(click, window, cx));
                    if clicked.is_err() {
                        break;
                    }
                }
            })
        });
        // With the menu bar item there, closing the window hides it alone:
        // Janner keeps going, in the bar, until it's quit.
        if menu_bar.is_some() {
            crate::menubar::remember_main_window(window);
            window.on_window_should_close(cx, |_, _| {
                crate::menubar::hide_main_window();
                false
            });
        }
        let today = planner.local_now().date_naive();
        let mut janner = Self {
            planner,
            cursor,
            settings,
            settings_path,
            pane: Pane::List,
            detail_item: 0,
            line: None,
            overlay: None,
            rating: None,
            focus_view: false,
            drag: None,
            moving: None,
            dragging: None,
            focus,
            families,
            list_scroll: ScrollHandle::new(),
            details_scroll: ScrollHandle::new(),
            panel_scroll: ScrollHandle::new(),
            list_timeline: crate::calendar::TimelineScroll::filling(),
            details_timeline: Default::default(),
            booker_timeline: Default::default(),
            _subscriptions: Vec::new(),
            _appearance: appearance,
            _tick: tick,
            menu_bar,
            _menu_clicks: menu_clicks,
            panel: None,
            away: None,
            folded_areas: Default::default(),
            away_watch: Watch::default(),
            noted_active: None,
            pomodoro_said: None,
            notifier: crate::notify::Notifier::new(),
            last_phase: None,
            backed_up: today,
        };
        janner.ask_about_left_running();
        if janner.settings.pomodoro.mode != janner_core::pomodoro::Mode::Off
            && let Some(notifier) = &janner.notifier
        {
            notifier.ask();
        }
        // Driven, for screenshots: the panel can't be clicked open from a
        // script (the menu bar isn't the window's), so it asks for it.
        #[cfg(feature = "driver")]
        if std::env::var_os("JANNER_OPEN_PANEL").is_some() {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let click = crate::menubar::Click { x: 900., y: 30. };
                let _ = this.update_in(cx, |this, window, cx| this.toggle_panel(click, window, cx));
            })
            .detach();
        }
        janner.apply_theme(window, cx);
        janner.refresh_menu_bar();
        janner
    }

    /// What the CLI wrote; the clock and the rating's bar move on.
    fn tick(&mut self, cx: &mut Context<Self>) {
        match self.planner.catch_up() {
            Ok(true) => self.cursor.rebuild(&self.planner, true),
            Ok(false) => {}
            Err(e) => eprintln!("janner: {e}"),
        }
        if self
            .rating
            .as_ref()
            .is_some_and(|r| r.until <= Instant::now())
        {
            self.rating = None;
        }
        if self.focus_view && !self.focus_shown() {
            self.focus_view = false;
        }
        self.pomodoro_tick();
        self.watch_away();
        // Open past midnight: the new day's backup (backup.rs; opening
        // made the first).
        let today = self.planner.local_now().date_naive();
        if self.backed_up != today {
            self.backed_up = today;
            if let Err(e) = self.planner.backup_daily() {
                eprintln!("janner: {e}");
            }
        }
        self.refresh_menu_bar();
        cx.notify();
    }

    /// Hard pomodoros' steps (work stopped for its break, the break
    /// ended), and each turn told by a notification: those, and soft
    /// ones' break earned and break over. Not on opening, nor for a step
    /// long past (a Janner closed meanwhile catching up).
    fn pomodoro_tick(&mut self) {
        use janner_core::pomodoro::Phase;
        let pomodoro = self.settings.pomodoro;
        let now = self.planner.now();
        let fresh = chrono::TimeDelta::minutes(2);
        let before = self.planner.pomodoro(&pomodoro, now);
        let name = self
            .planner
            .running()
            .map(|s| self.planner.session_name(s))
            .unwrap_or_default();
        match self.planner.pomodoro_step(&pomodoro, now) {
            Ok(Some(done)) => {
                if let Err(e) = self.planner.record(done.change) {
                    eprintln!("janner: {e}");
                }
                self.cursor.rebuild(&self.planner, true);
                let told = match before {
                    Some(Phase::Earned { over }) if over < fresh => Some((
                        "Pomodoro done: break time",
                        done.summary
                            .trim_start_matches("Pomodoro done: ")
                            .to_string(),
                    )),
                    Some(Phase::Rested { over }) if over < fresh => Some((
                        "Break's over",
                        match self.planner.last_work_task() {
                            Some(task) => format!(
                                "Back to {}? r gets back to it, w on something else.",
                                task.title
                            ),
                            None => "w starts on something.".to_string(),
                        },
                    )),
                    _ => None,
                };
                if let Some((title, body)) = told {
                    self.notify(title, &body);
                }
                self.pomodoro_said = Some(done.summary);
            }
            Ok(None) => {}
            Err(e) => eprintln!("janner: {e}"),
        }
        // Soft ones' turns: the phase changing under the same session.
        let after = self.planner.pomodoro(&pomodoro, now);
        let session = self.planner.running().map(|s| s.id);
        let seen = session
            .zip(after)
            .map(|(id, p)| (id, std::mem::discriminant(&p)));
        let last = std::mem::replace(&mut self.last_phase, seen);
        let same_session = last.zip(seen).is_some_and(|(a, b)| a.0 == b.0);
        if pomodoro.mode == janner_core::pomodoro::Mode::Soft && same_session && last != seen {
            match after {
                Some(Phase::Earned { .. }) => self.notify(
                    "Break earned",
                    &format!(
                        "{} on {name}. b takes the break.",
                        janner_core::quick_add::format_estimate(i64::from(pomodoro.work))
                    ),
                ),
                Some(Phase::Rested { .. }) => {
                    let body = match self.planner.last_work_task() {
                        Some(task) => {
                            format!(
                                "Back to {}? r gets back to it, w on something else.",
                                task.title
                            )
                        }
                        None => "w starts on something.".to_string(),
                    };
                    self.notify("Break's over", &body)
                }
                _ => {}
            }
        }
    }

    /// A notification, with the pomodoros' sound setting.
    fn notify(&self, title: &str, body: &str) {
        if let Some(notifier) = &self.notifier {
            notifier.send(title, body, self.settings.pomodoro.sound);
        }
    }

    /// Janner's data dir: where the settings are.
    pub fn data_dir(&self) -> Option<PathBuf> {
        Some(self.settings_path.as_ref()?.parent()?.to_path_buf())
    }

    pub fn views(&self) -> Views<'_> {
        self.cursor.views(&self.planner)
    }

    pub fn selected_task(&self) -> Option<&Task> {
        self.cursor.selected_task(&self.planner)
    }

    /// The task the details show: the selected one, unless the sidebar
    /// has the keys or the details show a day.
    pub fn details_task(&self) -> Option<&Task> {
        match self.pane {
            Pane::Sidebar => None,
            _ if self.cursor.shows_day() => None,
            _ => self.selected_task(),
        }
    }

    pub fn notice(&self, text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        window.push_notification(Notification::info(text), cx);
    }

    pub fn error(&self, text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        window.push_notification(Notification::error(text), cx);
    }

    /// An action's outcome: recorded and said, its task selected; work
    /// it ended asks for focus. Its error said.
    pub fn act(
        &mut self,
        result: Result<Done, DbError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(done) => self.done(done, window, cx),
            Err(e) => self.error(e.to_string(), window, cx),
        }
    }

    fn done(&mut self, done: Done, window: &mut Window, cx: &mut Context<Self>) {
        if done.change.is_empty() {
            return;
        }
        let was = self.planner.running().cloned();
        let (task, note, summary) = (done.task, done.note, done.summary);
        if let Err(e) = self.planner.record(done.change) {
            return self.error(e.to_string(), window, cx);
        }
        self.cursor.rebuild(&self.planner, true);
        let mut said = format!("{summary} u undoes.");
        if let Some(id) = task {
            self.cursor.select(Row::Task(id), true);
            if let Some(note) = note
                && let Some(task) = self.planner.task(id)
                && let Some(at) = self
                    .planner
                    .items(task)
                    .iter()
                    .position(|i| *i == Item::Note(note))
            {
                self.detail_item = at;
            }
            // An open task this view doesn't list (added for next week from
            // Today): say where it went.
            if !self.cursor.current_view_has(id)
                && let Some(task) = self.planner.task(id)
                && !task.status.is_closed()
            {
                said = format!(
                    "{summary} It's {}. u undoes.",
                    self.planner.whereabouts(task)
                );
            }
        }
        if let Some(was) = was
            && was.asks_focus()
            && self.planner.running().is_none_or(|now| now.id != was.id)
        {
            self.rating = Some(Rating {
                session: was.id,
                until: Instant::now() + FOCUS_WINDOW,
            });
        }
        self.scroll_to_selection();
        self.notice(said, window, cx);
        cx.notify();
    }

    pub fn scroll_to_selection(&self) {
        if !self.cursor.is_grid() {
            self.list_scroll.scroll_to_item(self.cursor.selected);
        }
    }

    /// The running session's rating window, while it's open.
    pub fn rating_open(&self) -> Option<i64> {
        let rating = self.rating.as_ref()?;
        (rating.until > Instant::now()).then_some(rating.session)
    }

    /// The focus view shows while something runs, or while focus is asked.
    pub fn focus_shown(&self) -> bool {
        self.focus_view && (self.planner.running().is_some() || self.rating_open().is_some())
    }

    fn rate(&mut self, session: i64, focus: u8, window: &mut Window, cx: &mut Context<Self>) {
        self.rating = None;
        let done = match self.planner.rate(session, focus) {
            Ok(done) => done,
            Err(e) => return self.error(e.to_string(), window, cx),
        };
        if let Err(e) = self.planner.record_with_last(done.change) {
            self.error(e.to_string(), window, cx);
        }
        self.cursor.rebuild(&self.planner, true);
        self.notice(format!("{} u undoes.", done.summary), window, cx);
    }

    pub fn rate_now(&mut self, focus: u8, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.rating_open() {
            self.rate(session, focus, window, cx);
            cx.notify();
        }
    }

    /// The project the focused pane is on: the sidebar's, or the list's
    /// heading.
    pub fn selected_project(&self) -> Option<i64> {
        match self.pane {
            Pane::Sidebar => match self.cursor.view {
                View::Project(id) => id,
                _ => None,
            },
            Pane::List => match self.cursor.selected_row()? {
                Row::Heading(Heading::Project(id)) => id,
                _ => None,
            },
            Pane::Details => None,
        }
    }

    pub fn show_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.cursor.show_view(&self.planner, view);
        self.scroll_to_selection();
        cx.notify();
    }

    /// Selects row `index` of the list (or of calendar day `day`), and
    /// gives the list the keys.
    pub fn click_row(&mut self, day: Option<usize>, index: usize, cx: &mut Context<Self>) {
        if let Some(day) = day {
            self.cursor.week_day = day;
        }
        self.cursor.selected = index;
        self.pane = Pane::List;
        cx.notify();
    }

    pub(crate) fn save_settings(&self, window: &mut Window, cx: &mut App) {
        if let Some(path) = &self.settings_path
            && let Err(e) = self.settings.save(path)
        {
            self.error(format!("Couldn't save the settings: {e}"), window, cx);
        }
    }

    /// `divider`'s pane at `percent` of the width, and kept.
    pub fn set_width(
        &mut self,
        divider: Divider,
        percent: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.settings.clone();
        self.settings.set_width(divider, percent);
        if self.settings != before {
            self.save_settings(window, cx);
        }
        cx.notify();
    }

    /// `<` and `>`: the border to the right of the focused pane (the
    /// details': on their left) a step left or right.
    fn nudge_divider(&mut self, right: bool, window: &mut Window, cx: &mut Context<Self>) {
        const STEP: i32 = 2;
        let step = if right { STEP } else { -STEP };
        match self.pane {
            Pane::Sidebar => {
                let width = i32::from(self.settings.sidebar_percent);
                self.set_width(Divider::Sidebar, width + step, window, cx);
            }
            Pane::List | Pane::Details => {
                let width = i32::from(self.settings.details_percent);
                self.set_width(Divider::Details, width - step, window, cx);
            }
        }
    }

    /// `/pomodoro`'s line saved: the settings as it says, or the box
    /// kept open saying what's wrong.
    fn set_pomodoro(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        match self.settings.pomodoro.parse(text, self.planner.now()) {
            Ok(pomodoro) => {
                self.close_line(window, cx);
                if pomodoro.mode != janner_core::pomodoro::Mode::Off
                    && let Some(notifier) = &self.notifier
                {
                    notifier.ask();
                }
                self.settings.pomodoro = pomodoro;
                self.save_settings(window, cx);
                self.notice(pomodoro.describe(), window, cx);
            }
            Err(e) => {
                if let Some(line) = self.line.as_mut() {
                    line.error = Some(e);
                }
            }
        }
        cx.notify();
    }

    fn toggle_hints(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.hints = !self.settings.hints;
        self.save_settings(window, cx);
        match self.settings.hints {
            true => self.notice("Hints on. /hints hides them.", window, cx),
            false => self.notice(
                "Hints off. /hints shows them; ? shows every key.",
                window,
                cx,
            ),
        }
    }

    // The boxes.

    /// Opens the box for `purpose` with `text`, the cursor `cursor` chars
    /// in.
    pub fn open(
        &mut self,
        purpose: Purpose,
        text: String,
        cursor: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = text
            .char_indices()
            .nth(cursor)
            .map_or(text.len(), |(i, _)| i);
        let editor = match purpose.multiline() {
            true => {
                let state = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .auto_grow(3, 14)
                        .submit_on_enter(true)
                        .placeholder(purpose.placeholder())
                });
                state.update(cx, |state, cx| {
                    state.set_value(text.clone(), window, cx);
                    state.set_selected_range(at..at, cx);
                    state.focus(window, cx);
                });
                let sub = cx.subscribe_in(&state, window, |this, _, event, window, cx| {
                    if let InputEvent::PressEnter { shift: false, .. } = event {
                        this.submit(window, cx);
                    }
                });
                self._subscriptions.push(sub);
                Editor::Text(state)
            }
            false => {
                let state =
                    cx.new(|cx| InputState::new(window, cx).placeholder(purpose.placeholder()));
                state.update(cx, |state, cx| {
                    state.set_value(text.clone(), window, cx);
                    state.set_selected_range(at..at, cx);
                    state.focus(window, cx);
                });
                let sub = cx.subscribe_in(&state, window, |this, _, event, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.submit(window, cx);
                    }
                });
                self._subscriptions.push(sub);
                Editor::Line(state)
            }
        };
        self.line = Some(LineBox {
            purpose,
            editor,
            error: None,
            completion: None,
        });
        cx.notify();
    }

    pub fn close_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.line = None;
        self._subscriptions.clear();
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn line_text(&self, cx: &App) -> String {
        match self.line.as_ref().map(|l| &l.editor) {
            Some(Editor::Line(state)) => state.read(cx).value().to_string(),
            Some(Editor::Text(state)) => state.read(cx).value().to_string(),
            None => String::new(),
        }
    }

    /// Saves the box; on a mistake it stays open, saying what's wrong.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.line.as_ref() else {
            return;
        };
        let purpose = line.purpose;
        let text = self.line_text(cx);
        if purpose == Purpose::Pomodoro {
            return self.set_pomodoro(&text, window, cx);
        }
        let result = match purpose {
            Purpose::Add { parent } => self.planner.add(&text, parent),
            Purpose::Work => self.planner.add_and_work(&text),
            Purpose::Edit(id) => self.planner.edit(id, &text),
            Purpose::Note(id) => self.planner.note(id, &text),
            Purpose::EditNote(note) => self.planner.edit_note(note, &text),
            Purpose::Field(id, field) => self.planner.edit_field(id, field, &text),
            Purpose::Capture => self.planner.capture(&text),
            Purpose::Rename(id) => self.planner.rename_project(id, &text),
            Purpose::AddDaily => self.planner.add_daily(&text),
            Purpose::RenameDaily(id) => self.planner.rename_daily(id, &text),
            Purpose::AddSection(project) => self.planner.add_section(project, &text),
            Purpose::RenameSection(id) => self.planner.rename_section(id, &text),
            Purpose::RenameArea(id) => self.planner.rename_area(id, &text),
            Purpose::AddProject => self.planner.add_project(&text),
            Purpose::AddArea => self.planner.add_area(&text),
            Purpose::Pomodoro => return,
        };
        match result {
            Ok(done) if purpose == Purpose::AddDaily => {
                self.close_line(window, cx);
                self.done(done, window, cx);
                // The new one is the last.
                self.cursor.select_end(true);
            }
            // A new project or area is shown, its sidebar entry picked.
            Ok(done) if matches!(purpose, Purpose::AddProject | Purpose::AddArea) => {
                self.close_line(window, cx);
                self.done(done, window, cx);
                let view = match purpose {
                    Purpose::AddProject => self
                        .planner
                        .projects()
                        .iter()
                        .max_by_key(|p| p.id)
                        .map(|p| View::Project(Some(p.id))),
                    _ => self
                        .planner
                        .areas()
                        .iter()
                        .max_by_key(|a| a.id)
                        .map(|a| View::Area(a.id)),
                };
                if let Some(view) = view {
                    self.show_view(view, cx);
                    self.pane = Pane::Sidebar;
                }
            }
            // A new section is its project's last: its heading selected.
            Ok(done) if matches!(purpose, Purpose::AddSection(_)) => {
                self.close_line(window, cx);
                self.done(done, window, cx);
                if let Purpose::AddSection(project) = purpose
                    && let Some(section) = self.planner.sections_of(project).last()
                {
                    let row = Row::Heading(Heading::Section(section.id));
                    self.cursor.select(row, true);
                }
            }
            Ok(done) => {
                self.close_line(window, cx);
                // A capture leaves the view and its selection as they were.
                let keep = matches!(purpose, Purpose::Capture);
                let selected = (self.cursor.week_day, self.cursor.selected);
                self.done(done, window, cx);
                if keep {
                    (self.cursor.week_day, self.cursor.selected) = selected;
                }
            }
            Err(e) => {
                if let Some(line) = self.line.as_mut() {
                    line.error = Some(e.to_string());
                }
                cx.notify();
            }
        }
    }

    /// Tab on an `@` word: the activities used before that start with
    /// what's typed (in any case), the most recent first, then those that
    /// only contain it; each Tab the next.
    fn complete_activity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let activities = self.planner.activities();
        let Some(line) = self.line.as_mut() else {
            return;
        };
        let Editor::Line(state) = &line.editor else {
            return;
        };
        let text = state.read(cx).value().to_string();
        let byte = state.read(cx).cursor();
        let cursor = text[..byte.min(text.len())].chars().count();
        let (start, typed, next) = match &line.completion {
            Some(c) if c.end == cursor => (c.start, c.typed.clone(), c.next),
            _ => match quick_add::activity_at(&text, cursor) {
                Some((start, typed)) => (start, typed, 0),
                None => return,
            },
        };
        let lower = typed.to_lowercase();
        let starts = activities
            .iter()
            .filter(|a| a.to_lowercase().starts_with(&lower));
        let contains = activities.iter().filter(|a| {
            let a = a.to_lowercase();
            !a.starts_with(&lower) && a.contains(&lower)
        });
        let matches = starts.chain(contains).collect::<Vec<_>>();
        if matches.is_empty() {
            let error = format!("No activity used yet matches @{typed}.");
            line.error = Some(error);
            cx.notify();
            return;
        }
        let word = quick_add::format_activity(matches[next % matches.len()]);
        let chars = text.chars().collect::<Vec<_>>();
        let mut new: String = chars[..start].iter().collect();
        new.push_str(&word);
        new.extend(&chars[cursor.min(chars.len())..]);
        let end = start + word.chars().count();
        let at = new.char_indices().nth(end).map_or(new.len(), |(i, _)| i);
        line.completion = Some(Completion {
            start,
            typed,
            next: next + 1,
            end,
        });
        state.update(cx, |state, cx| {
            state.set_value(new, window, cx);
            state.set_selected_range(at..at, cx);
        });
        cx.notify();
    }

    /// What `a` and `W` start the line with: the `p:` or `on:` of where
    /// the selection is.
    fn add_context(&self) -> String {
        let today = self.planner.today();
        let heading = match (self.pane, self.cursor.view) {
            (Pane::Sidebar, View::Today) => Some(Heading::Day(today)),
            (_, View::Tomorrow) => Some(Heading::Day(today + chrono::Days::new(1))),
            // In a project, the section the selection is in.
            (Pane::List | Pane::Details, View::Project(id)) => {
                match self.cursor.current_heading() {
                    Some(section @ Heading::Section(_)) => Some(section),
                    _ => Some(Heading::Project(id)),
                }
            }
            (_, View::Project(id)) => Some(Heading::Project(id)),
            (Pane::Sidebar, _) => None,
            (_, View::Week | View::Month) => {
                Some(Heading::Day(self.cursor.selected_day(&self.planner)))
            }
            (Pane::List | Pane::Details, _) => self.cursor.current_heading(),
        };
        self.planner.add_line_for(heading)
    }

    pub fn open_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cursor.view == View::Dailies {
            return self.open(Purpose::AddDaily, String::new(), 0, window, cx);
        }
        // An area holds projects, not tasks: Add adds a project to it.
        if let View::Area(_) = self.cursor.view {
            return self.open_add_project(None, window, cx);
        }
        let text = self.add_context();
        self.open(Purpose::Add { parent: None }, text, 0, window, cx);
    }

    pub fn open_work(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.add_context();
        self.open(Purpose::Work, text, 0, window, cx);
    }

    pub fn open_subtask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.selected_task() {
            Some(task) => {
                let parent = task.parent_id.unwrap_or(task.id);
                self.open(
                    Purpose::Add {
                        parent: Some(parent),
                    },
                    String::new(),
                    0,
                    window,
                    cx,
                );
            }
            None => self.error("Select a task to add a subtask to.", window, cx),
        }
    }

    /// `P`: a new project's line: in the area the view is in, or (from a
    /// sidebar group's `+`, `Some`) in that group's area, or none.
    pub fn open_add_project(
        &mut self,
        group: Option<Option<i64>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = match group {
            None => self.planner.new_project_line(self.cursor.view),
            Some(Some(area)) => self.planner.new_project_line(View::Area(area)),
            Some(None) => String::new(),
        };
        self.open(Purpose::AddProject, text, 0, window, cx);
    }

    /// A command that has no key, from the palette or a menu, by name.
    pub fn run_named(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        match name {
            "schedule-tomorrow" => self.schedule(1, window, cx),
            "book-next" => self.book_next_free(window, cx),
            "board" => self.toggle_board(window, cx),
            "new-project" => self.open_add_project(None, window, cx),
            "new-area" => self.open(Purpose::AddArea, String::new(), 0, window, cx),
            "pomodoro" => {
                let line = self.settings.pomodoro.line();
                let at = line.chars().count();
                self.open(Purpose::Pomodoro, line, at, window, cx)
            }
            "hints" => self.toggle_hints(window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// The area the sidebar is on.
    fn selected_area(&self) -> Option<i64> {
        match (self.pane, self.cursor.view) {
            (Pane::Sidebar, View::Area(id)) => Some(id),
            _ => None,
        }
    }

    /// `F`: on an area in the sidebar, focus on it (again: off); else the
    /// next area in focus, and after the last, none.
    pub fn cycle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let areas = self
            .planner
            .areas()
            .iter()
            .map(|a| a.id)
            .collect::<Vec<_>>();
        if areas.is_empty() {
            return self.error(
                "No areas yet: a:work on a project's line (e) puts it in one.",
                window,
                cx,
            );
        }
        self.cursor.focus = match self.selected_area() {
            Some(id) if self.cursor.focus == Some(id) => None,
            Some(id) => Some(id),
            None => match self
                .cursor
                .focus
                .and_then(|f| areas.iter().position(|&a| a == f))
            {
                Some(at) => areas.get(at + 1).copied(),
                None => areas.first().copied(),
            },
        };
        self.cursor.rebuild(&self.planner, true);
        self.settings.focus_area = self.cursor.focus;
        self.save_settings(window, cx);
        let said = match self.planner.area(self.cursor.focus) {
            Some(area) => format!(
                "Focus: {}. The Overview and the days show its tasks alone; F for the next.",
                area.name
            ),
            None => "No focus: every area's tasks show.".to_string(),
        };
        self.notice(said, window, cx);
        cx.notify();
    }

    /// `J` `K` on an area in the sidebar: it down or up.
    fn move_area(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_area() {
            let result = self.planner.move_area(id, up);
            self.act(result, window, cx);
        } else if let Some(id) = self.selected_project() {
            let result = self.planner.move_project(id, up);
            self.act(result, window, cx);
        }
    }

    pub fn open_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(area) = self
            .selected_area()
            .and_then(|id| self.planner.area(Some(id)))
        {
            let (id, text) = (area.id, area.name.clone());
            let end = text.chars().count();
            return self.open(Purpose::RenameArea(id), text, end, window, cx);
        }
        if self.pane != Pane::Sidebar
            && let Some(id) = self.cursor.selected_section()
        {
            return self.open_rename_section(id, window, cx);
        }
        if let Some(id) = self.selected_project() {
            let Some(project) = self.planner.project(Some(id)) else {
                return;
            };
            let text = quick_add::format_project(
                &project.name,
                project.activity.as_deref(),
                self.planner.area(project.area_id).map(|a| a.name.as_str()),
            );
            let cursor = text.chars().count();
            return self.open(Purpose::Rename(id), text, cursor, window, cx);
        }
        if self.pane == Pane::Sidebar {
            return;
        }
        let Some(task) = self.selected_task() else {
            return;
        };
        let id = task.id;
        let place = self.planner.place_name(task);
        let text = quick_add::format(task, place.as_deref(), &self.planner.future_slots(id));
        let cursor = text.chars().count();
        self.open(Purpose::Edit(id), text, cursor, window, cx);
    }

    pub fn open_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.selected_task() {
            Some(task) => {
                let id = task.id;
                self.open(Purpose::Note(id), String::new(), 0, window, cx);
            }
            None => self.error("Select a task to write a note on.", window, cx),
        }
    }

    /// The details' item `index` on its own line, as it's written in quick
    /// add, or the note.
    pub fn open_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.details_task().cloned() else {
            return;
        };
        let task = &task;
        let items = self.planner.items(task);
        let Some(item) = items.get(index.min(items.len().saturating_sub(1))).copied() else {
            return;
        };
        self.detail_item = index;
        let (purpose, text) = match item {
            Item::Field(field) => (
                Purpose::Field(task.id, field),
                self.planner.field_text(task, field),
            ),
            Item::Note(id) => {
                let note = self.planner.notes().iter().find(|n| n.id == id);
                (
                    Purpose::EditNote(id),
                    note.map(|n| n.text.clone()).unwrap_or_default(),
                )
            }
        };
        let cursor = text.chars().count();
        self.open(purpose, text, cursor, window, cx);
    }

    /// Ctrl+D and Ctrl+U: the details half a page down or up.
    fn scroll_details(&self, direction: f32) {
        let half = self.details_scroll.bounds().size.height / 2.;
        let offset = self.details_scroll.offset();
        let max = self.details_scroll.max_offset();
        let y = (offset.y - half * direction).clamp(-max.y, px(0.));
        self.details_scroll.set_offset(point(offset.x, y));
    }

    fn move_item(&mut self, delta: isize) {
        let Some(task) = self.details_task() else {
            return;
        };
        let last = self.planner.items(task).len().saturating_sub(1);
        self.detail_item = self
            .detail_item
            .min(last)
            .saturating_add_signed(delta)
            .min(last);
    }

    // The pickers.

    fn picker_input(
        &mut self,
        placeholder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let placeholder = placeholder.to_string();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        input.update(cx, |state, cx| state.focus(window, cx));
        let sub = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Change => {
                this.reset_selection();
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.pick(window, cx),
            _ => {}
        });
        self._subscriptions.push(sub);
        input
    }

    fn reset_selection(&mut self) {
        match &mut self.overlay {
            Some(Overlay::Palette { selection, .. })
            | Some(Overlay::Projects { selection, .. })
            | Some(Overlay::Slot { selection, .. })
            | Some(Overlay::Themes { selection, .. }) => *selection = 0,
            _ => {}
        }
    }

    pub fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.picker_input("a command", window, cx);
        self.overlay = Some(Overlay::Palette {
            input,
            selection: 0,
        });
        cx.notify();
    }

    pub fn open_project_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.selected_task() else {
            return self.error("Select a task to move to a project.", window, cx);
        };
        if task.parent_id.is_some() {
            return self.error(
                "A subtask is in its task's project; p on the task moves both.",
                window,
                cx,
            );
        }
        let task = task.id;
        let input = self.picker_input("a project, or a new one's name", window, cx);
        self.overlay = Some(Overlay::Projects {
            task,
            input,
            selection: 0,
        });
        cx.notify();
    }

    pub fn open_slot_picker(
        &mut self,
        day: NaiveDate,
        start: i64,
        minutes: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.picker_input("a task, or a new one to make", window, cx);
        self.overlay = Some(Overlay::Slot {
            day,
            start,
            minutes,
            input,
            selection: 0,
        });
        cx.notify();
    }

    pub fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay = None;
        self._subscriptions.clear();
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// How many choices the open picker has.
    pub fn choice_count(&self, cx: &App) -> usize {
        match &self.overlay {
            Some(Overlay::Palette { input, .. }) => palette_entries(&input.read(cx).value()).len(),
            Some(Overlay::Themes { input, .. }) => {
                self.theme_choices(&input.read(cx).value()).len()
            }
            Some(Overlay::Projects { input, .. }) => {
                self.planner.project_choices(&input.read(cx).value()).len()
            }
            Some(Overlay::Slot { input, .. }) => self.slot_choices(&input.read(cx).value()).len(),
            _ => 0,
        }
    }

    pub fn slot_choices(&self, query: &str) -> Vec<(SlotChoice, String)> {
        let selected = self.selected_task().map(|t| t.id);
        self.views().slot_choices(query, selected)
    }

    fn move_choice(&mut self, delta: isize, cx: &App) {
        let last = self.choice_count(cx).saturating_sub(1);
        match &mut self.overlay {
            Some(Overlay::Palette { selection, .. })
            | Some(Overlay::Projects { selection, .. })
            | Some(Overlay::Slot { selection, .. })
            | Some(Overlay::Themes { selection, .. }) => {
                *selection = selection.saturating_add_signed(delta).min(last);
            }
            _ => {}
        }
    }

    /// Enter in a picker: what it's on.
    pub fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(overlay) = self.overlay.as_ref() else {
            return;
        };
        match overlay {
            Overlay::Palette { input, selection } => {
                let query = input.read(cx).value().to_string();
                let Some(run) = palette_entries(&query).get(*selection).map(|e| e.run) else {
                    return;
                };
                self.close_overlay(window, cx);
                self.run(run, window, cx);
            }
            Overlay::Projects {
                task,
                input,
                selection,
            } => {
                let task = *task;
                let choices = self.planner.project_choices(&input.read(cx).value());
                let Some((choice, _)) = choices.get(*selection).cloned() else {
                    return;
                };
                self.close_overlay(window, cx);
                let name = match choice {
                    ProjectChoice::Inbox => None,
                    ProjectChoice::Project(p) => {
                        self.planner.project(Some(p)).map(|p| p.name.clone())
                    }
                    ProjectChoice::New(name) => Some(name),
                };
                let result = self.planner.move_to(task, name.as_deref());
                self.act(result, window, cx);
            }
            Overlay::Slot {
                day,
                start,
                minutes,
                input,
                selection,
            } => {
                let (day, start, minutes) = (*day, *start, *minutes);
                let choices = self.slot_choices(&input.read(cx).value());
                let Some((choice, _)) = choices.get(*selection).cloned() else {
                    return;
                };
                self.close_overlay(window, cx);
                let result = match choice {
                    SlotChoice::Task(id) => self.planner.book(id, day, start, minutes),
                    SlotChoice::New(line) => self.planner.add_in_slot(&line, day, start, minutes),
                };
                self.act(result, window, cx);
            }
            Overlay::Themes { input, selection } => {
                let choices = self.theme_choices(&input.read(cx).value());
                let Some(name) = choices.get(*selection).cloned() else {
                    return;
                };
                self.close_overlay(window, cx);
                self.choose_theme(name, window, cx);
            }
            Overlay::Book(_) | Overlay::Help => {}
        }
    }

    // Themes.

    /// A palette entry's work.
    pub fn run(&mut self, run: Run, window: &mut Window, cx: &mut Context<Self>) {
        match run {
            Run::Key(key) => self.list_key(Key::Char(key), window, cx),
            Run::Named(name) => self.run_named(name, window, cx),
            Run::Theme => self.open_themes(window, cx),
            Run::Appearance => self.cycle_appearance(window, cx),
            Run::Quit => cx.quit(),
        }
    }

    /// The themes' names for what's typed, the one in use first.
    pub fn theme_choices(&self, query: &str) -> Vec<SharedString> {
        let mut names = self
            .families
            .iter()
            .map(|f| f.name.clone())
            .filter(|name| subsequence(name, query.trim()))
            .collect::<Vec<_>>();
        names.sort_by_key(|name| name.as_ref() != self.settings.theme);
        names
    }

    fn open_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.picker_input("a theme", window, cx);
        self.overlay = Some(Overlay::Themes {
            input,
            selection: 0,
        });
        cx.notify();
    }

    /// Shows the theme in the settings, light or dark as they say; the
    /// Default when there's none by its name.
    pub fn apply_theme(&self, window: &mut Window, cx: &mut App) {
        let family = self
            .families
            .iter()
            .find(|f| f.name.as_ref() == self.settings.theme)
            .or(self.families.first());
        if let Some(family) = family {
            crate::themes::apply(family, self.settings.appearance, window, cx);
        }
    }

    fn choose_theme(&mut self, name: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.theme = name.to_string();
        self.save_settings(window, cx);
        self.apply_theme(window, cx);
        self.notice(format!("Theme: {name}."), window, cx);
        cx.notify();
    }

    fn cycle_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.appearance = self.settings.appearance.next();
        self.save_settings(window, cx);
        self.apply_theme(window, cx);
        let said = match self.settings.appearance {
            Appearance::System => "Light or dark as the system is.",
            Appearance::Light => "Light.",
            Appearance::Dark => "Dark.",
        };
        self.notice(said, window, cx);
        cx.notify();
    }

    // Booking.

    /// `o`: the booking picker for the selected task, on the day the view
    /// plans (the next once it has no room left), at the next free time
    /// it fits.
    pub fn open_booker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.selected_task() else {
            return self.error("Select a task to book.", window, cx);
        };
        let id = task.id;
        let minutes = self.planner.slot_length(id);
        let mut day = self.cursor.planned_day(&self.planner);
        let mut start = self.views().first_free(day, minutes);
        if start.is_none() {
            day = day + chrono::Days::new(1);
            start = self.views().first_free(day, minutes);
        }
        let start = start.unwrap_or_else(|| self.planner.earliest(day));
        self.overlay = Some(Overlay::Book(Booker {
            task: id,
            day,
            start: start.min(DAY_MINUTES - minutes),
            minutes,
            typed: String::new(),
        }));
        cx.notify();
    }

    /// `O`: books the selected task at the soonest free time on the day
    /// the view plans.
    fn book_next_free(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.selected_task() else {
            return self.error("Select a task to book.", window, cx);
        };
        let id = task.id;
        let minutes = self.planner.slot_length(id);
        let day = self.cursor.planned_day(&self.planner);
        match self.views().first_free(day, minutes) {
            Some(start) => {
                let result = self.planner.book(id, day, start, minutes);
                self.act(result, window, cx);
            }
            None => self.error(
                format!(
                    "No free {} left {}; o picks another day.",
                    quick_add::format_estimate(minutes),
                    janner_core::days::fmt_day(day, self.planner.today())
                ),
                window,
                cx,
            ),
        }
    }

    fn booker_key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Book(booker)) = &self.overlay else {
            return;
        };
        let (task, mut day, mut start, mut minutes) =
            (booker.task, booker.day, booker.start, booker.minutes);
        if let Key::Char(c @ ('0'..='9' | ':')) = key {
            let mut typed = booker.typed.clone();
            typed.push(c);
            let could_be = |t: &str| {
                [t.to_string(), format!("{t}0"), format!("{t}00")]
                    .iter()
                    .any(|t| typed_time(t).is_some())
            };
            if !could_be(&typed) {
                typed = c.to_string();
            }
            if let Some(at) = typed_time(&typed) {
                start = at;
            }
            if let Some(Overlay::Book(booker)) = &mut self.overlay {
                booker.typed = typed;
                booker.start =
                    start.clamp(0, DAY_MINUTES - minutes.clamp(BOOKING_STEP, DAY_MINUTES));
            }
            return cx.notify();
        }
        if let Some(Overlay::Book(booker)) = &mut self.overlay {
            booker.typed.clear();
        }
        let free = |this: &Self, day, from: Option<i64>, minutes| match from {
            Some(from) => this.views().next_free(day, from, minutes),
            None => this.views().first_free(day, minutes),
        };
        match key {
            Key::Esc => return self.close_overlay(window, cx),
            Key::Enter => {
                self.close_overlay(window, cx);
                let result = self.planner.book(task, day, start, minutes);
                return self.act(result, window, cx);
            }
            Key::Down | Key::Char('j') => start += BOOKING_STEP,
            Key::Up | Key::Char('k') => start -= BOOKING_STEP,
            Key::Char('J') => minutes += BOOKING_STEP,
            Key::Char('K') => minutes -= BOOKING_STEP,
            Key::Left | Key::Char('h') if day > self.planner.today() => {
                day = day - chrono::Days::new(1)
            }
            Key::Right | Key::Char('l') => day = day + chrono::Days::new(1),
            Key::Char('g') => match free(self, day, None, minutes) {
                Some(at) => start = at,
                None => self.notice(
                    format!(
                        "No free {} left that day.",
                        quick_add::format_estimate(minutes)
                    ),
                    window,
                    cx,
                ),
            },
            Key::Char('n') => {
                let after = free(self, day, Some(start + BOOKING_STEP), minutes);
                match after.or_else(|| free(self, day, None, minutes)) {
                    Some(at) => start = at,
                    None => self.notice(
                        format!(
                            "No free {} left that day.",
                            quick_add::format_estimate(minutes)
                        ),
                        window,
                        cx,
                    ),
                }
            }
            _ => {}
        }
        let minutes = minutes.clamp(BOOKING_STEP, DAY_MINUTES);
        let start = start.clamp(0, DAY_MINUTES - minutes);
        if let Some(Overlay::Book(booker)) = &mut self.overlay {
            (booker.day, booker.start, booker.minutes) = (day, start, minutes);
        }
        cx.notify();
    }

    /// A click on the booking picker's row starting at `row` (minutes):
    /// the slot starts there; dragging to `row` sets where it ends.
    pub fn booker_at(&mut self, row: i64, dragging: bool, cx: &mut Context<Self>) {
        let Some(Overlay::Book(booker)) = &mut self.overlay else {
            return;
        };
        match dragging {
            false => booker.start = row.clamp(0, DAY_MINUTES - booker.minutes),
            true => booker.minutes = (row + BOOKING_STEP - booker.start).max(BOOKING_STEP),
        }
        cx.notify();
    }

    /// A slot dragged out on a timeline, from the row starting at `from`
    /// to the one at `to` (minutes): shaded as it goes, then what goes
    /// in it.
    pub fn drag_slot(&mut self, day: NaiveDate, from: i64, to: i64, cx: &mut Context<Self>) {
        let start = match self.drag {
            Some((on, start, _)) if on == day => start,
            _ => from,
        };
        self.drag = Some((day, start, to));
        cx.notify();
    }

    pub fn dragged(&self) -> Option<(NaiveDate, i64, i64)> {
        let (day, start, to) = self.drag?;
        Some((day, start.min(to), start.max(to)))
    }

    /// A booking grabbed at the row starting at `row`: to move it, or
    /// (`resize`, its last row) make it longer or shorter.
    #[allow(clippy::too_many_arguments)]
    pub fn grab_booking(
        &mut self,
        booking: i64,
        day: NaiveDate,
        start: i64,
        minutes: i64,
        row: i64,
        resize: bool,
        pressed_y: f32,
        cx: &mut Context<Self>,
    ) {
        self.moving = Some(Moving {
            pressed_y,
            booking,
            day,
            start,
            minutes,
            grab: row - start,
            resize,
            moved: false,
        });
        cx.notify();
    }

    /// The grabbed booking dragged over the row starting at `row`, on its
    /// day: there, or ending there.
    pub fn drag_booking(&mut self, day: NaiveDate, row: i64, y: f32, cx: &mut Context<Self>) {
        /// How far the pointer goes before a grab's a drag.
        const SLACK: f32 = 5.;
        let Some(moving) = &mut self.moving else {
            return;
        };
        if moving.day != day || (!moving.moved && (y - moving.pressed_y).abs() < SLACK) {
            return;
        }
        let (start, minutes) = match moving.resize {
            true => (
                moving.start,
                (row + crate::calendar::STEP - moving.start)
                    .clamp(BOOKING_STEP, DAY_MINUTES - moving.start),
            ),
            false => (
                (row - moving.grab).clamp(0, DAY_MINUTES - moving.minutes),
                moving.minutes,
            ),
        };
        if (start, minutes) != (moving.start, moving.minutes) {
            (moving.start, moving.minutes, moving.moved) = (start, minutes, true);
            cx.notify();
        }
    }

    pub fn finish_drag(&mut self, step: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(moving) = self.moving.take() {
            let task = self
                .planner
                .bookings()
                .iter()
                .find(|b| b.id == moving.booking)
                .map(|b| b.task_id);
            match (moving.moved, task) {
                (true, _) => {
                    let done = self.planner.move_booking(
                        moving.booking,
                        moving.day,
                        moving.start,
                        moving.minutes,
                    );
                    self.act(done, window, cx);
                }
                (false, Some(task)) => self.go_to_task(task, window, cx),
                (false, None) => {}
            }
            return cx.notify();
        }
        let Some((day, from, to)) = self.dragged() else {
            return;
        };
        self.drag = None;
        self.open_slot_picker(day, from, to + step - from, window, cx);
    }

    // Keys.

    /// A key while the panes have them (no box, no picker but the
    /// booking one): the TUI's keys.
    pub fn list_key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        // Just after work ends, 1–5 rate it rather than pick views.
        if let Key::Char(c @ '1'..='5') = key
            && let Some(session) = self.rating_open()
        {
            self.rate(session, c as u8 - b'0', window, cx);
            return cx.notify();
        }
        if self.focus_shown() {
            match key {
                Key::Esc | Key::Char('f') => {
                    self.focus_view = false;
                    return cx.notify();
                }
                Key::Char('w' | 's' | 'n' | 'i' | 'b' | 'm' | 'r' | 'x' | '{' | '}') => {}
                _ => return,
            }
        }
        let view = self.cursor.view;
        let (week, month, grid) = (
            view == View::Week,
            view == View::Month,
            self.cursor.is_grid(),
        );
        let board = self.cursor.is_board();
        let sidebar = self.pane == Pane::Sidebar;
        let details = self.pane == Pane::Details;
        match key {
            Key::CtrlD => self.scroll_details(1.),
            Key::CtrlU => self.scroll_details(-1.),
            Key::Char('?') => {
                self.panel_scroll.set_offset(point(px(0.), px(0.)));
                self.overlay = Some(Overlay::Help)
            }
            Key::Char('/') => self.open_palette(window, cx),
            Key::Char(c @ '1'..='8') => self.show_view(View::FIXED[c as usize - '1' as usize], cx),
            Key::Tab => {
                self.pane = match self.pane {
                    Pane::Sidebar => Pane::List,
                    Pane::List => Pane::Details,
                    Pane::Details => Pane::Sidebar,
                }
            }
            Key::BackTab => {
                self.pane = match self.pane {
                    Pane::Sidebar => Pane::Details,
                    Pane::Details => Pane::List,
                    Pane::List => Pane::Sidebar,
                }
            }
            Key::CtrlH => {
                self.pane = match self.pane {
                    Pane::Details => Pane::List,
                    _ => Pane::Sidebar,
                }
            }
            Key::CtrlL => {
                self.pane = match self.pane {
                    Pane::Sidebar => Pane::List,
                    _ => Pane::Details,
                }
            }
            Key::Esc if details => self.pane = Pane::List,
            Key::Backspace => self.pane = Pane::Sidebar,
            Key::Down | Key::Char('j') if sidebar => self.cursor.move_in_sidebar(&self.planner, 1),
            Key::Up | Key::Char('k') if sidebar => self.cursor.move_in_sidebar(&self.planner, -1),
            Key::Home | Key::Char('g') if sidebar => {
                self.cursor.move_in_sidebar(&self.planner, isize::MIN)
            }
            Key::End | Key::Char('G') if sidebar => {
                self.cursor.move_in_sidebar(&self.planner, isize::MAX)
            }
            Key::Enter if sidebar => self.pane = Pane::List,
            Key::Down | Key::Char('j') if details => self.move_item(1),
            Key::Up | Key::Char('k') if details => self.move_item(-1),
            Key::Home | Key::Char('g') if details => self.move_item(isize::MIN),
            Key::End | Key::Char('G') if details => self.move_item(isize::MAX),
            Key::Enter | Key::Char('e') if details => {
                let index = self.detail_item;
                self.open_item(index, window, cx);
            }
            Key::Down | Key::Char('j') if month => self.cursor.move_in_month(1),
            Key::Up | Key::Char('k') if month => self.cursor.move_in_month(-1),
            Key::Down | Key::Char('j') => self.cursor.move_by(1),
            Key::Up | Key::Char('k') => self.cursor.move_by(-1),
            Key::Home | Key::Char('g') => self.cursor.select_end(false),
            Key::End | Key::Char('G') => self.cursor.select_end(true),
            Key::Left | Key::Char('h') if board && self.pane == Pane::List => {
                self.cursor.move_column(-1)
            }
            Key::Right | Key::Char('l') if board && self.pane == Pane::List => {
                self.cursor.move_column(1)
            }
            Key::Char('H') if board && !sidebar => self.move_card_along(false, window, cx),
            Key::Char('L') if board && !sidebar => self.move_card_along(true, window, cx),
            Key::Char('F') => self.cycle_focus(window, cx),
            Key::Char('J') if sidebar => self.move_area(false, window, cx),
            Key::Char('K') if sidebar => self.move_area(true, window, cx),
            Key::Left | Key::Char('h') if grid && self.pane == Pane::List => {
                self.cursor.move_day(-1)
            }
            Key::Right | Key::Char('l') if grid && self.pane == Pane::List => {
                self.cursor.move_day(1)
            }
            Key::Char('[') if week => self.cursor.move_week(&self.planner, -1),
            Key::Char(']') if week => self.cursor.move_week(&self.planner, 1),
            Key::Char('[') if month => self.cursor.move_month(&self.planner, -1),
            Key::Char(']') if month => self.cursor.move_month(&self.planner, 1),
            Key::Enter if !sidebar && self.cursor.selected_section().is_some() => {
                if let Some(id) = self.cursor.selected_section() {
                    self.toggle_folded(id, window, cx);
                }
            }
            Key::Char('J') if !sidebar => self.move_selected(false, window, cx),
            Key::Char('K') if !sidebar => self.move_selected(true, window, cx),
            Key::Char('S') => self.open_add_section(window, cx),
            Key::Char('a') => self.open_add(window, cx),
            Key::Char('e') => self.open_edit(window, cx),
            Key::Char('d') => self.delete(window, cx),
            Key::Char('z') => self.toggle_archived(window, cx),
            Key::Char('u') => self.undo(window, cx),
            Key::Char('.') => self.cursor.toggle_closed(&self.planner),
            Key::Char('W') => self.open_work(window, cx),
            Key::Char('c') => self.open(Purpose::Capture, String::new(), 0, window, cx),
            Key::Char('f') => self.open_focus(window, cx),
            Key::Char('<') => self.nudge_divider(false, window, cx),
            Key::Char('>') => self.nudge_divider(true, window, cx),
            Key::Char('s') => self.stop(window, cx),
            Key::Char('i') => self.detour(Detour::Interruption, window, cx),
            Key::Char('b') => self.detour(Detour::Break, window, cx),
            Key::Char('m') => self.detour(Detour::Meeting, window, cx),
            Key::Char('r') => self.resume(window, cx),
            Key::Char('{') => {
                let result = self.planner.shift_start(-SHIFT_MINUTES);
                self.act(result, window, cx);
            }
            Key::Char('}') => {
                let result = self.planner.shift_start(SHIFT_MINUTES);
                self.act(result, window, cx);
            }
            // The rest are for tasks, in the list or its details.
            _ if sidebar => {}
            Key::Char('w') => self.work_on_selected(window, cx),
            Key::Enter => self.open_edit(window, cx),
            Key::Char('A') => self.open_subtask(window, cx),
            Key::Char('n') => self.open_note(window, cx),
            Key::Char('t') => self.schedule(0, window, cx),
            Key::Char('p') => self.open_project_picker(window, cx),
            Key::Char('o') => self.open_booker(window, cx),
            Key::Char('x') => self.toggle_status(Status::Done, window, cx),
            Key::Char('-') => self.toggle_status(Status::Dropped, window, cx),
            _ => {}
        }
        self.scroll_to_selection();
        cx.notify();
    }

    /// Every key down in the window: the open box's and pickers' few
    /// (the inputs take the rest), else the panes'. True when taken.
    pub fn key_down(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = Key::from(keystroke);
        if self.line.is_some() {
            match key {
                Some(Key::Esc) => self.close_line(window, cx),
                Some(Key::Tab) => self.complete_activity(window, cx),
                _ => return false,
            }
            return true;
        }
        // The away question takes the keys, but not Cmd's.
        if self.away.is_some() && !keystroke.modifiers.platform {
            self.away_key(keystroke, window, cx);
            return true;
        }
        match &self.overlay {
            // j k (or the arrows, Space) scroll it; any other key closes.
            Some(Overlay::Help) => {
                let by = match keystroke.key.as_str() {
                    "j" | "down" => 60.,
                    "k" | "up" => -60.,
                    "space" | "pagedown" => 400.,
                    "pageup" => -400.,
                    _ => {
                        self.overlay = None;
                        return true;
                    }
                };
                let handle = &self.panel_scroll;
                let offset = handle.offset();
                let y = (-f32::from(offset.y) + by).clamp(0., f32::from(handle.max_offset().y));
                handle.set_offset(point(offset.x, px(-y)));
                cx.notify();
                return true;
            }
            Some(Overlay::Book(_)) => {
                if let Some(key) = key {
                    self.booker_key(key, window, cx);
                }
                return true;
            }
            Some(
                Overlay::Palette { .. }
                | Overlay::Projects { .. }
                | Overlay::Slot { .. }
                | Overlay::Themes { .. },
            ) => {
                match key {
                    Some(Key::Esc) => self.close_overlay(window, cx),
                    Some(Key::Down) => self.move_choice(1, cx),
                    Some(Key::Up) => self.move_choice(-1, cx),
                    Some(Key::Tab) => self.complete_palette(window, cx),
                    _ => return false,
                }
                cx.notify();
                return true;
            }
            None => {}
        }
        match key {
            Some(key) => {
                if !self.dailies_key(key, window, cx) {
                    self.list_key(key, window, cx);
                }
                true
            }
            None => false,
        }
    }

    /// Tab in the palette: the picked command's name.
    fn complete_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Palette { input, selection }) = &mut self.overlay else {
            return;
        };
        let query = input.read(cx).value().to_string();
        if let Some(entry) = palette_entries(&query).get(*selection) {
            let name = entry.name.to_string();
            *selection = 0;
            input.update(cx, |state, cx| {
                let end = name.len();
                state.set_value(name, window, cx);
                state.set_selected_range(end..end, cx);
            });
        }
    }

    // What the keys do.

    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.planner.undo() {
            Ok(true) => {
                self.rating = None;
                self.cursor.rebuild(&self.planner, true);
                self.notice("Undone.", window, cx);
            }
            Ok(false) => self.notice("Nothing to undo.", window, cx),
            Err(e) => self.error(e.to_string(), window, cx),
        }
        cx.notify();
    }

    pub fn toggle_status(&mut self, status: Status, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_task().map(|t| t.id) {
            self.toggle_status_of(id, status, window, cx);
        }
    }

    pub fn toggle_status_of(
        &mut self,
        id: i64,
        status: Status,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.planner.toggle_status(id, status);
        self.act(result, window, cx);
    }

    pub fn work_on_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_task().map(|t| t.id) else {
            return self.error(
                "Select a task to work on, or W for something new.",
                window,
                cx,
            );
        };
        self.toggle_work(id, window, cx);
    }

    /// Work on task `id`; on the one that runs, stop.
    pub fn toggle_work(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .planner
            .running()
            .is_some_and(|s| s.task_id == Some(id))
        {
            return self.stop(window, cx);
        }
        let result = self.planner.work_on(id);
        self.act(result, window, cx);
    }

    pub fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.planner.running().is_none() {
            return self.notice("Nothing is running.", window, cx);
        }
        let result = self.planner.stop();
        self.act(result, window, cx);
    }

    pub fn detour(&mut self, detour: Detour, window: &mut Window, cx: &mut Context<Self>) {
        let back = match self.planner.last_work_task() {
            Some(task) => format!(" r goes back to {}.", task.title),
            None => String::new(),
        };
        let result = self.planner.step_away(detour).map(|mut done| {
            done.summary.push_str(&back);
            done
        });
        self.act(result, window, cx);
    }

    pub fn resume(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.planner.last_work_task() {
            None => return self.notice("No work to go back to yet.", window, cx),
            Some(task)
                if self
                    .planner
                    .running()
                    .is_some_and(|s| s.task_id == Some(task.id)) =>
            {
                return self.notice(format!("Already working on {}.", task.title), window, cx);
            }
            Some(_) => {}
        }
        let result = self.planner.resume();
        self.act(result, window, cx);
    }

    fn schedule(&mut self, days: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_task().map(|t| t.id) else {
            return self.error("Select a task to book.", window, cx);
        };
        let result = self.planner.toggle_day(id, days);
        self.act(result, window, cx);
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_area() {
            let result = self.planner.delete_area(id);
            self.act(result, window, cx);
            if self.planner.area(Some(id)).is_none() && self.cursor.focus == Some(id) {
                self.cursor.focus = None;
                self.settings.focus_area = None;
                self.save_settings(window, cx);
                self.cursor.rebuild(&self.planner, true);
            }
            return;
        }
        if self.pane != Pane::Sidebar
            && let Some(id) = self.cursor.selected_section()
        {
            let result = self.planner.delete_section(id);
            return self.act(result, window, cx);
        }
        if let Some(id) = self.selected_project() {
            let result = self.planner.delete_project(id);
            return self.act(result, window, cx);
        }
        if self.pane != Pane::Sidebar
            && let Some(Row::Task(id)) = self.cursor.selected_row()
        {
            let result = self.planner.delete_task(id);
            self.act(result, window, cx);
        }
    }

    fn toggle_archived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(task) = self.selected_task()
            && !self.planner.missed(task).is_empty()
        {
            let result = self.planner.let_go_missed(task.id);
            return self.act(result, window, cx);
        }
        let Some(id) = self.selected_project() else {
            return self.error("Select a project to archive, in the sidebar.", window, cx);
        };
        let Some(project) = self.planner.project(Some(id)) else {
            return;
        };
        let archive = project.archived_at.is_none();
        let hidden = archive && !self.cursor.show_closed;
        let result = self.planner.set_archived(id, archive).map(|mut done| {
            if hidden {
                done.summary = format!(
                    "{}; . shows archived projects.",
                    done.summary.trim_end_matches('.')
                );
            }
            done
        });
        self.act(result, window, cx);
    }

    /// From the strip: the task being worked on, selected in a view that
    /// lists it, its details beside.
    pub fn go_to_running(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.planner.running().and_then(|s| s.task_id) {
            self.go_to_task(id, window, cx);
        }
    }

    /// A task's name, clicked (the strip's, a subtask's, a parent's):
    /// selects it in the list, in this view if it's there (`Cursor::go_to`).
    pub fn go_to_task(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self.cursor.go_to(&self.planner, id) {
            self.pane = Pane::List;
            self.detail_item = 0;
            self.scroll_to_selection();
        } else {
            self.notice("It's in no view shown; . shows closed tasks.", window, cx);
        }
        cx.notify();
    }

    /// `f`: the session alone, large; with nothing running, how to start.
    fn open_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.planner.running().is_none() {
            return self.notice(
                "Nothing is running: w works on the selected task.",
                window,
                cx,
            );
        }
        self.focus_view = true;
    }
}
