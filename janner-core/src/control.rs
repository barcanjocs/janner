//! What the keys do, once for both front ends: a key, where it's pressed
//! (`Pane`, and the view the cursor's on), gives a `Command`, which each
//! front end runs its way (the TUI's status line, the GUI's
//! notifications). The palette's commands are `Command`s too
//! (commands.rs), so a key and its name always do the same.
//!
//! The front ends keep what's theirs: the input box's and the overlays'
//! own keys, the focus view, and just after work ends 1–5 rating it.

use crate::cursor::Cursor;
use crate::session::Detour;
use crate::task::Status;
use crate::views::View;

/// A key, as both front ends read theirs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Esc,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Tab,
    BackTab,
    Backspace,
    CtrlH,
    CtrlL,
    CtrlD,
    CtrlU,
    CtrlC,
}

/// The three panes: the keys go to one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Sidebar,
    List,
    Details,
}

/// How far `{` and `}` move the running session's start.
pub use crate::db::SHIFT_MINUTES;

/// What a key (or the palette) asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// The TUI's `q`; the GUI quits on ⌘Q alone.
    Quit,
    Help,
    Palette,
    ShowView(View),
    /// Tab and Shift+Tab: the next pane round (the TUI skips the details
    /// when they're hidden), and back.
    NextPane,
    PreviousPane,
    /// Ctrl+H, Ctrl+L: the pane to the left, to the right.
    PaneLeft,
    PaneRight,
    /// Esc in the details, Enter in the sidebar: the list.
    ToList,
    /// Backspace: the sidebar.
    ToSidebar,
    /// Esc in a project's or an area's list: no task selected, so the
    /// details show its page.
    Deselect,
    /// Ctrl+D, Ctrl+U: the details scrolled down, up.
    ScrollDetails(isize),
    MoveInSidebar(isize),
    /// In the details, the item picked, and it opened.
    MoveItem(isize),
    OpenItem,
    MoveBy(isize),
    MoveInMonth(isize),
    /// Home and End: the first row, the last.
    SelectEnd(bool),
    MoveColumn(isize),
    /// H and L on a board: the card a column left, right.
    MoveCard(bool),
    MoveDay(isize),
    MoveWeek(i64),
    MoveMonth(i64),
    /// F: an area in focus, the next, or none.
    CycleFocus,
    /// J and K in the sidebar: the area down, up (`true` up).
    MoveArea(bool),
    /// J and K in the list: the task or section down, up (`true` up).
    MoveSelected(bool),
    /// Enter on a section's heading: folded or open.
    ToggleFolded,
    AddSection,
    Add,
    AddSubtask,
    Edit,
    Delete,
    Archive,
    /// A missed task let go of: still open, on no day (`v`).
    LetGo,
    Undo,
    /// What undo took back, put back (`U`).
    Redo,
    /// The selected task taken off a day (the week's or month's menu).
    TakeOff(chrono::NaiveDate),
    ToggleClosed,
    /// W: a box to work on something new.
    WorkNew,
    Capture,
    FocusView,
    NudgeDivider(bool),
    Stop,
    Detour(Detour),
    Resume,
    ShiftStart(i64),
    /// w: work on the selected task (on the running one, stop).
    WorkOnSelected,
    Note,
    /// The selected task's description, to write.
    Describe,
    /// t: booked today (0) or, by name, tomorrow (1); again, unbooked.
    Schedule(u64),
    ProjectPicker,
    /// o: the booking picker.
    Book,
    /// By name: booked at the soonest free time.
    BookNext,
    ToggleStatus(Status),
    /// By name: a project's list as a board, or back.
    Board,
    /// By name, and a project's or an area's menu: the area or project
    /// shown (else the selected task's project) as Markdown, saved by the
    /// front end (export.rs).
    Export,
    NewProject,
    NewArea,
    Hints,
    Pomodoro,
    /// The selected project's colour, to pick.
    ProjectColor,
    /// The calendars' links, to set.
    Calendars,
    /// The search box (`/`).
    Search,
    /// The Dailies' list: the selected daily rated 0–5 on the day shown.
    RateDaily(u8),
    DailyDay(i64),
    DailyToday,
    AddDaily,
    RenameDaily,
    RemoveDaily,
    /// J and K there: the daily down, up (`true` up).
    MoveDaily(bool),
}

/// What `key` asks for, pressed in `pane` with the cursor as it is;
/// `None` when it's nothing here.
pub fn command_for(key: Key, pane: Pane, cursor: &Cursor) -> Option<Command> {
    use Command as C;
    use Key as K;
    let view = cursor.view;
    let (week, month) = (view == View::Week, view == View::Month);
    let (grid, board) = (cursor.is_grid(), cursor.is_board());
    let (sidebar, list, details) = (
        pane == Pane::Sidebar,
        pane == Pane::List,
        pane == Pane::Details,
    );
    // The Dailies' own, on its list (its views still pick views).
    if view == View::Dailies && list {
        let daily = match key {
            K::Char(c @ '0'..='5') => Some(C::RateDaily(c as u8 - b'0')),
            K::Left | K::Char('h' | '[') => Some(C::DailyDay(-1)),
            K::Right | K::Char('l' | ']') => Some(C::DailyDay(1)),
            K::Char('t') => Some(C::DailyToday),
            K::Char('a') => Some(C::AddDaily),
            K::Char('e') | K::Enter => Some(C::RenameDaily),
            K::Char('d') => Some(C::RemoveDaily),
            K::Char('J') => Some(C::MoveDaily(false)),
            K::Char('K') => Some(C::MoveDaily(true)),
            _ => None,
        };
        if daily.is_some() {
            return daily;
        }
    }
    Some(match key {
        K::Char('q') | K::CtrlC => C::Quit,
        K::CtrlD => C::ScrollDetails(1),
        K::CtrlU => C::ScrollDetails(-1),
        K::Char('?') => C::Help,
        K::Char('/') => C::Search,
        K::Char(':') => C::Palette,
        K::Char(c @ '1'..='8') => C::ShowView(View::FIXED[c as usize - '1' as usize]),
        K::Tab => C::NextPane,
        K::BackTab => C::PreviousPane,
        K::CtrlH => C::PaneLeft,
        K::CtrlL => C::PaneRight,
        K::Esc if details => C::ToList,
        // Esc goes a level up: in the list, to the day or the period or
        // the page, then out to the sidebar.
        K::Esc if list && cursor.can_step_out() => C::Deselect,
        K::Esc if list => C::ToSidebar,
        K::Backspace => C::ToSidebar,
        K::Down | K::Char('j') if sidebar => C::MoveInSidebar(1),
        K::Up | K::Char('k') if sidebar => C::MoveInSidebar(-1),
        K::Home | K::Char('g') if sidebar => C::MoveInSidebar(isize::MIN),
        K::End | K::Char('G') if sidebar => C::MoveInSidebar(isize::MAX),
        K::Enter if sidebar => C::ToList,
        K::Down | K::Char('j') if details => C::MoveItem(1),
        K::Up | K::Char('k') if details => C::MoveItem(-1),
        K::Home | K::Char('g') if details => C::MoveItem(isize::MIN),
        K::End | K::Char('G') if details => C::MoveItem(isize::MAX),
        K::Enter | K::Char('e') if details => C::OpenItem,
        K::Down | K::Char('j') if month => C::MoveInMonth(1),
        K::Up | K::Char('k') if month => C::MoveInMonth(-1),
        K::Down | K::Char('j') => C::MoveBy(1),
        K::Up | K::Char('k') => C::MoveBy(-1),
        K::Home | K::Char('g') => C::SelectEnd(false),
        K::End | K::Char('G') => C::SelectEnd(true),
        K::Left | K::Char('h') if board && list => C::MoveColumn(-1),
        K::Right | K::Char('l') if board && list => C::MoveColumn(1),
        K::Char('H') if board && !sidebar => C::MoveCard(false),
        K::Char('L') if board && !sidebar => C::MoveCard(true),
        K::Char('F') => C::CycleFocus,
        K::Char('J') if sidebar => C::MoveArea(false),
        K::Char('K') if sidebar => C::MoveArea(true),
        K::Left | K::Char('h') if grid && list => C::MoveDay(-1),
        K::Right | K::Char('l') if grid && list => C::MoveDay(1),
        K::Char('[') if week => C::MoveWeek(-1),
        K::Char(']') if week => C::MoveWeek(1),
        K::Char('[') if month => C::MoveMonth(-1),
        K::Char(']') if month => C::MoveMonth(1),
        K::Enter if !sidebar && cursor.selected_section().is_some() => C::ToggleFolded,
        // In an area, a project's heading: Enter opens the project.
        K::Enter if list && let Some(id) = cursor.selected_project_heading() => {
            C::ShowView(View::Project(Some(id)))
        }
        K::Char('J') if !sidebar => C::MoveSelected(false),
        K::Char('K') if !sidebar => C::MoveSelected(true),
        K::Char('S') => C::AddSection,
        K::Char('a') => C::Add,
        K::Char('e') => C::Edit,
        K::Char('d') => C::Delete,
        K::Char('z') => C::Archive,
        K::Char('v') => C::LetGo,
        K::Char('u') => C::Undo,
        K::Char('U') => C::Redo,
        K::Char('.') => C::ToggleClosed,
        K::Char('W') => C::WorkNew,
        K::Char('c') => C::Capture,
        K::Char('f') => C::FocusView,
        K::Char('<') => C::NudgeDivider(false),
        K::Char('>') => C::NudgeDivider(true),
        K::Char('s') => C::Stop,
        K::Char('i') => C::Detour(Detour::Interruption),
        K::Char('b') => C::Detour(Detour::Break),
        K::Char('m') => C::Detour(Detour::Meeting),
        K::Char('r') => C::Resume,
        K::Char('{') => C::ShiftStart(-SHIFT_MINUTES),
        K::Char('}') => C::ShiftStart(SHIFT_MINUTES),
        // On a project or an area: a note on it, its description.
        K::Char('n') if sidebar && cursor.scope(pane).is_some() => C::Note,
        K::Char('D') if sidebar && cursor.scope(pane).is_some() => C::Describe,
        // The rest are for tasks, in the list or its details.
        _ if sidebar => return None,
        K::Char('w') => C::WorkOnSelected,
        // Enter goes in, as from the sidebar: the task's details (e edits).
        K::Enter => C::PaneRight,
        K::Char('A') => C::AddSubtask,
        K::Char('n') => C::Note,
        K::Char('D') => C::Describe,
        K::Char('t') => C::Schedule(0),
        K::Char('p') => C::ProjectPicker,
        K::Char('o') => C::Book,
        K::Char('x') => C::ToggleStatus(Status::Done),
        K::Char('-') => C::ToggleStatus(Status::Dropped),
        // In progress without a session: the `[~]` it shows.
        K::Char('~') => C::ToggleStatus(Status::Doing),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::planner::Planner;

    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn cursor_on(view: View) -> (Planner, Cursor, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "janner-control-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let planner = Planner::new(Db::open_at(&dir.join("janner.db")).unwrap()).unwrap();
        let mut cursor = Cursor::new(&planner);
        cursor.view = view;
        cursor.rebuild(&planner, true);
        (planner, cursor, dir)
    }

    #[test]
    fn a_key_means_what_its_pane_and_view_say() {
        let (_p, list, dir) = cursor_on(View::Today);
        let on = |key, pane| command_for(key, pane, &list);
        assert_eq!(
            on(Key::Char('3'), Pane::List),
            Some(Command::ShowView(View::Today))
        );
        // j moves in the pane it's pressed in.
        assert_eq!(
            on(Key::Char('j'), Pane::Sidebar),
            Some(Command::MoveInSidebar(1))
        );
        assert_eq!(
            on(Key::Char('j'), Pane::Details),
            Some(Command::MoveItem(1))
        );
        assert_eq!(on(Key::Char('j'), Pane::List), Some(Command::MoveBy(1)));
        // Task keys aren't the sidebar's; J K there move an area.
        assert_eq!(on(Key::Char('x'), Pane::Sidebar), None);
        assert_eq!(
            on(Key::Char('x'), Pane::List),
            Some(Command::ToggleStatus(Status::Done))
        );
        assert_eq!(
            on(Key::Char('~'), Pane::List),
            Some(Command::ToggleStatus(Status::Doing))
        );
        assert_eq!(
            on(Key::Char('K'), Pane::Sidebar),
            Some(Command::MoveArea(true))
        );
        let _ = std::fs::remove_dir_all(dir);
        // The Dailies' list: numbers rate, h l the day; its views still pick views.
        let (_p, dailies, dir) = cursor_on(View::Dailies);
        let on = |key| command_for(key, Pane::List, &dailies);
        assert_eq!(on(Key::Char('4')), Some(Command::RateDaily(4)));
        assert_eq!(on(Key::Char('0')), Some(Command::RateDaily(0)));
        assert_eq!(on(Key::Char('[')), Some(Command::DailyDay(-1)));
        assert_eq!(on(Key::Char('7')), Some(Command::ShowView(View::Projects)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn every_palette_command_with_a_key_runs_what_the_key_does() {
        // Where its key does it: the list, on Today (the views' keys, and
        // the tasks').
        let (_p, cursor, dir) = cursor_on(View::Today);
        for command in crate::commands::COMMANDS {
            let Some(key) = command.key else { continue };
            assert_eq!(
                command_for(Key::Char(key), Pane::List, &cursor),
                Some(command.run),
                "/{}",
                command.name
            );
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
