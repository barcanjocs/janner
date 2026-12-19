//! Drawing: the sidebar, the list (or the week) and the details, the
//! input line and the status line under them, and the help or palette
//! over it all. Reads only what `reload` and `rebuild` left in `App`.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph};

use std::time::Instant;

use chrono::{Datelike, Local, Timelike, Utc};

use crate::theme;
use janner_core::quick_add;
use janner_core::session::{FOCUS, Session, fmt_clock};
use janner_core::task::{Booking, Slot, Status, Task};

use super::help::draw_help;
use super::modal::{self, PALETTE_HEIGHT, WrappedInput, modal_inner_width, palette_layout};
use super::mouse::Hits;
use super::palette::draw_palette;
use super::text::{plural, truncate, wrap_text};
use super::{App, Input, Message, Overlay, Pane, Purpose};
use janner_core::days::{day_heading, fmt_day};
use janner_core::details::{self, Field, Item};
use janner_core::settings::Settings;
use janner_core::views::{Heading, Row, View, month_grid, overdue, week_start};

/// The frame: the strip with what's running, the panes and the status
/// line. Shared by `draw` and `cursor_position`.
fn chrome(area: Rect) -> [Rect; 3] {
    Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(area)
}

/// The input box: centred across, in the top half of `area`, a fifth
/// down; wide enough for a long line, up to `INPUT_MAX_ROWS` of it.
/// Returns the box, where the text goes and where the hint goes, and the
/// text wrapped to fit. Shared by `draw` and `cursor_position`.
fn input_layout(area: Rect, input: &Input) -> (Rect, Rect, Rect, WrappedInput) {
    let width = (area.width * 6 / 10).clamp(40, 90).min(area.width);
    // Border and a column of padding each side.
    let text_width = width.saturating_sub(4);
    // As tall as fits below the box's top, a fifth down.
    let room = area.height.saturating_sub(area.height / 5 + 4).max(1);
    let max_rows = match input.purpose.multiline() {
        true => NOTE_MAX_ROWS,
        false => INPUT_MAX_ROWS,
    };
    let wrapped = WrappedInput::with_cursor(
        &input.text,
        input.purpose.placeholder(),
        text_width,
        max_rows.min(room),
        input.cursor,
    );
    // The text, a gap, the hint, inside the border.
    let height = (wrapped.height() + 4).min(area.height);
    let modal = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + area.height / 5,
        width,
        height,
    }
    .intersection(area);
    let inner = Block::bordered().inner(modal);
    let inner = Rect {
        x: inner.x + 1,
        width: inner.width.saturating_sub(2),
        ..inner
    };
    let [text, _, hint] = Layout::vertical([
        Constraint::Length(wrapped.height()),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(inner);
    (modal, text, hint, wrapped)
}

/// How tall the input box's text gets before it scrolls.
const INPUT_MAX_ROWS: u16 = 6;
/// As tall for a note, which can run to paragraphs.
const NOTE_MAX_ROWS: u16 = 14;

/// How wide Today's timeline (two lanes) and Tomorrow's are, centred
/// under their tasks.
const TIMELINE_LANES_WIDTH: u16 = 72;
const TIMELINE_WIDTH: u16 = 40;

/// A stretch of the worked lane (see `App::worked_spans`).
struct WorkedSpan {
    from: i64,
    to: i64,
    mark: char,
    style: Style,
    name: String,
}

/// Narrower than this, the details give their room to the list.
pub(super) const DETAILS_MIN_WIDTH: u16 = 100;

/// The panes side by side: the sidebar, the list, and (on a wide enough
/// screen) the details, the sides as wide as the settings say (in
/// percent), the list the rest.
fn panes(body: Rect, settings: &Settings) -> (Rect, Rect, Option<Rect>) {
    let share = |percent: u16| (u32::from(body.width) * u32::from(percent) / 100) as u16;
    let sidebar = share(settings.sidebar_percent).max(14);
    let details = match body.width >= DETAILS_MIN_WIDTH {
        true => share(settings.details_percent).max(24),
        false => 0,
    };
    let [sidebar, list, right] = Layout::horizontal([
        Constraint::Length(sidebar),
        Constraint::Fill(1),
        Constraint::Length(details),
    ])
    .areas(body);
    (sidebar, list, (details > 0).then_some(right))
}

/// Fades everything drawn in `area` to dark grey: what's behind the focus
/// view, a box or a picker.
pub(super) fn dim(frame: &mut Frame, area: Rect) {
    let faded = Style::reset().fg(ratatui::style::Color::DarkGray);
    let buffer = frame.buffer_mut();
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            buffer[(x, y)].set_style(faded);
        }
    }
}

/// A pane's frame: the focused one heavy, in the accent, so focus shows
/// even on an empty pane; the others dimmed. A column of padding inside.
fn pane_block(title: Line<'_>, focused: bool) -> Block<'_> {
    let block = match focused {
        true => Block::bordered()
            .border_type(BorderType::Thick)
            .border_style(theme::FOCUS)
            .title(title.style(theme::FOCUS)),
        false => Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(theme::BORDER)
            .title(title),
    };
    block.padding(Padding::horizontal(1))
}

/// The selected row's style: filled in the focused pane, bold in the
/// other, so both selections show.
fn selected_style(focused: bool) -> Style {
    match focused {
        true => theme::SELECTED,
        false => theme::VALUE,
    }
}

impl App {
    pub fn draw(&self, frame: &mut Frame) {
        let [strip, body, status] = chrome(frame.area());
        *self.hits.borrow_mut() = Hits {
            strip,
            ..Hits::default()
        };
        frame.render_widget(Paragraph::new(self.strip_line()), strip);
        let (sidebar, list, details) = panes(body, &self.settings);
        {
            let mut hits = self.hits.borrow_mut();
            hits.body = body;
            hits.sidebar_pane = sidebar;
            hits.details_pane = details;
        }
        self.draw_sidebar(frame, sidebar);
        let block = pane_block(self.list_title(), self.focus == Pane::List);
        let inner = block.inner(list);
        frame.render_widget(block, list);
        self.hits.borrow_mut().list = inner;
        match self.view {
            View::Week => self.draw_week(frame, inner),
            View::Month => self.draw_month(frame, inner),
            _ => self.draw_list(frame, inner),
        }
        match details {
            // The month's: the selected day, to book on (not focusable);
            // the week's too while the day itself is selected, a task's
            // details otherwise.
            Some(area) if self.shows_day() => {
                self.details_shown.set(false);
                self.draw_day(frame, area);
            }
            Some(area) => self.draw_details(frame, area),
            None => self.details_shown.set(false),
        }
        let behind = Rect {
            height: strip.height + body.height,
            ..strip
        };
        if self.focus_shown() {
            self.draw_focus(frame, behind);
        }
        // A box or a picker over it all: what's behind fades, as behind
        // the focus view, so only it stands out.
        if self.input.is_some() || self.overlay.is_some() {
            dim(frame, behind);
        }
        // While a line is typed, its hints and errors are in its box.
        match &self.input {
            Some(input) => {
                let above = Rect {
                    height: strip.height + body.height,
                    ..strip
                };
                let (modal, text, hint, wrapped) = input_layout(above, input);
                // For Up and Down, which move by the rows shown.
                self.input_width.set(modal::text_width(text.width));
                frame.render_widget(Clear, modal);
                frame.render_widget(
                    Block::bordered()
                        .border_type(BorderType::Rounded)
                        .border_style(theme::FOCUS)
                        .title(
                            Line::from(format!(" {} ", input.purpose.title())).style(theme::FOCUS),
                        ),
                    modal,
                );
                frame.render_widget(wrapped.paragraph(), text);
                let width = usize::from(hint.width);
                let line = self.status_line();
                let line = Line::from(
                    line.spans
                        .into_iter()
                        .map(|s| Span::styled(truncate(&s.content, width), s.style))
                        .collect::<Vec<_>>(),
                );
                frame.render_widget(Paragraph::new(line), hint);
            }
            None => frame.render_widget(Paragraph::new(self.status_line()), status),
        }
        if let Some(position) = self.cursor_position(frame.area()) {
            frame.set_cursor_position(position);
        }
        match &self.overlay {
            Some(Overlay::Help) => draw_help(frame, body),
            Some(Overlay::Palette(form)) => {
                if let Some(input) = self.palette_input(body) {
                    draw_palette(frame, body, form, &input);
                }
            }
            Some(Overlay::Projects(picker)) => self.draw_project_picker(frame, body, picker),
            Some(Overlay::Book(booker)) => self.draw_booker(frame, body, booker),
            Some(Overlay::Slot(picker)) => self.draw_slot_picker(frame, body, picker),
            None => {}
        }
    }

    /// What runs, as `● 0:42:07  write the release notes · janner ·
    /// programming`; just after work ends, the focus question with a bar
    /// that drains; with nothing running, how to start.
    pub(super) fn strip_line(&self) -> Line<'_> {
        if let Some((name, bar)) = self.rating_question() {
            let mut spans = vec![
                Span::styled(format!(" How focused was {name}?  "), theme::TITLE),
                Span::styled(format!("{}  ", focus_choices()), theme::VALUE),
            ];
            spans.extend(bar.spans);
            return Line::from(spans);
        }
        let Some(running) = self.planner.running() else {
            let text = match self.settings.hints {
                true => " Not working. w works on the selected task, W on something new.",
                false => " Not working.",
            };
            return Line::from(Span::styled(text, theme::DETAIL));
        };
        let mut spans = vec![
            Span::styled(" ● ", theme::TITLE),
            Span::styled(fmt_clock(running.duration(Utc::now())), theme::TITLE),
            Span::raw("  "),
            Span::styled(self.planner.session_name(running), theme::VALUE),
        ];
        let task = running.task_id.and_then(|id| self.planner.task(id));
        let project = task.and_then(|t| {
            let top = t.parent_id.and_then(|p| self.planner.task(p)).unwrap_or(t);
            self.planner.project(top.project_id)
        });
        let mut details = Vec::new();
        details.extend(project.map(|p| p.name.clone()));
        details.extend(running.activity.clone());
        if running.detour.is_some()
            && let Some(back) = self.planner.last_work_task()
        {
            details.push(format!("r goes back to {}", back.title));
        }
        for detail in details {
            spans.push(Span::styled(format!(" · {detail}"), theme::DETAIL));
        }
        Line::from(spans)
    }

    /// While the rating window is open: what it asks about, and the bar
    /// that drains with the time left.
    pub(super) fn rating_question(&self) -> Option<(String, Line<'static>)> {
        let rating = self.rating.as_ref()?;
        let left = rating.until.checked_duration_since(Instant::now())?;
        let name = self
            .planner
            .sessions()
            .iter()
            .find(|s| s.id == rating.session)
            .map_or("it".to_string(), |s| self.planner.session_name(s));
        let cells = (left.as_millis() as usize).div_ceil(500).min(10);
        let bar = Line::from(vec![
            Span::styled("▰".repeat(cells), theme::NOTICE),
            Span::styled("▱".repeat(10 - cells), theme::DETAIL),
        ]);
        Some((name, bar))
    }

    /// A view's name: the sidebar's, and the list's title.
    pub(super) fn view_name(&self, view: View) -> &str {
        match view {
            View::Overview => "Overview",
            View::Today => "Today",
            View::Tomorrow => "Tomorrow",
            View::Upcoming => "Upcoming",
            View::Week => "Week",
            View::Month => "Month",
            View::Projects => "Projects",
            View::Project(id) => self
                .planner
                .project(id)
                .map_or("Inbox", |p| p.name.as_str()),
        }
    }

    /// The list's title: the view, with which week for the week.
    fn list_title(&self) -> Line<'_> {
        let mut spans = vec![Span::raw(" "), Span::raw(self.view_name(self.view))];
        if self.view == View::Week {
            let monday = week_start(self.planner.today(), self.week_offset);
            let sunday = monday + chrono::Days::new(6);
            let relative = match self.week_offset {
                0 => "this week".to_string(),
                1 => "next week".to_string(),
                -1 => "last week".to_string(),
                n if n > 1 => format!("in {n} weeks"),
                n => format!("{} weeks ago", -n),
            };
            spans.push(Span::raw(format!(
                " · {} – {} · {relative}",
                monday.format("%-d %b"),
                sunday.format("%-d %b %Y")
            )));
        }
        if self.view == View::Month {
            let (first, _, _) = month_grid(self.planner.today(), self.month_offset);
            let relative = match self.month_offset {
                0 => "this month".to_string(),
                1 => "next month".to_string(),
                -1 => "last month".to_string(),
                n if n > 1 => format!("in {n} months"),
                n => format!("{} months ago", -n),
            };
            spans.push(Span::raw(format!(
                " · {} · {relative}",
                first.format("%B %Y")
            )));
        }
        if let View::Project(id) = self.view
            && self
                .planner
                .project(id)
                .is_some_and(|p| p.archived_at.is_some())
        {
            spans.push(Span::raw(" · archived"));
        }
        spans.push(Span::raw(" "));
        Line::from(spans)
    }

    /// The fixed views, a gap, then Projects with the projects under it,
    /// each with its open count on the right. Today's date in the bottom
    /// border.
    fn draw_sidebar(&self, frame: &mut Frame, area: Rect) {
        let focused = self.focus == Pane::Sidebar;
        let block =
            pane_block(Line::from(" Janner "), focused).title_bottom(Line::from(Span::styled(
                format!(" {} ", self.planner.today().format("%a %-d %b")),
                theme::DETAIL,
            )));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let width = usize::from(inner.width);
        let mut lines = Vec::new();
        // A gap after the Inbox and before Projects.
        let mut entries = Vec::new();
        for (index, entry) in self.sidebar.iter().enumerate() {
            if matches!(entry.view, View::Today | View::Projects) {
                lines.push(Line::default());
                entries.push(None);
            }
            entries.push(Some(index));
            // The view the list shows: an accent bar on its left and its
            // name in the accent, whichever pane is focused; filled too
            // when the sidebar is.
            let current = entry.view == self.view;
            let (indent, style) = match entry.view {
                View::Project(Some(_)) => ("  ", Style::new()),
                _ => ("", theme::HEADING),
            };
            let (marker, style, count_style) = match current {
                true => ("▌", theme::TITLE, theme::NOTICE),
                false => (" ", style, theme::DETAIL),
            };
            let count = match entry.open {
                0 => String::new(),
                n => format!(" {n}"),
            };
            let room = width.saturating_sub(1 + indent.len() + count.len());
            let name = truncate(self.view_name(entry.view), room);
            let gap = width.saturating_sub(1 + indent.len() + name.chars().count() + count.len());
            let line = Line::from(vec![
                Span::styled(marker, theme::TITLE),
                Span::raw(indent),
                Span::styled(name, style),
                Span::raw(" ".repeat(gap)),
                Span::styled(
                    count,
                    match entry.view {
                        // The Overview's count is red when something's overdue.
                        View::Overview if !self.views().attention().overdue.is_empty() => {
                            Style::new().fg(theme::BAD).add_modifier(Modifier::BOLD)
                        }
                        _ => count_style,
                    },
                ),
            ]);
            lines.push(match (current, focused) {
                (true, true) => line.style(theme::SELECTED),
                (true, false) => line.style(theme::CURRENT),
                (false, _) => line,
            });
        }
        // Scrolled just enough to keep the selection in view (the gaps
        // count as rows).
        let index = self.sidebar_index();
        let gap = usize::from(index >= 2) + usize::from(index >= View::FIXED.len() - 1);
        let height = usize::from(inner.height).max(1);
        let first = (self.sidebar_index() + gap).saturating_sub(height - 1);
        let mut hits = self.hits.borrow_mut();
        hits.sidebar = inner;
        hits.sidebar_rows = entries.into_iter().skip(first).collect();
        drop(hits);
        frame.render_widget(Paragraph::new(lines).scroll((first as u16, 0)), inner);
    }

    fn draw_list(&self, frame: &mut Frame, area: Rect) {
        // Today and Tomorrow: the day's timeline at the bottom, the full
        // width, about half the height (at most what a row a half hour
        // needs); the tasks above it scroll on their own.
        let timeline_day = match self.view {
            View::Today => Some(self.planner.today()),
            View::Tomorrow => Some(self.planner.today() + chrono::Days::new(1)),
            _ => None,
        }
        .filter(|_| !self.planner.tasks().is_empty());
        let (area, timeline) = match timeline_day {
            Some(day) => {
                let hours = (self.settings.day_end - self.settings.day_start) as u16;
                let tall = (hours * 2 + 2)
                    .min(area.height / 2)
                    .max(hours.min(area.height / 2));
                let [tasks, _, below] = Layout::vertical([
                    Constraint::Fill(1),
                    Constraint::Length(1),
                    Constraint::Length(tall),
                ])
                .areas(area);
                (tasks, Some((day, below)))
            }
            None => (area, None),
        };
        if let Some((day, below)) = timeline {
            // Centred, as wide as it reads well: two lanes in Today.
            let lanes = self.view == View::Today;
            let width = match lanes {
                true => TIMELINE_LANES_WIDTH,
                false => TIMELINE_WIDTH,
            }
            .min(below.width);
            let below = Rect {
                x: below.x + (below.width - width) / 2,
                width,
                ..below
            };
            self.draw_timeline(frame, day, below, lanes, true);
            self.hits.borrow_mut().list = area;
        }
        // A blank line before each heading but the first, so the groups
        // stand apart; each line knows its row, for the mouse. Before them,
        // the view's own lines (the Overview's summary, Today's).
        let mut drawn: Vec<(Option<usize>, Line)> = self
            .list_top_lines()
            .into_iter()
            .map(|line| (None, line))
            .collect();
        for (i, row) in self.rows.iter().enumerate() {
            if matches!(row, Row::Heading(_)) && i > 0 {
                drawn.push((None, Line::default()));
            }
            drawn.push((Some(i), self.list_row_line(i, usize::from(area.width))));
        }
        // Scrolled just enough to keep the selection in view (its heading
        // shows with it whenever they fit together).
        let height = usize::from(area.height).max(1);
        let at = drawn
            .iter()
            .position(|(row, _)| *row == Some(self.selected))
            .unwrap_or(0);
        let first = at.saturating_sub(height - 1);
        let style = selected_style(self.focus == Pane::List);
        let mut rows = Vec::new();
        let mut lines = Vec::new();
        for (row, line) in drawn.into_iter().skip(first).take(height) {
            rows.push(row);
            lines.push(match row == Some(self.selected) {
                true => line.style(style),
                false => line,
            });
        }
        // So the mouse finds them; only the hint below them wraps.
        self.hits.borrow_mut().list_rows = rows;
        if timeline.is_some() {
            return frame.render_widget(Paragraph::new(lines), area);
        }
        if self.planner.tasks().is_empty() {
            lines.push(Line::from(Span::styled(
                "No tasks yet. a adds one, like: plan the week p:home on:mon every:week",
                theme::NONE,
            )));
        } else if self.rows.is_empty() && self.view != View::Overview {
            lines.push(Line::from(Span::styled(
                "Nothing to do here. a adds a task; . shows done ones.",
                theme::NONE,
            )));
        } else {
            return frame.render_widget(Paragraph::new(lines), area);
        }
        frame.render_widget(Paragraph::new(lines).wrap(Default::default()), area);
    }

    /// Whether the details are the selected day: always in the month, in
    /// the week while the day (its heading) is selected.
    fn shows_day(&self) -> bool {
        match self.view {
            View::Month => true,
            View::Week => self.selected == 0,
            _ => false,
        }
    }

    /// The day selected in the week or the month.
    fn selected_day(&self) -> chrono::NaiveDate {
        let first = match self.view {
            View::Month => month_grid(self.planner.today(), self.month_offset).1,
            _ => week_start(self.planner.today(), self.week_offset),
        };
        first + chrono::Days::new(self.week_day as u64)
    }

    /// The details as the selected day: how many tasks, then its timeline
    /// down the pane (two lanes on today), where dragging books a slot.
    fn draw_day(&self, frame: &mut Frame, area: Rect) {
        let day = self.selected_day();
        let title = format!(" {} ", day_heading(day, self.planner.today()));
        let block = pane_block(Line::from(title), false);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let tasks = self
            .columns
            .get(self.week_day)
            .map_or(0, |c| c.len().saturating_sub(1));
        let [about, _, timeline] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(inner);
        let line = match tasks {
            0 => "nothing on it".to_string(),
            n => plural(n, "task"),
        };
        frame.render_widget(Paragraph::new(Span::styled(line, theme::DETAIL)), about);
        self.draw_timeline(frame, day, timeline, day == self.planner.today(), true);
    }

    /// The selected task, all of it: title, project and status, its days,
    /// estimate and repeat, its subtasks and its notes. With the sidebar
    /// focused, or nothing selected, a summary of the view instead.
    fn draw_details(&self, frame: &mut Frame, area: Rect) {
        self.details_shown.set(true);
        let focused = self.focus == Pane::Details;
        let block = pane_block(Line::from(" Details "), focused);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let width = usize::from(inner.width);
        let task = match self.focus {
            Pane::List | Pane::Details => self.selected_task(),
            Pane::Sidebar => None,
        };
        let Some(task) = task else {
            return frame.render_widget(Paragraph::new(self.view_summary()), inner);
        };
        // The selected item highlighted while the pane is focused.
        let selected = self.selected_item().filter(|_| focused);
        let rows = self.task_details(task, width);
        let height = usize::from(inner.height).max(1);
        self.detail_height.set(height);
        // Scrolled to the selected item when it (or the task) changes;
        // otherwise where Ctrl+D and Ctrl+U left it.
        let seen = Some((task.id, selected.map(|_| self.detail_item)));
        let mut first = self.detail_scroll.get();
        if self.detail_seen.get() != seen {
            if self.detail_seen.get().map(|(id, _)| id) != Some(task.id) {
                first = 0;
            }
            let on = |(_, item): &(Line, Option<Item>)| item.is_some() && *item == selected;
            if let (Some(top), Some(bottom)) = (rows.iter().position(on), rows.iter().rposition(on))
            {
                first = first.min(top).max((bottom + 1).saturating_sub(height));
            }
            self.detail_seen.set(seen);
        }
        let first = first.min(rows.len().saturating_sub(height));
        self.detail_scroll.set(first);
        let mut hits = self.hits.borrow_mut();
        hits.details = inner;
        hits.detail_rows = rows.iter().skip(first).map(|(_, item)| *item).collect();
        drop(hits);
        let lines = rows
            .into_iter()
            .map(|(line, item)| match item.is_some() && item == selected {
                true => line.style(theme::SELECTED),
                false => line,
            })
            .collect::<Vec<_>>();
        frame.render_widget(Paragraph::new(lines).scroll((first as u16, 0)), inner);
    }

    /// The selected task, all of it, a line each, with the item each line
    /// shows, if any: title, status, its fields (`—` for those it hasn't
    /// set), the time on it, its subtasks, its sessions and its notes, the
    /// last two by day, newest first.
    pub(super) fn task_details<'a>(
        &'a self,
        task: &'a Task,
        width: usize,
    ) -> Vec<(Line<'a>, Option<Item>)> {
        let title_style = match task.status.is_closed() {
            true => theme::CLOSED,
            false => theme::TITLE,
        };
        let mut lines = wrap_text(&task.title, width)
            .into_iter()
            .map(|row| {
                let line = Line::from(Span::styled(row.trim_end().to_string(), title_style));
                (line, Some(Item::Field(Field::Title)))
            })
            .collect::<Vec<_>>();
        let status = match task.parent_id.and_then(|id| self.planner.task(id)) {
            Some(parent) => format!("subtask of {} · {}", parent.title, task.status.label()),
            None => task.status.label().to_string(),
        };
        lines.push((Line::from(Span::styled(status, theme::DETAIL)), None));
        lines.push((Line::default(), None));

        let row = |name: &'static str, value: Option<String>| {
            Line::from(vec![
                Span::styled(format!("{name:<10}"), theme::DETAIL),
                match value {
                    Some(value) => Span::raw(value),
                    None => Span::styled("—", theme::NONE),
                },
            ])
        };
        for field in details::fields(task) {
            let value = match field {
                Field::Title => continue,
                Field::Project => self
                    .planner
                    .project(task.project_id)
                    .map(|p| p.name.clone()),
                Field::Booked => {
                    let slots = self
                        .planner
                        .bookings_of(task.id)
                        .filter(|b| b.day >= self.planner.today())
                        .map(|b| {
                            format!(
                                "{} {}",
                                fmt_day(b.day, self.planner.today()),
                                fmt_booking(b.slot())
                            )
                        })
                        .collect::<Vec<_>>();
                    (!slots.is_empty()).then(|| slots.join(", "))
                }
                Field::Due => task.due.map(|d| match task.due_time {
                    Some(time) => format!(
                        "{} {}",
                        fmt_day(d, self.planner.today()),
                        time.format("%H:%M")
                    ),
                    None => fmt_day(d, self.planner.today()),
                }),
                Field::Estimate => task.estimate_minutes.map(quick_add::format_estimate),
                Field::Repeat => task.repeat.map(|r| r.to_string()),
                Field::Activity => task.activity.clone(),
            };
            // Unfocused, only what's set; focused, every field, to edit.
            if value.is_none() && self.focus != Pane::Details {
                continue;
            }
            lines.push((row(field.name(), value), Some(Item::Field(field))));
        }
        let spent = self.planner.spent(task.id, Utc::now());
        if spent.num_minutes() > 0 {
            let spent = quick_add::format_estimate(spent.num_minutes());
            lines.push((row("spent", Some(spent)), None));
        }
        // Time across a repeating task's occurrences.
        let series = task.series_id.unwrap_or(task.id);
        let occurrences = self
            .planner
            .tasks()
            .iter()
            .filter(|t| t.series_id == Some(series))
            .map(|t| t.id)
            .collect::<Vec<_>>();
        if occurrences.len() > 1 {
            let total: chrono::TimeDelta = occurrences
                .iter()
                .map(|&id| self.planner.spent(id, Utc::now()))
                .sum();
            let value = format!(
                "{} over {}",
                quick_add::format_estimate(total.num_minutes()),
                plural(occurrences.len(), "time")
            );
            lines.push((row("series", Some(value)), None));
        }
        let day = |at: chrono::DateTime<Utc>| {
            fmt_day(at.with_timezone(&Local).date_naive(), self.planner.today())
        };
        lines.push((row("added", Some(day(task.created_at))), None));
        if let Some(done) = task.done_at {
            let name = match task.status {
                Status::Dropped => "dropped",
                _ => "done",
            };
            lines.push((row(name, Some(day(done))), None));
        }

        let subtasks = self
            .planner
            .tasks()
            .iter()
            .filter(|t| t.parent_id == Some(task.id))
            .collect::<Vec<_>>();
        if !subtasks.is_empty() {
            let done = subtasks.iter().filter(|t| t.status.is_closed()).count();
            lines.push((Line::default(), None));
            let count = format!("{done}/{}", subtasks.len());
            lines.push((section("Subtasks", &count, width), None));
            for sub in subtasks {
                let style = match sub.status.is_closed() {
                    true => theme::CLOSED,
                    false => Style::new(),
                };
                let room = width.saturating_sub(4);
                let line = Line::from(vec![
                    self.mark_span(sub, theme::DETAIL),
                    Span::styled(truncate(&sub.title, room), style),
                ]);
                lines.push((line, None));
            }
        }

        // Every booking, newest first, with how it went.
        let bookings = self.planner.bookings_of(task.id).collect::<Vec<_>>();
        if !bookings.is_empty() {
            lines.push((Line::default(), None));
            let count = bookings.len().to_string();
            lines.push((section("Bookings", &count, width), None));
            for booking in bookings.iter().rev() {
                let worked = self.planner.worked_on(task.id, booking.day).num_minutes();
                let length = quick_add::format_estimate(booking.minutes);
                let (how, style) = match booking.day.cmp(&self.planner.today()) {
                    std::cmp::Ordering::Greater => ("booked".to_string(), theme::DETAIL),
                    std::cmp::Ordering::Equal => (
                        format!("{} of {length} so far", quick_add::format_estimate(worked)),
                        theme::NOTICE,
                    ),
                    std::cmp::Ordering::Less if worked >= booking.minutes => {
                        ("met".to_string(), theme::DETAIL)
                    }
                    std::cmp::Ordering::Less if worked > 0 => (
                        format!("short: {} of {length}", quick_add::format_estimate(worked)),
                        Style::new().fg(theme::WARN),
                    ),
                    std::cmp::Ordering::Less if booking.dismissed => {
                        ("missed, let go".to_string(), theme::DETAIL)
                    }
                    std::cmp::Ordering::Less => ("missed".to_string(), Style::new().fg(theme::BAD)),
                };
                let when = format!(
                    "{} {}",
                    fmt_day(booking.day, self.planner.today()),
                    fmt_booking(booking.slot())
                );
                lines.push((
                    Line::from(vec![
                        Span::styled(format!("{when}  "), theme::DETAIL),
                        Span::styled(how, style),
                    ]),
                    None,
                ));
            }
        }

        let sessions = self
            .planner
            .sessions()
            .iter()
            .rev()
            .filter(|s| s.task_id == Some(task.id))
            .collect::<Vec<_>>();
        if !sessions.is_empty() {
            lines.push((Line::default(), None));
            let count = sessions.len().to_string();
            lines.push((section("Sessions", &count, width), None));
            let mut day = None;
            for session in sessions {
                let on = session.started_at.with_timezone(&Local).date_naive();
                if day != Some(on) {
                    day = Some(on);
                    lines.push((self.day_line(on), None));
                }
                lines.push((self.session_line(session), None));
            }
        }

        // Notes last, a heading a day, each note under the time it was
        // written, wrapped beside it.
        let notes = self.planner.task_notes(task.id).collect::<Vec<_>>();
        lines.push((Line::default(), None));
        let count = match notes.len() {
            0 => String::new(),
            n => n.to_string(),
        };
        lines.push((section("Notes", &count, width), None));
        if notes.is_empty() {
            let text = match self.settings.hints {
                true => "None yet: n writes one.",
                false => "None yet.",
            };
            lines.push((Line::from(Span::styled(text, theme::NONE)), None));
        }
        let mut day = None;
        for note in notes {
            let written = note.created_at.with_timezone(&Local);
            if day != Some(written.date_naive()) {
                day = Some(written.date_naive());
                lines.push((self.day_line(written.date_naive()), None));
            }
            let item = Some(Item::Note(note.id));
            let time = written.format("%H:%M  ").to_string();
            let indent = " ".repeat(time.len());
            // A note written outside (`janner note`) may have line breaks;
            // each line wraps on its own.
            let rows = note
                .text
                .lines()
                .flat_map(|line| wrap_text(line, width.saturating_sub(time.len())));
            for (i, row) in rows.enumerate() {
                let lead = match i {
                    0 => Span::styled(time.clone(), theme::DETAIL),
                    _ => Span::raw(indent.clone()),
                };
                let line = Line::from(vec![lead, Span::raw(row.trim_end().to_string())]);
                lines.push((line, item));
            }
        }
        lines
    }

    /// A day heading in the details: "Today", "Yesterday", "Sun 22 Nov".
    pub(super) fn day_line(&self, day: chrono::NaiveDate) -> Line<'static> {
        let name = match (self.planner.today() - day).num_days() {
            0 => "Today".to_string(),
            1 => "Yesterday".to_string(),
            _ => day_heading(day, self.planner.today()),
        };
        Line::from(Span::styled(
            name,
            theme::DETAIL.add_modifier(ratatui::style::Modifier::BOLD),
        ))
    }

    /// `10:02–10:30  28m  F4`, under its day.
    fn session_line(&self, session: &Session) -> Line<'_> {
        let start = session.started_at.with_timezone(&Local);
        let end = match session.ended_at {
            Some(end) => end.with_timezone(&Local).format("%H:%M").to_string(),
            None => "now".to_string(),
        };
        let mut spans = vec![
            Span::styled(format!("{}–{end}", start.format("%H:%M")), theme::DETAIL),
            Span::raw(format!(
                "  {}",
                quick_add::format_estimate(session.duration(Utc::now()).num_minutes())
            )),
        ];
        if let Some(focus) = session.focus {
            spans.push(Span::styled(format!("  F{focus}"), theme::DETAIL));
        }
        Line::from(spans)
    }

    /// What a task line says about time: spent against the estimate
    /// (`1h10/2h`), or either alone.
    /// Time shows from a minute on, or while it runs.
    fn time_label(&self, task: &Task) -> Option<String> {
        let spent = self.planner.spent(task.id, Utc::now());
        let estimate = task.estimate_minutes.map(quick_add::format_estimate);
        let running = self
            .planner
            .running()
            .is_some_and(|s| s.task_id == Some(task.id));
        match (spent.num_minutes() == 0 && !running, estimate) {
            (true, estimate) => estimate,
            (false, None) => Some(quick_add::format_estimate(spent.num_minutes())),
            (false, Some(estimate)) => Some(format!(
                "{}/{estimate}",
                quick_add::format_estimate(spent.num_minutes())
            )),
        }
    }

    /// A task's mark in a month's box: `○ ` to do, `~ ` in progress, `✓ ` done,
    /// `– ` dropped, `● ` in the accent while it's worked on.
    fn compact_mark(&self, task: &Task, style: Style) -> Span<'static> {
        if self
            .planner
            .running()
            .is_some_and(|s| s.task_id == Some(task.id))
        {
            return Span::styled("● ", theme::TITLE);
        }
        let mark = match task.status {
            Status::Todo => "○ ",
            Status::Doing => "~ ",
            Status::Done => "✓ ",
            Status::Dropped => "– ",
        };
        Span::styled(mark, style)
    }

    /// A task's mark; `[●] ` in the accent while it's worked on.
    fn mark_span(&self, task: &Task, style: Style) -> Span<'static> {
        match self
            .planner
            .running()
            .is_some_and(|s| s.task_id == Some(task.id))
        {
            true => Span::styled("[●] ", theme::TITLE),
            false => Span::styled(mark(task), style),
        }
    }

    /// What the view lists, in a few words: how many open tasks, and the
    /// time estimated for them. Today's adds the day's work and
    /// interruptions.
    fn view_summary(&self) -> Vec<Line<'_>> {
        let rows = match self.view {
            View::Week | View::Month => self.columns.concat(),
            _ => self.rows.clone(),
        };
        let open = rows
            .iter()
            .filter_map(|row| match row {
                Row::Task(id) => self.planner.task(*id),
                Row::Heading(_) => None,
            })
            .filter(|t| t.parent_id.is_none() && !t.status.is_closed())
            .collect::<Vec<_>>();
        let mut lines = vec![
            Line::from(Span::styled(self.view_name(self.view), theme::VALUE)),
            Line::from(Span::styled(
                match open.len() {
                    0 => "nothing open".to_string(),
                    n => format!("{} open", plural(n, "task")),
                },
                theme::DETAIL,
            )),
        ];
        let estimated = open
            .iter()
            .filter_map(|t| t.estimate_minutes)
            .collect::<Vec<_>>();
        if !estimated.is_empty() {
            let total = estimated.iter().sum();
            lines.push(Line::from(Span::styled(
                format!(
                    "{} estimated, for {} of them",
                    quick_add::format_estimate(total),
                    estimated.len()
                ),
                theme::DETAIL,
            )));
        }
        if self.view == View::Today {
            let today = self
                .planner
                .sessions()
                .iter()
                .filter(|s| s.started_at.with_timezone(&Local).date_naive() == self.planner.today())
                .collect::<Vec<_>>();
            let worked: chrono::TimeDelta = today
                .iter()
                .filter(|s| s.is_work())
                .map(|s| s.duration(Utc::now()))
                .sum();
            let interruptions = today
                .iter()
                .filter(|s| s.detour == Some(janner_core::session::Detour::Interruption))
                .count();
            lines.push(Line::default());
            lines.push(Line::from(Span::styled(
                format!(
                    "{} worked today, {}",
                    quick_add::format_estimate(worked.num_minutes()),
                    plural(interruptions, "interruption")
                ),
                theme::DETAIL,
            )));
        }
        lines
    }

    /// The list's row `index` as text, for tests: a task says what it is
    /// under its heading (its slot under a day, what it missed under
    /// Missed), its halves joined; drawn, see `list_row_line`.
    #[cfg(test)]
    pub(super) fn list_line(&self, index: usize) -> Line<'_> {
        let Some(row) = self.rows.get(index) else {
            return Line::default();
        };
        let under = self.rows[..index].iter().rev().find_map(|row| match row {
            Row::Heading(heading) => Some(*heading),
            Row::Task(_) => None,
        });
        match row {
            Row::Heading(heading) => self.heading_line(*heading),
            Row::Task(id) => match self.planner.task(*id) {
                Some(task) => self.task_line(task, under),
                None => Line::default(),
            },
        }
    }

    fn heading_line(&self, heading: Heading) -> Line<'_> {
        match heading {
            Heading::Project(id) => {
                let open = self
                    .planner
                    .tasks()
                    .iter()
                    .filter(|t| t.project_id == id && t.parent_id.is_none())
                    .filter(|t| !t.status.is_closed())
                    .count();
                let mut spans = match self.planner.project(id) {
                    Some(project) => vec![Span::styled(project.name.as_str(), theme::HEADING)],
                    None => vec![Span::styled("Inbox", theme::HEADING)],
                };
                spans.push(Span::styled(format!("  {open} open"), theme::DETAIL));
                if self
                    .planner
                    .project(id)
                    .is_some_and(|p| p.archived_at.is_some())
                {
                    spans.push(Span::styled("  archived", theme::DETAIL));
                }
                Line::from(spans)
            }
            Heading::Doing => Line::from(Span::styled("In progress", theme::HEADING)),
            Heading::Overdue => Line::from(Span::styled("Overdue", theme::OVERDUE)),
            Heading::Missed => self.explained(
                Span::styled(
                    "Missed",
                    Style::new().fg(theme::WARN).add_modifier(Modifier::BOLD),
                ),
                "booked, not worked on; t books today, z lets go",
            ),
            Heading::LeftFromToday => self.explained(
                Span::styled("Left from today", theme::HEADING),
                "booked today, still open; t books tomorrow too",
            ),
            Heading::NeedsBooking => self.explained(
                Span::styled("Needs booking", theme::HEADING),
                "due, with less booked than left to do",
            ),
            Heading::Day(day) => {
                let mut spans = vec![Span::styled(
                    day_heading(day, self.planner.today()),
                    theme::HEADING,
                )];
                // Today and Tomorrow say which day they are too.
                if (day - self.planner.today()).num_days() <= 1 {
                    spans.push(Span::styled(
                        format!("  {}", day.format("%a %-d %b")),
                        theme::DETAIL,
                    ));
                }
                Line::from(spans)
            }
        }
    }

    /// `  [ ] title  jiary · 14:00–14:45 · due Fri · 1h/2h · every week ·
    /// 1/3`. The date views name the project. Under a day, a task says its
    /// slot that day; under Missed, what it missed; under Needs booking,
    /// what's left to book; elsewhere, its next booking.
    #[cfg(test)]
    fn task_line<'a>(&'a self, task: &'a Task, under: Option<Heading>) -> Line<'a> {
        let (mut left, right) = self.task_parts(task, under);
        if !right.is_empty() {
            left.push(Span::raw("  "));
            left.extend(right);
        }
        Line::from(left)
    }

    /// A task line's two halves: its mark and title, and what's said
    /// about it (` · ` between), for the list to set right-aligned.
    fn task_parts<'a>(
        &'a self,
        task: &'a Task,
        under: Option<Heading>,
    ) -> (Vec<Span<'a>>, Vec<Span<'a>>) {
        // A subtask hangs off its task.
        let indent = match task.parent_id {
            Some(_) => "  └ ",
            None => "  ",
        };
        let title_style = match task.status {
            _ if task.status.is_closed() => theme::CLOSED,
            Status::Doing => theme::VALUE,
            _ => Style::new(),
        };
        // Lists that mix projects name each task's (the date views, the
        // Overview).
        let by_day =
            (self.view.by_day() || self.view == View::Overview) && task.parent_id.is_none();
        let mut details: Vec<Span> = Vec::new();
        if by_day && let Some(project) = self.planner.project(task.project_id) {
            details.push(Span::styled(project.name.as_str(), theme::DETAIL));
        }
        match under {
            Some(Heading::Day(day)) => {
                let slots = self
                    .planner
                    .bookings_of(task.id)
                    .filter(|b| b.day == day)
                    .map(|b| fmt_booking(b.slot()))
                    .collect::<Vec<_>>();
                if !slots.is_empty() {
                    details.push(Span::styled(slots.join(", "), theme::NOTICE));
                }
            }
            Some(Heading::Missed) => {
                if let Some(last) = self.planner.missed(task).last() {
                    details.push(Span::styled(
                        format!("missed {}", fmt_day(last.day, self.planner.today())),
                        Style::new().fg(theme::WARN),
                    ));
                }
            }
            Some(Heading::NeedsBooking) => {
                let text = match self.planner.to_book(task) {
                    Some(0) | None => "nothing booked".to_string(),
                    Some(minutes) => format!("{} to book", quick_add::format_estimate(minutes)),
                };
                details.push(Span::styled(text, Style::new().fg(theme::WARN)));
            }
            _ => {
                let mut next = self
                    .planner
                    .bookings_of(task.id)
                    .filter(|b| b.day >= self.planner.today());
                if let Some(first) = next.next() {
                    let mut text = format!(
                        "on {} {}",
                        fmt_day(first.day, self.planner.today()),
                        fmt_booking(first.slot())
                    );
                    let more = next.count();
                    if more > 0 {
                        text.push_str(&format!(" +{more}"));
                    }
                    details.push(Span::styled(text, theme::DETAIL));
                }
            }
        }
        if let Some(day) = task.due {
            let now = Local::now().naive_local();
            let style = match day.cmp(&self.planner.today()) {
                _ if task.status.is_closed() => theme::DETAIL,
                _ if overdue(task, now) => Style::new().fg(theme::BAD),
                std::cmp::Ordering::Equal => Style::new().fg(theme::WARN),
                _ => theme::DETAIL,
            };
            let mut text = format!("due {}", fmt_day(day, self.planner.today()));
            if let Some(time) = task.due_time {
                text.push_str(&format!(" {}", time.format("%H:%M")));
            }
            details.push(Span::styled(text, style));
        }
        if let Some(time) = self.time_label(task) {
            details.push(Span::styled(time, theme::DETAIL));
        }
        if let Some(rule) = task.repeat {
            details.push(Span::styled(format!("every {rule}"), theme::DETAIL));
        }
        let subtasks = self
            .planner
            .tasks()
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
        let left = vec![
            Span::styled(indent, theme::BORDER),
            self.mark_span(task, theme::DETAIL),
            Span::styled(task.title.as_str(), title_style),
        ];
        let mut right = Vec::new();
        for (i, detail) in details.into_iter().enumerate() {
            if i > 0 {
                right.push(Span::styled(" · ", theme::DETAIL));
            }
            right.push(detail);
        }
        (left, right)
    }

    /// The list's row `index` as drawn `width` wide: a heading with a rule
    /// after it; a task with its details right-aligned, its title cut
    /// first when they don't both fit.
    fn list_row_line(&self, index: usize, width: usize) -> Line<'_> {
        let Some(row) = self.rows.get(index) else {
            return Line::default();
        };
        let under = self.rows[..index].iter().rev().find_map(|row| match row {
            Row::Heading(heading) => Some(*heading),
            Row::Task(_) => None,
        });
        let length = |spans: &[Span]| {
            spans
                .iter()
                .map(|s| s.content.chars().count())
                .sum::<usize>()
        };
        match row {
            Row::Heading(heading) => {
                let mut line = self.heading_line(*heading);
                let used = length(&line.spans);
                if used + 2 < width {
                    line.spans.push(Span::styled(
                        format!(" {}", "─".repeat(width - used - 1)),
                        theme::BORDER,
                    ));
                }
                line
            }
            Row::Task(id) => {
                let Some(task) = self.planner.task(*id) else {
                    return Line::default();
                };
                let (mut left, mut right) = self.task_parts(task, under);
                // The title (the last span on the left) keeps up to
                // `TITLE_KEPT` columns; the details give way from their end
                // first, then the title.
                let lead = length(&left[..left.len() - 1]);
                let title_len = left.last().map_or(0, |t| t.content.chars().count());
                let kept = title_len.min(TITLE_KEPT);
                let for_right = width.saturating_sub(lead + kept + 2);
                if length(&right) > for_right {
                    right = cut_spans(right, for_right);
                }
                let room = width.saturating_sub(length(&right) + 2);
                if let Some(title) = left.last_mut() {
                    let fit = room.saturating_sub(lead);
                    title.content = truncate(&title.content, fit).into();
                }
                let right_width = length(&right);
                let gap = width.saturating_sub(length(&left) + right_width);
                left.push(Span::raw(" ".repeat(gap.max(2))));
                left.extend(right);
                Line::from(left)
            }
        }
    }

    /// A column a day (the title says which week).
    /// The week, a column a day: the day at the top with its booked
    /// total, its tasks under it (a third of the column at most,
    /// scrolled to the selection), and the rest its timeline, where
    /// dragging books a slot.
    fn draw_week(&self, frame: &mut Frame, area: Rect) {
        let areas = Layout::horizontal([Constraint::Ratio(1, 7); 7]).split(area);
        let style = selected_style(self.focus == Pane::List);
        let monday = week_start(self.planner.today(), self.week_offset);
        // Every day gives its tasks the same room, the busiest's (a third
        // of the column at most), so the hours line up across the week.
        let busiest = self
            .columns
            .iter()
            .map(|c| c.len().saturating_sub(1))
            .max()
            .unwrap_or(0);
        let room = (busiest as u16).min(area.height / 3).max(1);
        for (day, (column, area)) in self.columns.iter().zip(areas.iter()).enumerate() {
            // One column of gap on the right.
            let area = Rect {
                width: area.width.saturating_sub(1),
                ..*area
            };
            let width = usize::from(area.width);
            let date = monday + chrono::Days::new(day as u64);
            let selected = (day == self.week_day).then_some(self.selected);
            let [head, list, _, timeline] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(room),
                Constraint::Length(1),
                Constraint::Fill(1),
            ])
            .areas(area);

            // The day, and what's booked on it.
            let mut heading = self.week_line(column[0], width);
            let booked: i64 = self.day_bookings(date).iter().map(|b| b.minutes).sum();
            let used = heading
                .spans
                .iter()
                .map(|s| s.content.chars().count())
                .sum::<usize>();
            if booked > 0 {
                let total = quick_add::format_estimate(booked);
                if used + total.len() < width {
                    heading
                        .spans
                        .push(Span::raw(" ".repeat(width - used - total.len())));
                    heading.spans.push(Span::styled(total, theme::DETAIL));
                }
            }
            if selected == Some(0) {
                heading = heading.style(style);
            }
            frame.render_widget(Paragraph::new(heading), head);

            // Its tasks, scrolled to keep the selected one in view.
            let height = usize::from(list.height).max(1);
            let first = match selected {
                Some(s) if s > 0 => (s - 1).saturating_sub(height - 1),
                _ => 0,
            };
            let lines = column
                .iter()
                .enumerate()
                .skip(1 + first)
                .take(height)
                .map(|(i, row)| {
                    let line = self.week_line(*row, width);
                    match Some(i) == selected {
                        true => line.style(style),
                        false => line,
                    }
                })
                .collect::<Vec<_>>();
            frame.render_widget(Paragraph::new(lines), list);
            let mut rows = vec![Some(0)];
            rows.extend((1 + first..column.len()).take(height).map(Some));
            let picked = Rect {
                height: head.height + list.height,
                ..head
            };
            self.hits.borrow_mut().week.push((picked, rows));

            // The rest: its timeline, no heading of its own (the day's is
            // it).
            self.draw_timeline(frame, date, timeline, false, false);
        }
    }

    /// The month: the weekdays' names across the top, then a box a day,
    /// a row a week. Each box is titled with its day (today's in the
    /// accent, other months' dimmed) and lists its tasks, `+N more` when
    /// they don't fit; the selected day's box is drawn heavy and scrolls
    /// to its selected task.
    fn draw_month(&self, frame: &mut Frame, area: Rect) {
        let (first, start, weeks) = month_grid(self.planner.today(), self.month_offset);
        let [names, grid] =
            Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(area);
        let columns = Layout::horizontal([Constraint::Ratio(1, 7); 7]).split(names);
        for (column, name) in columns
            .iter()
            .zip(["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"])
        {
            let line = Line::from(Span::styled(name, theme::DETAIL)).centered();
            frame.render_widget(Paragraph::new(line), *column);
        }
        let rows = Layout::vertical(vec![Constraint::Ratio(1, weeks as u32); weeks]).split(grid);
        let focused = self.focus == Pane::List;
        for (week, row) in rows.iter().enumerate() {
            let cells = Layout::horizontal([Constraint::Ratio(1, 7); 7]).split(*row);
            for (weekday, cell) in cells.iter().enumerate() {
                let index = week * 7 + weekday;
                let day = start + chrono::Days::new(index as u64);
                let column = self.columns.get(index).map_or(&[][..], Vec::as_slice);
                let selected = index == self.week_day;
                let title_style = match day {
                    _ if day == self.planner.today() => theme::TITLE,
                    _ if day.month() != first.month() => theme::BORDER,
                    _ => theme::HEADING,
                };
                let title = Line::from(Span::styled(format!(" {} ", day.day()), title_style));
                let block = match (selected, focused) {
                    (true, true) => Block::bordered()
                        .border_type(BorderType::Thick)
                        .border_style(theme::FOCUS),
                    (true, false) => Block::bordered()
                        .border_type(BorderType::Rounded)
                        .border_style(theme::VALUE),
                    (false, _) => Block::bordered()
                        .border_type(BorderType::Rounded)
                        .border_style(theme::BORDER),
                }
                .title(title);
                let inner = block.inner(*cell);
                frame.render_widget(block, *cell);
                // The tasks, the heading being the box's title.
                let tasks = column.len().saturating_sub(1);
                let height = usize::from(inner.height);
                let room = match tasks > height {
                    true => height.saturating_sub(1),
                    false => height,
                };
                let first_task = match selected {
                    true => self
                        .selected
                        .saturating_sub(1)
                        .saturating_sub(room.saturating_sub(1)),
                    false => 0,
                };
                let width = usize::from(inner.width);
                let style = selected_style(focused);
                let mut lines = Vec::new();
                let mut hit_rows = Vec::new();
                for (i, row) in column.iter().enumerate().skip(1 + first_task).take(room) {
                    let line = self.day_task_line(*row, width, true);
                    lines.push(match selected && i == self.selected {
                        true => line.style(style),
                        false => line,
                    });
                    hit_rows.push(Some(i));
                }
                let hidden = tasks.saturating_sub(first_task + room);
                if hidden > 0 {
                    lines.push(Line::from(Span::styled(
                        format!("+{hidden} more"),
                        theme::DETAIL,
                    )));
                }
                // The title row, then the lines, for the mouse.
                let mut rows = vec![None];
                rows.extend(hit_rows);
                self.hits.borrow_mut().week.push((*cell, rows));
                frame.render_widget(Paragraph::new(lines), inner);
            }
        }
    }

    /// The bookings on `day` of tasks the views show.
    fn day_bookings(&self, day: chrono::NaiveDate) -> Vec<&Booking> {
        self.planner
            .bookings()
            .iter()
            .filter(|b| b.day == day)
            .filter(|b| {
                self.planner
                    .task(b.task_id)
                    .is_some_and(|t| self.views().shown(t))
            })
            .collect()
    }

    /// `day`'s booked time as a column, top to bottom: a heading with the
    /// total, then the working day (the settings' hours) a row per half
    /// hour (per hour when `height` is short), the hour on its rows,
    /// filled where it's booked, the task's name where a booking starts;
    /// on today, now marked on its row (`▶`). Untimed bookings last, as a
    /// total. At most `height` lines, `width` wide.
    /// Drawn at `area`, recorded for the mouse, which drags out bookings
    /// on it.
    fn draw_timeline(
        &self,
        frame: &mut Frame,
        day: chrono::NaiveDate,
        area: Rect,
        worked: bool,
        heading: bool,
    ) {
        let (mut lines, mut rows) = self.timeline(
            day,
            usize::from(area.width),
            usize::from(area.height) + usize::from(!heading),
            worked,
        );
        // Without its heading (the week's day heads it instead).
        if !heading && !lines.is_empty() {
            lines.remove(0);
            rows.remove(0);
        }
        self.hits.borrow_mut().timelines.push((area, day, rows));
        frame.render_widget(Paragraph::new(lines), area);
    }

    /// The lines, and the time each stands for (none for the heading and
    /// the untimed line). With `worked`, a second lane beside the booked
    /// one: what was worked on, when (see `worked_spans`).
    pub(super) fn timeline(
        &self,
        day: chrono::NaiveDate,
        width: usize,
        height: usize,
        worked: bool,
    ) -> (Vec<Line<'_>>, super::mouse::TimelineRows) {
        // With two lanes, the booked one takes half after the hour.
        let lane = match worked {
            true => width.saturating_sub(3) / 2 + 3,
            false => width,
        };
        let worked_spans = match worked {
            true => self.worked_spans(day),
            false => Vec::new(),
        };
        let bookings = self.day_bookings(day);
        let total: i64 = bookings.iter().map(|b| b.minutes).sum();
        let untimed: i64 = bookings
            .iter()
            .filter(|b| b.start.is_none())
            .map(|b| b.minutes)
            .sum();
        // "Booked  3h30", or only the total where that doesn't fit.
        let amount = match total {
            0 => "nothing yet".to_string(),
            n => quick_add::format_estimate(n),
        };
        let heading = match lane >= "Booked  ".len() + amount.len() {
            true => vec![
                Span::styled("Booked", theme::HEADING),
                Span::styled(format!("  {amount}"), theme::DETAIL),
            ],
            false => vec![Span::styled(
                match total {
                    0 => "free".to_string(),
                    _ => amount,
                },
                theme::DETAIL,
            )],
        };
        let mut heading = heading;
        if worked {
            let used = heading
                .iter()
                .map(|s| s.content.chars().count())
                .sum::<usize>();
            let total: i64 = worked_spans
                .iter()
                .filter(|w| w.mark != '░' && w.mark != '!')
                .map(|w| w.to - w.from)
                .sum();
            heading.push(Span::raw(" ".repeat(lane.saturating_sub(used) + 1)));
            heading.push(Span::styled("Worked", theme::HEADING));
            heading.push(Span::styled(
                format!("  {}", quick_add::format_estimate(total)),
                theme::DETAIL,
            ));
        }
        let mut lines = vec![Line::from(heading)];
        let mut times = vec![None];
        // A slot being dragged out with the mouse, shaded as it goes.
        let dragged = self
            .booking_drag
            .filter(|(on, ..)| *on == day)
            .map(|(_, from, to)| (from, to));
        let start = i64::from(self.settings.day_start) * 60;
        let end = i64::from(self.settings.day_end) * 60;
        // The heading and the untimed line take a row each.
        let room = height.saturating_sub(1 + usize::from(untimed > 0)) as i64;
        let step = match room >= (end - start) / 30 {
            true => 30,
            false => 60,
        };
        let minutes = |t: chrono::NaiveTime| i64::from(t.hour() * 60 + t.minute());
        let spans = bookings
            .iter()
            .filter_map(|b| {
                let (from, _) = b.slot().span()?;
                let title = self
                    .planner
                    .task(b.task_id)
                    .map_or("", |t| t.title.as_str());
                Some((minutes(from), minutes(from) + b.minutes, title))
            })
            .collect::<Vec<_>>();
        let now = Local::now();
        let now = (day == now.date_naive()).then(|| minutes(now.time()));
        let mut row = start;
        while row < end && (lines.len() as i64) <= room {
            let next = row + step;
            let label = match row % 60 {
                0 => format!("{:02}", row / 60),
                _ => "  ".to_string(),
            };
            let here = now.is_some_and(|n| (row..next).contains(&n));
            let mut spans_out = vec![
                Span::styled(label, if here { theme::TITLE } else { theme::DETAIL }),
                Span::styled(if here { "▶" } else { " " }, theme::TITLE),
            ];
            let taken = spans.iter().find(|&&(a, b, _)| a < next && b > row);
            let drag = dragged.is_some_and(|(from, to)| from < next && to > row);
            match taken {
                _ if drag => spans_out.push(Span::styled(
                    "▒".repeat(width.saturating_sub(3)),
                    theme::NOTICE,
                )),
                Some(&(a, _, title)) => {
                    spans_out.push(Span::styled("█", theme::NOTICE));
                    // The name on the row it starts in (or the first one
                    // shown, when it starts before the day does).
                    if (row..next).contains(&a) || (a < start && row == start) {
                        let room = lane.saturating_sub(5);
                        spans_out.push(Span::styled(
                            format!(" {}", truncate(title, room)),
                            theme::VALUE,
                        ));
                    }
                }
                None => spans_out.push(Span::styled("·", theme::BORDER)),
            }
            if worked {
                let used = spans_out
                    .iter()
                    .map(|s| s.content.chars().count())
                    .sum::<usize>();
                spans_out.push(Span::raw(" ".repeat(lane.saturating_sub(used) + 1)));
                // One starting in the row first, so each stretch of work
                // shows where it begins; else what runs through it.
                let starting = worked_spans.iter().find(|w| (row..next).contains(&w.from));
                let through = || worked_spans.iter().find(|w| w.from < next && w.to > row);
                match starting.or_else(through) {
                    Some(w) => {
                        spans_out.push(Span::styled(w.mark.to_string(), w.style));
                        if (row..next).contains(&w.from) {
                            let room = width.saturating_sub(lane + 3);
                            spans_out.push(Span::styled(
                                format!(" {}", truncate(&w.name, room)),
                                theme::DETAIL,
                            ));
                        }
                    }
                    None => spans_out.push(Span::styled("·", theme::BORDER)),
                }
            }
            lines.push(Line::from(spans_out));
            times.push(Some((row, next)));
            row = next;
        }
        if untimed > 0 {
            lines.push(Line::from(Span::styled(
                format!("+{} untimed", quick_add::format_estimate(untimed)),
                theme::DETAIL,
            )));
            times.push(None);
        }
        (lines, times)
    }

    /// What was worked on `day`, as the worked lane shows it: work on a
    /// task booked that day solid, unplanned work shaded, breaks and
    /// meetings dotted, an interruption a mark; each named where it
    /// starts. Minutes from midnight, the running session's to now.
    fn worked_spans(&self, day: chrono::NaiveDate) -> Vec<WorkedSpan> {
        use janner_core::session::Detour;
        let minutes = |t: chrono::DateTime<Utc>| {
            let t = t.with_timezone(&Local).time();
            i64::from(t.hour() * 60 + t.minute())
        };
        let booked = self
            .day_bookings(day)
            .iter()
            .map(|b| b.task_id)
            .collect::<Vec<_>>();
        self.planner
            .sessions()
            .iter()
            .filter(|s| s.started_at.with_timezone(&Local).date_naive() == day)
            .map(|s| {
                let from = minutes(s.started_at);
                let to = minutes(s.ended_at.unwrap_or_else(Utc::now)).max(from + 1);
                let task = s.task_id.and_then(|id| self.planner.task(id));
                let planned = task.is_some_and(|t| {
                    booked.contains(&t.id) || t.parent_id.is_some_and(|p| booked.contains(&p))
                });
                let (mark, style) = match s.detour {
                    Some(Detour::Interruption) => ('!', Style::new().fg(theme::WARN)),
                    Some(_) => ('░', theme::DETAIL),
                    None if planned => ('█', theme::NOTICE),
                    None => ('▓', Style::new().fg(theme::WARN)),
                };
                WorkedSpan {
                    from,
                    to,
                    mark,
                    style,
                    name: self.planner.session_name(s),
                }
            })
            .collect()
    }

    /// A week column's line: the day (today's in the accent), or a task
    /// as `[ ] title`, cut to fit; a subtask indented, an overdue task's
    /// mark in red.
    fn week_line(&self, row: Row, width: usize) -> Line<'_> {
        self.day_task_line(row, width, false)
    }

    /// A day's line in the week or (`compact`, with a one-character mark
    /// for its narrow boxes) the month.
    fn day_task_line(&self, row: Row, width: usize, compact: bool) -> Line<'_> {
        match row {
            Row::Heading(Heading::Day(day)) => {
                let style = match day == self.planner.today() {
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
                let Some(task) = self.planner.task(id) else {
                    return Line::default();
                };
                let indent = if task.parent_id.is_some() { " " } else { "" };
                let late = task.parent_id.is_none() && overdue(task, Local::now().naive_local());
                let mark_style = match late {
                    true => Style::new().fg(theme::BAD),
                    false => theme::DETAIL,
                };
                let mark = match compact {
                    true => self.compact_mark(task, mark_style),
                    false => self.mark_span(task, mark_style),
                };
                let title_style = match task.status {
                    _ if task.status.is_closed() => theme::CLOSED,
                    Status::Doing => theme::VALUE,
                    _ => Style::new(),
                };
                let room = width.saturating_sub(indent.len() + mark.content.chars().count());
                Line::from(vec![
                    Span::raw(indent),
                    mark,
                    Span::styled(truncate(&task.title, room), title_style),
                ])
            }
        }
    }

    /// The lines a view puts before its rows: the Overview's summary;
    /// Today's, what needs attention (when something does) and how the
    /// day's going. Each with a blank line after.
    fn list_top_lines(&self) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        match self.view {
            View::Overview => {
                let line = match self.views().attention().summary() {
                    Some(summary) => Span::styled(summary, theme::VALUE),
                    None => Span::styled("Nothing needs a decision.", theme::NOTICE),
                };
                lines.push(Line::from(line));
            }
            View::Today => {
                if let Some(summary) = self.views().attention().short_summary() {
                    lines.push(Line::from(vec![
                        Span::styled("⚠ ", Style::new().fg(theme::WARN)),
                        Span::styled(summary, Style::new().fg(theme::WARN)),
                        Span::styled("  → 1", theme::DETAIL),
                    ]));
                }
                lines.push(Line::from(Span::styled(
                    self.day_summary(self.planner.today()),
                    theme::DETAIL,
                )));
            }
            _ => return lines,
        }
        lines.push(Line::default());
        lines
    }

    /// How `day` is going: `worked 3h10 of 4h30 booked · 1h05 unplanned ·
    /// 2 interruptions · focus 3.8`, the parts it has.
    pub(super) fn day_summary(&self, day: chrono::NaiveDate) -> String {
        let fmt = |minutes: i64| quick_add::format_estimate(minutes);
        let sessions = self
            .planner
            .sessions()
            .iter()
            .filter(|s| s.started_at.with_timezone(&Local).date_naive() == day)
            .collect::<Vec<_>>();
        let worked: i64 = sessions
            .iter()
            .filter(|s| s.is_work())
            .map(|s| s.duration(Utc::now()).num_minutes())
            .sum();
        let booked: i64 = self.day_bookings(day).iter().map(|b| b.minutes).sum();
        let booked_tasks = self
            .day_bookings(day)
            .iter()
            .map(|b| b.task_id)
            .collect::<Vec<_>>();
        let unplanned: i64 = sessions
            .iter()
            .filter(|s| s.task_id.is_some_and(|t| !booked_tasks.contains(&t)))
            .filter(|s| {
                // A subtask's work counts for its task's booking.
                s.task_id
                    .and_then(|t| self.planner.task(t))
                    .and_then(|t| t.parent_id)
                    .is_none_or(|p| !booked_tasks.contains(&p))
            })
            .map(|s| s.duration(Utc::now()).num_minutes())
            .sum();
        let interruptions = sessions
            .iter()
            .filter(|s| s.detour == Some(janner_core::session::Detour::Interruption))
            .count();
        let rated = sessions.iter().filter_map(|s| s.focus).collect::<Vec<_>>();
        let mut parts = vec![match booked {
            0 => format!("worked {}", fmt(worked)),
            _ => format!("worked {} of {} booked", fmt(worked), fmt(booked)),
        }];
        if unplanned > 0 {
            parts.push(format!("{} unplanned", fmt(unplanned)));
        }
        if interruptions > 0 {
            parts.push(plural(interruptions, "interruption"));
        }
        if !rated.is_empty() {
            let average = rated.iter().map(|&f| f64::from(f)).sum::<f64>() / rated.len() as f64;
            parts.push(format!("focus {average:.1}"));
        }
        parts.join(" · ")
    }

    /// A heading and, with hints on, what it means after it.
    fn explained(&self, heading: Span<'static>, meaning: &'static str) -> Line<'static> {
        let mut spans = vec![heading];
        if self.settings.hints {
            spans.push(Span::styled(format!("  {meaning}"), theme::DETAIL));
        }
        Line::from(spans)
    }

    /// What happened, the error, or (with hints on) the keys that fit.
    /// With hints off, only `?` is offered.
    pub(super) fn status_line(&self) -> Line<'_> {
        match &self.message {
            Some(Message::Error(e)) => Line::from(Span::styled(e.as_str(), theme::ERROR)),
            Some(Message::Notice(n)) => Line::from(Span::styled(n.as_str(), theme::NOTICE)),
            None if !self.settings.hints => match self.input.is_some() || self.overlay.is_some() {
                true => Line::default(),
                false => Line::from(Span::styled("? keys", theme::HINT)),
            },
            None => {
                let project = self.selected_project().is_some();
                let hints = match (&self.input, &self.overlay, self.focus) {
                    (Some(input), _, _) => match input.purpose {
                        Purpose::Add { .. }
                        | Purpose::Work
                        | Purpose::Capture
                        | Purpose::Edit(_) => {
                            "Enter saves · Esc cancels · p: on: due: est: every: @ · Tab completes"
                        }
                        Purpose::Rename(_) => {
                            "Enter saves · Esc cancels · @ sets its tasks' activity · Tab completes @"
                        }
                        Purpose::Note(_) => {
                            "Enter saves · Shift+Enter new line · Esc cancels · Ctrl+U clears"
                        }
                        Purpose::EditNote(_) => {
                            "Enter saves · Shift+Enter new line · Esc cancels · empty deletes it"
                        }
                        Purpose::Field(_, Field::Activity) => {
                            "Enter saves · Esc cancels · empty clears · Tab completes"
                        }
                        Purpose::Field(_, Field::Booked) => {
                            "Enter saves · Esc cancels · empty clears · a day, a time, a length, commas between"
                        }
                        Purpose::Field(_, Field::Due) => {
                            "Enter saves · Esc cancels · empty clears · a day, and a time if it has one"
                        }
                        Purpose::Field(..) => "Enter saves · Esc cancels · empty clears",
                    },
                    (None, Some(Overlay::Help), _) => "Any key closes the help.",
                    (None, Some(Overlay::Slot(_)), _) => {
                        "↑↓ pick · type to find a task or name a new one · Enter puts it there · Esc"
                    }
                    (None, Some(Overlay::Book(_)), _) => {
                        "Enter books it · Esc cancels · drag on its rows with the mouse"
                    }
                    (None, Some(Overlay::Projects(_)), _) => {
                        "↑↓ pick · Enter moves it · type a new name for a new project · Esc closes"
                    }
                    (None, Some(Overlay::Palette(_)), _) => {
                        "↑↓ pick · Tab completes · Enter runs · Esc closes"
                    }
                    (None, None, Pane::Sidebar) if project => {
                        "Enter its tasks · a add · e rename · z archive · d delete · u undo · ? help"
                    }
                    (None, None, Pane::Sidebar) => {
                        "j k pick · Enter its tasks · a add · u undo · / commands · ? help · q quit"
                    }
                    (None, None, Pane::Details) => {
                        "j k pick · e edit · n note · Ctrl+D Ctrl+U scroll · x done · w work · Esc list · ? help"
                    }
                    (None, None, Pane::List) if project => {
                        "a add · e rename · z archive · d delete · u undo · / commands · ? help"
                    }
                    (None, None, Pane::List) => match self.selected_row() {
                        Some(Row::Task(_)) => {
                            "w work · o book · a add · e edit · n note · x done · d delete · ? help"
                        }
                        _ => "W work on something new · a add · u undo · / commands · ? help",
                    },
                };
                let hints = match (&self.input, &self.overlay, self.focus_shown()) {
                    (None, None, true) => {
                        "n note · i b m step away · r back · s stop · x done · { } start · Esc leave"
                    }
                    _ => hints,
                };
                let week = match (self.view, &self.input, &self.overlay, self.focus) {
                    _ if self.focus_shown() => "",
                    (View::Week, None, None, Pane::List) => "h l day · [ ] week · ",
                    (View::Month, None, None, Pane::List) => "h l day · j k move · [ ] month · ",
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
        let [strip, body, _] = chrome(area);
        if let Some(input) = self.palette_input(body) {
            let (_, _, input_area, _) = palette_layout(body, input.height());
            let (x, y) = input.cursor_in(input_area);
            return Some(Position::new(x, y));
        }
        if let Some((x, y)) = self
            .project_picker_cursor(body)
            .or_else(|| self.slot_picker_cursor(body))
        {
            return Some(Position::new(x, y));
        }
        let input = self.input.as_ref()?;
        let above = Rect {
            height: strip.height + body.height,
            ..strip
        };
        let (_, text, _, wrapped) = input_layout(above, input);
        let (x, y) = wrapped.cursor_in(text);
        Some(Position::new(x, y))
    }
}

/// `1 bad · 2 poor · 3 ok · 4 good · 5 great`.
pub(super) fn focus_choices() -> String {
    FOCUS
        .iter()
        .enumerate()
        .map(|(i, word)| format!("{} {word}", i + 1))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A section's heading in the details: its name, a count, and a rule to
/// `width`.
fn section(name: &'static str, count: &str, width: usize) -> Line<'static> {
    let used = name.chars().count() + count.chars().count() + 3;
    Line::from(vec![
        Span::styled(name, theme::HEADING),
        Span::styled(
            match count.is_empty() {
                true => String::new(),
                false => format!("  {count}"),
            },
            theme::DETAIL,
        ),
        Span::styled(
            format!(" {}", "─".repeat(width.saturating_sub(used))),
            theme::BORDER,
        ),
    ])
}

/// How much of a title the list keeps before a task's details are cut.
const TITLE_KEPT: usize = 20;

/// `spans` cut to `width` columns, `…` at the cut.
fn cut_spans(spans: Vec<Span<'_>>, width: usize) -> Vec<Span<'_>> {
    let mut out = Vec::new();
    let mut used = 0;
    for span in spans {
        let len = span.content.chars().count();
        if used + len <= width {
            used += len;
            out.push(span);
            continue;
        }
        let rest = width.saturating_sub(used);
        if rest > 0 {
            out.push(Span::styled(truncate(&span.content, rest), span.style));
        }
        break;
    }
    out
}

/// A booking as a task line shows it: `14:00–14:45`, or its length when
/// it has no time (`30m`).
fn fmt_booking(slot: Slot) -> String {
    match slot.span() {
        Some((start, end)) => format!("{}–{}", start.format("%H:%M"), end.format("%H:%M")),
        None => quick_add::format_estimate(slot.minutes),
    }
}

/// A task's status as `[ ] `, `[~] ` (in progress), `[x] ` or `[-] `.
fn mark(task: &Task) -> &'static str {
    match task.status {
        Status::Todo => "[ ] ",
        Status::Doing => "[~] ",
        Status::Done => "[x] ",
        Status::Dropped => "[-] ",
    }
}
