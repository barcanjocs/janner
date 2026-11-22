//! The mouse, foldly's way: a click selects what's under it and focuses
//! its pane, a double click opens it (as `Enter` or `e`), and the wheel
//! moves through the sidebar and the list and scrolls the details.
//!
//! `draw` records where everything landed in `hits`, so a click finds
//! what's on screen where it fell, scrolled lists included.

use std::time::{Duration, Instant};

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

use super::details::Item;
use super::{App, Pane};

/// Two clicks on the same thing this close together are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// How many lines the wheel scrolls the details.
const WHEEL_LINES: usize = 3;

/// Where the last frame put things.
#[derive(Default)]
pub(super) struct Hits {
    pub(super) strip: Rect,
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
}

/// What a click fell on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Entry(usize),
    Row(usize),
    Day(usize, usize),
    Item(Item),
}

/// The thing on `rows` at line `y` of `area`.
fn line_of<T: Copy>(area: Rect, rows: &[Option<T>], y: u16) -> Option<T> {
    rows.get(usize::from(y.checked_sub(area.y)?))
        .copied()
        .flatten()
}

impl App {
    pub fn handle_mouse(&mut self, mouse: MouseEvent, now: Instant) {
        // The input box, the overlays and the focus view take the keys;
        // the mouse waits until they close.
        if self.input.is_some() || self.overlay.is_some() || self.focus_view {
            return;
        }
        let at = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => self.click(at, now),
            MouseEventKind::ScrollDown => self.wheel(at, 1),
            MouseEventKind::ScrollUp => self.wheel(at, -1),
            _ => {}
        }
    }

    fn click(&mut self, at: Position, now: Instant) {
        self.message = None;
        let hits = self.hits.borrow();
        if hits.strip.contains(at) && self.running().is_some() {
            drop(hits);
            self.focus_view = true;
            return;
        }
        let target = if hits.sidebar.contains(at) {
            line_of(hits.sidebar, &hits.sidebar_rows, at.y).map(Target::Entry)
        } else if hits.list.contains(at) {
            let day = hits
                .week
                .iter()
                .enumerate()
                .find(|(_, (area, _))| area.contains(at));
            match day {
                Some((day, (area, rows))) => {
                    line_of(*area, rows, at.y).map(|row| Target::Day(day, row))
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
            Target::Entry(index) => {
                self.focus = Pane::Sidebar;
                if let Some(entry) = self.sidebar.get(index) {
                    self.show_view(entry.view);
                }
                if double {
                    self.focus = Pane::List;
                }
            }
            Target::Row(row) => {
                self.focus = Pane::List;
                self.selected = row;
                if double {
                    self.open_edit();
                }
            }
            Target::Day(day, row) => {
                self.focus = Pane::List;
                self.week_day = day;
                self.selected = row;
                if double {
                    self.open_edit();
                }
            }
            Target::Item(item) => {
                let Some(task) = self.selected_task() else {
                    return;
                };
                if let Some(index) = self.items(task).iter().position(|i| *i == item) {
                    self.focus = Pane::Details;
                    self.detail_item = index;
                    if double {
                        self.open_item();
                    }
                }
            }
        }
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
