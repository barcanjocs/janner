//! What a front end offers, by name and by key: the palette's commands,
//! each standing for the key that does it, and the help's keys in groups.
//! A front end runs a command as its key, so the two can't drift apart.

use std::sync::LazyLock;

use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;

/// A command: its name (typed after `/`), what it does, and its key,
/// which is what it runs, so a command can never drift from its key. The
/// rare ones have no key: a front end runs them by name
/// (`Command::key` is `None`).
pub struct Command {
    pub name: &'static str,
    pub description: &'static str,
    pub key: Option<char>,
}

const fn command(name: &'static str, description: &'static str, key: char) -> Command {
    Command {
        name,
        description,
        key: Some(key),
    }
}

/// A command found by name in the palette alone.
const fn named(name: &'static str, description: &'static str) -> Command {
    Command {
        name,
        description,
        key: None,
    }
}

/// Everything the palette offers, in the order it lists them: the views
/// first, then what is used most.
pub const COMMANDS: &[Command] = &[
    command("overview", "what needs a decision", '1'),
    command("inbox", "tasks with no project yet", '2'),
    command("today", "today, and how it's going", '3'),
    command("tomorrow", "tomorrow, to plan it", '4'),
    command("week", "the week, by day", '5'),
    command("month", "the month, a box a day", '6'),
    command("projects", "every task, by project", '7'),
    command("dailies", "rate the day, 1 to 5 each", '8'),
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
    named("schedule-tomorrow", "for tomorrow, or no day"),
    command("move", "move to a project", 'p'),
    command("book", "book a time slot", 'o'),
    named("book-next", "the soonest free slot today"),
    command("add", "add a task", 'a'),
    command("capture", "to the Inbox, to sort later", 'c'),
    command("subtask", "add a subtask", 'A'),
    command("edit", "edit task, rename project", 'e'),
    command("note", "write a note on the task", 'n'),
    command("done", "mark done, or reopen", 'x'),
    command("drop", "drop, or reopen", '-'),
    command("delete", "delete task or project", 'd'),
    command("section", "add a section to the project", 'S'),
    named("board", "the project as a board, or a list"),
    named("new-project", "add a project"),
    named("new-area", "add an area"),
    command("focus-area", "narrow the days to an area, or not", 'F'),
    command("move-down", "move it down in its project", 'J'),
    command("move-up", "move it up in its project", 'K'),
    command("archive", "archive or unarchive", 'z'),
    command("undo", "undo the last change", 'u'),
    command("closed", "show or hide closed", '.'),
    command("help", "show all keys", '?'),
    named("hints", "explanations on or off"),
    named("pomodoro", "pomodoros off, hard or soft, and their minutes"),
    command("quit", "quit Janner", 'q'),
];

/// The fuzzy matcher, built once: the palette matches on every keystroke.
fn matcher() -> &'static SkimMatcherV2 {
    static MATCHER: LazyLock<SkimMatcherV2> = LazyLock::new(SkimMatcherV2::default);
    &MATCHER
}

/// The commands matching `query` (fuzzy, on the name), best first; all of
/// them, in order, for an empty query.
pub fn palette_matches(query: &str) -> Vec<&'static Command> {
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
            ("t", "for today (/schedule-tomorrow)"),
            ("o", "book a slot (/book-next)"),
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

pub const HELP_RIGHT: &[Group] = &[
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
            ("1 … 8", "Overview, Inbox … Dailies"),
            ("←→  h l", "day (week, month)"),
            ("[  ]", "week / month before, after"),
            (".", "show closed and archived"),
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
            ("/", "command palette; and only there:"),
            ("", "board, new-project, new-area,"),
            ("", "book-next, schedule-tomorrow, hints,"),
            ("", "pomodoro"),
            ("?", "this help"),
            ("q  Ctrl+C", "quit"),
        ],
    ),
];
