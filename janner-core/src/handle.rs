//! What a command does, once for both front ends: from the selection
//! (the cursor and the focused pane) to the planner's actions, as a list
//! of `Effect`s the front end carries out in order: a change to record
//! and say (`Act`), the input box to open, something to say, settings to
//! keep. What only a front end can do (panes, overlays, scrolling, its
//! pickers) comes back as `Front`, for it to handle as before.

use crate::actions::Done;
use crate::control::{Command, Pane};
use crate::cursor::Cursor;
use crate::db::DbError;
use crate::input::Purpose;
use crate::planner::Planner;
use crate::quick_add;
use crate::settings::Settings;
use crate::task::NoteOn;
use crate::views::{Heading, Row, View};

/// What's left to do once the planner has changed: given it, the cursor
/// and the settings, more effects.
pub type Then = Box<dyn FnOnce(&mut Planner, &mut Cursor, &mut Settings) -> Vec<Effect>>;

/// One thing for a front end to do. Made and carried out at once, so
/// `Act`'s size doesn't matter.
#[allow(clippy::large_enum_variant)]
pub enum Effect {
    /// An action's outcome: recorded and said (the front end's `act`),
    /// or its error shown.
    Act(Result<Done, DbError>),
    /// The input box for `purpose`, holding `text`, the cursor `at` that
    /// many characters in.
    Open {
        purpose: Purpose,
        text: String,
        at: usize,
    },
    Notice(String),
    Error(String),
    /// The settings changed: kept (a failure to save, said).
    SaveSettings,
    /// `row` selected, where it is.
    Select(Row),
    /// Undo happened: whatever the front end asked about the work undone
    /// (rating its focus) let go.
    Undone,
    /// Run after what came before, on the planner as it is then.
    Then(Then),
    /// An export (export.rs), for the front end to save where it saves
    /// them and say where.
    Export(crate::export::Export),
    /// Not core's to do: the front end's own command.
    Front(Command),
}

/// Where the selection is: the focused pane, and the planner and cursor.
pub struct Here<'a> {
    pub planner: &'a mut Planner,
    pub cursor: &'a mut Cursor,
    pub settings: &'a mut Settings,
    pub pane: Pane,
}

fn notice(text: impl Into<String>) -> Vec<Effect> {
    vec![Effect::Notice(text.into())]
}

fn error(text: impl Into<String>) -> Vec<Effect> {
    vec![Effect::Error(text.into())]
}

fn open(purpose: Purpose, text: String) -> Vec<Effect> {
    let at = text.chars().count();
    vec![Effect::Open { purpose, text, at }]
}

/// The box opened with `text`, the cursor at its start (a line whose
/// `p:` or `on:` follows where the title goes).
fn open_at_start(purpose: Purpose, text: String) -> Vec<Effect> {
    vec![Effect::Open {
        purpose,
        text,
        at: 0,
    }]
}

impl Cursor {
    /// The project the focused pane is on: the sidebar's, the list's
    /// heading, or the details' page.
    pub fn selected_project(&self, pane: Pane) -> Option<i64> {
        match pane {
            Pane::Sidebar => match self.view {
                View::Project(id) => id,
                _ => None,
            },
            Pane::List => match self.selected_row()? {
                Row::Heading(Heading::Project(id)) => id,
                _ => None,
            },
            Pane::Details => match self.scope(pane)? {
                NoteOn::Project(id) => Some(id),
                _ => None,
            },
        }
    }

    /// The area the sidebar is on, or the details' page.
    pub fn selected_area(&self, pane: Pane) -> Option<i64> {
        match (pane, self.view) {
            (Pane::Sidebar, View::Area(id)) => Some(id),
            (Pane::Details, _) => match self.scope(pane)? {
                NoteOn::Area(id) => Some(id),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether the keys in `pane` act on the list's selected row: the
    /// list's, and the details' unless they show a page (whose project
    /// or area they act on instead, as the sidebar's).
    pub fn on_rows(&self, pane: Pane) -> bool {
        match pane {
            Pane::List => true,
            Pane::Details => self.scope(pane).is_none(),
            Pane::Sidebar => false,
        }
    }

    /// What `a` and `W` start the line with: the `p:` or `on:` of where
    /// the selection is (a day picked in the week or month, the section in
    /// a project).
    pub fn add_context(&self, planner: &Planner, pane: Pane) -> String {
        let today = planner.today();
        let heading = match (pane, self.view) {
            (Pane::Sidebar, View::Today) => Some(Heading::Day(today)),
            // Planning tomorrow: what's added is for then.
            (_, View::Tomorrow) => Some(Heading::Day(today + chrono::Days::new(1))),
            (Pane::List | Pane::Details, View::Project(id)) => match self.current_heading() {
                Some(section @ Heading::Section(_)) => Some(section),
                _ => Some(Heading::Project(id)),
            },
            (_, View::Project(id)) => Some(Heading::Project(id)),
            (Pane::Sidebar, _) => None,
            (_, View::Week | View::Month) => Some(Heading::Day(self.selected_day(planner))),
            (Pane::List | Pane::Details, _) => self.current_heading(),
        };
        planner.add_line_for(heading)
    }
}

/// What `command` comes to, where the selection is.
pub fn handle(here: Here, command: Command) -> Vec<Effect> {
    use Command as C;
    let Here {
        planner,
        cursor,
        settings,
        pane,
    } = here;
    // The list's task, unless the details show a page: then theirs.
    let task_id = cursor
        .selected_task(planner)
        .filter(|_| pane != Pane::Details || cursor.on_rows(pane))
        .map(|t| t.id);
    // With none selected in a project's or an area's list, its title is
    // what's picked: e, d and z act on it, as from the sidebar.
    if pane == Pane::List
        && cursor.unselected()
        && matches!(cursor.view, View::Project(Some(_)) | View::Area(_))
        && matches!(command, C::Edit | C::Delete | C::Archive)
    {
        let here = Here {
            planner,
            cursor,
            settings,
            pane: Pane::Sidebar,
        };
        return handle(here, command);
    }
    // A task's keys, with none selected (a project's page showing).
    if pane == Pane::List
        && cursor.unselected()
        && matches!(
            command,
            C::Edit
                | C::Delete
                | C::Archive
                | C::ToggleStatus(_)
                | C::MoveSelected(_)
                | C::MoveCard(_)
                | C::ToggleFolded
        )
    {
        return error("Pick a task first: j, or a click.");
    }
    match command {
        C::Deselect => {
            cursor.step_out();
            Vec::new()
        }
        C::Capture => open(Purpose::Capture, String::new()),
        C::NewArea => open(Purpose::AddArea, String::new()),
        C::AddDaily => open(Purpose::AddDaily, String::new()),
        C::NewProject => open_at_start(Purpose::AddProject, planner.new_project_line(cursor.view)),
        C::Add => match cursor.view {
            View::Dailies => open(Purpose::AddDaily, String::new()),
            // An area holds projects, not tasks: a adds a project to it.
            View::Area(_) => {
                open_at_start(Purpose::AddProject, planner.new_project_line(cursor.view))
            }
            _ => open_at_start(
                Purpose::Add { parent: None },
                cursor.add_context(planner, pane),
            ),
        },
        C::WorkNew => open_at_start(Purpose::Work, cursor.add_context(planner, pane)),
        C::AddSubtask => match cursor.selected_task(planner) {
            // A subtask's subtasks are its task's.
            Some(task) => {
                let parent = task.parent_id.unwrap_or(task.id);
                open(
                    Purpose::Add {
                        parent: Some(parent),
                    },
                    String::new(),
                )
            }
            None => error("Select a task to add a subtask to."),
        },
        // On a project or an area picked in the sidebar: its own.
        C::Note if let Some(on) = cursor.scope(pane) => open(Purpose::NoteOn(on), String::new()),
        C::Describe if let Some(on) = cursor.scope(pane) => {
            open(Purpose::DescribeOn(on), planner.description_of(on))
        }
        C::Note => match task_id {
            Some(id) => open(Purpose::Note(id), String::new()),
            None => error("Select a task to write a note on."),
        },
        C::Describe => match cursor.selected_task(planner) {
            Some(task) => open(
                Purpose::Describe(task.id),
                task.description.clone().unwrap_or_default(),
            ),
            None => error("Select a task to describe."),
        },
        C::Edit => edit(planner, cursor, pane),
        C::AddSection => {
            let project = match cursor.view {
                View::Project(Some(id)) => Some(id),
                _ => cursor
                    .selected_project(pane)
                    .or_else(|| cursor.selected_task(planner).and_then(|t| t.project_id))
                    .or_else(|| {
                        let id = cursor.selected_section()?;
                        Some(planner.section(Some(id))?.project_id)
                    }),
            };
            match project {
                Some(project) => open(Purpose::AddSection(project), String::new()),
                None => error("Sections are in a project: pick one first."),
            }
        }
        C::Pomodoro => open(Purpose::Pomodoro, settings.pomodoro.line()),
        C::Calendars => open(Purpose::Calendars, settings.calendars.clone()),
        C::ProjectColor => {
            let project = cursor
                .selected_project(pane)
                .or_else(|| cursor.selected_task(planner).and_then(|t| t.project_id));
            match project.and_then(|id| planner.project(Some(id))) {
                Some(project) => {
                    let mut effects = open(
                        Purpose::Rename(project.id),
                        project_line(planner, project.id),
                    );
                    effects.push(Effect::Notice(
                        "c: and a colour: red, orange, yellow, green, teal, blue, indigo, purple, \
                         pink, grey or none."
                            .to_string(),
                    ));
                    effects
                }
                None => error("Pick a project (or one of its tasks) for its colour."),
            }
        }
        C::RenameDaily => match cursor.selected_daily().and_then(|id| planner.daily(id)) {
            Some(daily) => open(Purpose::RenameDaily(daily.id), daily.name.clone()),
            None => Vec::new(),
        },
        C::RemoveDaily => match cursor.selected_daily() {
            Some(id) => vec![Effect::Act(planner.remove_daily(id))],
            None => Vec::new(),
        },
        C::MoveDaily(up) => match cursor.selected_daily() {
            Some(id) => vec![
                Effect::Act(planner.move_daily(id, up)),
                Effect::Select(Row::Daily(id)),
            ],
            None => Vec::new(),
        },
        C::RateDaily(rating) => {
            let Some(id) = cursor.selected_daily() else {
                return error("Nothing to rate yet: a adds a daily.");
            };
            let day = cursor.daily_day(planner);
            vec![
                Effect::Act(planner.rate_daily(id, day, rating)),
                // Rated (not taken back): on to the next.
                Effect::Then(Box::new(move |planner, cursor, _| {
                    if planner.daily_rating(id, day) == Some(rating) {
                        cursor.move_by(1);
                    }
                    Vec::new()
                })),
            ]
        }
        C::TakeOff(day) => match task_id {
            Some(id) => vec![Effect::Act(planner.take_off_day(id, day))],
            None => error("Select a task to take off a day."),
        },
        C::Schedule(days) => match task_id {
            Some(id) => vec![Effect::Act(planner.toggle_day(id, days))],
            None => error("Select a task to book."),
        },
        C::BookNext => match task_id {
            Some(id) => {
                let day = cursor.planned_day(planner);
                vec![Effect::Act(planner.book_next(id, day))]
            }
            None => error("Select a task to book."),
        },
        C::ToggleStatus(status) => match task_id {
            Some(id) => vec![Effect::Act(planner.toggle_status(id, status))],
            None => Vec::new(),
        },
        C::WorkOnSelected => {
            let Some(id) = task_id else {
                return error("Select a task to work on, or W for something new.");
            };
            // On the task that runs: stop.
            match planner.running().is_some_and(|s| s.task_id == Some(id)) {
                true => vec![Effect::Act(planner.stop())],
                false => vec![Effect::Act(planner.work_on(id))],
            }
        }
        C::Stop => match planner.running() {
            None => notice("Nothing is being worked on."),
            Some(_) => vec![Effect::Act(planner.stop())],
        },
        C::Detour(detour) => {
            let back = match planner.last_work_task() {
                Some(task) => format!(" r goes back to {}.", task.title),
                None => String::new(),
            };
            let result = planner.step_away(detour).map(|mut done| {
                done.summary.push_str(&back);
                done
            });
            vec![Effect::Act(result)]
        }
        C::Resume => match planner.last_work_task() {
            // Nothing to go back to is news, not a mistake.
            None => notice("No work to go back to yet."),
            Some(task)
                if planner
                    .running()
                    .is_some_and(|s| s.task_id == Some(task.id)) =>
            {
                notice(format!("Already working on {}.", task.title))
            }
            Some(_) => vec![Effect::Act(planner.resume())],
        },
        C::ShiftStart(minutes) => vec![Effect::Act(planner.shift_start(minutes))],
        C::MoveCard(right) => {
            let Some(id) = task_id else {
                return Vec::new();
            };
            let column = cursor.week_day;
            let to = match right {
                true => (column + 1).min(2),
                false => column.saturating_sub(1),
            };
            vec![
                Effect::Act(planner.move_to_column(id, to)),
                Effect::Select(Row::Task(id)),
            ]
        }
        C::MoveSelected(up) => {
            if let Some(id) = cursor.selected_section() {
                return vec![
                    Effect::Act(planner.move_section(id, up)),
                    Effect::Select(Row::Heading(Heading::Section(id))),
                ];
            }
            let Some(id) = task_id else {
                return Vec::new();
            };
            if cursor.view.by_day() || cursor.view == View::Overview {
                return error("Tasks are put in order in their project's list.");
            }
            let result = match cursor.is_board() {
                true => planner.move_card(id, up),
                false => planner.move_task(id, up),
            };
            vec![Effect::Act(result), Effect::Select(Row::Task(id))]
        }
        C::MoveArea(up) => {
            if let Some(id) = cursor.selected_area(pane) {
                vec![Effect::Act(planner.move_area(id, up))]
            } else if let Some(id) = cursor.selected_project(pane) {
                vec![Effect::Act(planner.move_project(id, up))]
            } else {
                Vec::new()
            }
        }
        C::ToggleFolded => match cursor.selected_section() {
            Some(id) => vec![
                Effect::Act(planner.toggle_folded(id)),
                Effect::Select(Row::Heading(Heading::Section(id))),
            ],
            None => Vec::new(),
        },
        C::Archive => {
            // `z` on a task that missed its bookings: let them go.
            if let Some(task) = cursor.selected_task(planner)
                && cursor.on_rows(pane)
                && !planner.missed(task).is_empty()
            {
                let id = task.id;
                return vec![Effect::Act(planner.let_go_missed(id))];
            }
            let Some(id) = cursor.selected_project(pane) else {
                return error("Select a project to archive, in the sidebar.");
            };
            let Some(project) = planner.project(Some(id)) else {
                return Vec::new();
            };
            let archive = project.archived_at.is_none();
            let hidden = archive && !cursor.show_closed;
            let result = planner.set_archived(id, archive).map(|mut done| {
                if hidden {
                    done.summary = format!(
                        "{}; . shows archived projects.",
                        done.summary.trim_end_matches('.')
                    );
                }
                done
            });
            vec![Effect::Act(result)]
        }
        C::Delete => delete(planner, cursor, pane),
        C::Undo => {
            // What it takes back, as that change said it ("Finished x.").
            let said = planner
                .undo_said()
                .map(|s| s.trim_end_matches('.').to_string());
            match planner.undo() {
                Ok(true) => {
                    cursor.rebuild(planner, true);
                    let more = match planner.undo_depth() {
                        0 => String::new(),
                        n => format!(" u again for the one before ({n} left)."),
                    };
                    let text = match said {
                        Some(said) => format!("Undid: {said}.{more}"),
                        None => format!("Undone.{more}"),
                    };
                    vec![Effect::Undone, Effect::Notice(text)]
                }
                Ok(false) => notice("Nothing to undo."),
                Err(e) => error(e.to_string()),
            }
        }
        C::Redo => {
            let said = planner
                .redo_said()
                .map(|s| s.trim_end_matches('.').to_string());
            match planner.redo() {
                Ok(true) => {
                    cursor.rebuild(planner, true);
                    let more = match planner.redo_depth() {
                        0 => String::new(),
                        n => format!(" U again for the next ({n} left)."),
                    };
                    let text = match said {
                        Some(said) => format!("Redid: {said}.{more}"),
                        None => format!("Redone.{more}"),
                    };
                    vec![Effect::Notice(text)]
                }
                Ok(false) => notice("Nothing to redo."),
                Err(e) => error(e.to_string()),
            }
        }
        C::Board => {
            if !cursor.toggle_board(planner) {
                return error("A board is a project's: pick one in the sidebar.");
            }
            settings.set_boards(&cursor.boards);
            let said = match cursor.is_board() {
                true => "A board: H L move a card along, J K up and down. :board for the list.",
                false => "The list. :board for the board.",
            };
            vec![Effect::SaveSettings, Effect::Notice(said.to_string())]
        }
        C::Export => {
            // The area shown: its projects.
            if let View::Area(id) = cursor.view {
                return match crate::export::area(&planner.records(), id, planner.now()) {
                    Some(export) => vec![Effect::Export(export)],
                    None => Vec::new(),
                };
            }
            // The project shown, else the one picked in a list of them,
            // else the selected task's.
            let project = match cursor.view {
                View::Project(id) => Some(id),
                _ => cursor.selected_project(pane).map(Some).or_else(|| {
                    let task = cursor.selected_task(planner)?;
                    let top = task
                        .parent_id
                        .and_then(|id| planner.task(id))
                        .unwrap_or(task);
                    top.project_id.map(Some)
                }),
            };
            let Some(project) = project else {
                return error("Open a project or an area to export it, or select a task.");
            };
            match crate::export::project(&planner.records(), project, planner.now()) {
                Some(export) => vec![Effect::Export(export)],
                None => Vec::new(),
            }
        }
        C::Hints => {
            settings.hints = !settings.hints;
            let said = match settings.hints {
                true => "Hints on. :hints hides them.",
                false => "Hints off. :hints shows them; ? shows every key.",
            };
            vec![Effect::SaveSettings, Effect::Notice(said.to_string())]
        }
        C::CycleFocus => cycle_focus(planner, cursor, settings, pane),
        C::ToggleClosed => {
            cursor.toggle_closed(planner);
            Vec::new()
        }
        C::DailyDay(by) => {
            cursor.move_daily_day(by);
            Vec::new()
        }
        C::DailyToday => {
            cursor.daily_offset = 0;
            Vec::new()
        }
        C::MoveColumn(by) => {
            cursor.move_column(by);
            Vec::new()
        }
        other => vec![Effect::Front(other)],
    }
}

/// What opens to edit `on`'s `field` on its page, on its own as a
/// task's field: a project's, or an area's name.
pub fn edit_page_field(
    planner: &Planner,
    on: NoteOn,
    field: crate::details::PageField,
) -> Option<(Purpose, String)> {
    let text = planner.page_field_text(on, field);
    match on {
        NoteOn::Project(id) => Some((Purpose::ProjectField(id, field), text)),
        NoteOn::Area(id) => Some((Purpose::RenameArea(id), text)),
        NoteOn::Task(_) => None,
    }
}

/// A project's line as it's edited: name, `@activity`, `a:area`,
/// `c:colour`, `due:` its due date.
fn project_line(planner: &Planner, id: i64) -> String {
    let Some(project) = planner.project(Some(id)) else {
        return String::new();
    };
    quick_add::format_project(
        &project.name,
        project.activity.as_deref(),
        planner.area(project.area_id).map(|a| a.name.as_str()),
        project.color,
        project.target,
    )
}

/// `e`: what's selected on its own line: an area's or a section's name, a
/// project's line, a task as quick add writes it.
fn edit(planner: &Planner, cursor: &Cursor, pane: Pane) -> Vec<Effect> {
    if let Some(area) = cursor
        .selected_area(pane)
        .and_then(|id| planner.area(Some(id)))
    {
        return open(Purpose::RenameArea(area.id), area.name.clone());
    }
    if cursor.on_rows(pane)
        && let Some(section) = cursor
            .selected_section()
            .and_then(|id| planner.section(Some(id)))
    {
        return open(Purpose::RenameSection(section.id), section.name.clone());
    }
    if let Some(id) = cursor.selected_project(pane) {
        return open(Purpose::Rename(id), project_line(planner, id));
    }
    if cursor.on_rows(pane)
        && let Some(Row::Task(id)) = cursor.selected_row()
        && let Some(task) = planner.task(id)
    {
        // A subtask's project is its task's; quick add doesn't take one
        // for it.
        let place = planner.place_name(task);
        let text = quick_add::format(task, place.as_deref(), &planner.future_slots(id));
        return open(Purpose::Edit(id), text);
    }
    Vec::new()
}

/// `d`: the area, section, project or task selected, deleted; an area in
/// focus, the focus with it.
fn delete(planner: &mut Planner, cursor: &Cursor, pane: Pane) -> Vec<Effect> {
    if let Some(id) = cursor.selected_area(pane) {
        return vec![
            Effect::Act(planner.delete_area(id)),
            Effect::Then(Box::new(move |planner, cursor, settings| {
                if planner.area(Some(id)).is_some() || cursor.focus != Some(id) {
                    return Vec::new();
                }
                cursor.focus = None;
                settings.focus_area = None;
                cursor.rebuild(planner, true);
                vec![Effect::SaveSettings]
            })),
        ];
    }
    if cursor.on_rows(pane)
        && let Some(id) = cursor.selected_section()
    {
        return vec![Effect::Act(planner.delete_section(id))];
    }
    if let Some(id) = cursor.selected_project(pane) {
        return vec![Effect::Act(planner.delete_project(id))];
    }
    match cursor.selected_row() {
        Some(Row::Task(id)) if cursor.on_rows(pane) => vec![Effect::Act(planner.delete_task(id))],
        _ => Vec::new(),
    }
}

/// `F`: on an area in the sidebar, focus on it (again: off); else the
/// next area in focus, and after the last, none.
fn cycle_focus(
    planner: &Planner,
    cursor: &mut Cursor,
    settings: &mut Settings,
    pane: Pane,
) -> Vec<Effect> {
    let areas = planner.areas().iter().map(|a| a.id).collect::<Vec<_>>();
    if areas.is_empty() {
        return error("No areas yet: a:work on a project's line (e) puts it in one.");
    }
    cursor.focus = match cursor.selected_area(pane) {
        Some(id) if cursor.focus == Some(id) => None,
        Some(id) => Some(id),
        None => match cursor
            .focus
            .and_then(|f| areas.iter().position(|&a| a == f))
        {
            Some(at) => areas.get(at + 1).copied(),
            None => areas.first().copied(),
        },
    };
    cursor.rebuild(planner, true);
    settings.focus_area = cursor.focus;
    let said = match planner.area(cursor.focus) {
        Some(area) => format!(
            "Focus: {}. The Overview and the days show its tasks alone; F for the next.",
            area.name
        ),
        None => "No focus: every area's tasks show.".to_string(),
    };
    vec![Effect::SaveSettings, Effect::Notice(said)]
}
