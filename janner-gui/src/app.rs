//! The window's state and what it does: the TUI's, key for key. Where it
//! is and what's selected is core's `Cursor`, every change one of core's
//! actions; this holds what only a window has (which pane has the keys,
//! the box or picker open, the focus rating's few seconds) and turns keys
//! and clicks into them.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;

use janner_core::actions::Done;
use janner_core::commands::COMMANDS;
use janner_core::cursor::Cursor;
use janner_core::db::DbError;
use janner_core::details::Item;
use janner_core::planner::Planner;
use janner_core::settings::{Appearance, Divider, Settings};

use crate::away::{Away, Watch};
use crate::menubar::MenuBar;
use crate::themes::Family;
use janner_core::task::{NoteOn, Task};
use janner_core::views::{Row, View, Views};

pub use crate::line::*;
pub use crate::pickers::*;
pub use crate::ticking::*;
pub use crate::timeline_mouse::*;

actions!(
    janner,
    [
        NextPane,
        PreviousPane,
        Quit,
        OpenPalette,
        UndoChange,
        RedoChange
    ]
);

/// The key context the window's keys work in: Tab and Shift+Tab are
/// bound in it, over GPUI Kit's moving focus, so they go round the panes
/// (and complete in a box) as in the TUI.
pub const CONTEXT: &str = "Janner";

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", NextPane, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousPane, Some(CONTEXT)),
        KeyBinding::new("cmd-q", Quit, None),
        // The palette, as Mac apps have it (`:` too).
        KeyBinding::new("cmd-k", OpenPalette, Some(CONTEXT)),
        // As Mac apps undo and redo (u and U too); a box's own keys come
        // first while one's open, for its text.
        KeyBinding::new("cmd-z", UndoChange, Some(CONTEXT)),
        KeyBinding::new("cmd-shift-z", RedoChange, Some(CONTEXT)),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
}

/// The window's own commands, after the TUI's.
pub(crate) const WINDOW_COMMANDS: [(&str, &str, Run); 2] = [
    ("theme", "pick a theme", Run::Theme),
    (
        "appearance",
        "light, dark, or as the system is",
        Run::Appearance,
    ),
];

/// How many commands the palette has in all.
pub const PALETTE_TOTAL: usize = COMMANDS.len() + WINDOW_COMMANDS.len();

/// How long the focus rating waits after work ends: short on purpose, so
/// the rating is the one you'd give right away (the TUI's).
const FOCUS_WINDOW: Duration = Duration::from_secs(5);

/// How often the window looks for what the CLI wrote, and moves its
/// clock on.
const TICK: Duration = Duration::from_millis(250);

pub use janner_core::input::{After, Purpose};

pub use janner_core::booker::{Booker, Step};

pub enum Overlay {
    Help,
    Palette {
        input: Entity<InputState>,
        selection: usize,
    },
    /// Search (`/`): tasks by title, project or note.
    Search {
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

pub use janner_core::control::{self, Command, Key, Pane};

/// The notifications' kind, for their ids: a notice and an error each
/// replace the last of theirs.
pub struct Toast;

/// A selection's place: view, week day, row, week and month shown.
pub type Spot = (View, usize, usize, i64, i64);

pub struct Janner {
    pub planner: Planner,
    pub cursor: Cursor,
    pub settings: Settings,
    pub(crate) settings_path: Option<PathBuf>,
    /// When the last use with work running was noted (away.rs).
    pub noted_active: Option<chrono::DateTime<chrono::Utc>>,
    /// What to say once there's a window to say it in (the tick, and
    /// opening, have none): a hard pomodoro's step, a shortcut not had.
    pub to_say: Option<String>,
    /// The system's notifications (notify.rs): none outside an app bundle.
    pub(crate) notifier: Option<crate::notify::Notifier>,
    /// The pomodoro's phase at the last tick, with its session: a turn is
    /// told when it changes, not on opening.
    pub(crate) last_phase: Option<(i64, std::mem::Discriminant<janner_core::pomodoro::Phase>)>,
    /// The day the planner was last backed up (opening backs it up).
    pub(crate) backed_up: NaiveDate,
    /// The calendars kept fresh (calendar.rs), made at the first tick.
    pub(crate) calendars: Option<janner_core::calendar::Sync>,
    pub pane: Pane,
    /// The details were focused from the sidebar on a project or an area,
    /// so they show its page (`set_pane`).
    pub details_of_sidebar: bool,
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
    /// A meeting clicked on a timeline, shown in the details while what's
    /// selected stays as it was then.
    pub meeting: Option<(janner_core::calendar::Event, Spot)>,
    /// The note box's text as of its last change (markdown_edit.rs).
    pub(crate) note_text: String,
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
    pub(crate) _subscriptions: Vec<Subscription>,
    /// Follows the system between light and dark, when the settings say.
    pub(crate) _appearance: Subscription,
    pub(crate) _tick: gpui_kit::Task<()>,
    /// The menu bar item (macOS; status.rs), the task its clicks come in
    /// by, and the panel a click opens (panel.rs), while it's open.
    pub menu_bar: Option<MenuBar>,
    pub(crate) _menu_clicks: Option<gpui_kit::Task<()>>,
    pub panel: Option<AnyWindowHandle>,
    /// The capture box, while it's open (capture.rs).
    pub capture: Option<AnyWindowHandle>,
    /// The shortcut from any app to it, listened for while this lives.
    pub(crate) _capture_shortcut: Option<crate::capture::Shortcut>,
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
            details_of_sidebar: false,
            detail_item: 0,
            line: None,
            overlay: None,
            rating: None,
            focus_view: false,
            drag: None,
            moving: None,
            meeting: None,
            note_text: String::new(),
            dragging: None,
            focus,
            families,
            list_scroll: ScrollHandle::new(),
            details_scroll: ScrollHandle::new(),
            panel_scroll: ScrollHandle::new(),
            list_timeline: crate::calendar::TimelineScroll::filling(),
            details_timeline: crate::calendar::TimelineScroll::filling(),
            booker_timeline: Default::default(),
            _subscriptions: Vec::new(),
            _appearance: appearance,
            _tick: tick,
            menu_bar,
            _menu_clicks: menu_clicks,
            panel: None,
            capture: None,
            _capture_shortcut: None,
            away: None,
            folded_areas: Default::default(),
            away_watch: Watch::default(),
            noted_active: None,
            to_say: None,
            notifier: crate::notify::Notifier::new(),
            last_phase: None,
            backed_up: today,
            calendars: None,
        };
        janner.calendars_tick();
        janner.ask_about_left_running();
        match janner.listen_for_capture(window, cx) {
            Ok(shortcut) => janner._capture_shortcut = shortcut,
            Err(e) => janner.to_say = Some(e),
        }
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
        #[cfg(feature = "driver")]
        if std::env::var_os("JANNER_OPEN_CAPTURE").is_some() {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let _ = this.update_in(cx, |this, window, cx| this.open_capture(window, cx));
            })
            .detach();
        }
        janner.apply_theme(window, cx);
        janner.refresh_menu_bar();
        janner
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
    /// has the keys, the details show a day, or a project's or an area's
    /// page.
    pub fn details_task(&self) -> Option<&Task> {
        match self.pane {
            Pane::Sidebar => None,
            _ if self.scope().is_some() => None,
            _ if self.cursor.shows_day() => None,
            _ => self.selected_task(),
        }
    }

    /// The project or area whose page the details show: the one the
    /// sidebar is on, while it has the keys or the details were focused
    /// from it, or the list's with no task selected.
    pub fn scope(&self) -> Option<NoteOn> {
        match self.pane {
            Pane::Details if self.details_of_sidebar => self.cursor.scope(Pane::Sidebar),
            pane => self.cursor.scope(pane),
        }
    }

    /// `pane` given the keys. The details reached from the sidebar on a
    /// project or an area stay its page; from anywhere else, the task's.
    pub fn set_pane(&mut self, pane: Pane) {
        if pane == Pane::Details && self.pane != Pane::Details {
            self.details_of_sidebar =
                self.pane == Pane::Sidebar && self.cursor.scope(Pane::Sidebar).is_some();
        }
        self.pane = pane;
    }

    /// The items the details list, to pick: the task's, or the page's.
    pub fn detail_items(&self) -> Vec<janner_core::details::Item> {
        match (self.scope(), self.details_task()) {
            (Some(on), _) => self.planner.scope_items(on),
            (None, Some(task)) => self.planner.items(task),
            (None, None) => Vec::new(),
        }
    }

    /// What an action says. One at a time: a new one takes the place of
    /// the last, rather than piling up over the details.
    pub fn notice(&self, text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        window.push_notification(Notification::info(text).id1::<Toast>("notice"), cx);
    }

    /// What went wrong; one at a time too, beside the notice.
    pub fn error(&self, text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        window.push_notification(Notification::error(text).id1::<Toast>("error"), cx);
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

    pub(crate) fn done(&mut self, done: Done, window: &mut Window, cx: &mut Context<Self>) {
        if done.change.is_empty() {
            return;
        }
        let was = self.planner.running().cloned();
        let (task, note, summary) = (done.task, done.note, done.summary);
        if let Err(e) = self.planner.record_as(done.change, &summary) {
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
            // None selected: from the top.
            let at = match self.cursor.unselected() {
                true => 0,
                false => self.cursor.selected,
            };
            self.list_scroll.scroll_to_item(at);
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
    pub(crate) fn nudge_divider(
        &mut self,
        right: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    // The boxes.

    /// Runs `command` (a key's, the palette's, a menu's): what the keys
    /// do, the window's way.
    pub fn run_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        use janner_core::handle::{Here, handle};
        // On a project's or an area's page, the details act as the
        // sidebar does: n and D write on that.
        let pane = match self.scope() {
            Some(_) if self.pane == Pane::Details => Pane::Sidebar,
            _ => self.pane,
        };
        let here = Here {
            planner: &mut self.planner,
            cursor: &mut self.cursor,
            settings: &mut self.settings,
            pane,
        };
        for effect in handle(here, command) {
            self.apply(effect, window, cx);
        }
        cx.notify();
    }

    /// One of core's effects (handle.rs) carried out.
    pub(crate) fn apply(
        &mut self,
        effect: janner_core::handle::Effect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use janner_core::handle::Effect;
        match effect {
            Effect::Act(result) => self.act(result, window, cx),
            Effect::Open { purpose, text, at } => self.open(purpose, text, at, window, cx),
            Effect::Notice(text) => self.notice(text, window, cx),
            Effect::Error(text) => self.error(text, window, cx),
            Effect::SaveSettings => self.save_settings(window, cx),
            Effect::Select(row) => self.cursor.select(row, true),
            Effect::Undone => self.rating = None,
            Effect::Export(export) => {
                let dir = janner_core::export::default_dir();
                match janner_core::export::save_and_say(dir.as_deref(), &export) {
                    Ok(said) => self.notice(said, window, cx),
                    Err(said) => self.error(said, window, cx),
                }
            }
            Effect::Then(then) => {
                let more = then(&mut self.planner, &mut self.cursor, &mut self.settings);
                for effect in more {
                    self.apply(effect, window, cx);
                }
            }
            Effect::Front(command) => self.front(command, window, cx),
        }
    }

    /// The commands that are the window's own: panes, overlays,
    /// scrolling, its pickers.
    pub(crate) fn front(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        use Command as C;
        match command {
            // ⌘Q alone quits the window (the palette's quit, through Run).
            C::Quit => {}
            C::Help => {
                self.panel_scroll.set_offset(point(px(0.), px(0.)));
                self.overlay = Some(Overlay::Help);
            }
            C::Palette => self.open_palette(window, cx),
            C::Search => self.open_search(window, cx),
            C::ShowView(view) => self.show_view(view, cx),
            C::NextPane => self.set_pane(match self.pane {
                Pane::Sidebar => Pane::List,
                Pane::List => Pane::Details,
                Pane::Details => Pane::Sidebar,
            }),
            C::PreviousPane => self.set_pane(match self.pane {
                Pane::Sidebar => Pane::Details,
                Pane::Details => Pane::List,
                Pane::List => Pane::Sidebar,
            }),
            C::PaneLeft => self.set_pane(match self.pane {
                Pane::Details => Pane::List,
                _ => Pane::Sidebar,
            }),
            C::PaneRight => self.set_pane(match self.pane {
                Pane::Sidebar => Pane::List,
                _ => Pane::Details,
            }),
            C::ToList => self.pane = Pane::List,
            C::ToSidebar => self.pane = Pane::Sidebar,
            C::ScrollDetails(by) => self.scroll_details(by as f32),
            C::MoveInSidebar(by) => self.cursor.move_in_sidebar(&self.planner, by),
            C::MoveItem(by) => self.move_item(by),
            C::OpenItem => {
                let index = self.detail_item;
                self.open_item(index, window, cx);
            }
            C::MoveBy(by) => self.cursor.move_by(by),
            C::MoveInMonth(by) => self.cursor.move_in_month(by),
            C::SelectEnd(last) => self.cursor.select_end(last),
            C::MoveDay(by) => self.cursor.move_day(by),
            C::MoveWeek(by) => self.cursor.move_week(&self.planner, by),
            C::MoveMonth(by) => self.cursor.move_month(&self.planner, by),
            C::FocusView => self.open_focus(window, cx),
            C::NudgeDivider(right) => self.nudge_divider(right, window, cx),
            C::ProjectPicker => self.open_project_picker(window, cx),
            C::Book => self.open_booker(window, cx),
            _ => {}
        }
    }

    /// Ctrl+D and Ctrl+U: the details half a page down or up.
    pub(crate) fn scroll_details(&self, direction: f32) {
        let half = self.details_scroll.bounds().size.height / 2.;
        let offset = self.details_scroll.offset();
        let max = self.details_scroll.max_offset();
        let y = (offset.y - half * direction).clamp(-max.y, px(0.));
        self.details_scroll.set_offset(point(offset.x, y));
    }

    pub(crate) fn move_item(&mut self, delta: isize) {
        let Some(last) = self.detail_items().len().checked_sub(1) else {
            return;
        };
        self.detail_item = self
            .detail_item
            .min(last)
            .saturating_add_signed(delta)
            .min(last);
    }

    // The pickers.

    // Themes.

    // Booking.

    // Keys.

    // What the keys do.
}
