//! The booking picker and the timelines' mouse: slots dragged out,
//! bookings grabbed and moved; and a meeting clicked, shown in the details.

use chrono::NaiveDate;
use gpui_kit::*;
use janner_core::booking::DAY_MINUTES;
use janner_core::task::BOOKING_STEP;

use crate::app::*;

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

impl Janner {
    /// `o`: the booking picker for the selected task, on the day the view
    /// plans (the next once it has no room left), at the next free time
    /// it fits.
    pub fn open_booker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.selected_task() else {
            return self.error("Select a task to book.", window, cx);
        };
        let day = self.cursor.planned_day(&self.planner);
        self.overlay = Some(Overlay::Book(Booker::for_task(&self.planner, task.id, day)));
        cx.notify();
    }

    pub(crate) fn booker_key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Book(booker)) = &mut self.overlay else {
            return;
        };
        match booker.key(key, &self.planner) {
            Step::Stay => {}
            Step::Tell(what) => self.notice(what, window, cx),
            Step::Cancel => return self.close_overlay(window, cx),
            Step::Book => {
                let result = booker.book(&mut self.planner);
                self.close_overlay(window, cx);
                return self.act(result, window, cx);
            }
        }
        cx.notify();
    }

    /// A click on the booking picker's row starting at `row` (minutes):
    /// the slot starts there; dragging to `row` sets where it ends.
    pub fn booker_at(&mut self, row: i64, dragging: bool, cx: &mut Context<Self>) {
        if let Some(Overlay::Book(booker)) = &mut self.overlay {
            booker.at(row, dragging);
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

    /// A key while the panes have them (no box, no picker but the
    /// booking one): the TUI's keys.
    /// Where the selection is: a meeting shows while it stays put.
    pub fn spot(&self) -> Spot {
        let c = &self.cursor;
        (
            c.view,
            c.week_day,
            c.selected(),
            c.week_offset,
            c.month_offset,
        )
    }

    /// The meeting `event` in the details.
    pub fn show_meeting(&mut self, event: janner_core::calendar::Event, cx: &mut Context<Self>) {
        // From the list's timeline, so the list is focused, as a click on
        // a task there makes it (the sidebar's summary would show instead).
        if self.pane == Pane::Sidebar {
            self.set_pane(Pane::List);
        }
        self.meeting = Some((event, self.spot()));
        cx.notify();
    }

    /// The meeting shown in the details, if one's still to show.
    pub fn shown_meeting(&self) -> Option<&janner_core::calendar::Event> {
        self.meeting
            .as_ref()
            .filter(|(_, spot)| *spot == self.spot() && self.pane != Pane::Sidebar)
            .map(|(event, _)| event)
    }
}
