//! Drawing: the header with the views' tabs, the current view, the input
//! line, the status line, and the help or palette over them. Reads only
//! what `reload` and `rebuild` left in `App`.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::quick_add;
use crate::task::{Status, Task};
use crate::theme;

use super::help::draw_help;
use super::modal::{PALETTE_HEIGHT, WrappedInput, modal_inner_width, palette_layout};
use super::palette::draw_palette;
use super::text::{day_heading, fmt_day, truncate};
use super::views::{Heading, Place, Row, View, place, week_start};
use super::{App, Message, Overlay};

/// The frame: header, the view, the input line (while one is open) and
/// the status line. Shared by `draw` and `cursor_position`.
fn chrome(area: Rect, input_open: bool) -> [Rect; 4] {
    Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(u16::from(input_open)),
        Constraint::Length(1),
    ])
    .areas(area)
}

impl App {
    pub fn draw(&self, frame: &mut Frame) {
        let [header, body, input, status] = chrome(frame.area(), self.input.is_some());
        frame.render_widget(Paragraph::new(self.header_line()), header);
        match self.view {
            View::Week => self.draw_week(frame, body),
            _ => self.draw_list(frame, body),
        }
        if let Some(line) = &self.input {
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(line.purpose.label(), theme::TITLE),
                    Span::raw(line.text.as_str()),
                ])),
                input,
            );
        }
        frame.render_widget(Paragraph::new(self.status_line()), status);
        match &self.overlay {
            Some(Overlay::Help) => draw_help(frame, body),
            Some(Overlay::Palette(form)) => {
                if let Some(input) = self.palette_input(body) {
                    draw_palette(frame, body, form, &input);
                }
            }
            None => {}
        }
    }

    /// `JANNER  Sun 22 Nov 2026   1 Today  2 Upcoming  3 Week  4 Projects`,
    /// the current view's tab in the accent.
    fn header_line(&self) -> Line<'static> {
        let mut spans = vec![
            Span::styled("JANNER", theme::TITLE),
            Span::styled(
                format!("  {}   ", self.today.format("%a %-d %b %Y")),
                theme::DETAIL,
            ),
        ];
        for (i, view) in View::ALL.iter().enumerate() {
            spans.push(Span::styled(format!("{} ", i + 1), theme::DETAIL));
            let style = match *view == self.view {
                true => theme::TITLE,
                false => theme::HINT,
            };
            spans.push(Span::styled(view.name(), style));
            spans.push(Span::raw("  "));
        }
        Line::from(spans)
    }

    fn draw_list(&self, frame: &mut Frame, area: Rect) {
        let mut lines = Vec::new();
        // Scrolled just enough to keep the selection in view.
        let height = usize::from(area.height).max(1);
        let first = self.selected.saturating_sub(height - 1);
        for (i, row) in self.rows.iter().enumerate().skip(first).take(height) {
            let line = self.row_line(*row);
            lines.push(match i == self.selected {
                true => line.style(theme::SELECTED),
                false => line,
            });
        }
        if self.tasks.is_empty() {
            lines.push(Line::default());
            lines.push(Line::from(Span::styled(
                "No tasks yet. a adds one, like: plan the week p:home on:mon every:week",
                theme::NONE,
            )));
        } else if self.rows.is_empty() {
            lines.push(Line::from(Span::styled(
                "Nothing left to do. . shows done tasks.",
                theme::NONE,
            )));
        }
        frame.render_widget(Paragraph::new(lines), area);
    }

    pub(super) fn row_line(&self, row: Row) -> Line<'_> {
        match row {
            Row::Heading(heading) => self.heading_line(heading),
            Row::Task(id) => match self.task(id) {
                Some(task) => self.task_line(task),
                None => Line::default(),
            },
        }
    }

    fn heading_line(&self, heading: Heading) -> Line<'_> {
        match heading {
            Heading::Project(id) => {
                let open = self
                    .tasks
                    .iter()
                    .filter(|t| t.project_id == id && t.parent_id.is_none())
                    .filter(|t| !t.status.is_closed())
                    .count();
                let mut spans = match self.project(id) {
                    Some(project) => vec![Span::styled(project.name.as_str(), theme::HEADING)],
                    None => vec![Span::styled("No project", theme::NONE)],
                };
                spans.push(Span::styled(format!("  {open} open"), theme::DETAIL));
                if self.project(id).is_some_and(|p| p.archived_at.is_some()) {
                    spans.push(Span::styled("  archived", theme::DETAIL));
                }
                Line::from(spans)
            }
            Heading::Doing => Line::from(Span::styled("Doing", theme::HEADING)),
            Heading::Overdue => Line::from(Span::styled("Overdue", theme::OVERDUE)),
            Heading::Day(day) => {
                let mut spans = vec![Span::styled(day_heading(day, self.today), theme::HEADING)];
                // Today and Tomorrow say which day they are too.
                if (day - self.today).num_days() <= 1 {
                    spans.push(Span::styled(
                        format!("  {}", day.format("%a %-d %b")),
                        theme::DETAIL,
                    ));
                }
                Line::from(spans)
            }
        }
    }

    /// `  [ ] title  jiary · on Mon · due Fri · 1h · every week · 1/3`.
    /// The date views name the project, and leave out the day a task is
    /// listed under.
    fn task_line<'a>(&'a self, task: &'a Task) -> Line<'a> {
        let indent = match task.parent_id {
            Some(_) => "    ",
            None => "  ",
        };
        let title_style = match task.status {
            _ if task.status.is_closed() => theme::CLOSED,
            Status::Doing => theme::VALUE,
            _ => Style::new(),
        };
        let by_day = self.view.by_day() && task.parent_id.is_none();
        let mut details: Vec<Span> = Vec::new();
        if by_day && let Some(project) = self.project(task.project_id) {
            details.push(Span::styled(project.name.as_str(), theme::DETAIL));
        }
        if let Some(day) = task.scheduled {
            let listed_under = by_day && place(task, self.today) == Place::Day(day);
            if !listed_under {
                details.push(Span::styled(
                    format!("on {}", fmt_day(day, self.today)),
                    theme::DETAIL,
                ));
            }
        }
        if let Some(day) = task.due {
            let style = match day.cmp(&self.today) {
                _ if task.status.is_closed() => theme::DETAIL,
                std::cmp::Ordering::Less => Style::new().fg(theme::BAD),
                std::cmp::Ordering::Equal => Style::new().fg(theme::WARN),
                std::cmp::Ordering::Greater => theme::DETAIL,
            };
            details.push(Span::styled(
                format!("due {}", fmt_day(day, self.today)),
                style,
            ));
        }
        if let Some(minutes) = task.estimate_minutes {
            details.push(Span::styled(
                quick_add::format_estimate(minutes),
                theme::DETAIL,
            ));
        }
        if let Some(rule) = task.repeat {
            details.push(Span::styled(format!("every {rule}"), theme::DETAIL));
        }
        let subtasks = self
            .tasks
            .iter()
            .filter(|t| t.parent_id == Some(task.id))
            .collect::<Vec<_>>();
        if !subtasks.is_empty() {
            let done = subtasks.iter().filter(|t| t.status.is_closed()).count();
            details.push(Span::styled(
                format!("{done}/{}", subtasks.len()),
                theme::DETAIL,
            ));
        }
        let mut spans = vec![
            Span::raw(indent),
            Span::styled(mark(task), theme::DETAIL),
            Span::styled(task.title.as_str(), title_style),
        ];
        for (i, detail) in details.into_iter().enumerate() {
            spans.push(Span::styled(
                if i == 0 { "  " } else { " · " },
                theme::DETAIL,
            ));
            spans.push(detail);
        }
        Line::from(spans)
    }

    /// A line saying which week this is, then a column a day.
    fn draw_week(&self, frame: &mut Frame, area: Rect) {
        let [label, grid] =
            Layout::vertical([Constraint::Length(2), Constraint::Fill(1)]).areas(area);
        let monday = week_start(self.today, self.week_offset);
        let sunday = monday + chrono::Days::new(6);
        let relative = match self.week_offset {
            0 => "this week".to_string(),
            1 => "next week".to_string(),
            -1 => "last week".to_string(),
            n if n > 1 => format!("in {n} weeks"),
            n => format!("{} weeks ago", -n),
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    format!(
                        "{} – {}",
                        monday.format("%-d %b"),
                        sunday.format("%-d %b %Y")
                    ),
                    theme::HEADING,
                ),
                Span::styled(format!("  {relative}"), theme::DETAIL),
            ])),
            label,
        );
        let areas = Layout::horizontal([Constraint::Ratio(1, 7); 7]).split(grid);
        for (day, (column, area)) in self.columns.iter().zip(areas.iter()).enumerate() {
            // One column of gap on the right.
            let width = usize::from(area.width.saturating_sub(1));
            let height = usize::from(area.height).max(1);
            let selected = (day == self.week_day).then_some(self.selected);
            let first = selected.map_or(0, |s| s.saturating_sub(height - 1));
            let lines = column
                .iter()
                .enumerate()
                .skip(first)
                .take(height)
                .map(|(i, row)| {
                    let line = self.week_line(*row, width);
                    match Some(i) == selected {
                        true => line.style(theme::SELECTED),
                        false => line,
                    }
                })
                .collect::<Vec<_>>();
            frame.render_widget(Paragraph::new(lines), *area);
        }
    }

    /// A week column's line: the day (today's in the accent), or a task
    /// as `[ ] title`, cut to fit; a subtask indented, an overdue task's
    /// mark in red.
    fn week_line(&self, row: Row, width: usize) -> Line<'_> {
        match row {
            Row::Heading(Heading::Day(day)) => {
                let style = match day == self.today {
                    true => theme::TITLE,
                    false => theme::HEADING,
                };
                Line::from(Span::styled(
                    truncate(&day.format("%a %-d").to_string(), width),
                    style,
                ))
            }
            Row::Heading(_) => Line::default(),
            Row::Task(id) => {
                let Some(task) = self.task(id) else {
                    return Line::default();
                };
                let indent = if task.parent_id.is_some() { " " } else { "" };
                let mark = mark(task);
                let overdue = task.parent_id.is_none() && place(task, self.today) == Place::Overdue;
                let mark_style = match overdue {
                    true => Style::new().fg(theme::BAD),
                    false => theme::DETAIL,
                };
                let title_style = match task.status {
                    _ if task.status.is_closed() => theme::CLOSED,
                    Status::Doing => theme::VALUE,
                    _ => Style::new(),
                };
                let room = width.saturating_sub(indent.len() + mark.chars().count());
                Line::from(vec![
                    Span::raw(indent),
                    Span::styled(mark, mark_style),
                    Span::styled(truncate(&task.title, room), title_style),
                ])
            }
        }
    }

    pub(super) fn status_line(&self) -> Line<'_> {
        match &self.message {
            Some(Message::Error(e)) => Line::from(Span::styled(e.as_str(), theme::ERROR)),
            Some(Message::Notice(n)) => Line::from(Span::styled(n.as_str(), theme::NOTICE)),
            None => {
                let hints = match (&self.input, &self.overlay, self.selected_row()) {
                    (Some(_), _, _) => {
                        "Enter saves · Esc cancels · Ctrl+U clears · p: on: due: est: every: set fields"
                    }
                    (None, Some(Overlay::Help), _) => "Any key closes the help.",
                    (None, Some(Overlay::Palette(_)), _) => {
                        "↑↓ pick · Tab completes · Enter runs · Esc closes"
                    }
                    (None, None, Some(Row::Task(_))) => {
                        "a add · e edit · x done · s doing · d delete · u undo · / commands · ? help"
                    }
                    (None, None, Some(Row::Heading(Heading::Project(Some(_))))) => {
                        "a add · e rename · z archive · d delete · u undo · / commands · ? help"
                    }
                    (None, None, _) => "a add · Tab views · u undo · / commands · ? help · q quit",
                };
                let week = match (self.view, &self.input, &self.overlay) {
                    (View::Week, None, None) => "h l day · [ ] week · ",
                    _ => "",
                };
                Line::from(Span::styled(format!("{week}{hints}"), theme::HINT))
            }
        }
    }

    /// The palette's input, wrapped to its modal on `content`. Shared by
    /// `draw` and `cursor_position` so the two always agree.
    fn palette_input(&self, content: Rect) -> Option<WrappedInput> {
        let Some(Overlay::Palette(form)) = &self.overlay else {
            return None;
        };
        let max_rows = content.height.saturating_sub(PALETTE_HEIGHT - 1).max(1);
        Some(WrappedInput::new(
            &form.input,
            "",
            modal_inner_width(content),
            max_rows,
        ))
    }

    /// Where the terminal cursor belongs, if anywhere: the palette's input
    /// or the input line.
    pub fn cursor_position(&self, area: Rect) -> Option<Position> {
        let [_, body, input_area, _] = chrome(area, self.input.is_some());
        if let Some(input) = self.palette_input(body) {
            let (_, _, input_area, _) = palette_layout(body, input.height());
            let (x, y) = input.cursor_in(input_area);
            return Some(Position::new(x, y));
        }
        let input = self.input.as_ref()?;
        let x = input.purpose.label().chars().count() + input.cursor;
        let x = u16::try_from(x)
            .unwrap_or(u16::MAX)
            .min(area.width.saturating_sub(1));
        Some(Position::new(input_area.x + x, input_area.y))
    }
}

/// A task's status as `[ ] `, `[>] `, `[x] ` or `[-] `.
fn mark(task: &Task) -> &'static str {
    match task.status {
        Status::Todo => "[ ] ",
        Status::Doing => "[>] ",
        Status::Done => "[x] ",
        Status::Dropped => "[-] ",
    }
}
