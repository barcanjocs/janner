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
use janner_core::db::{Change, DbError};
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
mod search;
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
    /// The calendars kept fresh (calendar.rs), once the data dir's known.
    calendars: Option<janner_core::calendar::Sync>,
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

pub use janner_core::control::Pane;
use janner_core::control::{self, Command, Key};

pub use janner_core::input::{After, Purpose};

enum Overlay {
    Help,
    Palette(PaletteForm),
    Search(search::SearchForm),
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
            calendars: None,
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
        self.calendars = path.parent().map(janner_core::calendar::Sync::new);
        self.settings_path = Some(path);
        self.catch_up_calendars();
    }

    /// The calendars' meetings read again when there's something new.
    fn catch_up_calendars(&mut self) {
        let today = self.planner.today();
        let Some(fresh) = self
            .calendars
            .as_mut()
            .and_then(|sync| sync.tick(&self.settings.calendars, today))
        else {
            return;
        };
        self.planner.set_events(fresh.events);
        if let Some(error) = fresh.errors.first() {
            self.error(format!("Calendars: {error}"));
        }
    }

    /// `:calendars`' line saved: the links kept, and read at once.
    fn set_calendars(&mut self, text: &str) {
        self.input = None;
        self.settings.calendars = janner_core::calendar::links(text).join(" ");
        if let Some(path) = &self.settings_path
            && let Err(e) = self.settings.save(path)
        {
            return self.error(format!("Couldn't save the settings: {e}"));
        }
        if let Some(sync) = self.calendars.as_mut() {
            sync.refresh();
        }
        self.catch_up_calendars();
        match janner_core::calendar::links(&self.settings.calendars).len() {
            0 => self.notice("No calendars."),
            n => self.notice(format!(
                "Reading {n} calendar{}; their meetings show as busy time in a moment.",
                if n == 1 { "" } else { "s" }
            )),
        }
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
    /// `:pomodoro`'s line saved: the settings as it says, or the line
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
            true => self.notice("Hints on. :hints hides them."),
            false => self.notice("Hints off. :hints shows them; ? shows every key."),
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
            Some(
                Overlay::Palette(_) | Overlay::Search(_) | Overlay::Projects(_) | Overlay::Slot(_)
            )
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
            let command = match key.code {
                KeyCode::Char('h') => Some(Command::PaneLeft),
                KeyCode::Char('l') => Some(Command::PaneRight),
                // Half a page of the details, as in Neovim.
                KeyCode::Char('d') => Some(Command::ScrollDetails(1)),
                KeyCode::Char('u') => Some(Command::ScrollDetails(-1)),
                _ => None,
            };
            return command.is_some_and(|command| self.run(command));
        }
        match self.overlay {
            // Any key closes the help.
            Some(Overlay::Help) => {
                self.overlay = None;
                false
            }
            Some(Overlay::Palette(_)) => self.palette_key(key.code),
            Some(Overlay::Search(_)) => {
                self.search_key(key.code);
                false
            }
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
            // The panes: core says what the key does (control.rs).
            None => key_of(key.code)
                .and_then(|key| control::command_for(key, self.focus, &self.cursor))
                .is_some_and(|command| self.run(command)),
        }
    }

    /// Runs `command` (a key's, or the palette's): true when Janner
    /// should quit.
    pub(super) fn run(&mut self, command: Command) -> bool {
        use Command as C;
        match command {
            C::Quit => return true,
            C::Help => self.overlay = Some(Overlay::Help),
            C::Palette => self.open_palette(),
            C::Search => self.open_search(),
            C::ShowView(view) => self.show_view(view),
            // Sidebar → list → details (when shown), and round.
            C::NextPane => match self.focus {
                Pane::Sidebar => self.focus = Pane::List,
                Pane::List if self.details_shown.get() => self.focus = Pane::Details,
                Pane::List | Pane::Details => self.focus = Pane::Sidebar,
            },
            C::PreviousPane => match self.focus {
                Pane::Sidebar if self.details_shown.get() => self.focus = Pane::Details,
                Pane::Sidebar | Pane::Details => self.focus = Pane::List,
                Pane::List => self.focus = Pane::Sidebar,
            },
            C::PaneLeft => match self.focus {
                Pane::Details => self.focus = Pane::List,
                _ => self.focus = Pane::Sidebar,
            },
            C::PaneRight => match self.focus {
                Pane::Sidebar => self.focus = Pane::List,
                _ => self.focus_details(),
            },
            C::ToList => self.focus = Pane::List,
            C::ToSidebar => self.focus = Pane::Sidebar,
            C::ScrollDetails(by) => self.scroll_details(by),
            C::MoveInSidebar(by) => self.move_in_sidebar(by),
            C::MoveItem(by) => self.move_item(by),
            C::OpenItem => self.open_item(),
            C::MoveBy(by) => self.move_by(by),
            C::MoveInMonth(by) => self.move_in_month(by),
            C::SelectEnd(last) => self.select_end(last),
            C::MoveColumn(by) => self.cursor.move_column(by),
            C::MoveCard(right) => self.move_card_along(right),
            C::MoveDay(by) => self.move_day(by),
            C::MoveWeek(by) => self.move_week(by),
            C::MoveMonth(by) => self.move_month(by),
            C::CycleFocus => self.cycle_focus(),
            C::MoveArea(up) => self.move_area(up),
            C::MoveSelected(up) => self.move_selected(up),
            C::ToggleFolded => self.toggle_folded(),
            C::AddSection => self.open_add_section(),
            C::Add => self.open_add(),
            C::AddSubtask => self.open_add_subtask(),
            C::Edit => self.open_edit(),
            C::Delete => self.delete(),
            C::Archive => self.toggle_archived(),
            C::Undo => self.undo(),
            C::ToggleClosed => {
                self.cursor.show_closed = !self.cursor.show_closed;
                self.rebuild(true);
            }
            C::WorkNew => self.open_work(),
            C::Capture => self.open(Purpose::Capture, String::new(), 0),
            C::FocusView => self.open_focus(),
            C::NudgeDivider(right) => self.nudge_divider(right),
            C::Stop => self.stop(),
            C::Detour(detour) => self.detour(detour),
            C::Resume => self.resume(),
            C::ShiftStart(minutes) => self.shift_start(minutes),
            C::WorkOnSelected => self.work_on_selected(),
            C::Note => self.open_note(),
            C::Describe => self.open_describe(),
            C::Schedule(days) => self.schedule(days),
            C::ProjectPicker => self.open_project_picker(),
            C::Book => self.open_booker(),
            C::BookNext => self.book_next_free(),
            C::ToggleStatus(status) => self.toggle_status(status),
            C::Board => self.toggle_board(),
            C::NewProject => {
                let text = self.planner.new_project_line(self.cursor.view);
                self.open(Purpose::AddProject, text, 0);
            }
            C::NewArea => self.open(Purpose::AddArea, String::new(), 0),
            C::Hints => self.toggle_hints(),
            C::Pomodoro => {
                let line = self.settings.pomodoro.line();
                let at = line.chars().count();
                self.open(Purpose::Pomodoro, line, at);
            }
            C::Calendars => {
                let line = self.settings.calendars.clone();
                let at = line.chars().count();
                self.open(Purpose::Calendars, line, at);
            }
            // The project's line, to type its colour (c:pink).
            C::ProjectColor => {
                let project = self
                    .selected_project()
                    .or_else(|| self.selected_task().and_then(|t| t.project_id));
                match project.and_then(|id| self.planner.project(Some(id))) {
                    Some(project) => {
                        let text = quick_add::format_project(
                            &project.name,
                            project.activity.as_deref(),
                            self.planner.area(project.area_id).map(|a| a.name.as_str()),
                            project.color,
                        );
                        let id = project.id;
                        let cursor = text.chars().count();
                        self.open(Purpose::Rename(id), text, cursor);
                        self.notice("c: and a colour: red, orange, yellow, green, teal, blue, indigo, purple, pink, grey or none.");
                    }
                    None => self.error("Pick a project (or one of its tasks) for its colour."),
                }
            }
            C::RateDaily(rating) => self.rate_daily(rating),
            C::DailyDay(by) => self.cursor.move_daily_day(by),
            C::DailyToday => self.cursor.daily_offset = 0,
            C::AddDaily => self.open(Purpose::AddDaily, String::new(), 0),
            C::RenameDaily => {
                let selected = self.cursor.selected_daily();
                if let Some(daily) = selected.and_then(|id| self.planner.daily(id)) {
                    let (id, text) = (daily.id, daily.name.clone());
                    let end = text.chars().count();
                    self.open(Purpose::RenameDaily(id), text, end);
                }
            }
            C::RemoveDaily => {
                if let Some(id) = self.cursor.selected_daily() {
                    let result = self.planner.remove_daily(id);
                    self.act(result);
                }
            }
            C::MoveDaily(up) => {
                if let Some(id) = self.cursor.selected_daily() {
                    let result = self.planner.move_daily(id, up);
                    self.act(result);
                    self.cursor.select(Row::Daily(id), true);
                }
            }
        }
        false
    }

    /// The selected daily rated `rating` on the day shown, and on to the
    /// next.
    fn rate_daily(&mut self, rating: u8) {
        let Some(id) = self.cursor.selected_daily() else {
            return self.error("Nothing to rate yet: a adds a daily.");
        };
        let day = self.cursor.daily_day(&self.planner);
        let result = self.planner.rate_daily(id, day, rating);
        self.act(result);
        if self.planner.daily_rating(id, day) == Some(rating) {
            self.move_by(1);
        }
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
                project.color,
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

    /// `D`: the selected task's description, to write or change.
    fn open_describe(&mut self) {
        match self.selected_task() {
            Some(task) => {
                let (id, text) = (task.id, task.description.clone().unwrap_or_default());
                let at = text.chars().count();
                self.open(Purpose::Describe(id), text, at);
            }
            None => self.error("Select a task to describe."),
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
        let (purpose, text) = (input.purpose, input.text.clone());
        if purpose == Purpose::Pomodoro {
            return self.set_pomodoro(&text);
        }
        if purpose == Purpose::Calendars {
            return self.set_calendars(&text);
        }
        let done = match self.planner.save_input(purpose, &text) {
            Ok(done) => done,
            Err(e) => return self.error(e.to_string()),
        };
        self.input = None;
        let (summary, task, note) = (done.summary.clone(), done.task, done.note);
        self.changed(done.change, done.summary);
        match self.planner.after_input(purpose, task, note) {
            After::Keep | After::Nothing => {}
            After::LastRow => self.select_end(true),
            After::Show(view) => {
                self.show_view(view);
                self.focus = Pane::Sidebar;
            }
            After::Select(row) => self.cursor.select(row, true),
            After::Task { task: id, note } => {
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
                // A task this view doesn't list (say, added for next week
                // from Today): say where it went.
                if !self.current_view_has(id)
                    && let Some(task) = self.planner.task(id)
                {
                    let where_to = self.planner.whereabouts(task);
                    self.notice(format!("{summary} It's {where_to}. u undoes."));
                }
            }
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
        self.catch_up_calendars();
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

/// A terminal key as core reads keys (control.rs): none for those the
/// panes don't take.
pub(super) fn key_of(code: KeyCode) -> Option<Key> {
    Some(match code {
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => Key::BackTab,
        KeyCode::Backspace => Key::Backspace,
        _ => return None,
    })
}
