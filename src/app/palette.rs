//! The command palette (`/`): the commands it offers, its fuzzy matching,
//! its keys and its modal. Jiary's, with Janner's commands.

use std::sync::LazyLock;

use crossterm::event::KeyCode;
use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, ListItem, ListState, Paragraph};

use crate::theme;

use super::modal::{WrappedInput, palette_layout, picker_list};
use super::text::plural;
use super::{App, Overlay};

/// The palette's state: what was typed (always starting with the `/` that
/// opened it) and the highlighted match.
pub(super) struct PaletteForm {
    pub(super) input: String,
    pub(super) selection: usize,
}

/// A command: its name (typed after `/`), what it does, and its key,
/// which is what it runs, so a command can never drift from its key.
pub(super) struct Command {
    pub(super) name: &'static str,
    description: &'static str,
    key: char,
}

const fn command(name: &'static str, description: &'static str, key: char) -> Command {
    Command {
        name,
        description,
        key,
    }
}

/// Everything the palette offers, in the order it lists them: the views
/// first, then what is used most.
pub(super) const COMMANDS: &[Command] = &[
    command("overview", "what needs a decision", '1'),
    command("inbox", "tasks with no project yet", '2'),
    command("today", "today, and how it's going", '3'),
    command("tomorrow", "tomorrow, to plan it", '4'),
    command("upcoming", "the days ahead", '5'),
    command("week", "the week, by day", '6'),
    command("month", "the month, a box a day", '7'),
    command("projects", "every task, by project", '8'),
    command("work", "work on the task, or stop", 'w'),
    command("new-work", "work on something new", 'W'),
    command("stop", "stop working", 's'),
    command("focus", "the session alone, large", 'f'),
    command("interruption", "interrupted: step away", 'i'),
    command("break", "take a break", 'b'),
    command("meeting", "join a meeting", 'm'),
    command("resume", "back to the last task", 'r'),
    command("earlier", "started 5 minutes earlier", '{'),
    command("later", "started 5 minutes later", '}'),
    command("schedule-today", "for today, or no day", 't'),
    command("schedule-tomorrow", "for tomorrow, or no day", 'T'),
    command("move", "move to a project", 'p'),
    command("book", "book a time slot", 'o'),
    command("book-next", "the soonest free slot today", 'O'),
    command("add", "add a task", 'a'),
    command("capture", "to the Inbox, to sort later", 'c'),
    command("subtask", "add a subtask", 'A'),
    command("edit", "edit task, rename project", 'e'),
    command("note", "write a note on the task", 'n'),
    command("done", "mark done, or reopen", 'x'),
    command("drop", "drop, or reopen", '-'),
    command("delete", "delete task or project", 'd'),
    command("archive", "archive or unarchive", 'z'),
    command("undo", "undo the last change", 'u'),
    command("closed", "show or hide closed", '.'),
    command("help", "show all keys", '?'),
    command("hints", "explanations on or off", 'H'),
    command("quit", "quit Janner", 'q'),
];

/// The fuzzy matcher, built once: the palette matches on every keystroke.
fn matcher() -> &'static SkimMatcherV2 {
    static MATCHER: LazyLock<SkimMatcherV2> = LazyLock::new(SkimMatcherV2::default);
    &MATCHER
}

/// The commands matching `query` (fuzzy, on the name), best first; all of
/// them, in order, for an empty query.
pub(super) fn palette_matches(query: &str) -> Vec<&'static Command> {
    if query.is_empty() {
        return COMMANDS.iter().collect();
    }
    let mut scored = COMMANDS
        .iter()
        .filter_map(|c| matcher().fuzzy_match(c.name, query).map(|score| (score, c)))
        .collect::<Vec<_>>();
    // Stable: ties keep the list's order.
    scored.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
    scored.into_iter().map(|(_, c)| c).collect()
}

/// The palette: a modal with the matches under the input as `name
/// description key`, the pick highlighted (the list scrolls to keep it in
/// view), and above them how many match.
pub(super) fn draw_palette(
    frame: &mut Frame,
    area: Rect,
    form: &PaletteForm,
    input: &WrappedInput,
) {
    let (modal, count_area, input_area, list_area) = palette_layout(area, input.height());
    frame.render_widget(ratatui::widgets::Clear, modal);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .title(Line::from(Span::styled(" Commands ", theme::TITLE)));
    frame.render_widget(block, modal);

    let matches = palette_matches(&form.input[1..]);
    let count = match matches.len() {
        0 => "no matching command".to_string(),
        n if n == COMMANDS.len() => plural(n, "command"),
        n => format!("{n} of {}", plural(COMMANDS.len(), "command")),
    };
    frame.render_widget(
        Paragraph::new(Span::styled(count, theme::DETAIL)),
        count_area,
    );
    frame.render_widget(input.paragraph(), input_area);

    // Indented two columns so names line up under the typed name (after
    // "› /"), with the highlight symbol under the "/".
    let list_area = Rect {
        x: list_area.x + 2,
        width: list_area.width.saturating_sub(2),
        ..list_area
    };
    let name_width = COMMANDS.iter().map(|c| c.name.len()).max().unwrap_or(0) + 2;
    let width = (list_area.width as usize).saturating_sub(1);
    let items = matches
        .iter()
        .map(|c| {
            let description_width = width.saturating_sub(name_width + 2);
            let description: String = c.description.chars().take(description_width).collect();
            ListItem::new(Line::from(vec![
                Span::styled(format!("{:name_width$}", c.name), theme::VALUE),
                Span::styled(format!("{description:description_width$} "), theme::DETAIL),
                Span::styled(
                    c.key.to_string(),
                    theme::DETAIL.add_modifier(Modifier::BOLD),
                ),
            ]))
        })
        .collect::<Vec<_>>();
    frame.render_stateful_widget(
        picker_list(items),
        list_area,
        &mut ListState::default().with_selected((!matches.is_empty()).then_some(form.selection)),
    );
}

impl App {
    pub(super) fn open_palette(&mut self) {
        self.overlay = Some(Overlay::Palette(PaletteForm {
            input: "/".to_string(),
            selection: 0,
        }));
    }

    /// Keys in the palette: typing filters, ↑↓ pick, Tab completes the
    /// pick's name, Enter runs it, Esc (or Backspace on the bare `/`)
    /// closes. Returns true if the command quits the app.
    pub(super) fn palette_key(&mut self, key: KeyCode) -> bool {
        let Some(Overlay::Palette(form)) = &mut self.overlay else {
            return false;
        };
        let matches = palette_matches(&form.input[1..]);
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
            KeyCode::Down => {
                form.selection = (form.selection + 1).min(matches.len().saturating_sub(1));
            }
            KeyCode::Tab => {
                if let Some(command) = matches.get(form.selection) {
                    form.input = format!("/{}", command.name);
                    form.selection = 0;
                }
            }
            KeyCode::Enter => {
                if let Some(command) = matches.get(form.selection) {
                    self.overlay = None;
                    return self.list_key(KeyCode::Char(command.key));
                }
            }
            _ => {}
        }
        false
    }
}
