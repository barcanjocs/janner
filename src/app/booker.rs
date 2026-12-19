//! Booking a time slot: the picker (`o`), the soonest free slot today
//! (`O`), and dragging across a timeline (mouse.rs). The picker is the
//! day's timeline in a box, the new slot on it: `j` `k` move it in
//! 15-minute steps, `J` `K` make it longer or shorter, `h` `l` change the
//! day, `n` jumps to the next free time it fits (`g` to the day's first),
//! typing a time (`14`, `930`, `14:15`) jumps there, `Enter` books.

use std::cell::Cell;

use chrono::{Days, NaiveDate};
use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph};

use crate::theme;
use janner_core::booking::{self, DAY_MINUTES, clock, round_up, typed_time};
use janner_core::quick_add;
use janner_core::task::BOOKING_STEP;

use super::text::truncate;
use super::{App, Overlay};
use janner_core::days::fmt_day;

/// The picker: which task, and the slot as it stands.
pub(super) struct Booker {
    pub(super) task: i64,
    pub(super) day: NaiveDate,
    /// Minutes from midnight, in steps of `BOOKING_STEP`.
    pub(super) start: i64,
    pub(super) minutes: i64,
    /// The first row on screen: it scrolls only when the slot reaches
    /// an edge, so moving the slot moves it, not the rows under it.
    pub(super) scroll: Cell<usize>,
    /// The time being typed, digits (and a colon) so far.
    pub(super) typed: String,
}

/// Where the picker's rows start on screen when it opens (minutes from
/// midnight): the slot then scrolls into view only if it's lower down.
const OPENS_AT: i64 = 7 * 60 + 30;

impl App {
    /// The day the view plans: tomorrow in Tomorrow, else today.
    fn planned_day(&self) -> NaiveDate {
        match self.view {
            janner_core::views::View::Tomorrow => self.planner.today() + Days::new(1),
            _ => self.planner.today(),
        }
    }

    /// `o`: the picker for the selected task, on the day the view plans
    /// (the next once its working day's over), the slot at the next free
    /// time it fits.
    pub(super) fn open_booker(&mut self) {
        let Some(task) = self.selected_task() else {
            return self.error("Select a task to book.");
        };
        let id = task.id;
        let minutes = self.planner.slot_length(id);
        let mut day = self.planned_day();
        let mut start = self.views().first_free(day, minutes, &self.settings);
        if start.is_none() {
            day = day + Days::new(1);
            start = self.views().first_free(day, minutes, &self.settings);
        }
        let start = start.unwrap_or_else(|| self.planner.earliest(day, &self.settings));
        self.overlay = Some(Overlay::Book(Booker {
            task: id,
            day,
            start: start.min(DAY_MINUTES - minutes),
            minutes,
            scroll: Cell::new(usize::MAX),
            typed: String::new(),
        }));
    }

    /// `O`: books the selected task at the soonest free time on the day
    /// the view plans (today, or tomorrow in Tomorrow), as long as the
    /// picker would start it.
    pub(super) fn book_next_free(&mut self) {
        let Some(task) = self.selected_task() else {
            return self.error("Select a task to book.");
        };
        let id = task.id;
        let minutes = self.planner.slot_length(id);
        let day = self.planned_day();
        match self.views().first_free(day, minutes, &self.settings) {
            Some(start) => self.book(id, day, start, minutes),
            None => self.error(format!(
                "No free {} left {}; o picks another day.",
                quick_add::format_estimate(minutes),
                fmt_day(day, self.planner.today())
            )),
        }
    }

    /// Books task `id` on `day` from `start` (minutes) for `minutes`.
    pub(super) fn book(&mut self, id: i64, day: NaiveDate, start: i64, minutes: i64) {
        let Some(title) = self.planner.task(id).map(|t| t.title.clone()) else {
            return;
        };
        let slot = booking::slot(day, start, minutes);
        let notice = format!(
            "Booked {title} for {} {}–{}.",
            fmt_day(day, self.planner.today()),
            clock(start),
            clock(start + minutes)
        );
        match self.planner.db.add_booking(id, slot) {
            Ok(change) => self.changed(change, notice),
            Err(e) => self.error(e.to_string()),
        }
    }

    pub(super) fn booker_key(&mut self, code: KeyCode) {
        let Some(Overlay::Book(booker)) = &self.overlay else {
            return;
        };
        let (task, day, start, minutes) = (booker.task, booker.day, booker.start, booker.minutes);
        let (mut day, mut start, mut minutes) = (day, start, minutes);
        // Typing a time: each digit goes on what's typed while that can
        // still become a time (`93` on the way to `930`), else starts a new
        // one; the slot jumps whenever it reads as one. Any other key
        // clears it.
        if let KeyCode::Char(c @ ('0'..='9' | ':')) = code {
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
            let minutes = minutes.clamp(BOOKING_STEP, DAY_MINUTES);
            if let Some(Overlay::Book(booker)) = &mut self.overlay {
                booker.typed = typed;
                booker.start = start.clamp(0, DAY_MINUTES - minutes);
            }
            return;
        }
        if let Some(Overlay::Book(booker)) = &mut self.overlay {
            booker.typed.clear();
        }
        match code {
            KeyCode::Esc => {
                self.overlay = None;
                return;
            }
            KeyCode::Enter => {
                self.overlay = None;
                return self.book(task, day, start, minutes);
            }
            KeyCode::Down | KeyCode::Char('j') => start += BOOKING_STEP,
            KeyCode::Up | KeyCode::Char('k') => start -= BOOKING_STEP,
            KeyCode::Char('J') => minutes += BOOKING_STEP,
            KeyCode::Char('K') => minutes -= BOOKING_STEP,
            KeyCode::Left | KeyCode::Char('h') if day > self.planner.today() => {
                day = day - Days::new(1)
            }
            KeyCode::Right | KeyCode::Char('l') => day = day + Days::new(1),
            KeyCode::Char('g') => match self.views().first_free(day, minutes, &self.settings) {
                Some(free) => start = free,
                None => self.notice(format!(
                    "No free {} left that day.",
                    quick_add::format_estimate(minutes)
                )),
            },
            KeyCode::Char('n') => {
                // The next free time after this one, wrapping to the day's
                // first.
                let after =
                    self.views()
                        .next_free(day, start + BOOKING_STEP, minutes, &self.settings);
                match after.or_else(|| self.views().first_free(day, minutes, &self.settings)) {
                    Some(free) => start = free,
                    None => self.notice(format!(
                        "No free {} left that day.",
                        quick_add::format_estimate(minutes)
                    )),
                }
            }
            _ => {}
        }
        let minutes = minutes.clamp(BOOKING_STEP, DAY_MINUTES);
        let start = start.clamp(0, DAY_MINUTES - minutes);
        if let Some(Overlay::Book(booker)) = &mut self.overlay {
            (booker.day, booker.start, booker.minutes) = (day, start, minutes);
        }
    }

    /// The picker: the task, the day, and the day's timeline a row per
    /// half hour, its bookings as Today's timeline has them and the new
    /// slot shaded across, red where it overlaps another.
    pub(super) fn draw_booker(&self, frame: &mut Frame, area: Rect, booker: &Booker) {
        let width = 64.min(area.width);
        let height = (area.height * 9 / 10).max(12).min(area.height);
        let modal = Rect {
            x: area.x + (area.width - width) / 2,
            y: area.y + (area.height - height) / 2,
            width,
            height,
        };
        frame.render_widget(Clear, modal);
        let title = self
            .planner
            .task(booker.task)
            .map_or("", |t| t.title.as_str());
        let inner_width = usize::from(width.saturating_sub(6));
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(theme::FOCUS)
            .title(
                Line::from(format!(" Book: {} ", truncate(title, inner_width - 8)))
                    .style(theme::FOCUS),
            )
            .padding(Padding::new(2, 2, 1, 0));
        let inner = block.inner(modal);
        frame.render_widget(block, modal);

        let (start, end) = (booker.start, booker.start + booker.minutes);
        let taken = self.views().taken(booker.day);
        let clash = taken.iter().any(|&(a, b, _)| a < end && b > start);
        let slot_style = match clash {
            true => Style::new().fg(theme::BAD),
            false => theme::NOTICE,
        };
        let mut lines = Vec::new();
        let mut about = vec![Span::styled(
            format!("← {} →", fmt_day(booker.day, self.planner.today())),
            theme::VALUE,
        )];
        if let Some(task) = self.planner.task(booker.task) {
            if let Some(left) = self.planner.to_book(task).filter(|&m| m > 0) {
                about.push(Span::styled(
                    format!("   {} to book", quick_add::format_estimate(left)),
                    theme::DETAIL,
                ));
            }
            if let Some(due) = task.due {
                about.push(Span::styled(
                    format!(" · due {}", fmt_day(due, self.planner.today())),
                    theme::DETAIL,
                ));
            }
        }
        lines.push(Line::from(about));
        lines.push(Line::from(vec![
            Span::styled(format!("{}–{}", clock(start), clock(end)), slot_style),
            Span::styled(
                format!("  {}", quick_add::format_estimate(booker.minutes)),
                theme::DETAIL,
            ),
            Span::styled(
                match booker.typed.is_empty() {
                    true => String::new(),
                    false => format!("  typed {}", booker.typed),
                },
                theme::VALUE,
            ),
            Span::styled(
                if clash {
                    "  overlaps another booking"
                } else {
                    ""
                },
                Style::new().fg(theme::BAD),
            ),
        ]));
        lines.push(Line::default());

        // The rows, a step each (so every j or k moves the slot a row):
        // the working day, stretched to the slot.
        let step = BOOKING_STEP;
        let first = (i64::from(self.settings.day_start) * 60)
            .min(OPENS_AT)
            .min(start / step * step);
        let last = (i64::from(self.settings.day_end) * 60).max(round_up(end, step));
        let rows = (first..last).step_by(step as usize).collect::<Vec<_>>();
        let room = usize::from(inner.height)
            .saturating_sub(lines.len() + 2)
            .max(1);
        // Scrolled only as far as keeps the slot on screen; at first, from
        // `OPENS_AT` (or as far down as shows the slot).
        let slot_top = rows.iter().position(|&r| r + step > start).unwrap_or(0);
        let slot_bottom = rows.iter().rposition(|&r| r < end).unwrap_or(slot_top);
        let skip = match booker.scroll.get() {
            usize::MAX => {
                let opens = rows.iter().position(|&r| r >= OPENS_AT).unwrap_or(0);
                match slot_bottom >= opens + room {
                    true => (slot_bottom + 1).saturating_sub(room),
                    false => opens.min(slot_top),
                }
            }
            skip if slot_top < skip => slot_top,
            skip if slot_bottom >= skip + room => (slot_bottom + 1).saturating_sub(room),
            skip => skip,
        }
        .min(rows.len().saturating_sub(room));
        booker.scroll.set(skip);
        let mut hits = Vec::new();
        let fill = inner_width.saturating_sub(4);
        for &row in rows.iter().skip(skip).take(room) {
            let next = row + step;
            let label = match row % 60 {
                0 => format!("{:02} ", row / 60),
                _ => "   ".to_string(),
            };
            let mut spans = vec![Span::styled(label, theme::DETAIL)];
            if row < end && next > start {
                spans.push(Span::styled("▒".repeat(fill), slot_style));
            } else if let Some(&(a, _, title)) =
                taken.iter().find(|&&(a, b, _)| a < next && b > row)
            {
                spans.push(Span::styled("█", theme::BORDER));
                if (row..next).contains(&a) {
                    spans.push(Span::styled(
                        format!(" {}", truncate(title, fill - 2)),
                        theme::DETAIL,
                    ));
                }
            } else {
                spans.push(Span::styled("·", theme::BORDER));
            }
            hits.push(Some(row));
            lines.push(Line::from(spans));
        }
        let rows_top = inner.y + 3;
        self.hits.borrow_mut().booker = Some((
            Rect {
                y: rows_top,
                height: hits.len() as u16,
                ..inner
            },
            hits,
        ));
        if self.settings.hints {
            lines.push(Line::default());
            lines.push(Line::from(Span::styled(
                "j k move · type 930 to go · J K length · h l day · g n free",
                theme::HINT,
            )));
        }
        frame.render_widget(Paragraph::new(lines), inner);
    }

    /// A click on the picker's row starting at `row` (minutes): the slot
    /// starts there; dragging to `row` sets where it ends.
    pub(super) fn booker_at(&mut self, row: i64, dragging: bool) {
        let Some(Overlay::Book(booker)) = &mut self.overlay else {
            return;
        };
        match dragging {
            false => booker.start = row.clamp(0, DAY_MINUTES - booker.minutes),
            true => booker.minutes = (row + BOOKING_STEP - booker.start).max(BOOKING_STEP),
        }
    }
}
