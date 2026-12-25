//! Drawing: the sidebar, the list (or the week) and the details, the
//! input line and the status line under them, and the help or palette
//! over it all. Reads only what `reload` and `rebuild` left in `App`.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph};

use std::time::Instant;

use chrono::{Datelike, Local, Timelike};

use crate::theme;
use janner_core::booking::{DAY_MINUTES, is_night};
use janner_core::dailies;
use janner_core::pomodoro::Phase;
use janner_core::quick_add;
use janner_core::session::{FOCUS, Session, fmt_clock};
use janner_core::task::{Booking, Note, NoteOn, Status, Task};

use super::help::draw_help;
use super::markdown::Tick;
use super::modal::{
    self, PALETTE_HEIGHT, SEARCH_HEIGHT, SEARCH_WIDTH, WrappedInput, modal_inner_width,
    modal_inner_width_at, palette_layout, picker_layout,
};
use super::mouse::Hits;
use super::palette::draw_palette;
use super::text::{plural, truncate, wrap_text};
use super::{App, Input, Message, Overlay, Pane};
use janner_core::days::day_heading;
use janner_core::describe::{self, Tone, WorkKind};
use janner_core::details::{self, Field, Item, PageField};
use janner_core::settings::Settings;
use janner_core::shown::Shown;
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
/// down; wide enough for a long line, up to `INPUT_MAX_ROWS` of it. A
/// note or a description shows under its text as it will show, as in the
/// desktop app. Shared by `draw` and `cursor_position`.
struct InputLayout {
    modal: Rect,
    text: Rect,
    /// Where the preview goes, under its heading, and its lines.
    preview: Option<(Rect, Vec<Line<'static>>)>,
    hint: Rect,
    /// The text wrapped to fit.
    wrapped: WrappedInput,
}

fn input_layout(area: Rect, input: &Input) -> InputLayout {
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
    // A note's preview, from the text's width, as tall as a share of the
    // screen and what's left below the box, cut with `…` when it's longer.
    let room = room.saturating_sub(wrapped.height());
    let share = (area.height * NOTE_PREVIEW_PERCENT / 100).max(1);
    let preview =
        (input.purpose.multiline() && !input.text.trim().is_empty() && room >= 3).then(|| {
            let mut lines = super::markdown::lines(&input.text, usize::from(text_width));
            let rows = usize::from(share.min(room - 2));
            if lines.len() > rows {
                lines.truncate(rows - 1);
                lines.push(Line::from(Span::styled("…", theme::DETAIL)));
            }
            lines
        });
    let preview_height = preview.as_ref().map_or(0, |lines| lines.len() as u16);
    // The text, a gap, the preview's heading and the preview if there's
    // one, a gap, the hint, inside the border.
    let extra = match preview_height {
        0 => 0,
        rows => rows + 2,
    };
    let height = (wrapped.height() + 4 + extra).min(area.height);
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
    let [text, _, heading, shown, hint] = Layout::vertical([
        Constraint::Length(wrapped.height()),
        Constraint::Length(1),
        Constraint::Length(extra.min(1)),
        Constraint::Length(preview_height + extra.min(1)),
        Constraint::Length(1),
    ])
    .areas(inner);
    InputLayout {
        modal,
        text,
        preview: preview.map(|lines| {
            let area = Rect {
                y: heading.y,
                height: heading.height + shown.height,
                ..heading
            };
            (area, lines)
        }),
        hint,
        wrapped,
    }
}

/// How much of the screen a note's preview takes at most, in percent:
/// the desktop's share.
const NOTE_PREVIEW_PERCENT: u16 = 30;

/// A line of the details: the item it stands for, and the task box on
/// it (a description's, a note's), if any.
pub(super) type DetailRow<'a> = (Line<'a>, Option<Item>, Option<Tick>);

/// How tall the input box's text gets before it scrolls.
const INPUT_MAX_ROWS: u16 = 6;
/// As tall for a note, which can run to paragraphs.
const NOTE_MAX_ROWS: u16 = 14;

/// The hours a day's timeline shows at once, at most: it opens on now,
/// or the morning, and runs on to midnight.
const TIMELINE_HOURS: u16 = 12;
/// How wide a day's timeline is, centred under its tasks.
const TIMELINE_WIDTH: u16 = 40;

/// A stretch of the worked strip (see `App::worked_spans`).
struct WorkedSpan {
    from: i64,
    to: i64,
    mark: char,
    style: Style,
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
pub(super) fn selected_style(focused: bool) -> Style {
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
        // With no row picked in a project, an area, the week or the month,
        // its title is what's picked: marked as a picked row is.
        let titled = matches!(
            self.cursor.view,
            View::Project(Some(_)) | View::Area(_) | View::Week | View::Month
        );
        let focused = self.focus == Pane::List;
        let mut title = self.list_title();
        if titled && focused && self.cursor.unselected() {
            // On the spans: pane_block sets the line's own style.
            for span in &mut title.spans {
                span.style = span.style.patch(theme::SELECTED);
            }
        }
        let block = pane_block(title, focused);
        let inner = block.inner(list);
        frame.render_widget(block, list);
        self.hits.borrow_mut().list = inner;
        match self.cursor.view {
            View::Week => self.draw_week(frame, inner),
            View::Month => self.draw_month(frame, inner),
            _ if self.cursor.is_board() => self.draw_board(frame, inner),
            _ => self.draw_list(frame, inner),
        }
        match details {
            // The week's or the month's selected day (its heading picked
            // in the list), to book on (not focusable); from the sidebar,
            // the summary and the tasks day by day (core's `shown`).
            Some(area) if self.shown() == Shown::Day => {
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
                let InputLayout {
                    modal,
                    text,
                    preview,
                    hint,
                    wrapped,
                } = input_layout(above, input);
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
                if let Some((area, lines)) = preview {
                    let mut lines = lines;
                    // A rule under its heading sets it apart, as the
                    // desktop's frame does.
                    let heading = "As it will show ";
                    let rule = usize::from(area.width).saturating_sub(heading.chars().count());
                    lines.insert(
                        0,
                        Line::from(vec![
                            Span::styled(heading, theme::DETAIL),
                            Span::styled("─".repeat(rule), theme::BORDER),
                        ]),
                    );
                    frame.render_widget(Paragraph::new(lines), area);
                }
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
            Some(Overlay::Search(form)) => {
                if let Some(input) = self.palette_input(body) {
                    self.draw_search(frame, body, form, &input);
                }
            }
            Some(Overlay::Projects(picker)) => self.draw_project_picker(frame, body, picker),
            Some(Overlay::Book(booker)) => self.draw_booker(frame, body, booker),
            Some(Overlay::Slot(picker)) => self.draw_slot_picker(frame, body, picker),
            None => {}
        }
    }

    /// What runs, as `● 00:42:07  write the release notes · janner ·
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
            Span::styled(
                fmt_clock(running.duration(self.planner.now())),
                theme::TITLE,
            ),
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
        // The pomodoro's time; green once a break's earned, yellow once
        // it's over.
        if let Some(phase) = self
            .planner
            .pomodoro(&self.settings.pomodoro, self.planner.now())
        {
            let style = match phase {
                Phase::Earned { .. } => Style::new().fg(Color::Green).add_modifier(Modifier::BOLD),
                Phase::Rested { .. } => Style::new().fg(theme::WARN).add_modifier(Modifier::BOLD),
                _ => theme::NOTICE,
            };
            // A bar of eight that fills as it goes, the time, what it is.
            let filled = (phase.progress(&self.settings.pomodoro) * 8.).round() as usize;
            spans.push(Span::styled(format!("  {}", "▰".repeat(filled)), style));
            spans.push(Span::styled("▱".repeat(8 - filled.min(8)), theme::DETAIL));
            spans.push(Span::styled(format!(" {}", phase.time()), style));
            spans.push(Span::styled(
                format!(" {}", phase.word()),
                match phase.due() {
                    true => style,
                    false => theme::DETAIL,
                },
            ));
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

    /// The list's title: the view, with which week for the week.
    fn list_title(&self) -> Line<'_> {
        let mut spans = vec![
            Span::raw(" "),
            Span::raw(self.planner.view_name(self.cursor.view)),
        ];
        if self.cursor.view == View::Week {
            let monday = week_start(self.planner.today(), self.cursor.week_offset);
            let sunday = monday + chrono::Days::new(6);
            let relative = match self.cursor.week_offset {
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
        if self.cursor.view == View::Month {
            let (first, _, _) = month_grid(self.planner.today(), self.cursor.month_offset);
            let relative = match self.cursor.month_offset {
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
        // The day views and the Overview, narrowed to an area, say so.
        if self.cursor.view.follows_focus()
            && let Some(area) = self.planner.area(self.cursor.focus)
        {
            spans.push(Span::raw(format!(" · {}", area.name)));
        }
        if self.cursor.view == View::Dailies {
            let day = self.cursor.daily_day(&self.planner);
            spans.push(Span::raw(format!(
                " · {} · {}",
                day.format("%a %-d %b"),
                daily_when(self.cursor.daily_offset)
            )));
        }
        if let View::Project(id) = self.cursor.view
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
        for (index, entry) in self.cursor.sidebar.iter().enumerate() {
            // Gaps after the Dailies, the Inbox and Month.
            if matches!(entry.view, View::Overview | View::Today | View::Projects) && index > 0 {
                lines.push(Line::default());
                entries.push(None);
            }
            entries.push(Some(index));
            // The view the list shows: an accent bar on its left and its
            // name in the accent, whichever pane is focused; filled too
            // when the sidebar is.
            let current = entry.view == self.cursor.view;
            // Under Projects: areas, their projects a step further in, then
            // the projects in none.
            let in_area = match entry.view {
                View::Project(id) => self
                    .planner
                    .project(id)
                    .is_some_and(|p| p.area_id.is_some()),
                _ => false,
            };
            let (indent, style) = match entry.view {
                View::Project(Some(_)) if in_area => ("    ", Style::new()),
                View::Project(Some(_)) => ("  ", Style::new()),
                View::Area(_) => ("  ", theme::HEADING),
                _ => ("", theme::HEADING),
            };
            // The area in focus says so.
            let focus = match entry.view {
                View::Area(id) if self.cursor.focus == Some(id) => " ◉",
                _ => "",
            };
            let (marker, style, count_style) = match current {
                true => ("▌", theme::TITLE, theme::NOTICE),
                false => (" ", style, theme::DETAIL),
            };
            let count = match entry.open {
                0 => String::new(),
                n => format!(" {n}"),
            };
            let room = width.saturating_sub(1 + indent.len() + count.len() + focus.chars().count());
            let name = format!(
                "{}{focus}",
                truncate(self.planner.view_name(entry.view), room)
            );
            let gap = width.saturating_sub(1 + indent.len() + name.chars().count() + count.len());
            // A project's dot, where its indent ends: the names stay put.
            let lead = match entry.view {
                View::Project(Some(id)) => vec![
                    Span::raw(&indent[..indent.len() - 2]),
                    project_dot(self.planner.project(Some(id)).and_then(|p| p.color)),
                ],
                _ => vec![Span::raw(indent)],
            };
            let mut spans = vec![Span::styled(marker, theme::TITLE)];
            spans.extend(lead);
            let line = Line::from(
                [
                    spans,
                    vec![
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
                    ],
                ]
                .concat(),
            );
            lines.push(match (current, focused) {
                (true, true) => line.style(theme::SELECTED),
                (true, false) => line.style(theme::CURRENT),
                (false, _) => line,
            });
        }
        // Scrolled just enough to keep the selection in view (the gaps
        // count as rows).
        let index = self.sidebar_index();
        let gap = self.cursor.sidebar[1..=index.max(1).min(self.cursor.sidebar.len() - 1)]
            .iter()
            .filter(|e| matches!(e.view, View::Overview | View::Today | View::Projects))
            .count();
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
        let timeline_day = match self.cursor.view {
            View::Today => Some(self.planner.today()),
            View::Tomorrow => Some(self.planner.today() + chrono::Days::new(1)),
            _ => None,
        }
        .filter(|_| !self.planner.tasks().is_empty());
        let (area, timeline) = match timeline_day {
            Some(day) => {
                // Half a day in sight; it opens on now (`timeline_opens`).
                let hours = TIMELINE_HOURS;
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
            // Centred, as wide as it reads well; Today's with the worked
            // strip beside its bookings.
            let width = TIMELINE_WIDTH.min(below.width);
            let below = Rect {
                x: below.x + (below.width - width) / 2,
                width,
                ..below
            };
            let opens = self.views().timeline_opens(&[day], 30);
            self.draw_timeline(frame, day, below, true, true, opens);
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
        for (i, row) in self.cursor.rows.iter().enumerate() {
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
            .position(|(row, _)| row.is_some() && *row == self.cursor.selected())
            .unwrap_or(0);
        let first = at.saturating_sub(height - 1);
        let style = selected_style(self.focus == Pane::List);
        let mut rows = Vec::new();
        let mut lines = Vec::new();
        for (row, line) in drawn.into_iter().skip(first).take(height) {
            rows.push(row);
            lines.push(match row.is_some() && row == self.cursor.selected() {
                true => line.style(style),
                false => line,
            });
        }
        // So the mouse finds them; only the hint below them wraps.
        self.hits.borrow_mut().list_rows = rows;
        if timeline.is_some() {
            return frame.render_widget(Paragraph::new(lines), area);
        }
        // Empty: core's words for it (the same as the desktop app's).
        let first_run = self.planner.tasks().is_empty() && self.cursor.view != View::Dailies;
        let empty = self.cursor.list_is_empty() && self.cursor.view != View::Overview;
        if !(empty || first_run) {
            return frame.render_widget(Paragraph::new(lines), area);
        }
        lines.push(Line::from(Span::styled(
            describe::empty_list(
                &self.planner,
                self.cursor.view,
                self.cursor.show_closed,
                self.settings.hints,
            ),
            theme::NONE,
        )));
        frame.render_widget(Paragraph::new(lines).wrap(Default::default()), area);
    }

    fn selected_day(&self) -> chrono::NaiveDate {
        self.cursor.selected_day(&self.planner)
    }

    /// The details as the selected day: how many tasks, then its timeline
    /// down the pane (two lanes on today), where dragging books a slot.
    fn draw_day(&self, frame: &mut Frame, area: Rect) {
        let day = self.selected_day();
        let title = format!(" {} ", day_heading(day, self.planner.today()));
        let block = pane_block(Line::from(title), false);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let column = self
            .cursor
            .columns
            .get(self.cursor.week_day)
            .cloned()
            .unwrap_or_default();
        let tasks = column.len().saturating_sub(1);
        // Its tasks under its schedule, booked or only due: a third of the
        // pane at most, the heading's line and one a task.
        let room = match tasks {
            0 => 0,
            n => (n as u16 + 2).min(inner.height / 3),
        };
        let [about, _, timeline, list] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(room),
        ])
        .areas(inner);
        let line = match tasks {
            0 => "nothing on it".to_string(),
            n => plural(n, "task"),
        };
        frame.render_widget(Paragraph::new(Span::styled(line, theme::DETAIL)), about);
        let opens = self.views().timeline_opens(&[day], 30);
        self.draw_timeline(frame, day, timeline, true, true, opens);
        if room > 0 {
            let width = usize::from(list.width);
            let mut lines = vec![Line::default(), section("Tasks", &tasks.to_string(), width)];
            let style = selected_style(self.focus == Pane::List);
            lines.extend(column.iter().enumerate().skip(1).map(|(i, _)| {
                let line = self.day_task_line(&column, i, width, false);
                match Some(i) == self.cursor.selected() {
                    true => line.style(style),
                    false => line,
                }
            }));
            frame.render_widget(Paragraph::new(lines), list);
        }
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
        // What they show is core's answer (janner_core::shown).
        let said_lines = |said: Vec<janner_core::describe::Said>| {
            said.into_iter()
                .enumerate()
                .map(|(i, said)| {
                    let style = match i {
                        0 => theme::TITLE,
                        _ => tone_style(said.tone),
                    };
                    Line::from(Span::styled(said.text, style))
                })
                .collect::<Vec<_>>()
        };
        let shown = self.shown();
        let rows = match shown {
            Shown::Section(id) => {
                let lines = said_lines(self.planner.section_details(id));
                return frame.render_widget(Paragraph::new(lines), inner);
            }
            Shown::Daily(id) => {
                let day = self.cursor.daily_day(&self.planner);
                let lines = said_lines(self.planner.daily_details(id, day));
                return frame.render_widget(Paragraph::new(lines), inner);
            }
            Shown::Page(on) => self.scope_details(on, width),
            Shown::Task(id) if let Some(task) = self.planner.task(id) => {
                self.task_details(task, width)
            }
            Shown::Task(_) | Shown::Day | Shown::Summary => {
                return frame.render_widget(Paragraph::new(self.view_summary(width)), inner);
            }
        };
        // The selected item highlighted while the pane is focused.
        let selected = self.selected_item().filter(|_| focused);
        let height = usize::from(inner.height).max(1);
        self.detail_height.set(height);
        // Scrolled to the selected item when it (or the task) changes;
        // otherwise where Ctrl+D and Ctrl+U left it.
        let seen = Some((shown, selected.map(|_| self.detail_item)));
        let mut first = self.detail_scroll.get();
        if self.detail_seen.get() != seen {
            if self.detail_seen.get().map(|(was, _)| was) != Some(shown) {
                first = 0;
            }
            let on = |(_, item, _): &DetailRow| item.is_some() && *item == selected;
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
        hits.detail_rows = rows.iter().skip(first).map(|(_, item, _)| *item).collect();
        hits.detail_ticks = rows
            .iter()
            .skip(first)
            .map(|(_, item, tick)| item.zip(tick.clone()))
            .collect();
        drop(hits);
        let lines = rows
            .into_iter()
            .map(|(line, item, _)| match item.is_some() && item == selected {
                true => line.style(theme::SELECTED),
                false => line,
            })
            .collect::<Vec<_>>();
        frame.render_widget(Paragraph::new(lines).scroll((first as u16, 0)), inner);
    }

    /// The selected task, all of it, as lines: each with the item it
    /// stands for (a field, a note), to pick and open, and the task box
    /// on it, if any, to tick.
    pub(super) fn task_details<'a>(&'a self, task: &'a Task, width: usize) -> Vec<DetailRow<'a>> {
        let plain = |rows: Vec<(Line<'a>, Option<Item>)>| {
            rows.into_iter().map(|(line, item)| (line, item, None))
        };
        let mut lines = plain(self.detail_title(task, width)).collect::<Vec<_>>();
        lines.extend(self.detail_description(task.description.as_deref(), width));
        lines.extend(plain(self.detail_fields(task, width)));
        lines.extend(plain(self.detail_subtasks(task, width)));
        lines.extend(plain(self.detail_bookings(task, width)));
        lines.extend(plain(self.detail_sessions(task, width)));
        let notes = self.planner.task_notes(task.id).collect::<Vec<_>>();
        lines.extend(self.detail_notes(notes, width));
        lines
    }

    /// A project's or an area's page, as a task's details are laid out
    /// (janner_core::page): its name and status, its description, its
    /// fields and facts, its notes. Its name and each field are items, as
    /// a task's (`e` opens the one picked); `D` and `n` write the rest.
    pub(super) fn scope_details(&self, on: NoteOn, width: usize) -> Vec<DetailRow<'_>> {
        let Some(page) = self.planner.page(on) else {
            return Vec::new();
        };
        let line = Some(Item::Page(PageField::Name));
        let mut lines = wrap_text(&page.title, width)
            .into_iter()
            .map(|row| {
                let title = Line::from(Span::styled(row.trim_end().to_string(), theme::TITLE));
                (title, line, None)
            })
            .collect::<Vec<DetailRow>>();
        lines.push((
            Line::from(Span::styled(page.status.text, tone_style(page.status.tone))),
            None,
            None,
        ));
        lines.push((Line::default(), None, None));
        let description = match self.planner.description_of(on) {
            text if text.is_empty() => None,
            text => Some(text),
        };
        lines.extend(self.detail_description(description.as_deref(), width));
        // Its fields as a task's: unset ones only while the pane has the
        // keys, to set; then the facts.
        let row = |name: &str, value: Span<'static>| {
            Line::from(vec![
                Span::styled(format!("{name:<10}"), theme::DETAIL),
                value,
            ])
        };
        for (field, value) in page.fields {
            let value = match value {
                Some(said) => Span::styled(said.text, tone_style(said.tone)),
                None if self.focus == Pane::Details => Span::styled("—", theme::NONE),
                None => continue,
            };
            lines.push((row(field.name(), value), Some(Item::Page(field)), None));
        }
        for (name, value) in page.facts {
            lines.push((row(name, Span::raw(value)), None, None));
        }
        let notes = self.planner.notes_on(on).collect::<Vec<_>>();
        lines.extend(self.detail_notes(notes, width));
        lines
    }

    /// The title, wrapped (the title field), and whose subtask it is and
    /// its status.
    fn detail_title<'a>(&self, task: &'a Task, width: usize) -> Vec<(Line<'a>, Option<Item>)> {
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
        // Its status; a subtask's task is a field (`parent`).
        lines.push((
            Line::from(Span::styled(task.status.label(), theme::DETAIL)),
            None,
        ));
        lines.push((Line::default(), None));
        lines
    }

    /// Its description, its Markdown drawn as the desktop app draws it
    /// (markdown.rs), under the title; with none yet, a quiet line to add
    /// one.
    fn detail_description<'a>(&self, text: Option<&str>, width: usize) -> Vec<DetailRow<'a>> {
        let item = Some(Item::Description);
        let Some(text) = text else {
            let add = match self.settings.hints {
                true => "Add a description (D)",
                false => "Add a description",
            };
            return vec![
                (Line::from(Span::styled(add, theme::NONE)), item, None),
                (Line::default(), None, None),
            ];
        };
        let mut lines = super::markdown::rows(text, width)
            .into_iter()
            .map(|(line, tick)| (line, item, tick))
            .collect::<Vec<_>>();
        lines.push((Line::default(), None, None));
        lines
    }

    /// The fields (unfocused, only what's set; focused, every one, to
    /// edit), then the time on it and when it was added and done.
    fn detail_fields<'a>(&self, task: &Task, width: usize) -> Vec<(Line<'a>, Option<Item>)> {
        // A value too long for the pane wraps under itself.
        let rows = |name: &'static str, value: Option<String>| {
            let Some(value) = value else {
                return vec![Line::from(vec![
                    Span::styled(format!("{name:<10}"), theme::DETAIL),
                    Span::styled("—", theme::NONE),
                ])];
            };
            wrap_text(&value, width.saturating_sub(10).max(10))
                .into_iter()
                .enumerate()
                .map(|(i, part)| {
                    let label = if i == 0 { name } else { "" };
                    Line::from(vec![
                        Span::styled(format!("{label:<10}"), theme::DETAIL),
                        Span::raw(part.trim_end().to_string()),
                    ])
                })
                .collect::<Vec<_>>()
        };
        let mut lines = Vec::new();
        for field in details::fields(task) {
            if field == Field::Title {
                continue;
            }
            let value = self.planner.field_value(task, field);
            if value.is_none() && self.focus != Pane::Details {
                continue;
            }
            for line in rows(field.name(), value) {
                lines.push((line, Some(Item::Field(field))));
            }
        }
        for (name, value) in self.planner.task_facts(task) {
            lines.extend(rows(name, Some(value)).into_iter().map(|line| (line, None)));
        }
        lines
    }

    /// Its subtasks, how many done.
    fn detail_subtasks<'a>(&self, task: &Task, width: usize) -> Vec<(Line<'a>, Option<Item>)> {
        let subtasks = self
            .planner
            .tasks()
            .iter()
            .filter(|t| t.parent_id == Some(task.id))
            .collect::<Vec<_>>();
        if subtasks.is_empty() {
            return Vec::new();
        }
        let done = subtasks.iter().filter(|t| t.status.is_closed()).count();
        let count = format!("{done}/{}", subtasks.len());
        let mut lines = vec![
            (Line::default(), None),
            (section("Subtasks", &count, width), None),
        ];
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
        lines
    }

    /// Every booking, newest first, with how it went.
    fn detail_bookings<'a>(&self, task: &Task, width: usize) -> Vec<(Line<'a>, Option<Item>)> {
        let bookings = self.planner.bookings_of(task.id).collect::<Vec<_>>();
        if bookings.is_empty() {
            return Vec::new();
        }
        let count = bookings.len().to_string();
        let mut lines = vec![
            (Line::default(), None),
            (section("Bookings", &count, width), None),
        ];
        for booking in bookings.iter().rev() {
            let outcome = self.planner.booking_outcome(task.id, booking);
            let (how, style) = (outcome.text, tone_style(outcome.tone));
            let when = describe::fmt_booked(booking.slot(), self.planner.today());
            lines.push((
                Line::from(vec![
                    Span::styled(format!("{when}  "), theme::DETAIL),
                    Span::styled(how, style),
                ]),
                None,
            ));
        }
        lines
    }

    /// Its sessions, newest first, a heading a day.
    fn detail_sessions<'a>(&'a self, task: &Task, width: usize) -> Vec<(Line<'a>, Option<Item>)> {
        // Its subtasks' too, each saying which: they're in its time spent.
        let sessions = self.planner.task_sessions(task.id);
        if sessions.is_empty() {
            return Vec::new();
        }
        let count = sessions.len().to_string();
        let mut lines = vec![
            (Line::default(), None),
            (section("Sessions", &count, width), None),
        ];
        let mut day = None;
        for session in sessions {
            let on = session.started_at.with_timezone(&Local).date_naive();
            if day != Some(on) {
                day = Some(on);
                lines.push((self.day_line(on), None));
            }
            let mut line = self.session_line(session);
            if let Some(subtask) = self.planner.session_subtask(session, task.id) {
                let room = width.saturating_sub(line.width() + 4);
                line.spans.push(Span::styled(
                    format!("  └ {}", truncate(subtask, room)),
                    theme::DETAIL,
                ));
            }
            lines.push((line, None));
        }
        lines
    }

    /// Notes last, a heading a day, each note under the time it was
    /// written, its Markdown drawn beside it (markdown.rs).
    fn detail_notes<'a>(&'a self, notes: Vec<&Note>, width: usize) -> Vec<DetailRow<'a>> {
        let count = match notes.len() {
            0 => String::new(),
            n => n.to_string(),
        };
        let mut lines = vec![
            (Line::default(), None, None),
            (section("Notes", &count, width), None, None),
        ];
        if notes.is_empty() {
            let text = match self.settings.hints {
                true => "None yet: n writes one.",
                false => "None yet.",
            };
            lines.push((Line::from(Span::styled(text, theme::NONE)), None, None));
        }
        let mut day = None;
        for note in notes {
            let written = note.created_at.with_timezone(&Local);
            if day != Some(written.date_naive()) {
                day = Some(written.date_naive());
                lines.push((self.day_line(written.date_naive()), None, None));
            }
            let item = Some(Item::Note(note.id));
            let time = written.format("%H:%M  ").to_string();
            let indent = " ".repeat(time.len());
            let rows = super::markdown::rows(&note.text, width.saturating_sub(time.len()));
            for (i, (row, tick)) in rows.into_iter().enumerate() {
                let lead = match i {
                    0 => Span::styled(time.clone(), theme::DETAIL),
                    _ => Span::raw(indent.clone()),
                };
                let mut spans = vec![lead];
                spans.extend(row.spans);
                let tick = tick.map(|t| t.shifted(time.len()));
                lines.push((Line::from(spans), item, tick));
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
                quick_add::format_estimate(session.duration(self.planner.now()).num_minutes())
            )),
        ];
        if let Some(focus) = session.focus {
            spans.push(Span::styled(format!("  F{focus}"), theme::DETAIL));
        }
        Line::from(spans)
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
    pub(super) fn mark_span(&self, task: &Task, style: Style) -> Span<'static> {
        match self
            .planner
            .running()
            .is_some_and(|s| s.task_id == Some(task.id))
        {
            true => Span::styled("[●] ", theme::TITLE),
            false => Span::styled(mark(task), style),
        }
    }

    /// What the view lists, in a few words (see core's `Views::summary`);
    /// Today's day line after a blank one.
    fn view_summary(&self, width: usize) -> Vec<Line<'_>> {
        let rows = match self.cursor.view {
            View::Week | View::Month => self.cursor.columns.concat(),
            _ => self.cursor.rows.clone(),
        };
        let said = self.views().summary(self.cursor.view, &rows);
        let today = self.cursor.view == View::Today;
        let last = said.len() - 1;
        let mut lines = Vec::new();
        for (i, part) in said.into_iter().enumerate() {
            if today && i == last {
                lines.push(Line::default());
            }
            let style = match i {
                0 => theme::VALUE,
                _ => tone_style(part.tone),
            };
            lines.push(Line::from(Span::styled(part.text, style)));
        }
        // The week's or the month's tasks, day by day, to see at once.
        for day in self.cursor.period_days(&self.planner) {
            let column = &self.cursor.columns[day];
            let date = self.cursor.column_day(&self.planner, day);
            lines.push(Line::default());
            lines.push(Line::from(Span::styled(
                janner_core::days::day_heading(date, self.planner.today()),
                theme::HEADING,
            )));
            for i in 1..column.len() {
                lines.push(self.day_task_line(column, i, width, false));
            }
        }
        lines
    }

    /// The list's row `index` as text, for tests: a task says what it is
    /// under its heading (its slot under a day, what it missed under
    /// Missed), its halves joined; drawn, see `list_row_line`.
    #[cfg(test)]
    pub(super) fn list_line(&self, index: usize) -> Line<'_> {
        let Some(row) = self.cursor.rows.get(index) else {
            return Line::default();
        };
        let under = self.cursor.rows[..index]
            .iter()
            .rev()
            .find_map(|row| match row {
                Row::Heading(heading) => Some(*heading),
                Row::Task(_) | Row::Daily(_) | Row::Parent(_) => None,
            });
        match row {
            Row::Heading(heading) => self.heading_line(*heading),
            Row::Task(id) => match self.planner.task(*id) {
                Some(task) => self.task_line(task, under),
                None => Line::default(),
            },
            Row::Daily(_) | Row::Parent(_) => self.list_row_line(index, 60),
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
                    .filter(|t| id.is_some() || self.planner.in_inbox(t))
                    .count();
                let mut spans = match self.planner.project(id) {
                    Some(project) => vec![
                        project_dot(project.color),
                        Span::styled(project.name.as_str(), theme::HEADING),
                    ],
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
            // `▾ docs  3 open`, or `▸` folded.
            Heading::Section(id) => {
                let Some(section) = self.planner.section(Some(id)) else {
                    return Line::default();
                };
                let mark = if section.folded { "▸ " } else { "▾ " };
                Line::from(vec![
                    Span::styled(mark, theme::DETAIL),
                    Span::styled(section.name.as_str(), theme::HEADING),
                    Span::styled(
                        format!("  {} open", self.planner.section_open(id)),
                        theme::DETAIL,
                    ),
                ])
            }
            Heading::Doing => Line::from(Span::styled("In progress", theme::HEADING)),
            Heading::Overdue => Line::from(Span::styled("Overdue", theme::OVERDUE)),
            Heading::Missed => self.explained(
                Span::styled(
                    "Missed",
                    Style::new().fg(theme::WARN).add_modifier(Modifier::BOLD),
                ),
                "booked, not worked on; t books today, v keeps it on no day",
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
        let (mut left, right) = self.task_parts(task, under, task.parent_id.is_some());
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
        nested: bool,
    ) -> (Vec<Span<'a>>, Vec<Span<'a>>) {
        // A subtask hangs off its task; on its own (on its day, under
        // Missed), it's listed as a task, marked as a subtask still.
        let indent = match (nested, task.parent_id.is_some()) {
            (true, _) => "  └ ",
            (false, true) => "└ ",
            (false, false) => "  ",
        };
        let title_style = match task.status {
            _ if task.status.is_closed() => theme::CLOSED,
            Status::Doing => theme::VALUE,
            _ => Style::new(),
        };
        // Lists that mix projects name each task's (the date views, the
        // Overview).
        let by_day = (self.cursor.view.by_day() || self.cursor.view == View::Overview) && !nested;
        let details = self
            .views()
            .row_details(task, under, by_day)
            .into_iter()
            .map(|said| Span::styled(said.text, tone_style(said.tone)))
            .collect::<Vec<_>>();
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
        let Some(row) = self.cursor.rows.get(index) else {
            return Line::default();
        };
        let under = self.cursor.rows[..index]
            .iter()
            .rev()
            .find_map(|row| match row {
                Row::Heading(heading) => Some(*heading),
                Row::Task(_) | Row::Daily(_) | Row::Parent(_) => None,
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
                let nested = self.planner.nested(&self.cursor.rows, index);
                let (mut left, mut right) = self.task_parts(task, under, nested);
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
            // A subtask's task above it, dimmed, its mark too: whose it
            // is; its project at the end, in its colour.
            Row::Parent(id) => {
                let Some(task) = self.planner.task(*id) else {
                    return Line::default();
                };
                let project = self.planner.project_said(task);
                let name = project.as_ref().map_or("", |p| p.text.as_str());
                let mark = Span::styled(mark(task), theme::DETAIL);
                let lead = 2 + mark.content.chars().count();
                let room = width.saturating_sub(lead + name.chars().count() + 4);
                let title = truncate(&task.title, room);
                let gap = width.saturating_sub(lead + title.chars().count() + name.chars().count());
                let mut spans = vec![
                    Span::raw("  "),
                    mark,
                    Span::styled(title, theme::DETAIL),
                    Span::raw(" ".repeat(gap.max(2))),
                ];
                if let Some(project) = project {
                    spans.push(Span::styled(project.text, tone_style(project.tone)));
                }
                Line::from(spans)
            }
            // The name, and its rating on the day shown as dots.
            Row::Daily(id) => {
                let Some(daily) = self.planner.daily(*id) else {
                    return Line::default();
                };
                let day = self.cursor.daily_day(&self.planner);
                let rating = self.planner.daily_rating(*id, day);
                let dots = format!("{} {}", dailies::dots(rating), dailies::number(rating));
                let name = truncate(&daily.name, width.saturating_sub(dots.chars().count() + 3));
                let gap = width.saturating_sub(name.chars().count() + dots.chars().count() + 1);
                Line::from(vec![
                    Span::raw(" "),
                    Span::raw(name),
                    Span::raw(" ".repeat(gap)),
                    Span::styled(
                        dots,
                        match rating {
                            Some(_) => theme::NOTICE,
                            None => theme::DETAIL,
                        },
                    ),
                ])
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
        let monday = week_start(self.planner.today(), self.cursor.week_offset);
        // Every day gives its tasks the same room, the busiest's (a third
        // of the column at most), so the hours line up across the week.
        let busiest = self
            .cursor
            .columns
            .iter()
            .map(|c| c.len().saturating_sub(1))
            .max()
            .unwrap_or(0);
        let room = (busiest as u16).min(area.height / 3).max(1);
        // The days' timelines open on one hour, so they line up.
        let days = (0..7)
            .map(|i| monday + chrono::Days::new(i))
            .collect::<Vec<_>>();
        let opens = self.views().timeline_opens(&days, 30);
        for (day, (column, area)) in self.cursor.columns.iter().zip(areas.iter()).enumerate() {
            // One column of gap on the right.
            let area = Rect {
                width: area.width.saturating_sub(1),
                ..*area
            };
            let width = usize::from(area.width);
            let date = monday + chrono::Days::new(day as u64);
            let selected = (day == self.cursor.week_day)
                .then(|| self.cursor.selected())
                .flatten();
            let [head, list, _, timeline] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(room),
                Constraint::Length(1),
                Constraint::Fill(1),
            ])
            .areas(area);

            // The day, and what's booked on it.
            let mut heading = self.week_line(column, 0, width);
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
                .map(|(i, _)| {
                    let line = self.week_line(column, i, width);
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
            self.draw_timeline(frame, date, timeline, true, false, opens);
        }
    }

    /// The month: the weekdays' names across the top, then a box a day,
    /// a row a week. Each box is titled with its day (today's in the
    /// accent, other months' dimmed) and lists its tasks, `+N more` when
    /// they don't fit; the selected day's box is drawn heavy and scrolls
    /// to its selected task.
    fn draw_month(&self, frame: &mut Frame, area: Rect) {
        let (first, start, weeks) = month_grid(self.planner.today(), self.cursor.month_offset);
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
                let column = self
                    .cursor
                    .columns
                    .get(index)
                    .map_or(&[][..], Vec::as_slice);
                // With none picked (the title clicked), the month is.
                let selected = index == self.cursor.week_day && !self.cursor.unselected();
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
                // The day's meetings first (all-day ones before), leaving a
                // line for its tasks; then the tasks, the heading being the
                // box's title.
                let mut meetings = self.planner.events_on(day);
                meetings.sort_by_key(|(_, m)| m.map_or(-1, |(from, _)| from));
                let tasks = column.len().saturating_sub(1);
                let full = usize::from(inner.height);
                let shown_meetings = meetings
                    .len()
                    .min(full.saturating_sub(usize::from(tasks > 0)));
                let height = full - shown_meetings;
                let room = match tasks > height {
                    true => height.saturating_sub(1),
                    false => height,
                };
                let first_task = match selected {
                    true => self
                        .cursor
                        .selected()
                        .unwrap_or(0)
                        .saturating_sub(1)
                        .saturating_sub(room.saturating_sub(1)),
                    false => 0,
                };
                let width = usize::from(inner.width);
                let style = selected_style(focused);
                let mut lines = Vec::new();
                let mut hit_rows = Vec::new();
                for (event, minutes) in meetings.iter().take(shown_meetings) {
                    let mark_style = match event.busy {
                        true => Style::new().fg(theme::WARN),
                        false => theme::DETAIL,
                    };
                    let time = minutes.map_or(String::new(), |(from, _)| {
                        format!("{:02}:{:02} ", from / 60, from % 60)
                    });
                    let text = format!("{time}{}", event.title);
                    lines.push(Line::from(vec![
                        Span::styled("▌", mark_style),
                        Span::styled(truncate(&text, width.saturating_sub(1)), theme::DETAIL),
                    ]));
                    hit_rows.push(None);
                }
                for (i, _) in column.iter().enumerate().skip(1 + first_task).take(room) {
                    let line = self.day_task_line(column, i, width, true);
                    lines.push(match selected && Some(i) == self.cursor.selected() {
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
        self.views().day_bookings(day)
    }

    /// `day`'s booked time as a column, top to bottom: a heading with the
    /// total, then the day from `opens` (as late as still fills `height`)
    /// to midnight, a row per half hour (per hour when `height` is short), the hour on its rows,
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
        opens: i64,
    ) {
        let (mut lines, mut rows) = self.timeline(
            day,
            usize::from(area.width),
            usize::from(area.height) + usize::from(!heading),
            worked,
            opens,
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
        opens: i64,
    ) -> (Vec<Line<'_>>, super::mouse::TimelineRows) {
        // With `worked`, a column after the hour (and now's mark) shows
        // what was worked then: a strip, the booked lane the full width.
        let lane = width;
        let strip = usize::from(worked);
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
            0 => "nothing booked".to_string(),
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
        let mut lines = vec![Line::from(heading)];
        let mut times = vec![None];
        // A slot being dragged out with the mouse, shaded as it goes.
        let dragged = self
            .booking_drag
            .filter(|(on, ..)| *on == day)
            .map(|(_, from, to)| (from, to));
        // The heading and the untimed line take a row each. Half hours
        // when half a day fits, else hours; from `opens` (as late as still
        // fills the rows) to midnight.
        let room = height.saturating_sub(1 + usize::from(untimed > 0)) as i64;
        let step = match room >= TIMELINE_HOURS as i64 * 2 {
            true => 30,
            false => 60,
        };
        let end = DAY_MINUTES;
        let start = (opens / step * step).min(end - room * step).max(0);
        let minutes = |t: chrono::NaiveTime| i64::from(t.hour() * 60 + t.minute());
        let spans = bookings
            .iter()
            .filter_map(|b| {
                let (from, _) = b.slot().span()?;
                let title = self
                    .planner
                    .task(b.task_id)
                    .map_or("", |t| t.title.as_str());
                // One with no length shows on its start's row.
                Some((minutes(from), minutes(from) + b.minutes.max(1), title))
            })
            .collect::<Vec<_>>();
        // The calendars' meetings, under any booking; all-day ones a line
        // at the end.
        let on_day = self.planner.events_on(day);
        let meetings = on_day
            .iter()
            .filter_map(|(e, m)| {
                m.map(|(from, to)| (from, to.max(from + 1), e.title.as_str(), e.busy))
            })
            .collect::<Vec<_>>();
        let all_day = on_day
            .iter()
            .filter(|(_, m)| m.is_none())
            .map(|(e, _)| e.title.as_str())
            .collect::<Vec<_>>();
        let room = room - i64::from(!all_day.is_empty());
        let now = self.planner.local_now();
        let now = (day == now.date_naive()).then(|| minutes(now.time()));
        let mut row = start;
        while row < end && (lines.len() as i64) <= room {
            let next = row + step;
            let label = match row % 60 {
                0 => format!("{:02}", row / 60),
                _ => "  ".to_string(),
            };
            let here = now.is_some_and(|n| (row..next).contains(&n));
            // The night's hours dimmer, so the day stands out.
            let label_style = match (here, is_night(row)) {
                (true, _) => theme::TITLE,
                (_, true) => theme::BORDER,
                _ => theme::DETAIL,
            };
            let mut spans_out = vec![
                Span::styled(label, label_style),
                Span::styled(if here { "▶" } else { " " }, theme::TITLE),
            ];
            // The worked strip: what was worked in the row, one starting
            // in it first (so each stretch shows where it begins), else
            // what runs through it.
            if worked {
                let starting = worked_spans.iter().find(|w| (row..next).contains(&w.from));
                let through = || worked_spans.iter().find(|w| w.from < next && w.to > row);
                spans_out.push(match starting.or_else(through) {
                    Some(w) => Span::styled(w.mark.to_string(), w.style),
                    None => Span::raw(" "),
                });
            }
            let taken = spans.iter().find(|&&(a, b, _)| a < next && b > row);
            let drag = dragged.is_some_and(|(from, to)| from < next && to > row);
            match taken {
                _ if drag => spans_out.push(Span::styled(
                    "▒".repeat(width.saturating_sub(3 + strip)),
                    theme::NOTICE,
                )),
                Some(&(a, _, title)) => {
                    spans_out.push(Span::styled("█", theme::NOTICE));
                    // The name on the row it starts in (or the first one
                    // shown, when it starts before the day does).
                    if (row..next).contains(&a) || (a < start && row == start) {
                        let room = lane.saturating_sub(5 + strip);
                        spans_out.push(Span::styled(
                            format!(" {}", truncate(title, room)),
                            theme::VALUE,
                        ));
                    }
                }
                None => match meetings.iter().find(|&&(a, b, ..)| a < next && b > row) {
                    // A meeting: its own mark, quieter than a booking.
                    Some(&(a, _, title, busy)) => {
                        let style = match busy {
                            true => Style::new().fg(theme::WARN),
                            false => theme::DETAIL,
                        };
                        spans_out.push(Span::styled("▌", style));
                        if (row..next).contains(&a) || (a < start && row == start) {
                            let room = lane.saturating_sub(5 + strip);
                            spans_out.push(Span::styled(
                                format!(" {}", truncate(title, room)),
                                theme::DETAIL,
                            ));
                        }
                    }
                    None => spans_out.push(Span::styled("·", theme::BORDER)),
                },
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
        if !all_day.is_empty() {
            lines.push(Line::from(Span::styled(
                truncate(&format!("all day: {}", all_day.join(", ")), lane),
                theme::DETAIL,
            )));
            times.push(None);
        }
        (lines, times)
    }

    /// What was worked on `day`, as the worked lane shows it: work on a
    /// task booked that day solid, unplanned work shaded, breaks and
    /// meetings dotted, an interruption a mark (see core's `Views::worked`).
    fn worked_spans(&self, day: chrono::NaiveDate) -> Vec<WorkedSpan> {
        self.views()
            .worked(day)
            .into_iter()
            .map(|w| {
                let (mark, style) = match w.kind {
                    WorkKind::Interruption => ('!', Style::new().fg(theme::WARN)),
                    WorkKind::Away => ('░', theme::DETAIL),
                    WorkKind::Planned => ('█', theme::NOTICE),
                    WorkKind::Unplanned => ('▓', Style::new().fg(theme::WARN)),
                };
                WorkedSpan {
                    from: w.from,
                    to: w.to,
                    mark,
                    style,
                }
            })
            .collect()
    }

    /// A week column's line: the day (today's in the accent), or a task
    /// as `[ ] title`, cut to fit; a subtask indented, an overdue task's
    /// mark in red.
    fn week_line(&self, rows: &[Row], index: usize, width: usize) -> Line<'_> {
        self.day_task_line(rows, index, width, false)
    }

    /// A day's line in the week or (`compact`, with a one-character mark
    /// for its narrow boxes) the month: `rows[index]`. A subtask under its
    /// task is indented; on its own, it's a task's line.
    fn day_task_line(&self, rows: &[Row], index: usize, width: usize, compact: bool) -> Line<'_> {
        let Some(&row) = rows.get(index) else {
            return Line::default();
        };
        let nested = self.planner.nested(rows, index);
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
            // A subtask's task above it, dimmed: whose it is.
            Row::Parent(id) => {
                let Some(task) = self.planner.task(id) else {
                    return Line::default();
                };
                let mark = mark(task);
                let room = width.saturating_sub(mark.chars().count());
                Line::from(vec![
                    Span::styled(mark, theme::DETAIL),
                    Span::styled(truncate(&task.title, room), theme::DETAIL),
                ])
            }
            Row::Heading(_) | Row::Daily(_) => Line::default(),
            Row::Task(id) => {
                let Some(task) = self.planner.task(id) else {
                    return Line::default();
                };
                // A subtask's mark, in the room an indent took.
                let indent = if task.parent_id.is_some() { "└" } else { "" };
                let late = !nested && overdue(task, self.planner.local_now().naive_local());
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
                let room =
                    width.saturating_sub(indent.chars().count() + mark.content.chars().count());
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
        match self.cursor.view {
            View::Overview => {
                // The morning header: a label column, then what it says.
                let morning = self.views().morning();
                for line in &morning {
                    lines.push(Line::from(vec![
                        Span::styled(format!("{:<11}", line.label), theme::DETAIL),
                        Span::styled(line.said.text.clone(), tone_style(line.said.tone)),
                    ]));
                }
                // The groups say what needs a decision; with none, that.
                if self.views().attention().summary().is_none() {
                    if !morning.is_empty() {
                        lines.push(Line::default());
                    }
                    lines.push(Line::from(Span::styled(
                        "Nothing needs a decision.",
                        theme::NOTICE,
                    )));
                }
                if lines.is_empty() {
                    return lines;
                }
            }
            // Today is about today: how it's going (what needs a decision
            // elsewhere is the Overview's, its count red in the sidebar).
            View::Today => {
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

    /// How `day` is going (see core's `Views::day_summary`).
    pub(super) fn day_summary(&self, day: chrono::NaiveDate) -> String {
        self.views().day_summary(day)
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
                let project = self.cursor.selected_project(self.focus).is_some();
                let hints = match (&self.input, &self.overlay, self.focus) {
                    (Some(input), _, _) => input.purpose.hint(),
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
                    (None, Some(Overlay::Search(_)), _) => {
                        "type words to find · ↑↓ pick · Enter goes to it · Esc closes"
                    }
                    (None, None, Pane::Sidebar) if project => {
                        "Enter its tasks · a add · e rename · D describe · n note · z archive · d delete · ? help"
                    }
                    (None, None, Pane::List)
                        if self.cursor.selected_project_heading().is_some() =>
                    {
                        "Enter opens it · e edit · D describe · n note · z archive · d delete · Esc the area · ? help"
                    }
                    (None, None, Pane::List) if self.scope().is_some() => {
                        "j k pick a task · a add · D describe · n note · Esc its page · ? help"
                    }
                    (None, None, Pane::Details) if self.scope().is_some() => {
                        "j k pick · e edit · D describe · n note · Esc list · ? help"
                    }
                    (None, None, Pane::Sidebar) => {
                        "j k pick · Enter its tasks · a add a task · :new-project · :new-area · ? help"
                    }
                    (None, None, Pane::Details) => {
                        "j k pick · e edit · n note · Ctrl+D Ctrl+U scroll · x done · w work · Esc list · ? help"
                    }
                    (None, None, Pane::List) if self.cursor.is_board() => {
                        "h l column · H L move it along · J K up/down · a add · e edit · :board · ? help"
                    }
                    (None, None, Pane::List) if self.cursor.view == View::Dailies => {
                        "1–5 rate · 0 not done · h l day · t today · a add · e rename · J K move · d remove"
                    }
                    (None, None, Pane::List) if project => {
                        "a add · e rename · z archive · d delete · u undo · / commands · ? help"
                    }
                    (None, None, Pane::List) => match self.selected_row() {
                        Some(Row::Heading(Heading::Section(_))) => {
                            "Enter fold · a add in it · e rename · J K move · S new section · d delete · ? help"
                        }
                        Some(Row::Task(_))
                            if matches!(
                                self.cursor.view,
                                View::Project(Some(_)) | View::Area(_)
                            ) =>
                        {
                            "w work · o book · a add · e edit · n note · x done · Esc its page · ? help"
                        }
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
                let week = match (self.cursor.view, &self.input, &self.overlay, self.focus) {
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
        let (input, width, height) = match &self.overlay {
            Some(Overlay::Palette(form)) => {
                (&form.input, modal_inner_width(content), PALETTE_HEIGHT)
            }
            Some(Overlay::Search(form)) => (
                &form.input,
                modal_inner_width_at(content, SEARCH_WIDTH),
                SEARCH_HEIGHT,
            ),
            _ => return None,
        };
        let max_rows = content.height.saturating_sub(height - 1).max(1);
        Some(WrappedInput::new(input, "", width, max_rows))
    }

    /// The box the palette's or search's input is in, as laid out.
    fn input_box_layout(&self, body: Rect, rows: u16) -> (Rect, Rect, Rect, Rect) {
        match &self.overlay {
            Some(Overlay::Search(_)) => picker_layout(body, SEARCH_WIDTH, SEARCH_HEIGHT, rows),
            _ => palette_layout(body, rows),
        }
    }

    /// Where the terminal cursor belongs, if anywhere: the palette's input
    /// or the input line.
    pub fn cursor_position(&self, area: Rect) -> Option<Position> {
        let [strip, body, _] = chrome(area);
        if let Some(input) = self.palette_input(body) {
            let (_, _, input_area, _) = self.input_box_layout(body, input.height());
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
        let layout = input_layout(above, input);
        let (x, y) = layout.wrapped.cursor_in(layout.text);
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

/// How a tone looks in the terminal.
pub(super) fn tone_style(tone: Tone) -> Style {
    match tone {
        Tone::Plain => Style::new(),
        Tone::Detail => theme::DETAIL,
        Tone::Notice => theme::NOTICE,
        Tone::Warn => Style::new().fg(theme::WARN),
        Tone::Bad => Style::new().fg(theme::BAD),
        // A project's name in its colour (no room for a dot on a row).
        Tone::Project(color) => color.map_or(theme::DETAIL, |c| Style::new().fg(rgb(c))),
    }
}

/// A project's colour in the terminal.
fn rgb(color: janner_core::color::ProjectColor) -> ratatui::style::Color {
    let rgb = color.rgb();
    ratatui::style::Color::Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// A project's dot: in its colour, or faint with none.
fn project_dot(color: Option<janner_core::color::ProjectColor>) -> Span<'static> {
    match color {
        Some(c) => Span::styled("● ", Style::new().fg(rgb(c))),
        None => Span::styled("● ", theme::BORDER),
    }
}

/// A task's status as `[ ] `, `[~] `, `[x] ` or `[-] `.
pub(super) fn mark_of(task: &Task) -> &'static str {
    mark(task)
}

fn mark(task: &Task) -> &'static str {
    describe::mark(task.status)
}

/// How far back the Dailies' day is: `today`, `yesterday`, `3 days ago`.
fn daily_when(offset: i64) -> String {
    match offset {
        0 => "today".to_string(),
        -1 => "yesterday".to_string(),
        n => format!("{} days ago", -n),
    }
}
