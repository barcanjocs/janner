//! All of the UI: `App`, its state, and `handle_key`. Drawing is in
//! draw.rs, what each view lists in views.rs.
//!
//! The screen is foldly's: a sidebar of views and projects, the list of
//! whichever is selected there, and the selected task's details. Keys act
//! on the focused pane, the sidebar or the list; the details only show.
//!
//! Draw never queries the db: `reload` copies what the views show into
//! `projects` and `tasks` after each change, and `rebuild` lays them out
//! as the sidebar and the current view's rows.

use chrono::{Local, NaiveDate};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::db::{Change, Db, DbError};
use crate::quick_add;
use crate::task::{Project, Status, Task};

use palette::PaletteForm;
use text::fmt_day;
use views::{Entry, Heading, Row, View, week_start};

mod draw;
mod help;
mod modal;
mod palette;
#[cfg(test)]
mod tests;
mod text;
mod views;

pub struct App {
    db: Db,
    projects: Vec<Project>,
    tasks: Vec<Task>,
    /// What keys act on.
    focus: Pane,
    /// The views and projects to pick from; `view` is always one of them.
    sidebar: Vec<Entry>,
    view: View,
    /// What a list view shows, in order; `selected` indexes it.
    rows: Vec<Row>,
    /// What the week shows: a column a day, Monday first, each a heading
    /// and that day's tasks. `week_day` picks the column and `selected`
    /// the row in it.
    columns: Vec<Vec<Row>>,
    week_day: usize,
    /// Weeks from this one that the week view shows.
    week_offset: i64,
    selected: usize,
    /// The task last selected when the view changed, selected again in
    /// the next view that lists it (Tab through views that don't, and
    /// back to it).
    view_task: Option<i64>,
    /// Show done and dropped tasks and archived projects too.
    show_closed: bool,
    /// The line being typed, when one is open.
    input: Option<Input>,
    /// The help screen or the palette, over the view.
    overlay: Option<Overlay>,
    /// The last change, for `u` to undo.
    undo: Option<Change>,
    /// The status line's message until the next key: what just happened,
    /// or the error that stopped it. Errors show here and nowhere else.
    message: Option<Message>,
    /// The day quick add's dates count from and the views' days read
    /// against; renewed on every reload.
    today: NaiveDate,
}

struct Input {
    purpose: Purpose,
    text: String,
    /// In chars, from the start.
    cursor: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pane {
    Sidebar,
    List,
}

#[derive(Clone, Copy)]
enum Purpose {
    Add { parent: Option<i64> },
    Edit(i64),
    Notes(i64),
    Rename(i64),
}

impl Purpose {
    fn label(self) -> &'static str {
        match self {
            Purpose::Add { parent: None } => "Add: ",
            Purpose::Add { parent: Some(_) } => "Add subtask: ",
            Purpose::Edit(_) => "Edit: ",
            Purpose::Notes(_) => "Notes: ",
            Purpose::Rename(_) => "Rename project: ",
        }
    }
}

enum Overlay {
    Help,
    Palette(PaletteForm),
}

enum Message {
    Notice(String),
    Error(String),
}

impl App {
    pub fn new(db: Db) -> Self {
        let today = Local::now().date_naive();
        let mut app = Self {
            db,
            projects: Vec::new(),
            tasks: Vec::new(),
            focus: Pane::List,
            sidebar: Vec::new(),
            view: View::Today,
            rows: Vec::new(),
            columns: Vec::new(),
            week_day: 0,
            week_offset: 0,
            selected: 0,
            view_task: None,
            show_closed: false,
            input: None,
            overlay: None,
            undo: None,
            message: None,
            today,
        };
        app.reload();
        app
    }

    /// Handles one key; returns true when the app should quit.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        if key.kind != KeyEventKind::Press {
            return false;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            return true;
        }
        self.message = None;
        if self.input.is_some() {
            self.input_key(key, ctrl);
            return false;
        }
        // Ctrl+h and Ctrl+l move between the panes, as in Neovim.
        if ctrl && self.overlay.is_none() {
            match key.code {
                KeyCode::Char('h') => self.focus = Pane::Sidebar,
                KeyCode::Char('l') => self.focus = Pane::List,
                _ => {}
            }
            return false;
        }
        match self.overlay {
            // Any key closes the help.
            Some(Overlay::Help) => {
                self.overlay = None;
                false
            }
            Some(Overlay::Palette(_)) => self.palette_key(key.code),
            None => self.list_key(key.code),
        }
    }

    /// Keys on the panes (also what the palette's commands run). Returns
    /// true when the app should quit.
    fn list_key(&mut self, code: KeyCode) -> bool {
        let week = self.view == View::Week;
        let sidebar = self.focus == Pane::Sidebar;
        match code {
            KeyCode::Char('q') => return true,
            KeyCode::Char('?') => self.overlay = Some(Overlay::Help),
            KeyCode::Char('/') => self.open_palette(),
            KeyCode::Char(c @ '1'..='4') => self.show_view(View::FIXED[c as usize - '1' as usize]),
            KeyCode::Tab | KeyCode::BackTab => {
                self.focus = match self.focus {
                    Pane::Sidebar => Pane::List,
                    Pane::List => Pane::Sidebar,
                }
            }
            KeyCode::Backspace => self.focus = Pane::Sidebar,
            KeyCode::Down | KeyCode::Char('j') if sidebar => self.move_in_sidebar(1),
            KeyCode::Up | KeyCode::Char('k') if sidebar => self.move_in_sidebar(-1),
            KeyCode::Home | KeyCode::Char('g') if sidebar => self.move_in_sidebar(isize::MIN),
            KeyCode::End | KeyCode::Char('G') if sidebar => self.move_in_sidebar(isize::MAX),
            KeyCode::Enter if sidebar => self.focus = Pane::List,
            KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
            KeyCode::Home | KeyCode::Char('g') => self.selected = 0,
            KeyCode::End | KeyCode::Char('G') => self.selected = self.row_count().saturating_sub(1),
            KeyCode::Left | KeyCode::Char('h') if week && !sidebar => self.move_day(-1),
            KeyCode::Right | KeyCode::Char('l') if week && !sidebar => self.move_day(1),
            KeyCode::Char('[') if week => self.move_week(-1),
            KeyCode::Char(']') if week => self.move_week(1),
            KeyCode::Char('a') => self.open_add(),
            KeyCode::Char('e') => self.open_edit(),
            KeyCode::Char('d') => self.delete(),
            KeyCode::Char('z') => self.toggle_archived(),
            KeyCode::Char('u') => self.undo(),
            KeyCode::Char('.') => {
                self.show_closed = !self.show_closed;
                self.rebuild(true);
            }
            // The rest are for tasks, in the list.
            _ if sidebar => {}
            KeyCode::Enter => self.open_edit(),
            KeyCode::Char('A') => self.open_add_subtask(),
            KeyCode::Char('n') => self.open_notes(),
            KeyCode::Char('x') => self.toggle_status(Status::Done),
            KeyCode::Char('s') => self.toggle_status(Status::Doing),
            KeyCode::Char('-') => self.toggle_status(Status::Dropped),
            _ => {}
        }
        false
    }

    /// Moves the sidebar's selection, showing what it lands on.
    fn move_in_sidebar(&mut self, delta: isize) {
        let index = self.sidebar_index();
        let last = self.sidebar.len().saturating_sub(1);
        let index = index.saturating_add_signed(delta).min(last);
        if let Some(entry) = self.sidebar.get(index) {
            self.show_view(entry.view);
        }
    }

    /// Where `view` is in the sidebar.
    fn sidebar_index(&self) -> usize {
        self.sidebar
            .iter()
            .position(|e| e.view == self.view)
            .unwrap_or(0)
    }

    /// Switches to `view`, on the selected task (or the one before, see
    /// `view_task`) when it's there too; the week opens on today's column.
    fn show_view(&mut self, view: View) {
        if view == self.view {
            return;
        }
        if let Some(Row::Task(id)) = self.selected_row() {
            self.view_task = Some(id);
        }
        if view == View::Week {
            self.week_offset = 0;
            self.week_day = (self.today - week_start(self.today, 0)).num_days() as usize;
        }
        self.view = view;
        self.selected = 0;
        self.rows = self.build_rows(view);
        self.columns = self.build_columns(self.week_offset);
        if let Some(id) = self.view_task {
            self.select(Row::Task(id), false);
        }
    }

    fn move_day(&mut self, delta: isize) {
        self.week_day = self.week_day.saturating_add_signed(delta).min(6);
        self.move_by(0);
    }

    fn move_week(&mut self, delta: i64) {
        self.week_offset += delta;
        self.selected = 0;
        self.rebuild(false);
    }

    /// The rows the selection moves through: the list's, or the week's
    /// selected column.
    fn current_rows(&self) -> &[Row] {
        match self.view {
            View::Week => self.columns.get(self.week_day).map_or(&[], Vec::as_slice),
            _ => &self.rows,
        }
    }

    /// Whether the current view lists task `id` (in the week, in any
    /// column).
    fn current_view_has(&self, id: i64) -> bool {
        let row = Row::Task(id);
        match self.view {
            View::Week => self.columns.iter().any(|column| column.contains(&row)),
            _ => self.rows.contains(&row),
        }
    }

    fn row_count(&self) -> usize {
        self.current_rows().len()
    }

    fn move_by(&mut self, delta: isize) {
        let last = self.row_count().saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(delta).min(last);
    }

    fn selected_row(&self) -> Option<Row> {
        self.current_rows().get(self.selected).copied()
    }

    fn selected_task(&self) -> Option<&Task> {
        match self.selected_row()? {
            Row::Task(id) => self.task(id),
            Row::Heading(_) => None,
        }
    }

    fn task(&self, id: i64) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    fn project(&self, id: Option<i64>) -> Option<&Project> {
        self.projects.iter().find(|p| Some(p.id) == id)
    }

    /// The project the focused pane is on: the sidebar's, or the list's
    /// heading.
    fn selected_project(&self) -> Option<i64> {
        match self.focus {
            Pane::Sidebar => match self.view {
                View::Project(id) => id,
                _ => None,
            },
            Pane::List => match self.selected_row()? {
                Row::Heading(Heading::Project(id)) => id,
                _ => None,
            },
        }
    }

    /// The heading the selection is under (or on).
    fn current_heading(&self) -> Option<Heading> {
        let rows = self.current_rows();
        rows[..(self.selected + 1).min(rows.len())]
            .iter()
            .rev()
            .find_map(|row| match row {
                Row::Heading(heading) => Some(*heading),
                Row::Task(_) => None,
            })
    }

    fn open(&mut self, purpose: Purpose, text: String, cursor: usize) {
        self.input = Some(Input {
            purpose,
            text,
            cursor,
        });
    }

    /// Under a project or a day, the line starts with its `p:` or `on:`,
    /// the cursor before it for the title. From the sidebar, or in a
    /// project's list, that's the view's: a project, or today.
    fn open_add(&mut self) {
        let heading = match (self.focus, self.view) {
            (Pane::Sidebar, View::Today) => Some(Heading::Day(self.today)),
            (_, View::Project(id)) => Some(Heading::Project(id)),
            (Pane::Sidebar, _) => None,
            (Pane::List, _) => self.current_heading(),
        };
        let text = match heading {
            Some(Heading::Project(id)) => match self.project(id) {
                Some(project) if project.name.contains(' ') => format!(" p:\"{}\"", project.name),
                Some(project) => format!(" p:{}", project.name),
                None => String::new(),
            },
            Some(Heading::Day(day)) => match (day - self.today).num_days() {
                0 => " on:today".to_string(),
                1 => " on:tomorrow".to_string(),
                _ => format!(" on:{day}"),
            },
            Some(Heading::Doing | Heading::Overdue) | None => String::new(),
        };
        self.open(Purpose::Add { parent: None }, text, 0);
    }

    fn open_add_subtask(&mut self) {
        match self.selected_task() {
            Some(task) => {
                let parent = task.parent_id.unwrap_or(task.id);
                self.open(
                    Purpose::Add {
                        parent: Some(parent),
                    },
                    String::new(),
                    0,
                );
            }
            None => self.error("Select a task to add a subtask to."),
        }
    }

    fn open_edit(&mut self) {
        if let Some(id) = self.selected_project() {
            let Some(project) = self.project(Some(id)) else {
                return;
            };
            let text = project.name.clone();
            let cursor = text.chars().count();
            return self.open(Purpose::Rename(id), text, cursor);
        }
        if self.focus == Pane::List
            && let Some(Row::Task(id)) = self.selected_row()
        {
            let Some(task) = self.task(id) else { return };
            // A subtask's project is its task's; quick add doesn't take
            // one for it.
            let project = match task.parent_id {
                Some(_) => None,
                None => self.project(task.project_id).map(|p| p.name.as_str()),
            };
            let text = quick_add::format(task, project);
            let cursor = text.chars().count();
            self.open(Purpose::Edit(id), text, cursor);
        }
    }

    fn open_notes(&mut self) {
        match self.selected_task() {
            Some(task) => {
                let text = task.notes.clone().unwrap_or_default();
                let cursor = text.chars().count();
                self.open(Purpose::Notes(task.id), text, cursor);
            }
            None => self.error("Select a task to write notes on."),
        }
    }

    fn input_key(&mut self, key: KeyEvent, ctrl: bool) {
        let Some(input) = self.input.as_mut() else {
            return;
        };
        let byte = |text: &str, chars: usize| {
            text.char_indices()
                .nth(chars)
                .map_or(text.len(), |(i, _)| i)
        };
        match key.code {
            KeyCode::Esc => self.input = None,
            KeyCode::Enter => self.submit(),
            KeyCode::Char('u') if ctrl => {
                input.text.clear();
                input.cursor = 0;
            }
            KeyCode::Char(c) if !ctrl => {
                let at = byte(&input.text, input.cursor);
                input.text.insert(at, c);
                input.cursor += 1;
            }
            KeyCode::Backspace if input.cursor > 0 => {
                input.cursor -= 1;
                let at = byte(&input.text, input.cursor);
                input.text.remove(at);
            }
            KeyCode::Delete if input.cursor < input.text.chars().count() => {
                let at = byte(&input.text, input.cursor);
                input.text.remove(at);
            }
            KeyCode::Left => input.cursor = input.cursor.saturating_sub(1),
            KeyCode::Right => input.cursor = (input.cursor + 1).min(input.text.chars().count()),
            KeyCode::Home => input.cursor = 0,
            KeyCode::End => input.cursor = input.text.chars().count(),
            _ => {}
        }
    }

    /// Saves the line; on a mistake it stays open, with the error below.
    fn submit(&mut self) {
        let Some(input) = self.input.as_ref() else {
            return;
        };
        let today = self.today;
        let result = match input.purpose {
            Purpose::Add { parent } => quick_add::parse(&input.text, today)
                .map_err(DbError::Invalid)
                .and_then(|draft| {
                    let (id, change) = self.db.add_task(&draft, parent, today)?;
                    Ok((Some(id), change, format!("Added {}.", draft.title)))
                }),
            Purpose::Edit(id) => quick_add::parse(&input.text, today)
                .map_err(DbError::Invalid)
                .and_then(|draft| {
                    let change = self.db.edit_task(id, &draft, today)?;
                    Ok((Some(id), change, "Saved.".to_string()))
                }),
            Purpose::Notes(id) => self
                .db
                .set_notes(id, &input.text)
                .map(|change| (Some(id), change, "Saved the notes.".to_string())),
            Purpose::Rename(id) => self
                .db
                .rename_project(id, &input.text)
                .map(|change| (None, change, "Renamed.".to_string())),
        };
        match result {
            Ok((id, change, notice)) => {
                self.input = None;
                self.changed(change, notice.clone());
                let Some(id) = id else { return };
                self.select(Row::Task(id), true);
                // A task this view doesn't list (say, added for next week
                // from Today): say where it went.
                if !self.current_view_has(id)
                    && let Some(task) = self.task(id)
                {
                    let where_to = match views::first_day(task) {
                        Some(day) => format!("for {}", fmt_day(day, self.today)),
                        None => match self.project(task.project_id) {
                            Some(project) => format!("with no day, in {}", project.name),
                            None => "with no day or project".to_string(),
                        },
                    };
                    self.notice(format!("{notice} It's {where_to}. u undoes."));
                }
            }
            Err(e) => self.error(e.to_string()),
        }
    }

    /// Sets `status` on the selected task, or back to todo when it has it.
    fn toggle_status(&mut self, status: Status) {
        let Some(task) = self.selected_task().cloned() else {
            return;
        };
        let status = if task.status == status {
            Status::Todo
        } else {
            status
        };
        let mut notice = match status {
            Status::Todo => format!("Reopened {}.", task.title),
            Status::Doing => format!("Started {}.", task.title),
            Status::Done => format!("Done: {}.", task.title),
            Status::Dropped => format!("Dropped {}.", task.title),
        };
        if let Some(rule) = task.repeat
            && status.is_closed()
            && !task.status.is_closed()
        {
            let anchor = task.scheduled.or(task.due).unwrap_or(self.today);
            let next = rule.roll(anchor, self.today);
            notice = format!("{notice} Next: {}.", fmt_day(next, self.today));
        }
        match self.db.set_status(task.id, status, self.today) {
            Ok(change) => self.changed(change, notice),
            Err(e) => self.error(e.to_string()),
        }
    }

    fn delete(&mut self) {
        if let Some(id) = self.selected_project() {
            let Some(project) = self.project(Some(id)) else {
                return;
            };
            let notice = format!(
                "Deleted project {}; its tasks are kept, without a project.",
                project.name
            );
            match self.db.delete_project(id) {
                Ok(change) => self.changed(change, notice),
                Err(e) => self.error(e.to_string()),
            }
            return;
        }
        let result = match self.selected_row() {
            Some(Row::Task(id)) if self.focus == Pane::List => {
                let Some(task) = self.task(id) else { return };
                let subtasks = self
                    .tasks
                    .iter()
                    .filter(|t| t.parent_id == Some(id))
                    .count();
                let notice = match subtasks {
                    0 => format!("Deleted {}.", task.title),
                    1 => format!("Deleted {} and its subtask.", task.title),
                    n => format!("Deleted {} and its {n} subtasks.", task.title),
                };
                self.db.delete_task(id).map(|change| (change, notice))
            }
            _ => return,
        };
        match result {
            Ok((change, notice)) => self.changed(change, notice),
            Err(e) => self.error(e.to_string()),
        }
    }

    fn toggle_archived(&mut self) {
        let Some(id) = self.selected_project() else {
            return self.error("Select a project to archive, in the sidebar.");
        };
        let Some(project) = self.project(Some(id)) else {
            return;
        };
        let archive = project.archived_at.is_none();
        let notice = match (archive, self.show_closed) {
            (true, false) => format!("Archived {}; . shows archived projects.", project.name),
            (true, true) => format!("Archived {}.", project.name),
            (false, _) => format!("Unarchived {}.", project.name),
        };
        match self.db.set_archived(id, archive) {
            Ok(change) => self.changed(change, notice),
            Err(e) => self.error(e.to_string()),
        }
    }

    fn undo(&mut self) {
        let Some(change) = self.undo.take() else {
            return self.notice("Nothing to undo.");
        };
        match self.db.undo(&change) {
            Ok(()) => {
                self.reload();
                self.notice("Undone.");
            }
            Err(e) => {
                self.undo = Some(change);
                self.error(e.to_string());
            }
        }
    }

    /// After a change: kept for undo, the views reloaded, `notice` shown
    /// (with how to undo).
    fn changed(&mut self, change: Change, notice: String) {
        if change.is_empty() {
            return;
        }
        self.undo = Some(change);
        self.reload();
        self.notice(format!("{notice} u undoes."));
    }

    fn notice(&mut self, notice: impl Into<String>) {
        self.message = Some(Message::Notice(notice.into()));
    }

    fn error(&mut self, error: impl Into<String>) {
        self.message = Some(Message::Error(error.into()));
    }

    /// Copies what the views show from the db.
    fn reload(&mut self) {
        self.today = Local::now().date_naive();
        match self.db.projects().and_then(|p| Ok((p, self.db.tasks()?))) {
            Ok((projects, tasks)) => {
                self.projects = projects;
                self.tasks = tasks;
            }
            Err(e) => self.error(e.to_string()),
        }
        self.rebuild(true);
    }

    /// Lays out the sidebar and the current view from `projects` and
    /// `tasks`, keeping the selection on the same row when it's still
    /// there. Otherwise, with `keep_index`, on the row that took its place
    /// (after a delete), or on the first row. A view that's gone from the
    /// sidebar (a deleted project) gives way to the entry in its place.
    fn rebuild(&mut self, keep_index: bool) {
        let index = self.sidebar_index();
        self.sidebar = self.build_sidebar();
        let mut was = self.selected_row();
        if !self.sidebar.iter().any(|e| e.view == self.view) {
            let entry = self.sidebar[index.min(self.sidebar.len() - 1)];
            self.view = entry.view;
            self.selected = 0;
            was = None;
        }
        self.rows = self.build_rows(self.view);
        self.columns = self.build_columns(self.week_offset);
        match was {
            Some(row) => self.select(row, keep_index),
            None => self.move_by(0),
        }
    }

    /// Selects `row` when the view has it (in the week, in whichever
    /// column); otherwise see `rebuild`.
    fn select(&mut self, row: Row, keep_index: bool) {
        let found = match self.view {
            View::Week => self.columns.iter().enumerate().find_map(|(day, column)| {
                let index = column.iter().position(|r| *r == row)?;
                Some((day, index))
            }),
            _ => self
                .rows
                .iter()
                .position(|r| *r == row)
                .map(|index| (self.week_day, index)),
        };
        match found {
            Some((day, index)) => {
                self.week_day = day;
                self.selected = index;
            }
            None if keep_index => self.move_by(0),
            None => self.selected = 0,
        }
    }
}
