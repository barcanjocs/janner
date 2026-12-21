//! The focus view (`f`): the session that runs, alone in the middle of the
//! screen over a dimmed Janner: a large clock at the top, its time against
//! the estimate and what it's on, and its notes filling the rest. The session's keys work there; the rest
//! of Janner waits behind it.

use chrono::Local;
use crossterm::event::KeyCode;
use janner_core::control::Command;
use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph};

use crate::theme;
use janner_core::db::SHIFT_MINUTES;
use janner_core::quick_add;
use janner_core::session::{Detour, FOCUS, fmt_clock};
use janner_core::task::Status;

use super::App;
use super::draw::{dim, focus_choices};
use super::text::wrap_text;

/// The digits and colon of the large clock, five rows each.
const GLYPHS: [(char, [&str; 5]); 11] = [
    ('0', ["███", "█ █", "█ █", "█ █", "███"]),
    ('1', [" █ ", "██ ", " █ ", " █ ", "███"]),
    ('2', ["███", "  █", "███", "█  ", "███"]),
    ('3', ["███", "  █", "███", "  █", "███"]),
    ('4', ["█ █", "█ █", "███", "  █", "  █"]),
    ('5', ["███", "█  ", "███", "  █", "███"]),
    ('6', ["███", "█  ", "███", "█ █", "███"]),
    ('7', ["███", "  █", "  █", "  █", "  █"]),
    ('8', ["███", "█ █", "███", "█ █", "███"]),
    ('9', ["███", "█ █", "███", "  █", "███"]),
    (':', [" ", "█", " ", "█", " "]),
];

/// `text` (digits and colons) in the large font, five rows.
pub(super) fn big(text: &str) -> [String; 5] {
    let mut rows: [String; 5] = Default::default();
    for (i, c) in text.chars().enumerate() {
        let Some((_, glyph)) = GLYPHS.iter().find(|(g, _)| *g == c) else {
            continue;
        };
        for (row, part) in rows.iter_mut().zip(glyph) {
            if i > 0 {
                row.push(' ');
            }
            row.push_str(part);
        }
    }
    rows
}

/// The panel's share of the screen, in tenths: most of it, so nothing
/// in it gets cut off.
const WIDTH_TENTHS: u16 = 7;
const HEIGHT_TENTHS: u16 = 9;

impl App {
    /// `f`: the focus view, when there's a session to show.
    pub(super) fn open_focus(&mut self) {
        match self.planner.running() {
            Some(_) => self.focus_view = true,
            None => self.notice("Nothing is being worked on: w works on the selected task."),
        }
    }

    /// Whether the focus view shows: once opened, while something runs,
    /// and in the moments after work ends, for the focus question. When
    /// the session stops it closes by itself, after that question.
    pub(super) fn focus_shown(&self) -> bool {
        self.focus_view && (self.planner.running().is_some() || self.rating_open().is_some())
    }

    /// Keys in the focus view: the session's. Returns true to quit.
    pub(super) fn focus_key(&mut self, code: KeyCode) -> bool {
        let task = self.planner.running().and_then(|s| s.task_id);
        match code {
            KeyCode::Esc | KeyCode::Char('f') => self.focus_view = false,
            KeyCode::Char('q') => return true,
            KeyCode::Char('?') => self.overlay = Some(super::Overlay::Help),
            KeyCode::Char('s') => return self.run(Command::Stop),
            KeyCode::Char('i') => return self.run(Command::Detour(Detour::Interruption)),
            KeyCode::Char('b') => return self.run(Command::Detour(Detour::Break)),
            KeyCode::Char('m') => return self.run(Command::Detour(Detour::Meeting)),
            KeyCode::Char('r') => return self.run(Command::Resume),
            KeyCode::Char('{') => return self.run(Command::ShiftStart(-SHIFT_MINUTES)),
            KeyCode::Char('}') => return self.run(Command::ShiftStart(SHIFT_MINUTES)),
            KeyCode::Char('W') => return self.run(Command::WorkNew),
            KeyCode::Char('c') => return self.run(Command::Capture),
            KeyCode::Char('u') => return self.run(Command::Undo),
            // On the task being worked on, whatever the list has selected.
            KeyCode::Char('n') => match task {
                Some(id) => self.open(super::Purpose::Note(id), String::new(), 0),
                None => self.notice("Nothing is being worked on to note."),
            },
            KeyCode::Char('x') => match task {
                Some(id) => {
                    let result = self.planner.toggle_status(id, Status::Done);
                    self.act(result);
                }
                None => self.notice("Nothing is being worked on to finish."),
            },
            _ => {}
        }
        false
    }

    /// Dims all of `area` (Janner behind the view), then draws the panel
    /// in its middle.
    pub(super) fn draw_focus(&self, frame: &mut Frame, area: Rect) {
        dim(frame, area);
        let width = (area.width * WIDTH_TENTHS / 10).max(20).min(area.width);
        let height = (area.height * HEIGHT_TENTHS / 10).max(10).min(area.height);
        // Border and padding.
        let inner_width = usize::from(width.saturating_sub(6));
        let inner_height = usize::from(height.saturating_sub(4));
        let (mut lines, middle) = self.focus_lines(inner_width);
        if middle {
            let above = inner_height.saturating_sub(lines.len()) / 2;
            lines.splice(0..0, std::iter::repeat_n(Line::default(), above));
        }
        let panel = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            y: area.y + (area.height.saturating_sub(height)) / 2,
            width: width.min(area.width),
            height,
        };
        frame.render_widget(Clear, panel);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(theme::FOCUS)
            .title(Line::from(" Focus ").style(theme::FOCUS))
            .padding(Padding::new(2, 2, 1, 1));
        frame.render_widget(
            Paragraph::new(lines)
                .alignment(Alignment::Center)
                .block(block),
            panel,
        );
    }

    /// What the panel says, and whether it sits in the middle: the
    /// rating question just after work ends, in the middle; else from the
    /// top, what runs (its clock first), and its
    /// notes in all the room below.
    pub(super) fn focus_lines(&self, width: usize) -> (Vec<Line<'_>>, bool) {
        let mut lines = Vec::new();
        // The question, the choices (a line each when they don't fit on
        // one), and the bar draining under them.
        if let Some((name, bar)) = self.rating_question() {
            for row in wrap_text(&format!("How focused was {name}?"), width) {
                lines.push(Line::from(Span::styled(
                    row.trim_end().to_string(),
                    theme::TITLE,
                )));
            }
            lines.push(Line::default());
            let choices = focus_choices();
            match choices.chars().count() <= width {
                true => lines.push(Line::from(Span::styled(choices, theme::VALUE))),
                false => lines.extend(FOCUS.iter().enumerate().map(|(i, word)| {
                    Line::from(Span::styled(format!("{} {word}", i + 1), theme::VALUE))
                })),
            }
            lines.push(Line::default());
            lines.push(bar);
            return (lines, true);
        }
        // Shown only while something runs (`focus_shown`).
        let Some(running) = self.planner.running() else {
            return (lines, true);
        };

        // The clock, and since when; then the time on the task against
        // its estimate, beside it.
        for row in big(&fmt_clock(running.duration(self.planner.now()))) {
            lines.push(Line::from(Span::styled(row, theme::TITLE)));
        }
        let task = running.task_id.and_then(|id| self.planner.task(id));
        let started = running.started_at.with_timezone(&Local).format("%H:%M");
        let mut under = vec![Span::styled(format!("since {started}"), theme::DETAIL)];
        if let Some(task) = task
            && let Some(estimate) = task.estimate_minutes
        {
            let spent = self
                .planner
                .spent(task.id, self.planner.now())
                .num_minutes();
            let cells = 20;
            let filled = ((spent * cells) / estimate.max(1)).clamp(0, cells) as usize;
            let over = spent > estimate;
            let style = match over {
                true => Style::new().fg(theme::BAD),
                false => theme::NOTICE,
            };
            let label = match over {
                true => format!(
                    "  {} over {}",
                    quick_add::format_estimate(spent - estimate),
                    quick_add::format_estimate(estimate)
                ),
                false => format!(
                    "  {} of {}",
                    quick_add::format_estimate(spent),
                    quick_add::format_estimate(estimate)
                ),
            };
            under.push(Span::styled("   ", theme::DETAIL));
            under.push(Span::styled("▰".repeat(filled), style));
            under.push(Span::styled(
                "▱".repeat(cells as usize - filled),
                theme::DETAIL,
            ));
            under.push(Span::styled(label, theme::DETAIL));
        }
        lines.push(Line::default());
        lines.push(Line::from(under));
        lines.push(Line::default());

        // What it's on.
        for row in wrap_text(&self.planner.session_name(running), width) {
            lines.push(Line::from(Span::styled(
                row.trim_end().to_string(),
                theme::VALUE,
            )));
        }
        let mut about = Vec::new();
        if let Some(task) = task {
            let top = task
                .parent_id
                .and_then(|p| self.planner.task(p))
                .unwrap_or(task);
            about.extend(self.planner.project(top.project_id).map(|p| p.name.clone()));
        }
        about.extend(running.activity.clone());
        if running.detour.is_some()
            && let Some(back) = self.planner.last_work_task()
        {
            about.push(format!("r goes back to {}", back.title));
        }
        if !about.is_empty() {
            lines.push(Line::from(Span::styled(about.join(" · "), theme::DETAIL)));
        }
        let Some(task) = task else {
            return (lines, false);
        };

        // The notes, the rest of the panel: by day, newest first, each
        // beside its time. Left-aligned: wrapped text reads badly centred.
        lines.push(Line::default());
        lines.push(Line::from(Span::styled("─".repeat(width), theme::BORDER)));
        let notes = self.planner.task_notes(task.id).collect::<Vec<_>>();
        let heading = match notes.len() {
            0 => "Notes".to_string(),
            n => format!("Notes  {n}"),
        };
        lines.push(Line::from(Span::styled(heading, theme::HEADING)).left_aligned());
        if notes.is_empty() {
            lines.push(
                Line::from(Span::styled(
                    if self.settings.hints {
                        "None yet: n writes one."
                    } else {
                        "None yet."
                    },
                    theme::NONE,
                ))
                .left_aligned(),
            );
        }
        let mut day = None;
        for note in notes {
            let written = note.created_at.with_timezone(&Local);
            if day != Some(written.date_naive()) {
                day = Some(written.date_naive());
                lines.push(self.day_line(written.date_naive()).left_aligned());
            }
            let time = written.format("%H:%M  ").to_string();
            let indent = " ".repeat(time.len());
            let rows = wrap_text(&note.text, width.saturating_sub(time.len()));
            for (i, row) in rows.into_iter().enumerate() {
                let lead = match i {
                    0 => Span::styled(time.clone(), theme::DETAIL),
                    _ => Span::raw(indent.clone()),
                };
                let line = Line::from(vec![lead, Span::raw(row.trim_end().to_string())]);
                lines.push(line.left_aligned());
            }
        }
        (lines, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_large_clock_is_five_rows_of_glyphs() {
        let rows = big("1:07");
        assert_eq!(rows[0], " █    ███ ███");
        assert_eq!(rows[1], "██  █ █ █   █");
        assert_eq!(rows[4], "███   ███   █");
        // Every row as wide.
        assert!(rows.iter().all(|r| r.chars().count() == 13));
    }
}
