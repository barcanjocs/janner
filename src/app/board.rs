//! A project's board (`v`): To do, Doing and Done side by side, the
//! project's sections as bands across them (core's `Views::build_board`),
//! and its keys: `h` `l` a column, `H` `L` the card along, `J` `K` the card
//! up and down.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use janner_core::views::{BOARD_COLUMNS, Heading, Row};

use super::text::truncate;
use super::{App, Pane};
use crate::theme;

/// A column's rows split into bands: its tasks in no section, then each
/// section's heading and tasks.
fn bands(column: &[Row]) -> Vec<Vec<(usize, Row)>> {
    let mut bands = vec![Vec::new()];
    for (i, row) in column.iter().enumerate() {
        if matches!(row, Row::Heading(_)) {
            bands.push(Vec::new());
        }
        if let Some(band) = bands.last_mut() {
            band.push((i, *row));
        }
    }
    bands
}

impl App {
    /// `v`: the project's list as a board, or back.
    pub(super) fn toggle_board(&mut self) {
        if !self.cursor.toggle_board(&self.planner) {
            return self.error("A board is a project's: pick one in the sidebar.");
        }
        self.settings.set_boards(&self.cursor.boards);
        if let Some(path) = &self.settings_path
            && let Err(e) = self.settings.save(path)
        {
            return self.error(format!("Couldn't save the settings: {e}"));
        }
        match self.cursor.is_board() {
            true => {
                self.notice("A board: H L move a card along, J K up and down. /board for the list.")
            }
            false => self.notice("The list. /board for the board."),
        }
    }

    /// `H` `L`: the selected card a column left or right (its status).
    pub(super) fn move_card_along(&mut self, right: bool) {
        let Some(id) = self.selected_task().map(|t| t.id) else {
            return;
        };
        let column = self.cursor.week_day;
        let to = match right {
            true => (column + 1).min(2),
            false => column.saturating_sub(1),
        };
        let result = self.planner.move_to_column(id, to);
        self.act(result);
        self.cursor.select(Row::Task(id), true);
    }

    /// The board: a column each, its name and count atop; its bands as
    /// tall as the tallest across, so they line up; scrolled together to
    /// keep the selection in sight.
    pub(super) fn draw_board(&self, frame: &mut Frame, area: Rect) {
        let areas = Layout::horizontal([Constraint::Ratio(1, 3); 3]).split(area);
        let columns = &self.cursor.columns;
        let banded = columns.iter().map(|c| bands(c)).collect::<Vec<_>>();
        let count = banded.iter().map(Vec::len).max().unwrap_or(1);
        let heights = (0..count)
            .map(|b| {
                banded
                    .iter()
                    .map(|bands| bands.get(b).map_or(0, Vec::len))
                    .max()
                    .unwrap_or(0)
                    // A band's gap after it, but for the last.
                    + usize::from(b + 1 < count)
            })
            .collect::<Vec<_>>();
        let style = super::draw::selected_style(self.focus == Pane::List);
        // The selection's line, to scroll to.
        let mut at = 0;
        for (band, rows) in banded
            .get(self.cursor.week_day)
            .into_iter()
            .flatten()
            .enumerate()
        {
            if let Some(line) = rows.iter().position(|(i, _)| *i == self.cursor.selected) {
                at = heights[..band].iter().sum::<usize>() + line;
            }
        }
        let height = usize::from(area.height.saturating_sub(2)).max(1);
        let first = at.saturating_sub(height - 1);
        for (c, (bands, area)) in banded.iter().zip(areas.iter()).enumerate() {
            let area = Rect {
                width: area.width.saturating_sub(1),
                ..*area
            };
            let width = usize::from(area.width);
            let open = columns[c]
                .iter()
                .filter(|r| matches!(r, Row::Task(_)))
                .count();
            let head = Line::from(vec![
                Span::styled(BOARD_COLUMNS[c], theme::HEADING),
                Span::styled(format!("  {open}"), theme::DETAIL),
            ]);
            let mut lines = vec![
                head,
                Line::from(Span::styled("─".repeat(width), theme::BORDER)),
            ];
            let mut rows = vec![None, None];
            for (b, band) in bands.iter().enumerate() {
                for (i, row) in band {
                    let line = self.card_line(*row, width);
                    let selected = c == self.cursor.week_day && *i == self.cursor.selected;
                    lines.push(match selected {
                        true => line.style(style),
                        false => line,
                    });
                    rows.push(Some(*i));
                }
                for _ in band.len()..heights.get(b).copied().unwrap_or(0) {
                    lines.push(Line::default());
                    rows.push(None);
                }
            }
            // The heading stays; the cards scroll under it.
            let mut shown = lines;
            shown.drain(2..(2 + first).min(shown.len()));
            let rows = rows
                .iter()
                .take(2)
                .copied()
                .chain(rows.iter().skip(2 + first).copied())
                .collect::<Vec<_>>();
            self.hits.borrow_mut().week.push((area, rows));
            frame.render_widget(Paragraph::new(shown), area);
        }
    }

    /// A board's line: a card (`[ ] title`), or a band's heading.
    fn card_line(&self, row: Row, width: usize) -> Line<'_> {
        match row {
            Row::Heading(Heading::Section(id)) => {
                let Some(section) = self.planner.section(Some(id)) else {
                    return Line::default();
                };
                let mark = if section.folded { "▸ " } else { "▾ " };
                Line::from(vec![
                    Span::styled(mark, theme::DETAIL),
                    Span::styled(
                        truncate(&section.name, width.saturating_sub(2)),
                        theme::HEADING,
                    ),
                ])
            }
            Row::Task(id) => {
                let Some(task) = self.planner.task(id) else {
                    return Line::default();
                };
                let mark = self.mark_span(task, theme::DETAIL);
                let room = width.saturating_sub(mark.content.chars().count());
                let style = match task.status.is_closed() {
                    true => theme::CLOSED,
                    false => ratatui::style::Style::new(),
                };
                Line::from(vec![mark, Span::styled(truncate(&task.title, room), style)])
            }
            _ => Line::default(),
        }
    }
}
