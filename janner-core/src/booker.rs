//! The booking picker (`o`), once for both front ends: the slot as it
//! stands, where it opens, and what its keys and its rows' clicks do. The
//! front ends draw it and keep how it's scrolled; `key` says when it's
//! done (booked or cancelled) and anything to tell.

use chrono::{Days, NaiveDate};

use crate::actions::Done;
use crate::booking::{DAY_MINUTES, typed_time};
use crate::control::Key;
use crate::days::fmt_day;
use crate::db::DbError;
use crate::planner::Planner;
use crate::quick_add;
use crate::task::BOOKING_STEP;
use crate::views::Views;

/// The picker: which task, and the slot as it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Booker {
    pub task: i64,
    pub day: NaiveDate,
    /// Minutes from midnight, in steps of `BOOKING_STEP`.
    pub start: i64,
    pub minutes: i64,
    /// The time being typed, digits (and a colon) so far.
    pub typed: String,
}

/// What a key in the picker came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Still picking (the slot may have moved).
    Stay,
    /// Esc: closed, nothing booked.
    Cancel,
    /// Enter: closed, the slot to book (`Planner::book`).
    Book,
    /// Still picking, with this to tell (no free time that day).
    Tell(String),
}

impl Booker {
    /// The picker for task `id`, on `day` (the day the view plans; the
    /// next once it has no room left), at the first free time the slot
    /// fits. Free against every booking, whatever area's in focus.
    pub fn for_task(planner: &Planner, id: i64, day: NaiveDate) -> Self {
        let views = Views::new(planner, false);
        let minutes = planner.slot_length(id);
        let mut day = day;
        let mut start = views.first_free(day, minutes);
        if start.is_none() {
            day = day + Days::new(1);
            start = views.first_free(day, minutes);
        }
        let start = start.unwrap_or_else(|| planner.earliest(day));
        Self {
            task: id,
            day,
            start: start.min(DAY_MINUTES - minutes),
            minutes,
            typed: String::new(),
        }
    }

    /// A key in the picker: digits type a time (the slot jumps there once
    /// it reads as one), j k move it, J K make it longer or shorter, h l
    /// the day, g the first free time, n the next; Enter books, Esc
    /// cancels.
    pub fn key(&mut self, key: Key, planner: &Planner) -> Step {
        let views = Views::new(planner, false);
        // Each digit goes on what's typed while that can still become a
        // time (`93` on the way to `930`), else starts a new one. Any other
        // key clears it.
        if let Key::Char(c @ ('0'..='9' | ':')) = key {
            let mut typed = std::mem::take(&mut self.typed);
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
                self.start = at;
            }
            self.typed = typed;
            self.fit();
            return Step::Stay;
        }
        self.typed.clear();
        let no_room = |minutes| {
            Step::Tell(format!(
                "No free {} left that day.",
                quick_add::format_estimate(minutes)
            ))
        };
        let step = match key {
            Key::Esc => return Step::Cancel,
            Key::Enter => return Step::Book,
            Key::Down | Key::Char('j') => {
                self.start += BOOKING_STEP;
                Step::Stay
            }
            Key::Up | Key::Char('k') => {
                self.start -= BOOKING_STEP;
                Step::Stay
            }
            Key::Char('J') => {
                self.minutes += BOOKING_STEP;
                Step::Stay
            }
            Key::Char('K') => {
                self.minutes -= BOOKING_STEP;
                Step::Stay
            }
            Key::Left | Key::Char('h') if self.day > planner.today() => {
                self.day = self.day - Days::new(1);
                Step::Stay
            }
            Key::Right | Key::Char('l') => {
                self.day = self.day + Days::new(1);
                Step::Stay
            }
            Key::Char('g') => match views.first_free(self.day, self.minutes) {
                Some(free) => {
                    self.start = free;
                    Step::Stay
                }
                None => no_room(self.minutes),
            },
            // The next free time after this one, wrapping to the day's
            // first.
            Key::Char('n') => {
                let after = views.next_free(self.day, self.start + BOOKING_STEP, self.minutes);
                match after.or_else(|| views.first_free(self.day, self.minutes)) {
                    Some(free) => {
                        self.start = free;
                        Step::Stay
                    }
                    None => no_room(self.minutes),
                }
            }
            _ => Step::Stay,
        };
        self.fit();
        step
    }

    /// A press on the row starting at `row` (minutes): the slot starts
    /// there; dragging (`dragging`) to `row` sets where it ends.
    pub fn at(&mut self, row: i64, dragging: bool) {
        match dragging {
            false => self.start = row.clamp(0, DAY_MINUTES - self.minutes),
            true => self.minutes = (row + BOOKING_STEP - self.start).max(BOOKING_STEP),
        }
        self.fit();
    }

    /// The slot kept within the day, a step long at least.
    fn fit(&mut self) {
        self.minutes = self.minutes.clamp(BOOKING_STEP, DAY_MINUTES);
        self.start = self.start.clamp(0, DAY_MINUTES - self.minutes);
    }

    /// The slot booked (Enter).
    pub fn book(&self, planner: &mut Planner) -> Result<Done, DbError> {
        planner.book(self.task, self.day, self.start, self.minutes)
    }
}

impl Planner {
    /// `/book-next`: task `id` booked at the soonest free time on `day`,
    /// as long as the picker would start it; else why not.
    pub fn book_next(&mut self, id: i64, day: NaiveDate) -> Result<Done, DbError> {
        let minutes = self.slot_length(id);
        let start = Views::new(self, false).first_free(day, minutes);
        match start {
            Some(start) => self.book(id, day, start, minutes),
            None => Err(DbError::Invalid(format!(
                "No free {} left {}; o picks another day.",
                quick_add::format_estimate(minutes),
                fmt_day(day, self.today())
            ))),
        }
    }
}
