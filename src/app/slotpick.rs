//! The slot picker: dragging across a timeline marks out a slot, and this
//! asks what goes in it, an open task (fuzzy, the selected one first) or
//! a new one typed as quick add writes it, which is made in the slot.

use chrono::NaiveDate;
use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, ListItem, ListState, Paragraph};

use crate::theme;
use janner_core::booking::clock;
use janner_core::quick_add;

use super::modal::{WrappedInput, modal_inner_width, palette_layout, picker_list};
use super::text::truncate;
use super::{App, Overlay};
use janner_core::days::fmt_day;

pub(super) struct SlotPicker {
    pub(super) day: NaiveDate,
    /// Minutes from midnight.
    pub(super) start: i64,
    pub(super) minutes: i64,
    pub(super) input: String,
    pub(super) selection: usize,
}

pub(super) use janner_core::choices::SlotChoice;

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

    /// The tasks it offers for what's typed (see core's `slot_choices`),
    /// the selected one first.
    pub(super) fn slot_choices(&self, query: &str) -> Vec<(SlotChoice, String)> {
        let selected = self.selected_task().map(|t| t.id);
        self.views().slot_choices(query, selected)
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
        match self.planner.add_in_slot(line, day, start, minutes) {
            Ok(done) => {
                let task = done.task;
                self.changed(done.change, done.summary);
                if let Some(id) = task {
                    self.select(janner_core::views::Row::Task(id), true);
                }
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
