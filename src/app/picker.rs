//! The project picker (`p`): moves the selected task to a project, the
//! Inbox, or a new project named as typed. Fuzzy, like the palette.

use crossterm::event::KeyCode;
use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, ListItem, ListState, Paragraph};

use crate::theme;

use super::modal::{WrappedInput, modal_inner_width, palette_layout, picker_list};
use super::text::truncate;
use super::{App, Overlay};
use janner_core::details::Field;

pub(super) struct ProjectPicker {
    /// The task being moved.
    pub(super) task: i64,
    pub(super) input: String,
    pub(super) selection: usize,
}

/// Where the task can go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Inbox,
    Project(i64),
    /// A project by the name typed, made when picked.
    New(String),
}

impl App {
    /// `p`: the picker for the selected task. A subtask's project is its
    /// task's, so it has none to pick.
    pub(super) fn open_project_picker(&mut self) {
        let Some(task) = self.selected_task() else {
            return self.error("Select a task to move to a project.");
        };
        if task.parent_id.is_some() {
            return self.error("A subtask is in its task's project; p on the task moves both.");
        }
        self.overlay = Some(Overlay::Projects(ProjectPicker {
            task: task.id,
            input: String::new(),
            selection: 0,
        }));
    }

    /// The choices for what's typed, best first: with nothing typed, the
    /// Inbox then every open project by name; else those matching, and a
    /// new project by that name when none has it.
    pub(super) fn project_choices(&self, query: &str) -> Vec<(Choice, String)> {
        let all = std::iter::once((Choice::Inbox, "Inbox".to_string())).chain(
            self.planner
                .projects()
                .iter()
                .filter(|p| p.archived_at.is_none())
                .map(|p| (Choice::Project(p.id), p.name.clone())),
        );
        let query = query.trim();
        if query.is_empty() {
            return all.collect();
        }
        let matcher = SkimMatcherV2::default();
        let mut scored = all
            .filter_map(|(choice, name)| {
                matcher
                    .fuzzy_match(&name, query)
                    .map(|score| (score, choice, name))
            })
            .collect::<Vec<_>>();
        scored.sort_by_key(|(score, ..)| std::cmp::Reverse(*score));
        let mut choices = scored
            .into_iter()
            .map(|(_, choice, name)| (choice, name))
            .collect::<Vec<_>>();
        let taken = self
            .planner
            .projects()
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(query))
            || query.eq_ignore_ascii_case("inbox");
        if !taken {
            choices.push((
                Choice::New(query.to_string()),
                format!("New project: {query}"),
            ));
        }
        choices
    }

    /// Keys in the picker: typing filters, ↑↓ pick, Enter moves the task,
    /// Esc (or Backspace on nothing typed) closes.
    pub(super) fn project_picker_key(&mut self, key: KeyCode) {
        let count = match &self.overlay {
            Some(Overlay::Projects(picker)) => self.project_choices(&picker.input).len(),
            _ => return,
        };
        let Some(Overlay::Projects(picker)) = &mut self.overlay else {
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
            KeyCode::Down => picker.selection = (picker.selection + 1).min(count.saturating_sub(1)),
            KeyCode::Enter => {
                let (task, input, selection) =
                    (picker.task, picker.input.clone(), picker.selection);
                let choices = self.project_choices(&input);
                let Some((choice, _)) = choices.get(selection.min(choices.len().saturating_sub(1)))
                else {
                    return;
                };
                self.overlay = None;
                self.move_to(task, choice.clone());
            }
            _ => {}
        }
    }

    fn move_to(&mut self, id: i64, choice: Choice) {
        let Some(title) = self.planner.task(id).map(|t| t.title.clone()) else {
            return;
        };
        let (name, notice) = match &choice {
            Choice::Inbox => (String::new(), format!("Moved {title} to the Inbox.")),
            Choice::Project(p) => {
                let name = self
                    .planner
                    .project(Some(*p))
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                let notice = format!("Moved {title} to {name}.");
                (name, notice)
            }
            Choice::New(name) => (
                name.clone(),
                format!("Moved {title} to {name}, a new project."),
            ),
        };
        match self.planner.save_field(id, Field::Project, &name) {
            Ok(change) => self.changed(change, notice),
            Err(e) => self.error(e.to_string()),
        }
    }

    pub(super) fn draw_project_picker(
        &self,
        frame: &mut Frame,
        area: Rect,
        picker: &ProjectPicker,
    ) {
        let width = modal_inner_width(area);
        let input = WrappedInput::new(&picker.input, "a project, or a new one's name", width, 1);
        let (modal, title_area, input_area, list_area) = palette_layout(area, input.height());
        frame.render_widget(ratatui::widgets::Clear, modal);
        frame.render_widget(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .title(Line::from(Span::styled(" Move to ", theme::TITLE))),
            modal,
        );
        let title = self
            .planner
            .task(picker.task)
            .map_or("", |t| t.title.as_str());
        let width = usize::from(title_area.width);
        frame.render_widget(
            Paragraph::new(Span::styled(truncate(title, width), theme::DETAIL)),
            title_area,
        );
        frame.render_widget(input.paragraph(), input_area);
        let choices = self.project_choices(&picker.input);
        let current = self.planner.task(picker.task).and_then(|t| t.project_id);
        let items = choices
            .iter()
            .map(|(choice, name)| {
                let here = match choice {
                    Choice::Inbox => current.is_none(),
                    Choice::Project(p) => current == Some(*p),
                    Choice::New(_) => false,
                };
                let style = match choice {
                    Choice::New(_) => theme::NONE,
                    _ => ratatui::style::Style::new(),
                };
                let mut spans = vec![Span::styled(name.clone(), style)];
                if here {
                    spans.push(Span::styled("  (here now)", theme::DETAIL));
                }
                ListItem::new(Line::from(spans))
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
    pub(super) fn project_picker_cursor(&self, area: Rect) -> Option<(u16, u16)> {
        let Some(Overlay::Projects(picker)) = &self.overlay else {
            return None;
        };
        let input = WrappedInput::new(&picker.input, "", modal_inner_width(area), 1);
        let (_, _, input_area, _) = palette_layout(area, input.height());
        Some(input.cursor_in(input_area))
    }
}
