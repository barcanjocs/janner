//! Search (`/`): every task by title, project or note (core's
//! `Planner::search`), the results updating as you type; Enter goes to
//! the pick. Its box is the palette's, wider.

use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, ListItem, ListState, Paragraph};

use crate::theme;

use janner_core::search::MAX_HITS;
use janner_core::task::Status;

use super::modal::{SEARCH_HEIGHT, SEARCH_WIDTH, WrappedInput, picker_layout, picker_list};
use super::text::truncate;
use super::{App, Overlay};

/// What was typed (starting with the `/` that opened it) and the pick.
pub(super) struct SearchForm {
    pub(super) input: String,
    pub(super) selection: usize,
}

impl App {
    pub(super) fn open_search(&mut self) {
        self.overlay = Some(Overlay::Search(SearchForm {
            input: "/".to_string(),
            selection: 0,
        }));
    }

    /// The box: how many found, the input, then each result: its mark,
    /// title and project, and under a note's find, the part that matched.
    pub(super) fn draw_search(
        &self,
        frame: &mut Frame,
        area: Rect,
        form: &SearchForm,
        input: &WrappedInput,
    ) {
        let (modal, count_area, input_area, list_area) =
            picker_layout(area, SEARCH_WIDTH, SEARCH_HEIGHT, input.height());
        frame.render_widget(ratatui::widgets::Clear, modal);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .title(Line::from(Span::styled(" Search ", theme::TITLE)));
        frame.render_widget(block, modal);
        let hits = self.planner.search(&form.input[1..]);
        let count = match (form.input.len() > 1, hits.len()) {
            (false, _) => "words in a task's title, project or notes".to_string(),
            (true, 0) => "nothing found".to_string(),
            (true, 1) => "1 task".to_string(),
            (true, n) if n == MAX_HITS => format!("the first {n} tasks"),
            (true, n) => format!("{n} tasks"),
        };
        frame.render_widget(
            Paragraph::new(Span::styled(count, theme::DETAIL)),
            count_area,
        );
        frame.render_widget(input.paragraph(), input_area);
        let list_area = Rect {
            x: list_area.x + 2,
            width: list_area.width.saturating_sub(2),
            ..list_area
        };
        let width = usize::from(list_area.width).saturating_sub(2);
        let items = hits
            .iter()
            .map(|hit| {
                let closed = hit.task.status.is_closed();
                let title_style = match (closed, hit.task.status) {
                    (true, _) => theme::DETAIL,
                    (_, Status::Doing) => theme::TITLE,
                    _ => theme::VALUE,
                };
                let project = hit.project.map(|p| p.name.as_str()).unwrap_or("Inbox");
                let room = width.saturating_sub(project.chars().count() + 7);
                let mut lines = vec![Line::from(vec![
                    Span::styled(
                        format!("{} ", super::draw::mark_of(hit.task)),
                        theme::DETAIL,
                    ),
                    Span::styled(truncate(&hit.task.title, room), title_style),
                    Span::styled(format!("  {project}"), theme::DETAIL),
                ])];
                if let Some(note) = &hit.note {
                    lines.push(Line::from(Span::styled(
                        format!("    {}", truncate(note, width.saturating_sub(4))),
                        theme::DETAIL,
                    )));
                }
                ListItem::new(lines)
            })
            .collect::<Vec<_>>();
        frame.render_stateful_widget(
            picker_list(items),
            list_area,
            &mut ListState::default().with_selected((!hits.is_empty()).then_some(form.selection)),
        );
    }

    /// Keys in search: typing searches, ↑↓ pick, Enter goes to the pick,
    /// Esc (or Backspace on the bare `/`) closes.
    pub(super) fn search_key(&mut self, key: KeyCode) {
        let Some(Overlay::Search(form)) = &mut self.overlay else {
            return;
        };
        let found = self.planner.search(&form.input[1..]);
        let count = found.len();
        let picked = found.get(form.selection).map(|h| h.task.id);
        match key {
            KeyCode::Esc => self.overlay = None,
            KeyCode::Backspace if form.input == "/" => self.overlay = None,
            KeyCode::Backspace => {
                form.input.pop();
                form.selection = 0;
            }
            KeyCode::Char(c) => {
                form.input.push(c);
                form.selection = 0;
            }
            KeyCode::Up => form.selection = form.selection.saturating_sub(1),
            KeyCode::Down => form.selection = (form.selection + 1).min(count.saturating_sub(1)),
            KeyCode::Enter => {
                if let Some(id) = picked {
                    self.overlay = None;
                    self.go_to_found(id);
                }
            }
            _ => {}
        }
    }

    /// Task `id`, found: selected where it shows (closed tasks shown, if
    /// they were hidden and it's one).
    pub(super) fn go_to_found(&mut self, id: i64) {
        if !self.cursor.go_to(&self.planner, id) {
            self.cursor.show_closed = true;
            self.rebuild(true);
            if !self.cursor.go_to(&self.planner, id) {
                return self.error("It's in no view shown.");
            }
            self.notice("Closed tasks are shown now; . hides them.");
        }
        self.focus = super::Pane::List;
    }
}
