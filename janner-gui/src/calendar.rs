//! The days as time: a day's timeline (the whole day a row per half
//! hour, half of it in sight and scrolling, booked time and, on today,
//! what was worked beside it), the week a column a day, and the month a
//! box a day. Dragging down a timeline books a slot, as in the TUI.

use std::cell::Cell;

use chrono::{Datelike, NaiveDate, Timelike};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use janner_core::booking::{DAY_MINUTES, is_night};
use janner_core::describe::WorkKind;
use janner_core::quick_add;
use janner_core::views::{Heading, Row, month_grid, overdue, week_start};

use crate::app::{Janner, Pane};
use crate::style;

/// A timeline's rows: half an hour each.
pub const STEP: i64 = 30;
/// A row's height, and how many are in sight at once where the
/// timeline doesn't fill its pane: half a day.
const ROW: f32 = 20.;
const ROWS_SHOWN: f32 = 24.;
/// The least a filling timeline keeps, however long the tasks above it.
const FILL_LEAST: f32 = 8. * ROW;
/// The hours' column, at the rows' left.
const LABEL_WIDTH: f32 = 26.;

/// How wide Today's worked strip is, beside its bookings.
const STRIP_WIDTH: f32 = 4.;

/// The most of its height a day's task list takes in the details, and
/// the week's tasks of the week, before they scroll: the timelines keep
/// the rest, whatever the window's size.
const DAY_TASKS_SHARE: f32 = 0.4;
const WEEK_TASKS_SHARE: f32 = 0.34;

/// A timeline's scrolling, and what it last opened on: a day (or the
/// week from it, with its length), so it opens where `timeline_opens`
/// says once, then stays where it's scrolled. One that `fills` takes
/// the height its pane leaves it (the list's); else `ROWS_SHOWN` rows.
#[derive(Default)]
pub struct TimelineScroll {
    pub handle: ScrollHandle,
    opened: Cell<Option<(NaiveDate, usize)>>,
    fills: bool,
}

impl TimelineScroll {
    /// One that takes the height left to it.
    pub fn filling() -> Self {
        Self {
            fills: true,
            ..Self::default()
        }
    }

    /// The box the rows scroll in: as tall as `ROWS_SHOWN` rows, or as
    /// what's left, when it fills.
    fn frame(&self, id: impl Into<ElementId>) -> Stateful<Div> {
        let frame = div().id(id).overflow_y_scroll().track_scroll(&self.handle);
        match self.fills {
            true => frame.flex_1().min_h(px(FILL_LEAST)),
            false => frame.h(px(ROW * ROWS_SHOWN)).flex_none(),
        }
    }

    /// Scrolled to `opens` (minutes) the first time it shows `key`.
    fn open(&self, key: (NaiveDate, usize), opens: i64) {
        if self.opened.get() != Some(key) {
            self.opened.set(Some(key));
            self.handle.set_offset(point(px(0.), -y_of(opens)));
        }
    }

    /// Scrolled as little as shows `from..to` (minutes), all of it.
    fn reveal(&self, from: i64, to: i64) {
        let height = match f32::from(self.handle.bounds().size.height) {
            0. => ROW * ROWS_SHOWN,
            height => height,
        };
        let top = -f32::from(self.handle.offset().y);
        let (from, to) = (f32::from(y_of(from)), f32::from(y_of(to + STEP - 1)));
        let top = match (from < top, to > top + height) {
            (true, _) => from,
            (_, true) => to - height,
            _ => return,
        };
        self.handle.set_offset(point(px(0.), px(-top.max(0.))));
    }
}

/// Where `minutes` from midnight is down a timeline: the top of its row.
fn y_of(minutes: i64) -> Pixels {
    px(ROW * (minutes / STEP) as f32)
}

/// What a timeline is for: a day in the views (drag to book), or the
/// booking picker's day (click and drag move the slot).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Day,
    Booker,
}

/// What a day's timeline rows draw from, gathered once (`day_rows`).
struct DayRows<'a> {
    day: NaiveDate,
    worked: bool,
    slot: Option<(i64, i64)>,
    for_use: Use,
    /// Whether the picker's slot meets a booking.
    clash: bool,
    /// Timed bookings: from, to (minutes), the booking, its task's title.
    timed: Vec<(i64, i64, i64, &'a str)>,
    /// The calendars' meetings: from, to, and the meeting.
    meetings: Vec<(i64, i64, &'a janner_core::calendar::Event)>,
    spans: Vec<janner_core::describe::Worked>,
    now: Option<i64>,
    /// A slot being dragged out, from and to.
    dragged: Option<(i64, i64)>,
}

impl Janner {
    /// `day`'s timeline: a heading with what's booked (and, with
    /// `worked`, what was worked), then its rows (`timeline_rows`), half
    /// a day of them in sight, scrolling on `scroll`; untimed bookings
    /// last. `slot`, the booking picker's, shaded across.
    pub fn timeline(
        &self,
        day: NaiveDate,
        worked: bool,
        slot: Option<(i64, i64)>,
        for_use: Use,
        scroll: &TimelineScroll,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let views = self.views();
        // It opens an hour before now on today, else in the morning; the
        // booking picker's keeps its slot in sight.
        match slot {
            Some((from, to)) => {
                scroll.open((day, 1), (from - 60).max(0));
                scroll.reveal(from, to);
            }
            None => scroll.open((day, 1), views.timeline_opens(&[day], STEP)),
        }
        let total: i64 = views.day_bookings(day).iter().map(|b| b.minutes).sum();
        let mut column = div().v_flex().w_full().text_xs();
        column = column.child(
            div()
                .h_flex()
                .gap_2()
                .pb_1()
                .text_sm()
                .child(div().font_semibold().child("Booked"))
                .child(div().text_color(theme.muted_foreground).child(match total {
                    0 => "nothing booked".to_string(),
                    n => quick_add::format_estimate(n),
                })),
        );
        column = column
            .child(
                scroll
                    .frame(ElementId::Name(
                        format!("timeline-{day}-{for_use:?}").into(),
                    ))
                    .child(self.timeline_rows(day, worked, slot, for_use, cx)),
            )
            .children(self.untimed(day, cx))
            .children(self.all_day(day, cx));
        column
            .when(scroll.fills, |column| column.flex_1().min_h_0())
            .into_any_element()
    }

    /// The calendars' all-day events on `day`, a line under its rows.
    fn all_day(&self, day: NaiveDate, cx: &mut Context<Self>) -> Option<Div> {
        let titles = self
            .planner
            .events_on(day)
            .into_iter()
            .filter(|(_, m)| m.is_none())
            .map(|(e, _)| e.title.clone())
            .collect::<Vec<_>>();
        (!titles.is_empty()).then(|| {
            div()
                .pt_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!("All day: {}", titles.join(", ")))
        })
    }

    /// A day's rows, midnight to midnight: the hour on its rows, booked
    /// time filled with the task named where it starts, now marked on
    /// today; with `worked`, what was worked beside it. `slot`, the
    /// booking picker's, shaded across.
    fn timeline_rows(
        &self,
        day: NaiveDate,
        worked: bool,
        slot: Option<(i64, i64)>,
        for_use: Use,
        cx: &mut Context<Self>,
    ) -> Div {
        let rows = self.day_rows(day, worked, slot, for_use);
        let mut column = div().v_flex().w_full().text_xs();
        let mut row = 0;
        while row < DAY_MINUTES {
            column = column.child(self.timeline_row(&rows, row, cx));
            row += STEP;
        }
        column
    }

    /// What `day`'s rows draw from, gathered once.
    fn day_rows(
        &self,
        day: NaiveDate,
        worked: bool,
        slot: Option<(i64, i64)>,
        for_use: Use,
    ) -> DayRows<'_> {
        let views = self.views();
        // The day's timed bookings, the one being moved (if on this day)
        // where it's been dragged to.
        let moving = self.moving.filter(|m| m.day == day);
        let timed = views
            .day_bookings(day)
            .into_iter()
            .filter_map(|b| {
                let (from, _) = b.slot().span()?;
                let from = i64::from(from.hour() * 60 + from.minute());
                let title = self
                    .planner
                    .task(b.task_id)
                    .map_or("", |t| t.title.as_str());
                Some(match moving.filter(|m| m.booking == b.id) {
                    Some(m) => (m.start, m.start + m.minutes.max(1), b.id, title),
                    // One with no length shows on its start's row.
                    None => (from, from + b.minutes.max(1), b.id, title),
                })
            })
            .collect::<Vec<_>>();
        let meetings = self
            .planner
            .events_on(day)
            .into_iter()
            .filter_map(|(e, m)| m.map(|(from, to)| (from, to.max(from + 1), e)))
            .collect::<Vec<_>>();
        let now = self.planner.local_now();
        let clash = slot.is_some_and(|(from, to)| {
            timed.iter().any(|&(a, b, ..)| a < to && b > from)
                || meetings
                    .iter()
                    .any(|&(a, b, e)| e.busy && a < to && b > from)
        });
        DayRows {
            day,
            worked,
            slot,
            for_use,
            clash,
            timed,
            meetings,
            spans: match worked {
                true => views.worked(day),
                false => Vec::new(),
            },
            now: (day == now.date_naive()).then(|| i64::from(now.hour() * 60 + now.minute())),
            dragged: self
                .dragged()
                .filter(|(on, ..)| *on == day)
                .map(|(_, from, to)| (from, to + STEP)),
        }
    }

    /// The row from `row` (minutes): the hour, the booked lane (and the
    /// worked one), now's line, and what a press there does.
    fn timeline_row(&self, rows: &DayRows, row: i64, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.theme().clone();
        let next = row + STEP;
        let here = rows.now.is_some_and(|n| (row..next).contains(&n));
        let dark = is_night(row);
        let label = match row % 60 {
            0 => format!("{:02}", row / 60),
            _ => String::new(),
        };
        let id = ElementId::named_usize(format!("{}-{:?}", rows.day, rows.for_use), row as usize);
        let line = div()
            .id(id)
            .relative()
            .h_flex()
            .h(px(ROW))
            .gap_1()
            .child(
                div()
                    .w(px(LABEL_WIDTH))
                    .flex_none()
                    .text_color(match (here, dark) {
                        (true, _) => theme.primary,
                        (_, true) => theme.muted_foreground.opacity(0.6),
                        _ => theme.muted_foreground,
                    })
                    .child(label),
            )
            // Today's: what was worked, a strip beside the bookings.
            .when(rows.worked, |line| {
                line.child(self.worked_strip(rows, row, cx))
            })
            .child(self.booked_cell(rows, row, cx))
            // Now: a line across the lanes, at the minute.
            .when_some(rows.now.filter(|_| here), |line, now| {
                line.child(
                    div()
                        .absolute()
                        .left(px(LABEL_WIDTH))
                        .right_0()
                        .top(px(ROW * (now - row) as f32 / STEP as f32 - 1.))
                        .h(px(2.))
                        .bg(theme.danger),
                )
            });
        self.row_mouse(line, rows, row, cx)
    }

    /// The booking (if any) through the row from `row`, and whether this
    /// is its last row, of one longer than a row (dragging there makes it
    /// longer or shorter; elsewhere, moves it).
    fn taken<'r>(rows: &'r DayRows, row: i64) -> (Option<&'r (i64, i64, i64, &'r str)>, bool) {
        let next = row + STEP;
        let taken = rows.timed.iter().find(|&&(a, b, ..)| a < next && b > row);
        let grip = taken.is_some_and(|&(a, b, ..)| next >= b && b - a > STEP);
        (taken, grip)
    }

    /// The booked lane's cell: night shaded, booked time filled (its name
    /// where it starts), a slot being dragged out, the picker's slot (red
    /// where it meets a booking).
    fn booked_cell(&self, rows: &DayRows, row: i64, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.theme().clone();
        let next = row + STEP;
        let (taken, grip) = Self::taken(rows, row);
        let starts = taken.filter(|&&(a, ..)| (row..next).contains(&a));
        let drag = rows
            .dragged
            .is_some_and(|(from, to)| from < next && to > row);
        let in_slot = rows.slot.is_some_and(|(from, to)| from < next && to > row);
        // A meeting shows where no booking does: a tint and a bar, its
        // title where it starts.
        let meeting = taken
            .is_none()
            .then(|| {
                rows.meetings
                    .iter()
                    .find(|&&(a, b, ..)| a < next && b > row)
            })
            .flatten();
        let meeting_starts =
            meeting.filter(|&&(a, ..)| (row..next).contains(&a) || (a < row && row == 0));
        let meeting_color = theme.warning;
        let chosen = meeting.is_some_and(|&(_, _, e)| self.shown_meeting() == Some(e));
        let clicked = meeting
            .filter(|_| rows.for_use == Use::Day)
            .map(|&(_, _, e)| e.clone());
        // On hover, what's there whole: the column cuts its title.
        let hm = |m: i64| format!("{:02}:{:02}", m / 60, m % 60);
        let full = match (taken, meeting) {
            (Some(&(from, to, _, title)), _) => Some(format!("{}–{} {title}", hm(from), hm(to))),
            (None, Some(&(from, to, e))) => Some(format!("{}–{} {}", hm(from), hm(to), e.title)),
            (None, None) => None,
        };
        div()
            .id(ElementId::named_usize(
                format!("cell-{}-{:?}", rows.day, rows.for_use),
                row as usize,
            ))
            .when_some(full, |cell, full| {
                cell.tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(full.clone()).build(window, cx)
                })
            })
            .flex_1()
            .h_full()
            .px_1()
            .overflow_hidden()
            .whitespace_nowrap()
            .border_t_1()
            .border_color(theme.border.opacity(0.5))
            .when(is_night(row), |cell| cell.bg(theme.muted.opacity(0.35)))
            .when_some(meeting, |cell, &(_, _, e)| {
                let tint = match (chosen, e.busy) {
                    (true, _) => 0.32,
                    (false, true) => 0.16,
                    (false, false) => 0.06,
                };
                cell.bg(meeting_color.opacity(tint))
                    .border_l_2()
                    .border_color(meeting_color.opacity(if e.busy { 0.8 } else { 0.35 }))
                    .text_color(match chosen {
                        true => theme.foreground,
                        false => theme.muted_foreground,
                    })
            })
            .when_some(meeting_starts, |cell, &(_, _, e)| {
                cell.child(e.title.clone())
            })
            // A click on a meeting shows it in the details, not a slot to
            // book.
            .when_some(clicked, |cell, event| {
                cell.cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.show_meeting(event.clone(), cx);
                    }),
                )
            })
            .when_some(taken, |cell, _| {
                cell.bg(style::booked(cx))
                    .text_color(theme.primary_foreground)
            })
            .when(
                taken.is_some() && rows.for_use == Use::Day,
                |cell| match grip {
                    true => cell.cursor_row_resize(),
                    false => cell.cursor_grab(),
                },
            )
            .when(drag, |cell| cell.bg(style::unplanned(cx)))
            // Red only where the slot itself meets a booking: a row is half
            // an hour and a slot moves by quarters.
            .when(in_slot, |cell| {
                cell.bg(match rows.clash {
                    true => theme.danger.opacity(0.6),
                    false => theme.primary.opacity(0.35),
                })
            })
            .when_some(starts, |cell, &(_, _, _, title)| {
                cell.child(title.to_string())
            })
    }

    /// The worked strip's piece of the row: what was worked then, in
    /// its colour (planned, unplanned, a break or meeting, an
    /// interruption), one starting in the row first so each stretch shows
    /// where it begins. Not a place to book: a press here stops at it, and
    /// on a task's work, picks the task.
    fn worked_strip(&self, rows: &DayRows, row: i64, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let next = row + STEP;
        let starting = rows.spans.iter().find(|w| (row..next).contains(&w.from));
        let through = || rows.spans.iter().find(|w| w.from < next && w.to > row);
        let span = starting.or_else(through);
        let task = span.and_then(|w| w.task);
        div()
            .w(px(STRIP_WIDTH))
            .flex_none()
            .h_full()
            .when_some(span, |strip, w| {
                strip.bg(match w.kind {
                    WorkKind::Planned => style::booked(cx),
                    WorkKind::Unplanned => style::unplanned(cx),
                    WorkKind::Away => theme.muted_foreground.opacity(0.4),
                    WorkKind::Interruption => theme.danger,
                })
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if let Some(task) = task {
                        this.go_to_task(task, window, cx);
                    }
                }),
            )
            .when(task.is_some(), |strip| strip.cursor_pointer())
    }

    /// What a press on the row does. A day's: on a booking, grab it (to
    /// move, or from its last row make longer or shorter; a click picks
    /// its task); else drag out a new one. The picker's: the slot there.
    fn row_mouse(
        &self,
        line: Stateful<Div>,
        rows: &DayRows,
        row: i64,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let day = rows.day;
        match rows.for_use {
            Use::Day => {
                let (taken, resize) = Self::taken(rows, row);
                let grabbed = taken.map(|&(from, to, booking, _)| (from, to, booking));
                line.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| match grabbed {
                        Some((from, to, booking)) => this.grab_booking(
                            booking,
                            day,
                            from,
                            to - from,
                            row,
                            resize,
                            f32::from(event.position.y),
                            cx,
                        ),
                        None => this.drag_slot(day, row, row, cx),
                    }),
                )
                .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                    if event.pressed_button != Some(MouseButton::Left) {
                        return;
                    }
                    if this.moving.is_some() {
                        this.drag_booking(day, row, f32::from(event.position.y), cx);
                    } else if this.drag.is_some() {
                        this.drag_slot(day, row, row, cx);
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.finish_drag(STEP, window, cx)),
                )
            }
            Use::Booker => line
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| this.booker_at(row, false, cx)),
                )
                .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.booker_at(row, true, cx);
                    }
                })),
        }
    }

    /// `+1h untimed`, under a day's timeline, when it has such bookings.
    fn untimed(&self, day: NaiveDate, cx: &mut Context<Self>) -> Option<Div> {
        let untimed: i64 = self
            .views()
            .day_bookings(day)
            .iter()
            .filter(|b| b.start.is_none())
            .map(|b| b.minutes)
            .sum();
        (untimed > 0).then(|| {
            div()
                .pt_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!("+{} untimed", quick_add::format_estimate(untimed)))
        })
    }

    /// A day's line in the week or the month: a task's mark and title, a
    /// subtask indented, an overdue one's mark in red.
    fn day_task(
        &self,
        row: Row,
        day_index: usize,
        index: usize,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        // A subtask's task above it, dimmed: whose it is.
        if let Row::Parent(id) = row {
            let Some(task) = self.planner.task(id) else {
                return div().into_any_element();
            };
            let size = if compact { 10. } else { 11. };
            return div()
                .id(ElementId::named_usize(
                    format!("cell-parent-{day_index}"),
                    index,
                ))
                .h_flex()
                .gap_1()
                .px_1()
                .rounded_sm()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_xs()
                .text_color(theme.muted_foreground)
                .cursor_pointer()
                .hover(|line| line.bg(theme.list_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.click_row(Some(day_index), index, cx);
                }))
                .child(self.faded_box(
                    format!("cell-parent-mark-{day_index}-{index}"),
                    task,
                    size,
                    cx,
                ))
                .child(task.title.clone())
                .into_any_element();
        }
        let Row::Task(id) = row else {
            return div().into_any_element();
        };
        let Some(task) = self.planner.task(id) else {
            return div().into_any_element();
        };
        let running = self
            .planner
            .running()
            .is_some_and(|s| s.task_id == Some(id));
        let nested = self
            .cursor
            .columns
            .get(day_index)
            .is_some_and(|column| self.planner.nested(column, index));
        let late = !nested && overdue(task, self.planner.local_now().naive_local());
        // Its box as the lists have it, small; red past its due date.
        let mark = self.status_box(
            format!("cell-mark-{day_index}-{index}"),
            id,
            task.status,
            if compact { 10. } else { 11. },
            late && !task.status.is_closed(),
            cx,
        );
        let selected = self.cursor.week_day == day_index && self.cursor.selected() == Some(index);
        let menu = self.task_menu(task, Some(self.cursor.column_day(&self.planner, day_index)));
        // The whole title on hover, and its project: the column cuts it.
        let place = self.planner.place_name(task);
        let full = match place {
            Some(place) => format!("{}\n{place}", task.title),
            None => task.title.clone(),
        };
        let element = div()
            .id(ElementId::named_usize(
                format!("day-task-{day_index}"),
                index,
            ))
            .h_flex()
            .h(px(18.))
            .px_1()
            .rounded_sm()
            .cursor_pointer()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_xs()
            .when(nested, |line| line.pl_3())
            .when(selected, |line| match self.pane == Pane::List {
                true => line.bg(theme.list_active),
                false => line.bg(theme.muted),
            })
            .when(!selected, |line| {
                line.hover(|line| line.bg(theme.list_hover))
            })
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(full.clone()).build(window, cx)
            })
            // The task, not the day: the box under it takes clicks too.
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.click_row(Some(day_index), index, cx);
                // Double: edited, as in the list.
                if event.click_count() >= 2 {
                    this.run_command(janner_core::control::Command::Edit, window, cx);
                }
            }))
            .gap_1()
            .when(task.parent_id.is_some(), |line| {
                line.child(
                    div()
                        .flex_none()
                        .text_color(theme.muted_foreground)
                        .child("└"),
                )
            })
            .child(mark)
            .child(
                div()
                    .when(task.status.is_closed(), |title| {
                        title.line_through().text_color(theme.muted_foreground)
                    })
                    // Being worked on: in the accent, as the list has it.
                    .when(running, |title| title.text_color(crate::style::accent(cx)))
                    .child(task.title.clone()),
            );
        self.with_menu(
            element,
            menu,
            crate::context::Place::Row {
                day: Some(day_index),
                index,
            },
            cx,
        )
    }

    /// The week, a column a day: the day with its booked total, its
    /// tasks, and its timeline; the timelines scroll as one, so the hours
    /// line up.
    pub fn render_week(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let today = self.planner.today();
        let monday = week_start(today, self.cursor.week_offset);
        let columns = self.cursor.columns.clone();
        let days = (0..7)
            .map(|i| monday + chrono::Days::new(i))
            .collect::<Vec<_>>();
        let scroll = &self.list_timeline;
        scroll.open((monday, 7), self.views().timeline_opens(&days, STEP));
        let across = || div().h_flex().items_start().gap_2().w_full().px_3();
        // The days stretch to the busiest's height, so the timelines under
        // them start level.
        let (mut week, mut timelines, mut untimed) = (across().items_stretch(), across(), across());
        for (index, column) in columns.iter().enumerate() {
            let date = monday + chrono::Days::new(index as u64);
            let booked: i64 = self
                .views()
                .day_bookings(date)
                .iter()
                .map(|b| b.minutes)
                .sum();
            let selected = self.cursor.week_day == index && self.cursor.selected() == Some(0);
            // The date, and under it the day's booked total (a line kept
            // even with none, so every column's tasks start level, at any
            // width).
            let head = div()
                .id(ElementId::named_usize("week-day", index))
                .v_flex()
                .px_1()
                .rounded_sm()
                .text_sm()
                .font_semibold()
                .when(date == today, |head| {
                    head.text_color(crate::style::accent(cx))
                })
                .cursor_pointer()
                .when(selected, |head| head.bg(theme.list_active))
                // Its hover as a task's row has it.
                .when(!selected, |head| {
                    head.hover(|head| head.bg(theme.list_hover))
                })
                .on_click(cx.listener(move |this, _, _, cx| this.click_row(Some(index), 0, cx)))
                .child(
                    div()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(date.format("%a %-d").to_string()),
                )
                .child(
                    div()
                        .text_xs()
                        .font_normal()
                        .text_color(theme.muted_foreground)
                        .child(match booked {
                            0 => "\u{a0}".to_string(),
                            n => quick_add::format_estimate(n),
                        }),
                );
            let tasks = column
                .iter()
                .enumerate()
                .skip(1)
                .map(|(i, row)| self.day_task(*row, index, i, false, cx))
                .collect::<Vec<_>>();
            week =
                week.child(
                    div()
                        .v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        // The day: its heading and the room under its tasks,
                        // a task's own click stopping at the task. (The
                        // timeline's presses book.)
                        .child(
                            div()
                                .id(ElementId::named_usize("week-day-tasks", index))
                                .v_flex()
                                .gap_1()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.click_row(Some(index), 0, cx)
                                }))
                                .flex_1()
                                .child(head)
                                .child(div().v_flex().children(tasks)),
                        ),
                );
            timelines = timelines.child(div().flex_1().min_w_0().child(self.timeline_rows(
                date,
                true,
                None,
                Use::Day,
                cx,
            )));
            untimed = untimed.child(div().flex_1().min_w_0().children(self.untimed(date, cx)));
        }
        // The days' tasks as tall as the busiest's, up to a third of the
        // pane (then scrolling, together); the timelines the rest.
        div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .gap_1()
            .pb_2()
            .child(
                div()
                    .id("week-days")
                    .flex_none()
                    .max_h(relative(WEEK_TASKS_SHARE))
                    .overflow_y_scroll()
                    .child(week),
            )
            .child(scroll.frame("week-timelines").child(timelines))
            .child(untimed)
            .into_any_element()
    }

    /// The month: the weekdays' names, then a box a day, a row a week,
    /// each titled with its day and listing its tasks.
    pub fn render_month(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let today = self.planner.today();
        let (first, start, weeks) = month_grid(today, self.cursor.month_offset);
        let names =
            div()
                .h_flex()
                .px_3()
                .children(
                    ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].map(|name| {
                        div()
                            .flex_1()
                            .text_center()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(name)
                    }),
                );
        let columns = self.cursor.columns.clone();
        let mut grid = div().v_flex().flex_1().gap_1().px_3().pb_3();
        for week in 0..weeks {
            let mut cells = div()
                .flex()
                .flex_row()
                .items_stretch()
                .flex_1()
                .gap_1()
                .min_h(px(96.));
            for weekday in 0..7 {
                let index = week * 7 + weekday;
                let day = start + chrono::Days::new(index as u64);
                let column = columns.get(index).cloned().unwrap_or_default();
                // With none picked (the title clicked), the month is.
                let selected = self.cursor.week_day == index && !self.cursor.unselected();
                const SHOWN: usize = 4;
                // The day's meetings first, by time (all-day ones before),
                // then its tasks, four in all.
                let mut meetings = self.planner.events_on(day);
                meetings.sort_by_key(|(_, m)| m.map_or(-1, |(from, _)| from));
                let meeting_count = meetings.len();
                let meeting_rows = meetings
                    .into_iter()
                    .take(SHOWN)
                    .enumerate()
                    .map(|(i, (event, minutes))| self.month_meeting(event, minutes, index, i, cx))
                    .collect::<Vec<_>>();
                let room = SHOWN - meeting_rows.len();
                let tasks = column
                    .iter()
                    .enumerate()
                    .skip(1)
                    .take(room)
                    .map(|(i, row)| self.day_task(*row, index, i, true, cx))
                    .collect::<Vec<_>>();
                let hidden = (column.len().saturating_sub(1) + meeting_count)
                    .saturating_sub(meeting_rows.len() + tasks.len());
                cells = cells.child(
                    div()
                        .id(ElementId::named_usize("month-day", index))
                        .flex()
                        .flex_col()
                        .justify_start()
                        .flex_1()
                        .min_w_0()
                        .p_1()
                        .gap_0p5()
                        .rounded_md()
                        .border_1()
                        .border_color(match (selected, self.pane == Pane::List) {
                            (true, true) => theme.primary,
                            (true, false) => theme.muted_foreground,
                            (false, _) => theme.border,
                        })
                        // Its hover as a task's row has it; its tasks', theirs.
                        .cursor_pointer()
                        .hover(|cell| cell.bg(theme.list_hover))
                        // The day, even with one of its tasks selected (a
                        // click on the task stops at the task).
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.click_row(Some(index), 0, cx)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(match day {
                                    _ if day == today => theme.primary,
                                    _ if day.month() != first.month() => {
                                        theme.muted_foreground.opacity(0.5)
                                    }
                                    _ => theme.foreground,
                                })
                                .child(day.day().to_string()),
                        )
                        .children(meeting_rows)
                        .children(tasks)
                        // The day's box takes the click: it picks the day,
                        // whose details list every task.
                        .when(hidden > 0, |cell| {
                            cell.child(
                                div()
                                    .id(ElementId::named_usize("month-more", index))
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .cursor_pointer()
                                    .hover(|more| more.underline())
                                    .tooltip(|window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(
                                            "All of them in the details",
                                        )
                                        .build(window, cx)
                                    })
                                    .child(format!("+{hidden} more")),
                            )
                        }),
                );
            }
            grid = grid.child(cells);
        }
        div()
            .v_flex()
            .size_full()
            .gap_1()
            .child(names)
            .child(grid)
            .into_any_element()
    }

    /// A meeting in a month's day: its time (none all day) and title,
    /// after a bar in the meetings' colour; a click shows it in the
    /// details.
    fn month_meeting(
        &self,
        event: &janner_core::calendar::Event,
        minutes: Option<(i64, i64)>,
        day_index: usize,
        i: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme().clone();
        let chosen = self.shown_meeting() == Some(event);
        let time = minutes.map(|(from, _)| format!("{:02}:{:02}", from / 60, from % 60));
        let clicked = event.clone();
        let full = match &time {
            Some(time) => format!("{time} {}", event.title),
            None => format!("All day: {}", event.title),
        };
        div()
            .id(ElementId::named_usize(
                format!("month-meeting-{day_index}"),
                i,
            ))
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(full.clone()).build(window, cx)
            })
            .h_flex()
            .gap_1()
            .px_1()
            .rounded_sm()
            .text_xs()
            .min_w_0()
            .text_color(match chosen {
                true => theme.foreground,
                false => theme.muted_foreground,
            })
            .when(chosen, |row| row.bg(theme.warning.opacity(0.25)))
            .hover(|row| row.bg(theme.warning.opacity(0.15)))
            .cursor_pointer()
            .child(
                div()
                    .flex_none()
                    .w(px(2.))
                    .h(px(12.))
                    .bg(theme.warning.opacity(if event.busy { 0.8 } else { 0.35 })),
            )
            .when_some(time, |row, time| row.child(div().flex_none().child(time)))
            .child(div().min_w_0().truncate().child(event.title.clone()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.show_meeting(clicked.clone(), cx);
                }),
            )
            .on_click(|_, _, cx| cx.stop_propagation())
    }

    /// The details as the selected day: its tasks (how many, in their
    /// heading), then its timeline (with what was worked), where dragging
    /// books a slot.
    pub fn render_day(&self, cx: &mut Context<Self>) -> AnyElement {
        let day = self.cursor.selected_day(&self.planner);
        div()
            .v_flex()
            .gap_2()
            .size_full()
            .child(
                div()
                    .flex_none()
                    .text_lg()
                    .font_semibold()
                    .child(janner_core::days::day_heading(day, self.planner.today())),
            )
            // Its tasks first, then its schedule, as Today and Tomorrow
            // have them; the schedule takes the height left.
            // As tall as its tasks, up to a share of the pane: past it, the
            // list shrinks and scrolls (flex shrinking under the cap).
            .child(
                div()
                    .flex_none()
                    .v_flex()
                    .max_h(relative(DAY_TASKS_SHARE))
                    .child(self.day_tasks(day, cx)),
            )
            .child(
                div()
                    .pt_2()
                    .flex_1()
                    .min_h_0()
                    .v_flex()
                    .child(self.timeline(day, true, None, Use::Day, &self.details_timeline, cx)),
            )
            .into_any_element()
    }

    /// Over a day's schedule, its tasks: those booked on it and those
    /// due then, which a timeline doesn't show unless they're booked at a
    /// time. A click selects one, a double click opens it.
    fn day_tasks(&self, day: NaiveDate, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let day_index = self.cursor.week_day;
        let column = self
            .cursor
            .columns
            .get(day_index)
            .cloned()
            .unwrap_or_default();
        let rows = column
            .iter()
            .enumerate()
            .skip(1)
            .filter_map(|(index, row)| {
                // A subtask's task above it, dimmed: whose it is.
                // Its box faded, its project's dot; a click picks it.
                if let Row::Parent(id) = row {
                    let task = self.planner.task(*id)?;
                    let selected = self.cursor.selected() == Some(index);
                    let project = self.planner.project_said(task);
                    return Some(
                        div()
                            .id(ElementId::named_usize("day-detail-parent", index))
                            .h_flex()
                            .gap_2()
                            .px_1()
                            .py_0p5()
                            .rounded_sm()
                            .text_sm()
                            .cursor_pointer()
                            .text_color(theme.muted_foreground)
                            .when(selected, |row| row.bg(theme.list_active))
                            .hover(|row| row.bg(theme.list_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.click_row(Some(day_index), index, cx);
                            }))
                            .child(self.faded_box(
                                format!("day-detail-parent-{index}"),
                                task,
                                16.,
                                cx,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(task.title.clone()),
                            )
                            .when_some(project, |row, project| {
                                row.child(
                                    div()
                                        .flex_none()
                                        .text_xs()
                                        .opacity(0.7)
                                        .child(crate::style::said(project, cx)),
                                )
                            })
                            .into_any_element(),
                    );
                }
                let Row::Task(id) = row else { return None };
                let task = self.planner.task(*id)?;
                let nested = self.planner.nested(&column, index);
                let details = self
                    .views()
                    .row_details(task, Some(Heading::Day(day)), !nested);
                let selected = self.cursor.selected() == Some(index);
                let id = *id;
                // Its menu, as in the week's column: on this day.
                let menu = self.task_menu(task, Some(day));
                let row = div()
                    .id(ElementId::named_usize("day-detail", index))
                    .h_flex()
                    .gap_2()
                    .px_1()
                    .py_0p5()
                    .rounded_sm()
                    .text_sm()
                    .when(nested, |row| row.pl_5())
                    .when(selected, |row| row.bg(theme.list_active))
                    .hover(|row| row.bg(theme.list_hover))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        this.click_row(Some(day_index), index, cx);
                        if event.click_count() >= 2 {
                            this.run_command(janner_core::control::Command::Edit, window, cx);
                        }
                    }))
                    .cursor_pointer()
                    .items_start()
                    // Centred on the title's first line: beside it a
                    // zero-width character in the same text, so the
                    // box is that line's height, whatever the font's.
                    .child(
                        div()
                            .flex_none()
                            .h_flex()
                            .items_center()
                            .child(div().w(px(0.)).overflow_hidden().child("\u{200B}"))
                            .child(self.status_mark("day-detail-done", id, task.status, cx)),
                    )
                    // The pane's narrow: the title wraps, what it says
                    // (its time, project) on a line under it.
                    .child(
                        div()
                            .v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .when(task.status.is_closed(), |t| {
                                        t.line_through().text_color(theme.muted_foreground)
                                    })
                                    .child(task.title.clone()),
                            )
                            .when(!details.is_empty(), |text| {
                                text.child(div().h_flex().flex_wrap().gap_1().text_xs().children(
                                    details.into_iter().enumerate().flat_map(|(i, said)| {
                                        let sep = (i > 0).then(|| {
                                            div().text_color(theme.muted_foreground).child("·")
                                        });
                                        let part = style::said(said, cx);
                                        sep.into_iter().chain(std::iter::once(part))
                                    }),
                                ))
                            }),
                    );
                Some(self.with_menu(
                    row,
                    menu,
                    crate::context::Place::Row {
                        day: Some(day_index),
                        index,
                    },
                    cx,
                ))
            })
            .collect::<Vec<_>>();
        let empty = rows.is_empty();
        div()
            .v_flex()
            .min_h_0()
            .gap_0p5()
            .pt_3()
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .pb_1()
                    .border_b_1()
                    .border_color(theme.border.opacity(0.6))
                    .child(div().font_semibold().child("Tasks"))
                    .when(!empty, |head| {
                        head.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(rows.len().to_string()),
                        )
                    }),
            )
            .when(empty, |col| {
                col.child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("None that day."),
                )
            })
            // As tall as its tasks, up to a cap, then they scroll: the
            // timeline under them keeps its room however many there are.
            .child(
                div()
                    .id("day-tasks")
                    .v_flex()
                    .gap_0p5()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .into_any_element()
    }

    /// The headings a list shows by a day's tasks: whether it heads a
    /// day, for the timeline after Today's and Tomorrow's lists.
    pub fn list_day(&self) -> Option<NaiveDate> {
        self.cursor.rows.iter().find_map(|row| match row {
            Row::Heading(Heading::Day(day)) => Some(*day),
            _ => None,
        })
    }
}
