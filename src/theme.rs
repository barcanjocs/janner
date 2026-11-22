//! Centralized palette and style helpers for the UI, Jiary's look.
//!
//! The 16 named colors only (no truecolor), so the app looks decent on any
//! terminal. All widgets should take their styles from here instead of
//! hardcoding them, so the look can be tweaked in one place.

use ratatui::style::{Color, Modifier, Style};

/// Accent: titles, selected items.
pub const ACCENT: Color = Color::Cyan;
/// Secondary text: labels, key hints, dates.
pub const MUTED: Color = Color::Gray;

/// Panel and screen titles: bold accent.
pub const TITLE: Style = Style::new().fg(ACCENT).add_modifier(Modifier::BOLD);
/// Key hints on the status line.
pub const HINT: Style = Style::new().fg(MUTED);
/// Due today.
pub const WARN: Color = Color::Yellow;
/// Overdue, and the status line's errors.
pub const BAD: Color = Color::Red;

/// The selected row.
pub const SELECTED: Style = Style::new().add_modifier(Modifier::REVERSED);
/// A task being done: bold.
pub const VALUE: Style = Style::new().add_modifier(Modifier::BOLD);
/// A project's name, heading its tasks.
pub const HEADING: Style = Style::new().add_modifier(Modifier::BOLD);
/// A task's dates, estimate and the like, after its title.
pub const DETAIL: Style = Style::new().fg(MUTED);
/// A done or dropped task's title.
pub const CLOSED: Style = Style::new().fg(MUTED).add_modifier(Modifier::CROSSED_OUT);
/// A missing value, like "No project": dimmed italic.
pub const NONE: Style = Style::new().fg(MUTED).add_modifier(Modifier::ITALIC);
/// The status line's notice of what just happened.
pub const NOTICE: Style = Style::new().fg(ACCENT);
/// The status line's error.
pub const ERROR: Style = Style::new().fg(BAD).add_modifier(Modifier::BOLD);
