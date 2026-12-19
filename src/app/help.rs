//! The help screen: every key, in two columns. Jiary's, with Janner's
//! keys.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

use crate::theme;

use super::modal::modal_layout;

type Group = (&'static str, &'static [(&'static str, &'static str)]);

const LEFT: &[Group] = &[
    (
        "Time",
        &[
            ("w", "work on it; on it, stop"),
            ("W", "work on something new"),
            ("s", "stop"),
            ("f", "focus view: the session alone"),
            ("i  b  m", "interruption, break, meeting"),
            ("r", "back to the last task"),
            ("{  }", "started 5 min earlier / later"),
            ("1 … 5", "rate focus, just after"),
        ],
    ),
    (
        "Tasks",
        &[
            ("a", "add (in this project or day)"),
            ("A", "add a subtask"),
            ("c", "capture to the Inbox"),
            ("e  Enter", "edit; rename a project"),
            ("n", "write a note"),
            ("t  T", "for today / tomorrow"),
            ("o  O", "book a slot / the next free"),
            ("p", "move to a project"),
            ("x", "done, or reopen"),
            ("-", "drop, or reopen"),
            ("d", "delete"),
            ("z", "archive a project"),
            ("u", "undo the last change"),
        ],
    ),
    (
        "Typing a line",
        &[
            ("Enter", "save"),
            ("Shift+Enter", "new line, in a note"),
            ("Esc", "cancel"),
            ("Ctrl+U", "clear"),
            ("Tab", "complete an @activity"),
        ],
    ),
];

const RIGHT: &[Group] = &[
    (
        "Panes",
        &[
            ("Ctrl+H  Ctrl+L", "pane left / right"),
            ("Tab  Shift+Tab", "next / previous pane"),
            ("e  Enter", "details: edit the field"),
            ("Ctrl+D  Ctrl+U", "scroll the details"),
            ("Enter", "sidebar: open the list"),
            ("Backspace", "back to the sidebar"),
            ("↑↓  j k", "move"),
            ("Home End  g G", "first / last"),
            ("1 … 8", "Overview, Inbox … Projects"),
            ("←→  h l", "day (week, month)"),
            ("[  ]", "week / month before, after"),
            (".", "show closed and archived"),
            ("<  >", "move the pane's border"),
        ],
    ),
    (
        "Janner",
        &[
            ("/", "command palette"),
            ("?", "this help"),
            ("H", "hints on / off"),
            ("q  Ctrl+C", "quit"),
        ],
    ),
];

fn key_width(groups: &[Group]) -> usize {
    let keys = groups.iter().flat_map(|(_, keys)| keys.iter());
    keys.map(|(key, _)| key.chars().count()).max().unwrap_or(0) + 2
}

/// Columns needed to show every key and description of `groups`.
fn column_width(groups: &[Group]) -> u16 {
    let keys = groups.iter().flat_map(|(_, keys)| keys.iter());
    let desc = keys.map(|(_, d)| d.chars().count()).max().unwrap_or(0);
    (key_width(groups) + desc) as u16
}

/// One column: each group is a heading with a rule to the column's width,
/// its keys, and a blank row before the next group.
fn column(groups: &[Group], width: u16) -> Vec<Line<'static>> {
    let key_width = key_width(groups);
    let mut lines = Vec::new();
    for (heading, keys) in groups {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        let rule = "─".repeat((width as usize).saturating_sub(heading.chars().count() + 1));
        lines.push(Line::from(vec![
            Span::styled(format!("{heading} "), theme::TITLE),
            Span::styled(rule, theme::DETAIL),
        ]));
        for (key, desc) in *keys {
            lines.push(Line::from(vec![
                Span::styled(format!("{key:<key_width$}"), theme::VALUE),
                Span::styled(desc.to_string(), theme::DETAIL),
            ]));
        }
    }
    lines
}

/// The help screen: a centered modal sized to its content, shrunk on
/// small terminals. Any key closes it.
pub(super) fn draw_help(frame: &mut Frame, content: Rect) {
    let rows = |groups: &[Group]| -> u16 {
        groups
            .iter()
            .map(|(_, keys)| keys.len() as u16 + 2)
            .sum::<u16>()
            - 1
    };
    let height = rows(LEFT).max(rows(RIGHT)) + 2;
    let (left_width, right_width) = (column_width(LEFT), column_width(RIGHT));
    // Border and padding (2 each side) plus a 3-column gutter.
    let width = left_width + 3 + right_width + 4;
    let (modal, inner) = modal_layout(content, width, height);
    frame.render_widget(Clear, modal);
    frame.render_widget(
        Block::bordered()
            .border_type(BorderType::Rounded)
            .title(Line::from(Span::styled(" Keys ", theme::TITLE))),
        modal,
    );
    let [left, _, right] = Layout::horizontal([
        Constraint::Length(left_width),
        Constraint::Length(3),
        Constraint::Min(0),
    ])
    .areas(inner);
    frame.render_widget(Paragraph::new(column(LEFT, left.width)), left);
    frame.render_widget(Paragraph::new(column(RIGHT, right.width)), right);
}
