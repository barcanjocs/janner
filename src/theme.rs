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
