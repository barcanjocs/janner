//! All of the UI: `App`, its state, and `handle_key`. Drawing is in
//! draw.rs, what each view lists in views.rs.
//!
//! The screen is foldly's: a sidebar of views and projects, the list of
//! whichever is selected there, and the selected task's details. Keys act
//! on the focused pane; in the details they pick and edit fields
//! (details.rs).
//!
//! Draw never queries the db: `reload` copies what the views show into
//! `projects` and `tasks` after each change, and `rebuild` lays them out
//! as the sidebar and the current view's rows.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, NaiveDate, TimeDelta, Utc};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use janner_core::db::{Change, Db, DbError, SHIFT_MINUTES};
use janner_core::quick_add;
use janner_core::session::{Detour, FOCUS, Session};
use janner_core::settings::{Divider, Settings};
use janner_core::task::{Booking, Note, Project, Slot, Status, Task};

use details::{Field, Item};
use palette::PaletteForm;
use text::fmt_day;
use views::{Entry, Heading, Row, View, month_grid, week_start};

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
mod views;

pub struct App {
    db: Db,
    projects: Vec<Project>,
    tasks: Vec<Task>,
    sessions: Vec<Session>,
    notes: Vec<Note>,
    bookings: Vec<Booking>,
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
    /// A note just written, for the details to select.
    new_note: Option<i64>,
    /// Whether the last frame had room for the details (set by `draw`):
    /// they can't be focused when they're hidden.
    details_shown: Cell<bool>,
    /// The views and projects to pick from; `view` is always one of them.
    sidebar: Vec<Entry>,
    view: View,
    /// What a list view shows, in order; `selected` indexes it.
    rows: Vec<Row>,
    /// What the week shows: a column a day, Monday first, each a heading
    /// and that day's tasks. `week_day` picks the column and `selected`
    /// the row in it.
    columns: Vec<Vec<Row>>,
    week_day: usize,
    /// Weeks from this one that the week view shows.
    week_offset: i64,
    /// Months from this one that the month view shows; its days are
    /// `columns` too, `week_day` the selected one.
    month_offset: i64,
    selected: usize,
    /// The task last selected when the view changed, selected again in
    /// the next view that lists it (Tab through views that don't, and
    /// back to it).
    view_task: Option<i64>,
    /// Show done and dropped tasks and archived projects too.
    show_closed: bool,
    /// The line being typed, when one is open.
    input: Option<Input>,
    /// The help screen or the palette, over the view.
    overlay: Option<Overlay>,
    /// The last change, for `u` to undo.
    undo: Option<Change>,
    /// `Db::data_version` as of the last reload, to see writes from
    /// outside (see cli.rs).
    db_version: i64,
    /// The status line's message until the next key: what just happened,
    /// or the error that stopped it. Errors show here and nowhere else.
    message: Option<Message>,
    /// The day quick add's dates count from and the views' days read
    /// against; renewed on every reload.
    today: NaiveDate,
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
    pub fn new(db: Db) -> Self {
        let today = Local::now().date_naive();
        let mut app = Self {
            db,
            projects: Vec::new(),
            tasks: Vec::new(),
            sessions: Vec::new(),
            notes: Vec::new(),
            bookings: Vec::new(),
            rating: None,
            focus: Pane::List,
            focus_view: false,
            hits: RefCell::default(),
            settings: Settings::default(),
            settings_path: None,
            dragging: None,
            booking_drag: None,
            last_click: None,
            detail_item: 0,
            detail_scroll: Cell::new(0),
            detail_seen: Cell::new(None),
            detail_height: Cell::new(0),
            input_width: Cell::new(60),
            new_note: None,
            details_shown: Cell::new(true),
            sidebar: Vec::new(),
            // The Inbox first: what's new, before what's planned.
            view: View::Overview,
            rows: Vec::new(),
            columns: Vec::new(),
            week_day: 0,
            week_offset: 0,
            month_offset: 0,
            selected: 0,
            view_task: None,
            show_closed: false,
            input: None,
            overlay: None,
            undo: None,
            db_version: 0,
            message: None,
            today,
        };
        app.reload();
        app
    }

    /// Reads the settings from `path`, and saves them there when they
    /// change. A file that can't be read leaves the defaults, and says so.
    pub fn use_settings(&mut self, path: std::path::PathBuf) {
        match Settings::load(&path) {
            Ok(settings) => self.settings = settings,
            Err(e) => self.error(format!("Couldn't read {}: {e}", path.display())),
        }
        self.settings_path = Some(path);
    }

    /// Moves `divider`'s pane to `percent` of the width, and keeps it.
    fn set_width(&mut self, divider: Divider, percent: i32) {
        let before = self.settings;
        self.settings.set_width(divider, percent);
        if self.settings != before
            && let Some(path) = &self.settings_path
            && let Err(e) = self.settings.save(path)
        {
            self.error(format!("Couldn't save the settings: {e}"));
        }
    }

    /// `H`: the explanations on or off, remembered.
    fn toggle_hints(&mut self) {
        self.settings.hints = !self.settings.hints;
        if let Some(path) = &self.settings_path
            && let Err(e) = self.settings.save(path)
        {
            return self.error(format!("Couldn't save the settings: {e}"));
        }
        match self.settings.hints {
            true => self.notice("Hints on. H hides them."),
            false => self.notice("Hints off. H shows them; ? shows every key."),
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
            None => self.list_key(key.code),
        }
    }

    /// Keys on the panes (also what the palette's commands run). Returns
    /// true when the app should quit.
    fn list_key(&mut self, code: KeyCode) -> bool {
        let week = self.view == View::Week;
        let month = self.view == View::Month;
        let grid = self.view.is_grid();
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
            KeyCode::Char('a') => self.open_add(),
            KeyCode::Char('e') => self.open_edit(),
            KeyCode::Char('d') => self.delete(),
            KeyCode::Char('z') => self.toggle_archived(),
            KeyCode::Char('u') => self.undo(),
            KeyCode::Char('.') => {
                self.show_closed = !self.show_closed;
                self.rebuild(true);
            }
            KeyCode::Char('W') => self.open_work(),
            KeyCode::Char('c') => self.open(Purpose::Capture, String::new(), 0),
            KeyCode::Char('f') => self.open_focus(),
            KeyCode::Char('H') => self.toggle_hints(),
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
            KeyCode::Char('T') => self.schedule(1),
            KeyCode::Char('p') => self.open_project_picker(),
            KeyCode::Char('o') => self.open_booker(),
            KeyCode::Char('O') => self.book_next_free(),
            KeyCode::Char('x') => self.toggle_status(Status::Done),
            KeyCode::Char('-') => self.toggle_status(Status::Dropped),
            _ => {}
        }
        false
    }

    /// Moves the sidebar's selection, showing what it lands on.
    fn move_in_sidebar(&mut self, delta: isize) {
        let index = self.sidebar_index();
        let last = self.sidebar.len().saturating_sub(1);
        let index = index.saturating_add_signed(delta).min(last);
        if let Some(entry) = self.sidebar.get(index) {
            self.show_view(entry.view);
        }
    }

    /// Where `view` is in the sidebar.
    fn sidebar_index(&self) -> usize {
        self.sidebar
            .iter()
            .position(|e| e.view == self.view)
            .unwrap_or(0)
    }

    /// Switches to `view`, on the selected task (or the one before, see
    /// `view_task`) when it's there too; the week opens on today's column.
    fn show_view(&mut self, view: View) {
        if view == self.view {
            return;
        }
        if let Some(Row::Task(id)) = self.selected_row() {
            self.view_task = Some(id);
        }
        match view {
            View::Week => {
                self.week_offset = 0;
                self.week_day = (self.today - week_start(self.today, 0)).num_days() as usize;
            }
            View::Month => {
                self.month_offset = 0;
                let (_, start, _) = month_grid(self.today, 0);
                self.week_day = (self.today - start).num_days() as usize;
            }
            _ => {}
        }
        self.view = view;
        self.selected = 0;
        self.rows = self.build_rows(view);
        self.columns = self.build_grid();
        match self.view_task {
            Some(id) => self.select(Row::Task(id), false),
            None => self.move_by(0),
        }
    }

    fn move_day(&mut self, delta: isize) {
        let last = self.columns.len().saturating_sub(1);
        self.week_day = self.week_day.saturating_add_signed(delta).min(last);
        self.move_by(0);
    }

    /// `j` `k` in the month: through the day's tasks, and past either end
    /// to the same day in the week below or above.
    fn move_in_month(&mut self, delta: isize) {
        let last = self.row_count().saturating_sub(1);
        match (delta > 0, self.selected) {
            (true, at) if at >= last && self.week_day + 7 < self.columns.len() => {
                self.week_day += 7;
                self.selected = 0;
            }
            (false, 0) if self.week_day >= 7 => {
                self.week_day -= 7;
                self.selected = self.row_count().saturating_sub(1);
            }
            _ => self.move_by(delta),
        }
    }

    /// `[` `]` in the month: the month before or after, on its first day.
    fn move_month(&mut self, delta: i64) {
        self.month_offset += delta;
        let (first, start, _) = month_grid(self.today, self.month_offset);
        self.week_day = (first - start).num_days() as usize;
        self.selected = 0;
        self.columns = self.build_grid();
    }

    fn move_week(&mut self, delta: i64) {
        self.week_offset += delta;
        self.selected = 0;
        self.rebuild(false);
    }

    /// The rows the selection moves through: the list's, or the week's
    /// selected column.
    fn current_rows(&self) -> &[Row] {
        match self.view {
            View::Week | View::Month => self.columns.get(self.week_day).map_or(&[], Vec::as_slice),
            _ => &self.rows,
        }
    }

    /// Whether the current view lists task `id` (in the week, in any
    /// column).
    fn current_view_has(&self, id: i64) -> bool {
        let row = Row::Task(id);
        match self.view {
            View::Week | View::Month => self.columns.iter().any(|column| column.contains(&row)),
            _ => self.rows.contains(&row),
        }
    }

    fn row_count(&self) -> usize {
        self.current_rows().len()
    }

    /// Moves the selection `delta` rows. In the lists only tasks are
    /// picked: headings are stepped over, and a selection left on one
    /// (after a change, a switch) goes to the nearest task. In the
    /// calendars a day's heading is the day, and stays pickable.
    fn move_by(&mut self, delta: isize) {
        let last = self.row_count().saturating_sub(1);
        if self.view.is_grid() {
            self.selected = self.selected.saturating_add_signed(delta).min(last);
            return;
        }
        let is_task = |app: &Self, i: usize| matches!(app.rows.get(i), Some(Row::Task(_)));
        let mut at = self.selected.min(last);
        for _ in 0..delta.unsigned_abs() {
            let next = match delta > 0 {
                true => (at + 1..=last).find(|&i| is_task(self, i)),
                false => (0..at).rev().find(|&i| is_task(self, i)),
            };
            match next {
                Some(i) => at = i,
                None => break,
            }
        }
        // Not on a task: the next one down, else up.
        if !is_task(self, at) {
            at = (at..=last)
                .find(|&i| is_task(self, i))
                .or_else(|| (0..at).rev().find(|&i| is_task(self, i)))
                .unwrap_or(at);
        }
        self.selected = at;
    }

    /// `g` and `G`: the first and last task (in a calendar day, row).
    fn select_end(&mut self, last: bool) {
        self.selected = match last {
            true => self.row_count().saturating_sub(1),
            false => 0,
        };
        let back = if last { -1 } else { 1 };
        self.move_by(0);
        // move_by(0) goes down first: from the end, go up instead.
        if last && !self.view.is_grid() && !matches!(self.selected_row(), Some(Row::Task(_))) {
            self.move_by(back);
        }
    }

    fn selected_row(&self) -> Option<Row> {
        self.current_rows().get(self.selected).copied()
    }

    fn selected_task(&self) -> Option<&Task> {
        match self.selected_row()? {
            Row::Task(id) => self.task(id),
            Row::Heading(_) => None,
        }
    }

    fn task(&self, id: i64) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    fn project(&self, id: Option<i64>) -> Option<&Project> {
        self.projects.iter().find(|p| Some(p.id) == id)
    }

    /// The project the focused pane is on: the sidebar's, or the list's
    /// heading.
    fn selected_project(&self) -> Option<i64> {
        match self.focus {
            Pane::Sidebar => match self.view {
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

    /// The heading the selection is under (or on).
    fn current_heading(&self) -> Option<Heading> {
        let rows = self.current_rows();
        rows[..(self.selected + 1).min(rows.len())]
            .iter()
            .rev()
            .find_map(|row| match row {
                Row::Heading(heading) => Some(*heading),
                Row::Task(_) => None,
            })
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
        let heading = match (self.focus, self.view) {
            (Pane::Sidebar, View::Today) => Some(Heading::Day(self.today)),
            // Planning tomorrow: what's added is for then.
            (_, View::Tomorrow) => Some(Heading::Day(self.today + chrono::Days::new(1))),
            (_, View::Project(id)) => Some(Heading::Project(id)),
            (Pane::Sidebar, _) => None,
            (Pane::List | Pane::Details, _) => self.current_heading(),
        };
        match heading {
            Some(Heading::Project(id)) => match self.project(id) {
                Some(project) if project.name.contains(' ') => format!(" p:\"{}\"", project.name),
                Some(project) => format!(" p:{}", project.name),
                None => String::new(),
            },
            Some(Heading::Day(day)) => match (day - self.today).num_days() {
                0 => " on:today".to_string(),
                1 => " on:tomorrow".to_string(),
                _ => format!(" on:{day}"),
            },
            Some(
                Heading::Doing
                | Heading::Overdue
                | Heading::Missed
                | Heading::NeedsBooking
                | Heading::LeftFromToday,
            )
            | None => String::new(),
        }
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

    fn open_edit(&mut self) {
        if let Some(id) = self.selected_project() {
            let Some(project) = self.project(Some(id)) else {
                return;
            };
            let text = quick_add::format_project(&project.name, project.activity.as_deref());
            let cursor = text.chars().count();
            return self.open(Purpose::Rename(id), text, cursor);
        }
        if self.focus != Pane::Sidebar
            && let Some(Row::Task(id)) = self.selected_row()
        {
            let Some(task) = self.task(id) else { return };
            // A subtask's project is its task's; quick add doesn't take
            // one for it.
            let project = match task.parent_id {
                Some(_) => None,
                None => self.project(task.project_id).map(|p| p.name.as_str()),
            };
            let text = quick_add::format(task, project, &self.future_slots(id));
            let cursor = text.chars().count();
            self.open(Purpose::Edit(id), text, cursor);
        }
    }

    /// `t` and `T`: the selected task scheduled `days` from today (0 or
    /// 1), or unscheduled when it already is.
    fn schedule(&mut self, days: u64) {
        let Some(task) = self.selected_task().cloned() else {
            return self.error("Select a task to book.");
        };
        let day = self.today + chrono::Days::new(days);
        let when = fmt_day(day, self.today);
        match self.db.toggle_day(task.id, day) {
            Ok((true, change)) => {
                self.changed(change, format!("{} is booked for {when}.", task.title));
            }
            Ok((false, change)) => {
                self.changed(
                    change,
                    format!("{} isn't booked for {when} any more.", task.title),
                );
            }
            Err(e) => self.error(e.to_string()),
        }
    }

    /// Task `id`'s bookings from today on, as quick add writes them.
    fn future_slots(&self, id: i64) -> Vec<Slot> {
        self.bookings_of(id)
            .filter(|b| b.day >= self.today)
            .map(Booking::slot)
            .collect()
    }

    /// `z` on a task that missed its bookings: let them go.
    fn dismiss_missed(&mut self, task: &Task) {
        let ids = self.missed(task).iter().map(|b| b.id).collect::<Vec<_>>();
        match self.db.dismiss_bookings(&ids) {
            Ok(change) => {
                let notice = format!("Let go of {}'s missed booking.", task.title);
                self.changed(change, notice);
            }
            Err(e) => self.error(e.to_string()),
        }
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
        let activities = self.activities();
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

    /// Every activity used, on sessions, tasks or projects: the most
    /// recently started first, each once (in any case).
    fn activities(&self) -> Vec<String> {
        let used = self
            .sessions
            .iter()
            .rev()
            .filter_map(|s| s.activity.as_ref())
            .chain(self.tasks.iter().rev().filter_map(|t| t.activity.as_ref()))
            .chain(self.projects.iter().filter_map(|p| p.activity.as_ref()));
        let mut activities: Vec<String> = Vec::new();
        for activity in used {
            if !activities.iter().any(|a| a.eq_ignore_ascii_case(activity)) {
                activities.push(activity.clone());
            }
        }
        activities
    }

    /// Saves the line; on a mistake it stays open, with the error below.
    fn submit(&mut self) {
        let Some(input) = self.input.as_ref() else {
            return;
        };
        let today = self.today;
        let result = match input.purpose {
            Purpose::Add { parent } => quick_add::parse(&input.text, today)
                .map_err(DbError::Invalid)
                .and_then(|draft| {
                    let (id, change) = self.db.add_task(&draft, parent, today)?;
                    Ok((Some(id), change, format!("Added {}.", draft.title)))
                }),
            Purpose::Work => quick_add::parse(&input.text, today)
                .map_err(DbError::Invalid)
                .and_then(|draft| {
                    let (id, mut change) = self.db.add_task(&draft, None, today)?;
                    match self.db.start_work(id, Utc::now()) {
                        Ok(started) => change.absorb(started),
                        Err(e) => {
                            // Not half done: the task goes too.
                            let _ = self.db.undo(&change);
                            return Err(e);
                        }
                    }
                    Ok((Some(id), change, format!("Working on {}.", draft.title)))
                }),
            Purpose::Edit(id) => quick_add::parse(&input.text, today)
                .map_err(DbError::Invalid)
                .and_then(|draft| {
                    let change = self.db.edit_task(id, &draft, today)?;
                    Ok((Some(id), change, "Saved.".to_string()))
                }),
            Purpose::Note(id) => {
                let text = input.text.clone();
                match self.db.add_note(id, &text, Utc::now()) {
                    Ok((note, change)) => {
                        self.new_note = Some(note);
                        Ok((Some(id), change, "Noted.".to_string()))
                    }
                    Err(e) => Err(e),
                }
            }
            Purpose::EditNote(note) => {
                let deleted = input.text.trim().is_empty();
                let task = self.notes.iter().find(|n| n.id == note).map(|n| n.task_id);
                self.db.edit_note(note, &input.text).map(|change| {
                    let notice = match deleted {
                        true => "Deleted the note.",
                        false => "Saved the note.",
                    };
                    (task, change, notice.to_string())
                })
            }
            Purpose::Field(id, field) => {
                let text = input.text.clone();
                self.save_field(id, field, &text)
                    .map(|change| (Some(id), change, "Saved.".to_string()))
            }
            // No task back: the view and its selection stay as they were.
            Purpose::Capture => quick_add::parse(&input.text, today)
                .map_err(DbError::Invalid)
                .and_then(|draft| {
                    let to = draft
                        .project
                        .clone()
                        .unwrap_or_else(|| "the Inbox".to_string());
                    let (_, change) = self.db.add_task(&draft, None, today)?;
                    Ok((None, change, format!("Captured {} to {to}.", draft.title)))
                }),
            Purpose::Rename(id) => quick_add::parse_project(&input.text)
                .map_err(DbError::Invalid)
                .and_then(|(name, activity)| {
                    let change = self.db.edit_project(id, &name, activity.as_deref())?;
                    Ok((None, change, "Saved.".to_string()))
                }),
        };
        match result {
            Ok((id, change, notice)) => {
                self.input = None;
                self.changed(change, notice.clone());
                let Some(id) = id else { return };
                self.select(Row::Task(id), true);
                // A note just written is selected in the details.
                if let Some(note) = self.new_note.take()
                    && let Some(task) = self.task(id)
                    && let Some(at) = self.items(task).iter().position(|i| *i == Item::Note(note))
                {
                    self.detail_item = at;
                }
                // A task this view doesn't list (say, added for next week
                // from Today): say where it went.
                if !self.current_view_has(id)
                    && let Some(task) = self.task(id)
                {
                    let where_to = match self.soonest(task) {
                        Some(day) => format!("for {}", fmt_day(day, self.today)),
                        None => match self.project(task.project_id) {
                            Some(project) => format!("with no day, in {}", project.name),
                            None => "in the Inbox".to_string(),
                        },
                    };
                    self.notice(format!("{notice} It's {where_to}. u undoes."));
                }
            }
            Err(e) => self.error(e.to_string()),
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
        let status = if task.status == status {
            Status::Todo
        } else {
            status
        };
        let mut notice = match status {
            Status::Todo => format!("Reopened {}.", task.title),
            Status::Doing => format!("Started {}.", task.title),
            Status::Done => format!("Done: {}.", task.title),
            Status::Dropped => format!("Dropped {}.", task.title),
        };
        if let Some(rule) = task.repeat
            && status.is_closed()
            && !task.status.is_closed()
        {
            let first_booked = self.bookings_of(task.id).map(|b| b.day).min();
            let anchor = [task.due, first_booked]
                .into_iter()
                .flatten()
                .min()
                .unwrap_or(self.today);
            let next = rule.roll(anchor, self.today);
            notice = format!("{notice} Next: {}.", fmt_day(next, self.today));
        }
        match self.db.set_status(task.id, status, self.today) {
            Ok(change) => self.changed(change, notice),
            Err(e) => self.error(e.to_string()),
        }
    }

    /// `w`: work on the selected task, ending what runs; on the task that
    /// runs, stop.
    fn work_on_selected(&mut self) {
        let Some(task) = self.selected_task().cloned() else {
            return self.error("Select a task to work on, or W for something new.");
        };
        if self.running().is_some_and(|s| s.task_id == Some(task.id)) {
            return self.stop();
        }
        match self.db.start_work(task.id, Utc::now()) {
            Ok(change) => self.changed(change, format!("Working on {}.", task.title)),
            Err(e) => self.error(e.to_string()),
        }
    }

    fn stop(&mut self) {
        let Some(running) = self.running().cloned() else {
            return self.notice("Nothing is running.");
        };
        let notice = format!(
            "Stopped {} after {}.",
            self.session_name(&running),
            quick_add::format_estimate(running.duration(Utc::now()).num_minutes())
        );
        match self.db.stop(Utc::now()) {
            Ok(change) => self.changed(change, notice),
            Err(e) => self.error(e.to_string()),
        }
    }

    fn detour(&mut self, detour: Detour) {
        let back = match self.last_work_task() {
            Some(task) => format!(" r goes back to {}.", task.title),
            None => String::new(),
        };
        let notice = format!("{}.{back}", detour.name());
        match self.db.start_detour(detour, Utc::now()) {
            Ok(change) => self.changed(change, notice),
            Err(e) => self.error(e.to_string()),
        }
    }

    /// `r`: back to the task last worked on.
    fn resume(&mut self) {
        let Some(task) = self.last_work_task().cloned() else {
            return self.notice("No work to go back to yet.");
        };
        if self.running().is_some_and(|s| s.task_id == Some(task.id)) {
            return self.notice(format!("Already working on {}.", task.title));
        }
        match self.db.start_work(task.id, Utc::now()) {
            Ok(change) => self.changed(change, format!("Back to {}.", task.title)),
            Err(e) => self.error(e.to_string()),
        }
    }

    fn shift_start(&mut self, minutes: i64) {
        match self.db.shift_start(minutes, Utc::now()) {
            Ok(change) => {
                self.changed(change, String::new());
                if let Some(running) = self.running() {
                    let at = running.started_at.with_timezone(&Local).format("%H:%M");
                    self.notice(format!("Started at {at}. u undoes."));
                }
            }
            Err(e) => self.error(e.to_string()),
        }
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
        match self.db.set_focus(session, focus) {
            Ok(change) => {
                match &mut self.undo {
                    Some(undo) => undo.absorb(change),
                    None => self.undo = Some(change),
                }
                self.reload();
                let word = FOCUS[usize::from(focus - 1)];
                self.notice(format!("Focus: {word}. u undoes."));
            }
            Err(e) => self.error(e.to_string()),
        }
    }

    fn running(&self) -> Option<&Session> {
        self.sessions.iter().find(|s| s.ended_at.is_none())
    }

    /// The task worked on last, which `r` goes back to.
    fn last_work_task(&self) -> Option<&Task> {
        let session = self.sessions.iter().rev().find(|s| s.task_id.is_some())?;
        self.task(session.task_id?)
    }

    /// A session as the strip and notices name it: its task's title, or
    /// its detour.
    fn session_name(&self, session: &Session) -> String {
        match (session.detour, session.task_id.and_then(|id| self.task(id))) {
            (Some(detour), _) => detour.name().to_string(),
            (None, Some(task)) => task.title.clone(),
            (None, None) => "work".to_string(),
        }
    }

    /// Time on task `id` and its subtasks, the running session's so far.
    fn spent(&self, id: i64, now: DateTime<Utc>) -> TimeDelta {
        let subtask = |task_id| self.task(task_id).is_some_and(|t| t.parent_id == Some(id));
        self.sessions
            .iter()
            .filter(|s| s.task_id.is_some_and(|t| t == id || subtask(t)))
            .map(|s| s.duration(now))
            .sum()
    }

    fn delete(&mut self) {
        if let Some(id) = self.selected_project() {
            let Some(project) = self.project(Some(id)) else {
                return;
            };
            let notice = format!(
                "Deleted project {}; its tasks are kept, without a project.",
                project.name
            );
            match self.db.delete_project(id) {
                Ok(change) => self.changed(change, notice),
                Err(e) => self.error(e.to_string()),
            }
            return;
        }
        let result = match self.selected_row() {
            Some(Row::Task(id)) if self.focus != Pane::Sidebar => {
                let Some(task) = self.task(id) else { return };
                let subtasks = self
                    .tasks
                    .iter()
                    .filter(|t| t.parent_id == Some(id))
                    .count();
                let notice = match subtasks {
                    0 => format!("Deleted {}.", task.title),
                    1 => format!("Deleted {} and its subtask.", task.title),
                    n => format!("Deleted {} and its {n} subtasks.", task.title),
                };
                self.db.delete_task(id).map(|change| (change, notice))
            }
            _ => return,
        };
        match result {
            Ok((change, notice)) => self.changed(change, notice),
            Err(e) => self.error(e.to_string()),
        }
    }

    fn toggle_archived(&mut self) {
        if let Some(task) = self.selected_task().cloned()
            && !self.missed(&task).is_empty()
        {
            return self.dismiss_missed(&task);
        }
        let Some(id) = self.selected_project() else {
            return self.error("Select a project to archive, in the sidebar.");
        };
        let Some(project) = self.project(Some(id)) else {
            return;
        };
        let archive = project.archived_at.is_none();
        let notice = match (archive, self.show_closed) {
            (true, false) => format!("Archived {}; . shows archived projects.", project.name),
            (true, true) => format!("Archived {}.", project.name),
            (false, _) => format!("Unarchived {}.", project.name),
        };
        match self.db.set_archived(id, archive) {
            Ok(change) => self.changed(change, notice),
            Err(e) => self.error(e.to_string()),
        }
    }

    fn undo(&mut self) {
        let Some(change) = self.undo.take() else {
            return self.notice("Nothing to undo.");
        };
        match self.db.undo(&change) {
            Ok(()) => {
                self.rating = None;
                self.reload();
                self.notice("Undone.");
            }
            Err(e) => {
                self.undo = Some(change);
                self.error(e.to_string());
            }
        }
    }

    /// After a change: kept for undo, the views reloaded, `notice` shown
    /// (with how to undo).
    /// Work it ended (a switch, `s`, a detour, `x`) gets the focus window.
    fn changed(&mut self, change: Change, notice: String) {
        if change.is_empty() {
            return;
        }
        let was = self.running().cloned();
        self.undo = Some(change);
        self.reload();
        self.notice(format!("{notice} u undoes."));
        if let Some(was) = was
            && was.asks_focus()
            && self.running().is_none_or(|now| now.id != was.id)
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

    /// Reloads when something outside Janner (`janner add`, `janner
    /// note`) wrote to the db since the last reload, and forgets the last
    /// change: undoing it could put back rows that were written since.
    /// Called on every tick.
    pub fn catch_up(&mut self) {
        match self.db.data_version() {
            Ok(version) if version != self.db_version => {
                self.undo = None;
                self.reload();
            }
            Ok(_) => {}
            Err(e) => self.error(e.to_string()),
        }
    }

    /// Copies what the views show from the db.
    fn reload(&mut self) {
        self.today = Local::now().date_naive();
        match self.db.data_version() {
            Ok(version) => self.db_version = version,
            Err(e) => self.error(e.to_string()),
        }
        let loaded = self.db.projects().and_then(|p| {
            let tasks = self.db.tasks()?;
            Ok((
                p,
                tasks,
                self.db.sessions()?,
                self.db.notes()?,
                self.db.bookings()?,
            ))
        });
        match loaded {
            Ok((projects, tasks, sessions, notes, bookings)) => {
                self.projects = projects;
                self.tasks = tasks;
                self.sessions = sessions;
                self.notes = notes;
                self.bookings = bookings;
            }
            Err(e) => self.error(e.to_string()),
        }
        self.rebuild(true);
    }

    /// Lays out the sidebar and the current view from `projects` and
    /// `tasks`, keeping the selection on the same row when it's still
    /// there. Otherwise, with `keep_index`, on the row that took its place
    /// (after a delete), or on the first row. A view that's gone from the
    /// sidebar (a deleted project) gives way to the entry in its place.
    fn rebuild(&mut self, keep_index: bool) {
        let index = self.sidebar_index();
        self.sidebar = self.build_sidebar();
        let mut was = self.selected_row();
        if !self.sidebar.iter().any(|e| e.view == self.view) {
            let entry = self.sidebar[index.min(self.sidebar.len() - 1)];
            self.view = entry.view;
            self.selected = 0;
            was = None;
        }
        self.rows = self.build_rows(self.view);
        self.columns = self.build_grid();
        match was {
            Some(row) => self.select(row, keep_index),
            None => self.move_by(0),
        }
    }

    /// Selects `row` when the view has it (in the week, in whichever
    /// column); otherwise see `rebuild`.
    fn select(&mut self, row: Row, keep_index: bool) {
        let found = match self.view {
            View::Week | View::Month => {
                self.columns.iter().enumerate().find_map(|(day, column)| {
                    let index = column.iter().position(|r| *r == row)?;
                    Some((day, index))
                })
            }
            _ => self
                .rows
                .iter()
                .position(|r| *r == row)
                .map(|index| (self.week_day, index)),
        };
        match found {
            Some((day, index)) => {
                self.week_day = day;
                self.selected = index;
            }
            None if keep_index => self.move_by(0),
            None => {
                self.selected = 0;
                self.move_by(0);
            }
        }
    }
}
