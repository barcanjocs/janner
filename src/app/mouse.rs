//! The mouse, foldly's way: a click selects what's under it and focuses
//! its pane, a double click opens it (as `Enter` or `e`), the wheel moves
//! through the sidebar and the list and scrolls the details, and the
//! borders between the panes drag to resize them (kept in the settings).
//! A click on a task's box in a description or a note ticks it, as in
//! the desktop app.
//!
//! `draw` records where everything landed in `hits`, so a click finds
//! what's on screen where it fell, scrolled lists included.

use std::time::{Duration, Instant};

use chrono::NaiveDate;

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

use janner_core::settings::Divider;

use super::details::Subject;
use super::markdown::{Tick, ticked};
use super::{App, Overlay, Pane};
use janner_core::details::Item;
use janner_core::task::NoteOn;
use janner_core::views::{Heading, Row, View};

/// Two clicks on the same thing this close together are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// How many lines the wheel scrolls the details.
const WHEEL_LINES: usize = 3;

/// The time each line of a timeline stands for: minutes from midnight,
/// from and to; none for its heading and its untimed line.
pub(super) type TimelineRows = Vec<Option<(i64, i64)>>;

/// Where the last frame put things.
#[derive(Default)]
pub(super) struct Hits {
    pub(super) strip: Rect,
    /// The panes, borders included, and the area they share.
    pub(super) body: Rect,
    pub(super) sidebar_pane: Rect,
    pub(super) details_pane: Option<Rect>,
    pub(super) sidebar: Rect,
    /// The sidebar entry on each line of `sidebar`, top first.
    pub(super) sidebar_rows: Vec<Option<usize>>,
    pub(super) list: Rect,
    /// The list row on each line of `list`.
    pub(super) list_rows: Vec<Option<usize>>,
    /// The week's columns: where each is, and the row on each line.
    pub(super) week: Vec<(Rect, Vec<Option<usize>>)>,
    pub(super) details: Rect,
    /// The details item on each line of `details`.
    pub(super) detail_rows: Vec<Option<Item>>,
    /// The task box on each line of `details`, and whose text it's in.
    pub(super) detail_ticks: Vec<Option<(Item, Tick)>>,
    /// The timelines (Today's, the week's days): where, which day, and
    /// the time each line stands for (minutes from midnight, from, to).
    pub(super) timelines: Vec<(Rect, NaiveDate, TimelineRows)>,
    /// The booking picker's rows, and the minute each starts at.
    pub(super) booker: Option<(Rect, Vec<Option<i64>>)>,
}

/// What a click fell on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Entry(usize),
    Row(usize),
    Day(usize, usize),
    Item(Item),
    /// The list's title, in its border: a project's or an area's page.
    Title,
}

/// The task box under `at` in the details, and whose text it's in.
fn tick_at(hits: &Hits, at: Position) -> Option<(Item, Tick)> {
    if !hits.details.contains(at) {
        return None;
    }
    let (item, tick) = hits
        .detail_ticks
        .get(usize::from(at.y - hits.details.y))?
        .clone()?;
    tick.columns
        .contains(&(at.x - hits.details.x))
        .then_some((item, tick))
}

/// The thing on `rows` at line `y` of `area`.
fn line_of<T: Copy>(area: Rect, rows: &[Option<T>], y: u16) -> Option<T> {
    rows.get(usize::from(y.checked_sub(area.y)?))
        .copied()
        .flatten()
}

impl App {
    pub fn handle_mouse(&mut self, mouse: MouseEvent, now: Instant) {
        let at = Position::new(mouse.column, mouse.row);
        // The booking picker takes clicks on its rows: where the slot
        // starts, and dragging, where it ends.
        if let Some(Overlay::Book(_)) = &self.overlay {
            let row = self
                .hits
                .borrow()
                .booker
                .as_ref()
                .filter(|(area, _)| area.contains(at))
                .and_then(|(area, rows)| line_of(*area, rows, at.y));
            match (mouse.kind, row) {
                (MouseEventKind::Down(MouseButton::Left), Some(row)) => self.booker_at(row, false),
                (MouseEventKind::Drag(MouseButton::Left), Some(row)) => self.booker_at(row, true),
                _ => {}
            }
            return;
        }
        // The input box, the other overlays and the focus view take the
        // keys; the mouse waits until they close.
        if self.input.is_some() || self.overlay.is_some() || self.focus_shown() {
            return;
        }
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => match self.divider_at(at) {
                Some(divider) => self.dragging = Some(divider),
                None => match self.timeline_at(at) {
                    Some((day, from, to)) => self.start_booking_drag(day, from, to),
                    None => self.click(at, now),
                },
            },
            MouseEventKind::Drag(MouseButton::Left) if self.booking_drag.is_some() => {
                self.drag_booking(at);
            }
            MouseEventKind::Drag(MouseButton::Left) => self.drag(at),
            MouseEventKind::Up(MouseButton::Left) => {
                self.dragging = None;
                self.finish_booking_drag();
            }
            MouseEventKind::ScrollDown => self.wheel(at, 1),
            MouseEventKind::ScrollUp => self.wheel(at, -1),
            _ => {}
        }
    }

    /// The timeline row at `at`: its day and the time it stands for.
    fn timeline_at(&self, at: Position) -> Option<(NaiveDate, i64, i64)> {
        let hits = self.hits.borrow();
        let (area, day, rows) = hits.timelines.iter().find(|(area, ..)| area.contains(at))?;
        let (from, to) = line_of(*area, rows, at.y)?;
        Some((*day, from, to))
    }

    /// A press on a timeline: a slot starts there.
    fn start_booking_drag(&mut self, day: NaiveDate, from: i64, to: i64) {
        self.booking_drag = Some((day, from, to));
    }

    /// Dragging on: the slot runs to the row under the pointer, on the
    /// same day's timeline.
    fn drag_booking(&mut self, at: Position) {
        let Some((day, from, _)) = self.booking_drag else {
            return;
        };
        if let Some((over, _, to)) = self.timeline_at(at)
            && over == day
        {
            self.booking_drag = Some((day, from, to.max(from + janner_core::task::BOOKING_STEP)));
        }
    }

    /// Let go: the slot dragged across, and the picker for what goes in
    /// it.
    fn finish_booking_drag(&mut self) {
        if let Some((day, from, to)) = self.booking_drag.take() {
            self.open_slot_picker(day, from, to - from);
        }
    }

    /// The divider at `at`: either border where two panes meet.
    fn divider_at(&self, at: Position) -> Option<Divider> {
        let hits = self.hits.borrow();
        if !hits.body.contains(at) {
            return None;
        }
        let sidebar = hits.sidebar_pane.right();
        if at.x + 1 == sidebar || at.x == sidebar {
            return Some(Divider::Sidebar);
        }
        let details = hits.details_pane?.x;
        (at.x + 1 == details || at.x == details).then_some(Divider::Details)
    }

    /// The dragged divider follows the pointer.
    fn drag(&mut self, at: Position) {
        let Some(divider) = self.dragging else {
            return;
        };
        let body = self.hits.borrow().body;
        if body.width == 0 {
            return;
        }
        let percent = |columns: u16| i32::from(columns) * 100 / i32::from(body.width);
        match divider {
            Divider::Sidebar => {
                self.set_width(divider, percent(at.x.saturating_sub(body.x) + 1));
            }
            Divider::Details => {
                self.set_width(divider, percent(body.right().saturating_sub(at.x)));
            }
        }
    }

    fn click(&mut self, at: Position, now: Instant) {
        self.message = None;
        let hits = self.hits.borrow();
        if hits.strip.contains(at) && self.planner.running().is_some() {
            drop(hits);
            self.open_focus();
            return;
        }
        if let Some((item, tick)) = tick_at(&hits, at) {
            drop(hits);
            self.tick(item, &tick);
            return;
        }
        let title = at.y + 1 == hits.list.y && at.x >= hits.list.x && at.x < hits.list.right();
        let target = if title {
            Some(Target::Title)
        } else if hits.sidebar.contains(at) {
            line_of(hits.sidebar, &hits.sidebar_rows, at.y).map(Target::Entry)
        } else if hits.list.contains(at) {
            let day = hits
                .week
                .iter()
                .enumerate()
                .find(|(_, (area, _))| area.contains(at));
            match day {
                // Anywhere else in a day, the day.
                Some((day, (area, rows))) => {
                    Some(Target::Day(day, line_of(*area, rows, at.y).unwrap_or(0)))
                }
                None => line_of(hits.list, &hits.list_rows, at.y).map(Target::Row),
            }
        } else if hits.details.contains(at) {
            line_of(hits.details, &hits.detail_rows, at.y).map(Target::Item)
        } else {
            None
        };
        drop(hits);
        let Some(target) = target else {
            return;
        };
        let double = self
            .last_click
            .is_some_and(|(when, last)| last == target && now.duration_since(when) < DOUBLE_CLICK);
        // A third click starts over rather than counting as another double.
        self.last_click = (!double).then_some((now, target));
        match target {
            Target::Title => {
                self.focus = Pane::List;
                self.cursor.deselect();
            }
            Target::Entry(index) => {
                self.focus = Pane::Sidebar;
                if let Some(entry) = self.cursor.sidebar.get(index) {
                    self.show_view(entry.view);
                }
                if double {
                    self.focus = Pane::List;
                }
            }
            Target::Row(row) => {
                // A heading isn't picked, but for a project's in an area.
                let project = match (self.cursor.view, self.cursor.rows.get(row)) {
                    (View::Area(_), Some(Row::Heading(Heading::Project(Some(id))))) => Some(*id),
                    _ => None,
                };
                if project.is_none() && !matches!(self.cursor.rows.get(row), Some(Row::Task(_))) {
                    return;
                }
                self.focus = Pane::List;
                self.cursor.selected = row;
                match (double, project) {
                    // A project's heading, twice: the project.
                    (true, Some(id)) => self.show_view(View::Project(Some(id))),
                    (true, None) => {
                        self.run(janner_core::control::Command::Edit);
                    }
                    (false, _) => {}
                }
            }
            Target::Day(day, row) => {
                self.focus = Pane::List;
                self.cursor.week_day = day;
                self.cursor.selected = row;
                if double {
                    self.run(janner_core::control::Command::Edit);
                }
            }
            Target::Item(item) => {
                // On a project's or an area's page, it stays that.
                let scope = self.scope().is_some();
                if let Some(index) = self.item_index(item) {
                    self.focus = Pane::Details;
                    self.details_of_sidebar = scope;
                    self.detail_item = index;
                    if double {
                        self.open_item();
                    }
                }
            }
        }
    }

    /// Ticks (or unticks) the box `tick` stands for in `item`'s text, the
    /// selected task's description or one of its notes, and saves it.
    /// Undone like any edit.
    fn tick(&mut self, item: Item, tick: &Tick) {
        let on = match self.subject() {
            Some(Subject::Task(id)) => NoteOn::Task(id),
            Some(Subject::Scope(on)) => on,
            None => return,
        };
        let text = match item {
            Item::Description => Some(self.planner.description_of(on)),
            Item::Note(note) => self
                .planner
                .notes()
                .iter()
                .find(|n| n.id == note)
                .map(|n| n.text.clone()),
            Item::Field(_) | Item::Line => None,
        };
        let Some(text) = text.and_then(|text| ticked(&text, &tick.marker)) else {
            return;
        };
        let result = match (item, on) {
            (Item::Note(note), _) => self.planner.edit_note(note, &text),
            (_, NoteOn::Task(id)) => self.planner.describe(id, &text),
            (_, NoteOn::Project(id)) => self.planner.describe_project(id, &text),
            (_, NoteOn::Area(id)) => self.planner.describe_area(id, &text),
        };
        self.act(result);
    }

    /// The wheel moves through whatever it's over, without focusing it.
    fn wheel(&mut self, at: Position, direction: isize) {
        let hits = self.hits.borrow();
        let (sidebar, list, details) = (
            hits.sidebar.contains(at),
            hits.list.contains(at),
            hits.details.contains(at),
        );
        drop(hits);
        if sidebar {
            self.move_in_sidebar(direction);
        } else if list {
            self.move_by(direction);
        } else if details {
            let lines = self.detail_scroll.get();
            self.detail_scroll.set(match direction > 0 {
                true => lines + WHEEL_LINES,
                false => lines.saturating_sub(WHEEL_LINES),
            });
        }
    }
}
