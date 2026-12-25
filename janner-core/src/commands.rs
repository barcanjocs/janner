//! What a front end offers, by name and by key: the palette's commands,
//! each a `Command` (control.rs) with the key that does the same, and the
//! help's keys in groups.

use std::sync::LazyLock;

use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;

use crate::control::{Command, Command as C, SHIFT_MINUTES};
use crate::session::Detour;
use crate::task::Status;
use crate::views::View;

/// A command in the palette: its name (typed after `:`), what it does,
/// the `Command` it runs, and the key that runs the same (shown beside
/// it; none for the rare ones, found by name alone).
pub struct PaletteCommand {
    pub name: &'static str,
    pub description: &'static str,
    pub key: Option<char>,
    pub run: Command,
}

const fn command(
    name: &'static str,
    description: &'static str,
    key: char,
    run: Command,
) -> PaletteCommand {
    PaletteCommand {
        name,
        description,
        key: Some(key),
        run,
    }
}

/// A command found by name in the palette alone.
const fn named(name: &'static str, description: &'static str, run: Command) -> PaletteCommand {
    PaletteCommand {
        name,
        description,
        key: None,
        run,
    }
}

/// Everything the palette offers, in the order it lists them: the views
/// first, then what is used most.
pub const COMMANDS: &[PaletteCommand] = &[
    command(
        "overview",
        "what needs a decision",
        '1',
        C::ShowView(View::Overview),
    ),
    command(
        "inbox",
        "tasks with no project yet",
        '2',
        C::ShowView(View::INBOX),
    ),
    command(
        "today",
        "today, and how it's going",
        '3',
        C::ShowView(View::Today),
    ),
    command(
        "tomorrow",
        "tomorrow, to plan it",
        '4',
        C::ShowView(View::Tomorrow),
    ),
    command("week", "the week, by day", '5', C::ShowView(View::Week)),
    command(
        "month",
        "the month, a box a day",
        '6',
        C::ShowView(View::Month),
    ),
    command(
        "projects",
        "every project's tasks",
        '7',
        C::ShowView(View::Projects),
    ),
    command(
        "dailies",
        "rate the day, 1 to 5 each",
        '8',
        C::ShowView(View::Dailies),
    ),
    command("work", "work on the task, or stop", 'w', C::WorkOnSelected),
    command("new-work", "work on something new", 'W', C::WorkNew),
    command("stop", "stop working", 's', C::Stop),
    command("focus", "the session alone, large", 'f', C::FocusView),
    command(
        "interruption",
        "interrupted: step away",
        'i',
        C::Detour(Detour::Interruption),
    ),
    command("break", "take a break", 'b', C::Detour(Detour::Break)),
    command("meeting", "join a meeting", 'm', C::Detour(Detour::Meeting)),
    command("resume", "back to the last task", 'r', C::Resume),
    command(
        "earlier",
        "started 5 minutes earlier",
        '{',
        C::ShiftStart(-SHIFT_MINUTES),
    ),
    command(
        "later",
        "started 5 minutes later",
        '}',
        C::ShiftStart(SHIFT_MINUTES),
    ),
    command(
        "schedule-today",
        "for today, or no day",
        't',
        C::Schedule(0),
    ),
    named(
        "schedule-tomorrow",
        "for tomorrow, or no day",
        C::Schedule(1),
    ),
    command("move", "move to a project", 'p', C::ProjectPicker),
    command("book", "book a time slot", 'o', C::Book),
    named("book-next", "the soonest free slot today", C::BookNext),
    command("add", "add a task", 'a', C::Add),
    command("capture", "to the Inbox, to sort later", 'c', C::Capture),
    command("subtask", "add a subtask", 'A', C::AddSubtask),
    command("edit", "edit task, rename project", 'e', C::Edit),
    command("note", "write a note on the task", 'n', C::Note),
    command(
        "describe",
        "the task's description, kept on top",
        'D',
        C::Describe,
    ),
    command(
        "done",
        "mark done, or reopen",
        'x',
        C::ToggleStatus(Status::Done),
    ),
    command(
        "drop",
        "drop, or reopen",
        '-',
        C::ToggleStatus(Status::Dropped),
    ),
    command(
        "in-progress",
        "in progress without a session, or back to to do",
        '~',
        C::ToggleStatus(Status::Doing),
    ),
    command("delete", "delete task or project", 'd', C::Delete),
    command(
        "section",
        "add a section to the project",
        'S',
        C::AddSection,
    ),
    named("board", "the project as a board, or a list", C::Board),
    named(
        "export",
        "the project or area, all of it, as Markdown in Downloads",
        C::Export,
    ),
    named("new-project", "add a project", C::NewProject),
    named("new-area", "add an area", C::NewArea),
    command(
        "focus-area",
        "narrow the days to an area, or not",
        'F',
        C::CycleFocus,
    ),
    command(
        "move-down",
        "move it down in its project",
        'J',
        C::MoveSelected(false),
    ),
    command(
        "move-up",
        "move it up in its project",
        'K',
        C::MoveSelected(true),
    ),
    command("archive", "archive or unarchive", 'z', C::Archive),
    command(
        "let-go",
        "a missed task kept open, on no day",
        'v',
        C::LetGo,
    ),
    command("undo", "undo the last change", 'u', C::Undo),
    command("redo", "put back what undo took", 'U', C::Redo),
    command("closed", "show or hide closed", '.', C::ToggleClosed),
    command("help", "show all keys", '?', C::Help),
    named("hints", "explanations on or off", C::Hints),
    named(
        "pomodoro",
        "pomodoros off, hard or soft, and their minutes",
        C::Pomodoro,
    ),
    named("color", "the project's colour", C::ProjectColor),
    command("search", "tasks by title, project or note", '/', C::Search),
    named(
        "calendars",
        "calendars shown as busy time (ICS links)",
        C::Calendars,
    ),
    command("quit", "quit Janner", 'q', C::Quit),
];

/// The fuzzy matcher, built once: the palette matches on every keystroke.
fn matcher() -> &'static SkimMatcherV2 {
    static MATCHER: LazyLock<SkimMatcherV2> = LazyLock::new(SkimMatcherV2::default);
    &MATCHER
}

/// The commands matching `query` (fuzzy, on the name), best first; all of
/// them, in order, for an empty query.
pub fn palette_matches(query: &str) -> Vec<&'static PaletteCommand> {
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

/// The help's keys for quitting, the TUI's: the GUI shows its ⌘Q there
/// (it quits on that alone).
pub const QUIT_KEYS: &str = "q  Ctrl+C";

/// The help: every key, in two columns of groups.
pub type Group = (&'static str, &'static [(&'static str, &'static str)]);

pub const HELP_LEFT: &[Group] = &[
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
            ("D", "its description"),
            ("t", "for today (:schedule-tomorrow)"),
            ("o", "book a slot (:book-next)"),
            ("p", "move to a project"),
            ("x", "done, or reopen"),
            ("-", "drop, or reopen"),
            ("d", "delete"),
            ("J  K", "move it down / up in its project"),
            ("S", "add a section to the project"),
            ("F", "focus on an area (the next; off)"),
            ("H  L", "board: move the card along"),
            ("Enter", "on a section: fold / unfold"),
            ("z", "archive a project"),
            ("u  U", "undo, redo"),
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

pub const HELP_RIGHT: &[Group] = &[
    (
        "Panes",
        &[
            ("Ctrl+H  Ctrl+L", "pane left / right"),
            ("Tab  Shift+Tab", "next / previous pane"),
            ("e  Enter", "details: edit the field"),
            ("Ctrl+D  Ctrl+U", "scroll the details"),
            ("Enter", "go in: the list, a task's details"),
            ("Esc", "a level up, then the sidebar"),
            ("n  D", "sidebar: note on, describe a project"),
            ("Backspace", "back to the sidebar"),
            ("↑↓  j k", "move"),
            ("Home End  g G", "first / last"),
            ("1 … 8", "Overview, Inbox … Dailies"),
            ("←→  h l", "day (week, month)"),
            ("[  ]", "week / month before, after"),
            (".", "hide or show closed and archived"),
            ("<  >", "move the pane's border"),
        ],
    ),
    (
        "Dailies (8)",
        &[
            ("1 … 5  0", "rate it; 0 not done; again clears"),
            ("←→  h l  t", "day before / after / today"),
            ("a  e  d", "add, rename, remove a daily"),
            ("J  K", "move it down / up"),
        ],
    ),
    (
        "Janner",
        &[
            ("/", "search tasks and notes"),
            (":", "command palette; and only there:"),
            ("", "board, new-project, new-area,"),
            ("", "book-next, schedule-tomorrow, hints,"),
            ("", "pomodoro, color, calendars"),
            ("?", "this help"),
            (QUIT_KEYS, "quit"),
        ],
    ),
];
