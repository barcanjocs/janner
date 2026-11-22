//! All of the UI: `App`, its state, and `handle_key`/`draw`.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::theme;

#[cfg(test)]
mod tests;

pub struct App {}

impl App {
    pub fn new() -> Self {
        Self {}
    }

    /// Handles one key; returns true when the app should quit.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        if key.kind != KeyEventKind::Press {
            return false;
        }
        matches!(key.code, KeyCode::Char('q'))
            || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
    }

    pub fn draw(&self, frame: &mut Frame) {
        let [title, _body, status] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        frame.render_widget(Paragraph::new(Span::styled("Janner", theme::TITLE)), title);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled("q quit", theme::HINT))),
            status,
        );
    }

    /// Where the terminal cursor belongs, if anywhere (input lines only).
    pub fn cursor_position(&self, _area: Rect) -> Option<Position> {
        None
    }
}
