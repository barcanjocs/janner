//! All of the UI: `App`, its state, and `handle_key`. Drawing is in
//! draw.rs; what each view lists is janner_core's `views`, the data and
//! undo its `Planner`.
//!
//! The screen is foldly's: a sidebar of views and projects, the list of
//! whichever is selected there, and the selected task's details. Keys act
//! on the focused pane; in the details they pick and edit fields
//! (details.rs; the fields themselves are janner_core's `details`).
//!
//! Draw never queries the db: the planner reloads after each change, and
//! `rebuild` lays out what it has as the sidebar and the current view's
//! rows.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use janner_core::actions::Done;
use janner_core::cursor::Cursor;
use janner_core::db::{Change, DbError, SHIFT_MINUTES};
use janner_core::details::{Field, Item};
use janner_core::planner::Planner;
use janner_core::quick_add;
use janner_core::session::Detour;
use janner_core::settings::{Divider, Settings};
use janner_core::task::{Status, Task};
use janner_core::views::{Heading, Row, View, Views};

use palette::PaletteForm;

mod board;
mod booker;
mod details;
mod draw;
mod focus;
mod help;
mod modal;
mod mouse;
mod palette;
mod picker;
mod slotpick;
#[cfg(test)]
mod tests;
mod text;

pub struct App {
    /// The db, what's in it, and the last change.
    planner: Planner,
    /// The view, what it lists, and the selection.
    cursor: Cursor,
    /// The few seconds after work ends, when `1`–`3` rate its focus.
    rating: Option<Rating>,
    /// What keys act on.
    focus: Pane,
    /// The focus view (`f`) was opened; it shows while something runs, or
    /// work just ended and asks about focus (see `focus_shown`).
    focus_view: bool,
    /// Where the last frame put things, for the mouse.
    hits: RefCell<mouse::Hits>,
    /// What's kept between runs (the pane widths), and where; none in
    /// tests, which keep theirs in memory.
    settings: Settings,
    settings_path: Option<std::path::PathBuf>,
    /// When a use with work running was last noted (`last_active`).
    noted_active: Option<std::time::Instant>,
    /// The divider being dragged with the mouse.
    dragging: Option<Divider>,
    /// A slot being dragged out on a timeline with the mouse: its day and
    /// first and last rows' start and end (minutes from midnight).
    booking_drag: Option<(NaiveDate, i64, i64)>,
    /// The last click, to tell a double click.
    last_click: Option<(Instant, mouse::Target)>,
    /// The details pane's selected item, an index into the task's
    /// `items`.
    detail_item: usize,
    /// The details' first line on screen, and what it was scrolled for
    /// (the task, and the item when focused): `draw` scrolls to the item
    /// when that changes, and `Ctrl+D` `Ctrl+U` scroll it by hand.
    detail_scroll: Cell<usize>,
    detail_seen: Cell<Option<(i64, Option<usize>)>>,
    /// The details' height on the last frame, for half a page.
    detail_height: Cell<usize>,
    /// The columns the input box's text wrapped to on the last frame, for
    /// Up and Down in a note.
    input_width: Cell<usize>,
    /// Whether the last frame had room for the details (set by `draw`):
    /// they can't be focused when they're hidden.
    details_shown: Cell<bool>,
    /// The line being typed, when one is open.
    input: Option<Input>,
    /// The help screen or the palette, over the view.
    overlay: Option<Overlay>,
    /// The status line's message until the next key: what just happened,
    /// or the error that stopped it. Errors show here and nowhere else.
    message: Option<Message>,
}

pub(super) struct Input {
    purpose: Purpose,
    text: String,
    /// In chars, from the start.
    cursor: usize,
    /// The `@` word Tab last completed, so the next Tab cycles on.
    completion: Option<Completion>,
}

impl Input {
    /// Puts `text` in at the cursor, the cursor after it.
    fn insert(&mut self, text: &str) {
        let at = self
            .text
            .char_indices()
            .nth(self.cursor)
            .map_or(self.text.len(), |(i, _)| i);
        self.text.insert_str(at, text);
        self.cursor += text.chars().count();
        self.completion = None;
    }
}

struct Completion {
    /// Where its `@` is, in chars.
    start: usize,
    /// What was typed before the first Tab.
    typed: String,
    /// Which match the next Tab takes.
    next: usize,
    /// Where the cursor was left: a Tab anywhere else starts over.
    end: usize,
}

/// How long the focus rating waits after work ends: short on purpose, so
/// the rating is the one you'd give right away (Jiary's).
const FOCUS_WINDOW: Duration = Duration::from_secs(5);

struct Rating {
    session: i64,
    until: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pane {
    Sidebar,
    List,
    Details,
}

#[derive(Clone, Copy)]
enum Purpose {
    Add {
        parent: Option<i64>,
    },
    /// A new task, worked on at once (`W`).
    Work,
    /// A task caught on the way (`c`): into the Inbox, nothing filled in,
    /// the view left as it is.
    Capture,
    Edit(i64),
    /// A new note on a task.
    Note(i64),
    /// A note rewritten (empty deletes it).
    EditNote(i64),
    /// One field of a task, from the details.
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
    /// The input box's title.
    fn title(self) -> String {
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

    /// A note: Shift+Enter breaks the line, and a paste keeps its line
    /// breaks. Everything else is one line.
    fn multiline(self) -> bool {
        matches!(self, Purpose::Note(_) | Purpose::EditNote(_))
    }

    /// What the empty box suggests.
    fn placeholder(self) -> &'static str {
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
}

enum Overlay {
    Help,
    Palette(PaletteForm),
    Projects(picker::ProjectPicker),
    /// The booking picker (`o`).
    Book(booker::Booker),
    /// What goes in a slot dragged out on a timeline.
    Slot(slotpick::SlotPicker),
}

enum Message {
    Notice(String),
    Error(String),
}

impl App {
    pub fn new(planner: Planner) -> Self {
        let cursor = Cursor::new(&planner);
        let mut app = Self {
            planner,
            cursor,
            rating: None,
            focus: Pane::List,
            focus_view: false,
            hits: RefCell::default(),
            settings: Settings::default(),
            settings_path: None,
            noted_active: None,
            dragging: None,
            booking_drag: None,
            last_click: None,
            detail_item: 0,
            detail_scroll: Cell::new(0),
            detail_seen: Cell::new(None),
            detail_height: Cell::new(0),
            input_width: Cell::new(60),
            details_shown: Cell::new(true),
            input: None,
            overlay: None,
            message: None,
        };
        app.rebuild(true);
        app
    }

    /// Reads the settings from `path`, and saves them there when they
    /// change. A file that can't be read leaves the defaults, and says so.
    pub fn use_settings(&mut self, path: std::path::PathBuf) {
        match Settings::load(&path) {
            Ok(settings) => {
                self.cursor.boards = settings.board_views();
                self.cursor.focus = settings.focus_area;
                self.settings = settings;
                self.rebuild(true);
            }
            Err(e) => self.error(format!("Couldn't read {}: {e}", path.display())),
        }
        self.settings_path = Some(path);
    }

    /// Moves `divider`'s pane to `percent` of the width, and keeps it.
    fn set_width(&mut self, divider: Divider, percent: i32) {
        let before = self.settings.clone();
        self.settings.set_width(divider, percent);
        if self.settings != before
            && let Some(path) = &self.settings_path
            && let Err(e) = self.settings.save(path)
        {
            self.error(format!("Couldn't save the settings: {e}"));
        }
    }

    /// `H`: the explanations on or off, remembered.
    /// `/pomodoro`'s line saved: the settings as it says, or the line
    /// kept open with what's wrong.
    fn set_pomodoro(&mut self, text: &str) {
        let pomodoro = match self.settings.pomodoro.parse(text, self.planner.now()) {
            Ok(pomodoro) => pomodoro,
            Err(e) => return self.error(e),
        };
        self.input = None;
        self.settings.pomodoro = pomodoro;
        if let Some(path) = &self.settings_path
            && let Err(e) = self.settings.save(path)
        {
            return self.error(format!("Couldn't save the settings: {e}"));
        }
        self.notice(pomodoro.describe());
    }

    fn toggle_hints(&mut self) {
        self.settings.hints = !self.settings.hints;
        if let Some(path) = &self.settings_path
            && let Err(e) = self.settings.save(path)
        {
            return self.error(format!("Couldn't save the settings: {e}"));
        }
        match self.settings.hints {
            true => self.notice("Hints on. /hints hides them."),
            false => self.notice("Hints off. /hints shows them; ? shows every key."),
        }
    }

    /// `<` and `>`: the divider to the right of the focused pane (the
    /// details': on their left) a step left or right.
    fn nudge_divider(&mut self, right: bool) {
        const STEP: i32 = 2;
        let step = if right { STEP } else { -STEP };
        match self.focus {
            Pane::Sidebar => {
                let width = i32::from(self.settings.sidebar_percent);
                self.set_width(Divider::Sidebar, width + step);
            }
            // Moving it right narrows the details.
            Pane::List | Pane::Details => {
                let width = i32::from(self.settings.details_percent);
                self.set_width(Divider::Details, width - step);
            }
        }
    }

    /// Pasted text (the terminal's bracketed paste, see main.rs), as one
    /// piece rather than as keys: a line break in it would otherwise save
    /// the box, and the rest would run as commands. Into the open box, its
    /// line breaks kept in a note and spaces anywhere else; with no box
    /// open, nowhere.
    pub fn paste(&mut self, text: &str) {
        self.message = None;
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let multiline = self.input.as_ref().is_some_and(|i| i.purpose.multiline());
        let text = match multiline {
            true => text,
            false => text.replace(['\n', '\t'], " "),
        };
        if let Some(input) = self.input.as_mut() {
            return input.insert(&text);
        }
        // The pickers' search lines take it as typed.
        if matches!(
            self.overlay,
            Some(Overlay::Palette(_) | Overlay::Projects(_) | Overlay::Slot(_))
        ) {
            for c in text.chars() {
                self.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
            }
            return;
        }
        self.notice("Nothing to paste into: open a box first (a, n, e).");
    }

    /// Handles one key; returns true when the app should quit.
    /// Someone's here: with work running, noted (at most a minute
    /// apart), so the desktop app can ask about a timer left going after
    /// (files.rs's `last_active`).
    pub fn note_active(&mut self) {
        let working = self
            .planner
            .running()
            .is_some_and(|s| s.task_id.is_some() && s.detour.is_none());
        let due = self
            .noted_active
            .is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(60));
        if working
            && due
            && let Some(dir) = self.settings_path.as_ref().and_then(|p| p.parent())
        {
            self.noted_active = Some(std::time::Instant::now());
            let _ = janner_core::files::note_active(dir, chrono::Utc::now());
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        if key.kind != KeyEventKind::Press {
            return false;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            return true;
        }
        self.message = None;
        // Closed by itself once the session stopped and was rated.
        if self.focus_view && !self.focus_shown() {
            self.focus_view = false;
        }
        if self.input.is_some() {
            self.input_key(key, ctrl);
            return false;
        }
        // Just after work ends, 1–5 rate it rather than pick views.
        if let KeyCode::Char(c @ '1'..='5') = key.code
            && self.overlay.is_none()
            && let Some(session) = self.rating_open()
        {
            self.rate(session, c as u8 - b'0');
            return false;
        }
        // Hidden (a narrow screen), the details give focus back.
        if self.focus == Pane::Details && !self.details_shown.get() {
            self.focus = Pane::List;
        }
        // Ctrl+h and Ctrl+l move between the panes, as in Neovim.
        if ctrl && self.overlay.is_none() {
            match (key.code, self.focus) {
                (KeyCode::Char('h'), Pane::Details) => self.focus = Pane::List,
                (KeyCode::Char('h'), _) => self.focus = Pane::Sidebar,
                (KeyCode::Char('l'), Pane::Sidebar) => self.focus = Pane::List,
                (KeyCode::Char('l'), _) => self.focus_details(),
                // Half a page of the details, as in Neovim.
                (KeyCode::Char('d'), _) => self.scroll_details(1),
                (KeyCode::Char('u'), _) => self.scroll_details(-1),
                _ => {}
            }
            return false;
        }
        match self.overlay {
            // Any key closes the help.
            Some(Overlay::Help) => {
                self.overlay = None;
                false
            }
            Some(Overlay::Palette(_)) => self.palette_key(key.code),
            Some(Overlay::Projects(_)) => {
                self.project_picker_key(key.code);
                false
            }
            Some(Overlay::Book(_)) => {
                self.booker_key(key.code);
                false
            }
            Some(Overlay::Slot(_)) => {
                self.slot_picker_key(key.code);
                false
            }
            None if self.focus_shown() => self.focus_key(key.code),
            None => !self.dailies_key(key.code) && self.list_key(key.code),
        }
    }

    /// Keys on the panes (also what the palette's commands run). Returns
    /// true when the app should quit.
    fn list_key(&mut self, code: KeyCode) -> bool {
        let week = self.cursor.view == View::Week;
        let month = self.cursor.view == View::Month;
        let grid = self.cursor.is_grid();
        let board = self.cursor.is_board();
        let sidebar = self.focus == Pane::Sidebar;
        let details = self.focus == Pane::Details;
        match code {
            KeyCode::Char('q') => return true,
            KeyCode::Char('?') => self.overlay = Some(Overlay::Help),
            KeyCode::Char('/') => self.open_palette(),
            KeyCode::Char(c @ '1'..='8') => self.show_view(View::FIXED[c as usize - '1' as usize]),
            // Sidebar → list → details (when shown), and round.
            KeyCode::Tab => match self.focus {
                Pane::Sidebar => self.focus = Pane::List,
                Pane::List if self.details_shown.get() => self.focus = Pane::Details,
                Pane::List | Pane::Details => self.focus = Pane::Sidebar,
            },
            KeyCode::BackTab => match self.focus {
                Pane::Sidebar if self.details_shown.get() => self.focus = Pane::Details,
                Pane::Sidebar | Pane::Details => self.focus = Pane::List,
                Pane::List => self.focus = Pane::Sidebar,
            },
            KeyCode::Esc if details => self.focus = Pane::List,
            KeyCode::Backspace => self.focus = Pane::Sidebar,
            KeyCode::Down | KeyCode::Char('j') if sidebar => self.move_in_sidebar(1),
            KeyCode::Up | KeyCode::Char('k') if sidebar => self.move_in_sidebar(-1),
            KeyCode::Home | KeyCode::Char('g') if sidebar => self.move_in_sidebar(isize::MIN),
            KeyCode::End | KeyCode::Char('G') if sidebar => self.move_in_sidebar(isize::MAX),
            KeyCode::Enter if sidebar => self.focus = Pane::List,
            KeyCode::Down | KeyCode::Char('j') if details => self.move_item(1),
            KeyCode::Up | KeyCode::Char('k') if details => self.move_item(-1),
            KeyCode::Home | KeyCode::Char('g') if details => self.move_item(isize::MIN),
            KeyCode::End | KeyCode::Char('G') if details => self.move_item(isize::MAX),
            KeyCode::Enter | KeyCode::Char('e') if details => self.open_item(),
            KeyCode::Down | KeyCode::Char('j') if month => self.move_in_month(1),
            KeyCode::Up | KeyCode::Char('k') if month => self.move_in_month(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
            KeyCode::Home | KeyCode::Char('g') => self.select_end(false),
            KeyCode::End | KeyCode::Char('G') => self.select_end(true),
            KeyCode::Left | KeyCode::Char('h') if board && self.focus == Pane::List => {
                self.cursor.move_column(-1);
            }
            KeyCode::Right | KeyCode::Char('l') if board && self.focus == Pane::List => {
                self.cursor.move_column(1);
            }
            KeyCode::Char('H') if board && !sidebar => self.move_card_along(false),
            KeyCode::Char('L') if board && !sidebar => self.move_card_along(true),
            KeyCode::Char('F') => self.cycle_focus(),
            KeyCode::Char('J') if sidebar => self.move_area(false),
            KeyCode::Char('K') if sidebar => self.move_area(true),
            KeyCode::Left | KeyCode::Char('h') if grid && self.focus == Pane::List => {
                self.move_day(-1);
            }
            KeyCode::Right | KeyCode::Char('l') if grid && self.focus == Pane::List => {
                self.move_day(1);
            }
            KeyCode::Char('[') if week => self.move_week(-1),
            KeyCode::Char(']') if week => self.move_week(1),
            KeyCode::Char('[') if month => self.move_month(-1),
            KeyCode::Char(']') if month => self.move_month(1),
            KeyCode::Enter if !sidebar && self.cursor.selected_section().is_some() => {
                self.toggle_folded();
            }
            KeyCode::Char('J') if !sidebar => self.move_selected(false),
            KeyCode::Char('K') if !sidebar => self.move_selected(true),
            KeyCode::Char('S') => self.open_add_section(),
            KeyCode::Char('a') => self.open_add(),
            KeyCode::Char('e') => self.open_edit(),
            KeyCode::Char('d') => self.delete(),
            KeyCode::Char('z') => self.toggle_archived(),
            KeyCode::Char('u') => self.undo(),
            KeyCode::Char('.') => {
                self.cursor.show_closed = !self.cursor.show_closed;
                self.rebuild(true);
            }
            KeyCode::Char('W') => self.open_work(),
            KeyCode::Char('c') => self.open(Purpose::Capture, String::new(), 0),
            KeyCode::Char('f') => self.open_focus(),
            KeyCode::Char('<') => self.nudge_divider(false),
            KeyCode::Char('>') => self.nudge_divider(true),
            KeyCode::Char('s') => self.stop(),
            KeyCode::Char('i') => self.detour(Detour::Interruption),
            KeyCode::Char('b') => self.detour(Detour::Break),
            KeyCode::Char('m') => self.detour(Detour::Meeting),
            KeyCode::Char('r') => self.resume(),
            KeyCode::Char('{') => self.shift_start(-SHIFT_MINUTES),
            KeyCode::Char('}') => self.shift_start(SHIFT_MINUTES),
            // The rest are for tasks, in the list or its details.
            _ if sidebar => {}
            KeyCode::Char('w') => self.work_on_selected(),
            KeyCode::Enter => self.open_edit(),
            KeyCode::Char('A') => self.open_add_subtask(),
            KeyCode::Char('n') => self.open_note(),
            KeyCode::Char('t') => self.schedule(0),
            KeyCode::Char('p') => self.open_project_picker(),
            KeyCode::Char('o') => self.open_booker(),
            KeyCode::Char('x') => self.toggle_status(Status::Done),
            KeyCode::Char('-') => self.toggle_status(Status::Dropped),
            _ => {}
        }
        false
    }

    /// The Dailies' own keys, on its list: 1–5 rate the selected daily
    /// on the day shown (and move on to the next), h l the day, t today;
    /// a e d J K the list itself. False for the keys it leaves to the
    /// rest (the palette's commands go straight there, so its views
    /// still pick views).
    fn dailies_key(&mut self, code: KeyCode) -> bool {
        if self.cursor.view != View::Dailies || self.focus != Pane::List {
            return false;
        }
        let selected = self.cursor.selected_daily();
        match code {
            KeyCode::Char(c @ '0'..='5') => {
                let Some(id) = selected else {
                    self.error("Nothing to rate yet: a adds a daily.");
                    return true;
                };
                let day = self.cursor.daily_day(&self.planner);
                let rating = c as u8 - b'0';
                let result = self.planner.rate_daily(id, day, rating);
                self.act(result);
                if self.planner.daily_rating(id, day) == Some(rating) {
                    self.move_by(1);
                }
            }
            KeyCode::Left | KeyCode::Char('h') => self.cursor.move_daily_day(-1),
            KeyCode::Right | KeyCode::Char('l') => self.cursor.move_daily_day(1),
            KeyCode::Char('t') => self.cursor.daily_offset = 0,
            KeyCode::Char('a') => self.open(Purpose::AddDaily, String::new(), 0),
            KeyCode::Char('e') | KeyCode::Enter => {
                if let Some(daily) = selected.and_then(|id| self.planner.daily(id)) {
                    let (id, text) = (daily.id, daily.name.clone());
                    let end = text.chars().count();
                    self.open(Purpose::RenameDaily(id), text, end);
                }
            }
            KeyCode::Char('d') => {
                if let Some(id) = selected {
                    let result = self.planner.remove_daily(id);
                    self.act(result);
                }
            }
            KeyCode::Char(c @ ('J' | 'K')) => {
                if let Some(id) = selected {
                    let result = self.planner.move_daily(id, c == 'K');
                    self.act(result);
                    self.cursor.select(Row::Daily(id), true);
                }
            }
            _ => return false,
        }
        true
    }

    /// `J` `K`: the selected task (or section) down or up.
    fn move_selected(&mut self, up: bool) {
        if let Some(id) = self.cursor.selected_section() {
            let result = self.planner.move_section(id, up);
            self.act(result);
            return self.cursor.select(Row::Heading(Heading::Section(id)), true);
        }
        let Some(id) = self.selected_task().map(|t| t.id) else {
            return;
        };
        if self.cursor.view.by_day() || self.cursor.view == View::Overview {
            return self.error("Tasks are put in order in their project's list.");
        }
        let result = match self.cursor.is_board() {
            true => self.planner.move_card(id, up),
            false => self.planner.move_task(id, up),
        };
        self.act(result);
        self.select(Row::Task(id), true);
    }

    /// Enter on a section's heading: its tasks hidden, or shown.
    fn toggle_folded(&mut self) {
        if let Some(id) = self.cursor.selected_section() {
            let result = self.planner.toggle_folded(id);
            self.act(result);
            self.cursor.select(Row::Heading(Heading::Section(id)), true);
        }
    }

    /// `S`: a new section, in the project shown or selected.
    fn open_add_section(&mut self) {
        let project = match self.cursor.view {
            View::Project(Some(id)) => Some(id),
            _ => self
                .selected_project()
                .or_else(|| self.selected_task().and_then(|t| t.project_id))
                .or_else(|| {
                    let id = self.cursor.selected_section()?;
                    Some(self.planner.section(Some(id))?.project_id)
                }),
        };
        match project {
            Some(project) => self.open(Purpose::AddSection(project), String::new(), 0),
            None => self.error("Sections are in a project: pick one first."),
        }
    }

    /// A command that has no key, from the palette (or a menu), by name.
    pub(super) fn run_named(&mut self, name: &str) {
        match name {
            "schedule-tomorrow" => self.schedule(1),
            "book-next" => self.book_next_free(),
            "board" => self.toggle_board(),
            "new-project" => {
                let text = self.planner.new_project_line(self.cursor.view);
                self.open(Purpose::AddProject, text, 0);
            }
            "new-area" => self.open(Purpose::AddArea, String::new(), 0),
            "pomodoro" => {
                let line = self.settings.pomodoro.line();
                let at = line.chars().count();
                self.open(Purpose::Pomodoro, line, at)
            }
            "hints" => self.toggle_hints(),
            _ => {}
        }
    }

    fn move_in_sidebar(&mut self, delta: isize) {
        self.cursor.move_in_sidebar(&self.planner, delta);
    }

    fn sidebar_index(&self) -> usize {
        self.cursor.sidebar_index()
    }

    fn show_view(&mut self, view: View) {
        self.cursor.show_view(&self.planner, view);
    }

    fn move_day(&mut self, delta: isize) {
        self.cursor.move_day(delta);
    }

    fn move_in_month(&mut self, delta: isize) {
        self.cursor.move_in_month(delta);
    }

    fn move_month(&mut self, delta: i64) {
        self.cursor.move_month(&self.planner, delta);
    }

    fn move_week(&mut self, delta: i64) {
        self.cursor.move_week(&self.planner, delta);
    }

    fn current_view_has(&self, id: i64) -> bool {
        self.cursor.current_view_has(id)
    }

    fn move_by(&mut self, delta: isize) {
        self.cursor.move_by(delta);
    }

    fn select_end(&mut self, last: bool) {
        self.cursor.select_end(last);
    }

    fn selected_row(&self) -> Option<Row> {
        self.cursor.selected_row()
    }

    fn selected_task(&self) -> Option<&Task> {
        self.cursor.selected_task(&self.planner)
    }

    /// The project the focused pane is on: the sidebar's, or the list's
    /// heading.
    fn selected_project(&self) -> Option<i64> {
        match self.focus {
            Pane::Sidebar => match self.cursor.view {
                View::Project(id) => id,
                _ => None,
            },
            Pane::List => match self.selected_row()? {
                Row::Heading(Heading::Project(id)) => id,
                _ => None,
            },
            Pane::Details => None,
        }
    }

    fn current_heading(&self) -> Option<Heading> {
        self.cursor.current_heading()
    }

    fn open(&mut self, purpose: Purpose, text: String, cursor: usize) {
        self.input = Some(Input {
            purpose,
            text,
            cursor,
            completion: None,
        });
    }

    /// Under a project or a day, the line starts with its `p:` or `on:`,
    /// the cursor before it for the title. From the sidebar, or in a
    /// project's list, that's the view's: a project, or today.
    fn open_add(&mut self) {
        // An area holds projects, not tasks: a adds a project to it.
        if let View::Area(_) = self.cursor.view {
            let text = self.planner.new_project_line(self.cursor.view);
            return self.open(Purpose::AddProject, text, 0);
        }
        let text = self.add_context();
        self.open(Purpose::Add { parent: None }, text, 0);
    }

    /// Like `a`'s line, and the task is worked on once it's made.
    fn open_work(&mut self) {
        let text = self.add_context();
        self.open(Purpose::Work, text, 0);
    }

    /// What `a` and `W` start the line with: the `p:` or `on:` of where
    /// the selection is.
    fn add_context(&self) -> String {
        let heading = match (self.focus, self.cursor.view) {
            (Pane::Sidebar, View::Today) => Some(Heading::Day(self.planner.today())),
            // Planning tomorrow: what's added is for then.
            (_, View::Tomorrow) => Some(Heading::Day(self.planner.today() + chrono::Days::new(1))),
            // In a project, the section the selection is in.
            (Pane::List | Pane::Details, View::Project(id)) => match self.current_heading() {
                Some(section @ Heading::Section(_)) => Some(section),
                _ => Some(Heading::Project(id)),
            },
            (_, View::Project(id)) => Some(Heading::Project(id)),
            (Pane::Sidebar, _) => None,
            (Pane::List | Pane::Details, _) => self.current_heading(),
        };
        self.planner.add_line_for(heading)
    }

    fn open_add_subtask(&mut self) {
        match self.selected_task() {
            Some(task) => {
                let parent = task.parent_id.unwrap_or(task.id);
                self.open(
                    Purpose::Add {
                        parent: Some(parent),
                    },
                    String::new(),
                    0,
                );
            }
            None => self.error("Select a task to add a subtask to."),
        }
    }

    /// The area the sidebar is on.
    fn selected_area(&self) -> Option<i64> {
        match (self.focus, self.cursor.view) {
            (Pane::Sidebar, View::Area(id)) => Some(id),
            _ => None,
        }
    }

    /// `F`: on an area in the sidebar, focus on it (again: off); else the
    /// next area in focus, and after the last, none.
    fn cycle_focus(&mut self) {
        let areas = self
            .planner
            .areas()
            .iter()
            .map(|a| a.id)
            .collect::<Vec<_>>();
        if areas.is_empty() {
            return self.error("No areas yet: a:work on a project's line (e) puts it in one.");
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
        self.rebuild(true);
        self.settings.focus_area = self.cursor.focus;
        if let Some(path) = &self.settings_path
            && let Err(e) = self.settings.save(path)
        {
            return self.error(format!("Couldn't save the settings: {e}"));
        }
        match self.planner.area(self.cursor.focus) {
            Some(area) => self.notice(format!(
                "Focus: {}. The Overview and the days show its tasks alone; F for the next.",
                area.name
            )),
            None => self.notice("No focus: every area's tasks show."),
        }
    }

    /// `J` `K` on an area in the sidebar: it down or up.
    /// `J` `K` in the sidebar: the area, or the project (among its
    /// area's), down or up.
    fn move_area(&mut self, up: bool) {
        if let Some(id) = self.selected_area() {
            let result = self.planner.move_area(id, up);
            self.act(result);
        } else if let Some(id) = self.selected_project() {
            let result = self.planner.move_project(id, up);
            self.act(result);
        }
    }

    fn open_edit(&mut self) {
        if let Some(area) = self
            .selected_area()
            .and_then(|id| self.planner.area(Some(id)))
        {
            let (id, text) = (area.id, area.name.clone());
            let end = text.chars().count();
            return self.open(Purpose::RenameArea(id), text, end);
        }
        if self.focus != Pane::Sidebar
            && let Some(section) = self
                .cursor
                .selected_section()
                .and_then(|id| self.planner.section(Some(id)))
        {
            let (id, text) = (section.id, section.name.clone());
            let end = text.chars().count();
            return self.open(Purpose::RenameSection(id), text, end);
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
            return self.open(Purpose::Rename(id), text, cursor);
        }
        if self.focus != Pane::Sidebar
            && let Some(Row::Task(id)) = self.selected_row()
        {
            let Some(task) = self.planner.task(id) else {
                return;
            };
            // A subtask's project is its task's; quick add doesn't take
            // one for it.
            let place = self.planner.place_name(task);
            let text = quick_add::format(task, place.as_deref(), &self.planner.future_slots(id));
            let cursor = text.chars().count();
            self.open(Purpose::Edit(id), text, cursor);
        }
    }

    /// `t` and `T`: the selected task scheduled `days` from today (0 or
    /// 1), or unscheduled when it already is.
    fn schedule(&mut self, days: u64) {
        let Some(id) = self.selected_task().map(|t| t.id) else {
            return self.error("Select a task to book.");
        };
        let result = self.planner.toggle_day(id, days);
        self.act(result);
    }

    /// `z` on a task that missed its bookings: let them go.
    fn dismiss_missed(&mut self, task: &Task) {
        let result = self.planner.let_go_missed(task.id);
        self.act(result);
    }

    /// `n`: a new note on the selected task, dated now.
    fn open_note(&mut self) {
        match self.selected_task() {
            Some(task) => self.open(Purpose::Note(task.id), String::new(), 0),
            None => self.error("Select a task to write a note on."),
        }
    }

    /// Scrolls the details half a page down (1) or up (-1); `draw` keeps
    /// it in range.
    fn scroll_details(&mut self, direction: isize) {
        let half = (self.detail_height.get() / 2).max(1);
        let at = self.detail_scroll.get();
        self.detail_scroll.set(match direction > 0 {
            true => at + half,
            false => at.saturating_sub(half),
        });
    }

    fn input_key(&mut self, key: KeyEvent, ctrl: bool) {
        if key.code == KeyCode::Tab {
            return self.complete_activity();
        }
        let Some(input) = self.input.as_mut() else {
            return;
        };
        input.completion = None;
        let byte = |text: &str, chars: usize| {
            text.char_indices()
                .nth(chars)
                .map_or(text.len(), |(i, _)| i)
        };
        let multiline = input.purpose.multiline();
        // Shift+Enter where the terminal tells it from Enter (see main.rs),
        // Alt+Enter where it doesn't.
        let line_break = key
            .modifiers
            .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT);
        match key.code {
            KeyCode::Esc => self.input = None,
            KeyCode::Enter if multiline && line_break => input.insert("\n"),
            KeyCode::Enter => self.submit(),
            KeyCode::Up | KeyCode::Down | KeyCode::Home | KeyCode::End if multiline => {
                let rows = modal::text_rows(&input.text, self.input_width.get());
                let (row, col) = modal::cursor_place(&rows, input.cursor);
                let target = match key.code {
                    KeyCode::Up => row.checked_sub(1),
                    KeyCode::Down => Some(row + 1).filter(|&r| r < rows.len()),
                    _ => Some(row),
                };
                input.cursor = match (key.code, target) {
                    (KeyCode::Home, _) => rows[row].start,
                    (KeyCode::End, _) => rows[row].start + rows[row].last_col(),
                    (_, Some(r)) => rows[r].start + col.min(rows[r].last_col()),
                    // Up on the first row goes to its start, Down on the
                    // last to its end.
                    (KeyCode::Up, None) => 0,
                    (_, None) => input.text.chars().count(),
                };
            }
            KeyCode::Char('u') if ctrl => {
                input.text.clear();
                input.cursor = 0;
            }
            KeyCode::Char(c) if !ctrl => {
                let at = byte(&input.text, input.cursor);
                input.text.insert(at, c);
                input.cursor += 1;
            }
            KeyCode::Backspace if input.cursor > 0 => {
                input.cursor -= 1;
                let at = byte(&input.text, input.cursor);
                input.text.remove(at);
            }
            KeyCode::Delete if input.cursor < input.text.chars().count() => {
                let at = byte(&input.text, input.cursor);
                input.text.remove(at);
            }
            KeyCode::Left => input.cursor = input.cursor.saturating_sub(1),
            KeyCode::Right => input.cursor = (input.cursor + 1).min(input.text.chars().count()),
            KeyCode::Home => input.cursor = 0,
            KeyCode::End => input.cursor = input.text.chars().count(),
            _ => {}
        }
    }

    /// Tab on an `@` word: the activities used before that start with what's
    /// typed (in any case), the most recent first, then those that only
    /// contain it; each Tab the next.
    fn complete_activity(&mut self) {
        let activities = self.planner.activities();
        let Some(input) = self.input.as_mut() else {
            return;
        };
        if matches!(
            input.purpose,
            Purpose::Note(_) | Purpose::EditNote(_) | Purpose::Field(_, Field::Title)
        ) {
            return;
        }
        // The activity field is all activity, written without its `@`.
        let whole = matches!(input.purpose, Purpose::Field(_, Field::Activity));
        let (start, typed, next) = match input.completion.take() {
            Some(c) if c.end == input.cursor => (c.start, c.typed, c.next),
            _ if whole => {
                let typed = input.text.chars().take(input.cursor).collect::<String>();
                (0, typed.trim_start_matches('@').to_string(), 0)
            }
            _ => match quick_add::activity_at(&input.text, input.cursor) {
                Some((start, typed)) => (start, typed, 0),
                None => return,
            },
        };
        let lower = typed.to_lowercase();
        let (mut matches, contains): (Vec<_>, Vec<_>) = activities
            .into_iter()
            .filter(|a| a.to_lowercase().contains(&lower))
            .partition(|a| a.to_lowercase().starts_with(&lower));
        matches.extend(contains);
        if matches.is_empty() {
            let typed = format!("@{typed}");
            return self.error(format!("No activity used yet matches {typed}."));
        }
        let pick = &matches[next % matches.len()];
        let word = match whole {
            true => pick.clone(),
            false => quick_add::format_activity(pick),
        };
        let chars = input.text.chars().collect::<Vec<_>>();
        let mut text = chars[..start].iter().collect::<String>();
        text.push_str(&word);
        text.extend(&chars[input.cursor..]);
        input.text = text;
        input.cursor = start + word.chars().count();
        input.completion = Some(Completion {
            start,
            typed,
            next: next + 1,
            end: input.cursor,
        });
    }

    /// Saves the line; on a mistake it stays open, with the error below.
    fn submit(&mut self) {
        let Some(input) = self.input.as_ref() else {
            return;
        };
        let text = input.text.clone();
        if matches!(input.purpose, Purpose::Pomodoro) {
            return self.set_pomodoro(&text);
        }
        let result = match input.purpose {
            Purpose::Add { parent } => self.planner.add(&text, parent),
            Purpose::Work => self.planner.add_and_work(&text),
            Purpose::Edit(id) => self.planner.edit(id, &text),
            Purpose::Note(id) => self.planner.note(id, &text),
            Purpose::EditNote(note) => self.planner.edit_note(note, &text),
            Purpose::Field(id, field) => self.planner.edit_field(id, field, &text),
            // No task back: the view and its selection stay as they were.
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
        let made = match input.purpose {
            Purpose::AddProject => Some(true),
            Purpose::AddArea => Some(false),
            _ => None,
        };
        let added_daily = matches!(input.purpose, Purpose::AddDaily);
        let added_section = match input.purpose {
            Purpose::AddSection(project) => Some(project),
            _ => None,
        };
        let done = match result {
            Ok(done) => done,
            Err(e) => return self.error(e.to_string()),
        };
        self.input = None;
        let (task, note, summary) = (done.task, done.note, done.summary.clone());
        self.changed(done.change, done.summary);
        // A new daily is the last.
        if added_daily {
            self.select_end(true);
        }
        // A new project or area is shown, its sidebar entry picked.
        if let Some(project) = made {
            let view = match project {
                true => self
                    .planner
                    .projects()
                    .iter()
                    .max_by_key(|p| p.id)
                    .map(|p| View::Project(Some(p.id))),
                false => self
                    .planner
                    .areas()
                    .iter()
                    .max_by_key(|a| a.id)
                    .map(|a| View::Area(a.id)),
            };
            if let Some(view) = view {
                self.show_view(view);
                self.focus = Pane::Sidebar;
            }
        }
        // A new section is its project's last: its heading selected.
        if let Some(project) = added_section
            && let Some(section) = self.planner.sections_of(project).last()
        {
            let row = Row::Heading(Heading::Section(section.id));
            self.cursor.select(row, true);
        }
        let Some(id) = task else { return };
        self.select(Row::Task(id), true);
        // A note just written is selected in the details.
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
        // A task this view doesn't list (say, added for next week from
        // Today): say where it went.
        if !self.current_view_has(id)
            && let Some(task) = self.planner.task(id)
        {
            let where_to = self.planner.whereabouts(task);
            self.notice(format!("{summary} It's {where_to}. u undoes."));
        }
    }

    /// Sets `status` on the selected task, or back to todo when it has it.
    fn toggle_status(&mut self, status: Status) {
        if let Some(task) = self.selected_task().cloned() {
            self.set_status_of(task, status);
        }
    }

    /// Sets `status` on `task`, or back to todo when it has it.
    fn set_status_of(&mut self, task: Task, status: Status) {
        let result = self.planner.toggle_status(task.id, status);
        self.act(result);
    }

    /// `w`: work on the selected task, ending what runs; on the task that
    /// runs, stop.
    fn work_on_selected(&mut self) {
        let Some(id) = self.selected_task().map(|t| t.id) else {
            return self.error("Select a task to work on, or W for something new.");
        };
        if self
            .planner
            .running()
            .is_some_and(|s| s.task_id == Some(id))
        {
            return self.stop();
        }
        let result = self.planner.work_on(id);
        self.act(result);
    }

    fn stop(&mut self) {
        if self.planner.running().is_none() {
            return self.notice("Nothing is running.");
        }
        let result = self.planner.stop();
        self.act(result);
    }

    fn detour(&mut self, detour: Detour) {
        let back = match self.planner.last_work_task() {
            Some(task) => format!(" r goes back to {}.", task.title),
            None => String::new(),
        };
        let result = self.planner.step_away(detour).map(|mut done| {
            done.summary.push_str(&back);
            done
        });
        self.act(result);
    }

    /// `r`: back to the task last worked on.
    fn resume(&mut self) {
        // Nothing to go back to is news, not a mistake.
        match self.planner.last_work_task() {
            None => return self.notice("No work to go back to yet."),
            Some(task)
                if self
                    .planner
                    .running()
                    .is_some_and(|s| s.task_id == Some(task.id)) =>
            {
                return self.notice(format!("Already working on {}.", task.title));
            }
            Some(_) => {}
        }
        let result = self.planner.resume();
        self.act(result);
    }

    fn shift_start(&mut self, minutes: i64) {
        let result = self.planner.shift_start(minutes);
        self.act(result);
    }

    /// The running session's rating window, while it's open.
    fn rating_open(&self) -> Option<i64> {
        self.rating
            .as_ref()
            .filter(|r| Instant::now() < r.until)
            .map(|r| r.session)
    }

    /// Rates `session`'s focus; undone together with the change that
    /// ended it.
    fn rate(&mut self, session: i64, focus: u8) {
        self.rating = None;
        let done = match self.planner.rate(session, focus) {
            Ok(done) => done,
            Err(e) => return self.error(e.to_string()),
        };
        if let Err(e) = self.planner.record_with_last(done.change) {
            self.error(e.to_string());
        }
        self.rebuild(true);
        self.notice(format!("{} u undoes.", done.summary));
    }

    fn delete(&mut self) {
        if let Some(id) = self.selected_area() {
            let result = self.planner.delete_area(id);
            self.act(result);
            if self.planner.area(Some(id)).is_none() && self.cursor.focus == Some(id) {
                self.cursor.focus = None;
                self.settings.focus_area = None;
                if let Some(path) = &self.settings_path {
                    let _ = self.settings.save(path);
                }
                self.rebuild(true);
            }
            return;
        }
        if self.focus != Pane::Sidebar
            && let Some(id) = self.cursor.selected_section()
        {
            let result = self.planner.delete_section(id);
            return self.act(result);
        }
        if let Some(id) = self.selected_project() {
            let result = self.planner.delete_project(id);
            return self.act(result);
        }
        match self.selected_row() {
            Some(Row::Task(id)) if self.focus != Pane::Sidebar => {
                let result = self.planner.delete_task(id);
                self.act(result);
            }
            _ => {}
        }
    }

    fn toggle_archived(&mut self) {
        if let Some(task) = self.selected_task().cloned()
            && !self.planner.missed(&task).is_empty()
        {
            return self.dismiss_missed(&task);
        }
        let Some(id) = self.selected_project() else {
            return self.error("Select a project to archive, in the sidebar.");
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
        self.act(result);
    }

    fn undo(&mut self) {
        match self.planner.undo() {
            Ok(true) => {
                self.rating = None;
                self.rebuild(true);
                self.notice("Undone.");
            }
            Ok(false) => self.notice("Nothing to undo."),
            Err(e) => self.error(e.to_string()),
        }
    }

    /// An action's outcome (janner_core's `actions`): recorded and said,
    /// as `changed` does, or its error shown.
    pub(super) fn act(&mut self, result: Result<Done, DbError>) {
        match result {
            Ok(done) => self.changed(done.change, done.summary),
            Err(e) => self.error(e.to_string()),
        }
    }

    /// After a change: kept for undo, the views reloaded, `notice` shown
    /// (with how to undo).
    /// Work it ended (a switch, `s`, a detour, `x`) gets the focus window.
    pub(super) fn changed(&mut self, change: Change, notice: String) {
        if change.is_empty() {
            return;
        }
        let was = self.planner.running().cloned();
        if let Err(e) = self.planner.record(change) {
            return self.error(e.to_string());
        }
        self.rebuild(true);
        self.notice(format!("{notice} u undoes."));
        if let Some(was) = was
            && was.asks_focus()
            && self.planner.running().is_none_or(|now| now.id != was.id)
        {
            self.rating = Some(Rating {
                session: was.id,
                until: Instant::now() + FOCUS_WINDOW,
            });
        }
    }

    fn notice(&mut self, notice: impl Into<String>) {
        self.message = Some(Message::Notice(notice.into()));
    }

    fn error(&mut self, error: impl Into<String>) {
        self.message = Some(Message::Error(error.into()));
    }

    /// Takes in what something outside Janner (`janner add`, `janner
    /// note`) wrote since the last reload. Called on every tick.
    pub fn catch_up(&mut self) {
        match self.planner.catch_up() {
            Ok(true) => self.rebuild(true),
            Ok(false) => {}
            Err(e) => self.error(e.to_string()),
        }
        // Hard pomodoros: work stops for its break, the break ends.
        match self
            .planner
            .pomodoro_step(&self.settings.pomodoro, self.planner.now())
        {
            Ok(Some(done)) => self.changed(done.change, done.summary),
            Ok(None) => {}
            Err(e) => self.error(e.to_string()),
        }
    }

    fn views(&self) -> Views<'_> {
        self.cursor.views(&self.planner)
    }

    fn rebuild(&mut self, keep_index: bool) {
        self.cursor.rebuild(&self.planner, keep_index);
    }

    fn select(&mut self, row: Row, keep_index: bool) {
        self.cursor.select(row, keep_index);
    }
}
