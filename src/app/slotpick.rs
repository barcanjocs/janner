//! The slot picker: dragging across a timeline marks out a slot, and this
//! asks what goes in it, an open task (fuzzy, the selected one first) or
//! a new one typed as quick add writes it, which is made in the slot.

use chrono::{NaiveDate, NaiveTime};
use crossterm::event::KeyCode;
use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, ListItem, ListState, Paragraph};

use crate::theme;
use janner_core::db::DbError;
use janner_core::quick_add;
use janner_core::task::Slot;

use super::modal::{WrappedInput, modal_inner_width, palette_layout, picker_list};
use super::text::{fmt_day, truncate};
use super::{App, Overlay};

pub(super) struct SlotPicker {
    pub(super) day: NaiveDate,
    /// Minutes from midnight.
    pub(super) start: i64,
    pub(super) minutes: i64,
    pub(super) input: String,
    pub(super) selection: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SlotChoice {
    Task(i64),
    /// A task to make, as typed (quick add's line).
    New(String),
}

fn clock(minutes: i64) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

impl App {
    /// A slot dragged out on `day`, `start` for `minutes`: what goes in?
    pub(super) fn open_slot_picker(&mut self, day: NaiveDate, start: i64, minutes: i64) {
        self.overlay = Some(Overlay::Slot(SlotPicker {
            day,
            start,
            minutes,
            input: String::new(),
            selection: 0,
        }));
    }

    /// The tasks it offers for what's typed: every open task, the
    /// selected one first, then as the views order them; typed, those
    /// matching best first, and a new task by what's typed last (first
    /// when nothing matches).
    pub(super) fn slot_choices(&self, query: &str) -> Vec<(SlotChoice, String)> {
        let selected = self.selected_task().map(|t| t.id);
        let mut tasks = self
            .planner
            .tasks()
            .iter()
            .filter(|t| !t.status.is_closed() && self.views().shown(t))
            .collect::<Vec<_>>();
        tasks.sort_by_key(|t| {
            (
                Some(t.id) != selected,
                self.planner.soonest(t).is_none(),
                self.planner.soonest(t),
                t.id,
            )
        });
        let query = query.trim();
        if query.is_empty() {
            return tasks
                .into_iter()
                .map(|t| (SlotChoice::Task(t.id), t.title.clone()))
                .collect();
        }
        let matcher = SkimMatcherV2::default();
        let mut scored = tasks
            .into_iter()
            .filter_map(|t| matcher.fuzzy_match(&t.title, query).map(|score| (score, t)))
            .collect::<Vec<_>>();
        scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        let mut choices = scored
            .into_iter()
            .map(|(_, t)| (SlotChoice::Task(t.id), t.title.clone()))
            .collect::<Vec<_>>();
        choices.push((
            SlotChoice::New(query.to_string()),
            format!("New task: {query}"),
        ));
        choices
    }

    pub(super) fn slot_picker_key(&mut self, key: KeyCode) {
        let Some(Overlay::Slot(picker)) = &self.overlay else {
            return;
        };
        let count = self.slot_choices(&picker.input).len();
        let Some(Overlay::Slot(picker)) = &mut self.overlay else {
            return;
        };
        match key {
            KeyCode::Esc => self.overlay = None,
            KeyCode::Backspace if picker.input.is_empty() => self.overlay = None,
            KeyCode::Backspace => {
                picker.input.pop();
                picker.selection = 0;
            }
            KeyCode::Char(c) => {
                picker.input.push(c);
                picker.selection = 0;
            }
            KeyCode::Up => picker.selection = picker.selection.saturating_sub(1),
            KeyCode::Down => {
                picker.selection = (picker.selection + 1).min(count.saturating_sub(1));
            }
            KeyCode::Enter => {
                let (day, start, minutes) = (picker.day, picker.start, picker.minutes);
                let input = picker.input.clone();
                let selection = picker.selection;
                let choices = self.slot_choices(&input);
                let Some((choice, _)) = choices.get(selection.min(choices.len().saturating_sub(1)))
                else {
                    return;
                };
                let choice = choice.clone();
                self.overlay = None;
                match choice {
                    SlotChoice::Task(id) => self.book(id, day, start, minutes),
                    SlotChoice::New(line) => self.new_task_in_slot(&line, day, start, minutes),
                }
            }
            _ => {}
        }
    }

    /// A new task from `line` (quick add's), booked in the slot.
    fn new_task_in_slot(&mut self, line: &str, day: NaiveDate, start: i64, minutes: i64) {
        let slot = Slot {
            day,
            start: NaiveTime::from_hms_opt((start / 60) as u32, (start % 60) as u32, 0),
            minutes,
        };
        let result = quick_add::parse(line, self.planner.today())
            .map_err(DbError::Invalid)
            .and_then(|mut draft| {
                draft.bookings.push(slot);
                let title = draft.title.clone();
                let (id, change) = self
                    .planner
                    .db
                    .add_task(&draft, None, self.planner.today())?;
                Ok((id, change, title))
            });
        match result {
            Ok((id, change, title)) => {
                let notice = format!(
                    "Added {title}, booked {} {}–{}.",
                    fmt_day(day, self.planner.today()),
                    clock(start),
                    clock(start + minutes)
                );
                self.changed(change, notice);
                self.select(janner_core::views::Row::Task(id), true);
            }
            Err(e) => self.error(e.to_string()),
        }
    }

    pub(super) fn draw_slot_picker(&self, frame: &mut Frame, area: Rect, picker: &SlotPicker) {
        let width = modal_inner_width(area);
        let input = WrappedInput::new(&picker.input, "a task, or a new one to make", width, 1);
        let (modal, about, input_area, list_area) = palette_layout(area, input.height());
        frame.render_widget(Clear, modal);
        let title = format!(
            " {} {}–{} ",
            fmt_day(picker.day, self.planner.today()),
            clock(picker.start),
            clock(picker.start + picker.minutes)
        );
        frame.render_widget(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .title(Line::from(Span::styled(title, theme::TITLE))),
            modal,
        );
        let length = quick_add::format_estimate(picker.minutes);
        frame.render_widget(
            Paragraph::new(Span::styled(
                format!("What goes in these {length}?"),
                theme::DETAIL,
            )),
            about,
        );
        frame.render_widget(input.paragraph(), input_area);
        let choices = self.slot_choices(&picker.input);
        let room = usize::from(list_area.width).saturating_sub(2);
        let items = choices
            .iter()
            .map(|(choice, label)| {
                let style = match choice {
                    SlotChoice::New(_) => theme::NOTICE,
                    SlotChoice::Task(_) => ratatui::style::Style::new(),
                };
                ListItem::new(Line::from(Span::styled(truncate(label, room), style)))
            })
            .collect::<Vec<_>>();
        let selected = picker.selection.min(choices.len().saturating_sub(1));
        frame.render_stateful_widget(
            picker_list(items),
            list_area,
            &mut ListState::default().with_selected((!choices.is_empty()).then_some(selected)),
        );
    }

    /// The picker's input, for the cursor.
    pub(super) fn slot_picker_cursor(&self, area: Rect) -> Option<(u16, u16)> {
        let Some(Overlay::Slot(picker)) = &self.overlay else {
            return None;
        };
        let input = WrappedInput::new(&picker.input, "", modal_inner_width(area), 1);
        let (_, _, input_area, _) = palette_layout(area, input.height());
        Some(input.cursor_in(input_area))
    }
}
