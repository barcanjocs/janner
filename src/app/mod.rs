//! All of the UI: `App`, its state, and `handle_key`/`draw`.
//!
//! For now one screen: every task, grouped by project, with subtasks
//! under their task; quick add to add and edit. The views (Today,
//! Upcoming, Projects, Week) are backlog item 4. Draw never queries the
//! db: `reload` copies what it shows into `projects` and `tasks` after
//! each change.

use chrono::{Local, NaiveDate};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::db::{Change, Db, DbError};
use crate::quick_add;
use crate::task::{Project, Status, Task};
use crate::theme;

use text::fmt_day;

#[cfg(test)]
mod tests;
mod text;

pub struct App {
    db: Db,
    projects: Vec<Project>,
    tasks: Vec<Task>,
    /// What the list shows, in order; `selected` indexes it.
    rows: Vec<Row>,
    selected: usize,
    /// Show done and dropped tasks and archived projects too.
    show_closed: bool,
    /// The line being typed, when one is open.
    input: Option<Input>,
    /// The last change, for `u` to undo.
    undo: Option<Change>,
    /// The status line's message until the next key: what just happened,
    /// or the error that stopped it. Errors show here and nowhere else.
    message: Option<Message>,
    /// The day quick add's dates count from and the list's days read
    /// against; renewed on every reload.
    today: NaiveDate,
}

/// A line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    /// A project heading, or (`None`) the tasks without one.
    Project(Option<i64>),
    Task(i64),
}

struct Input {
    purpose: Purpose,
    text: String,
    /// In chars, from the start.
    cursor: usize,
}

#[derive(Clone, Copy)]
enum Purpose {
    Add { parent: Option<i64> },
    Edit(i64),
    Rename(i64),
}

impl Purpose {
    fn label(self) -> &'static str {
        match self {
            Purpose::Add { parent: None } => "Add: ",
            Purpose::Add { parent: Some(_) } => "Add subtask: ",
            Purpose::Edit(_) => "Edit: ",
            Purpose::Rename(_) => "Rename project: ",
        }
    }
}

enum Message {
    Notice(String),
    Error(String),
}

impl App {
    pub fn new(db: Db) -> Self {
        let mut app = Self {
            db,
            projects: Vec::new(),
            tasks: Vec::new(),
            rows: Vec::new(),
            selected: 0,
            show_closed: false,
            input: None,
            undo: None,
            message: None,
            today: Local::now().date_naive(),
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
        match key.code {
            KeyCode::Char('q') => return true,
            KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
            KeyCode::Home | KeyCode::Char('g') => self.selected = 0,
            KeyCode::End | KeyCode::Char('G') => self.selected = self.rows.len().saturating_sub(1),
            KeyCode::Char('a') => self.open_add(),
            KeyCode::Char('A') => self.open_add_subtask(),
            KeyCode::Char('e') | KeyCode::Enter => self.open_edit(),
            KeyCode::Char('x') => self.toggle_status(Status::Done),
            KeyCode::Char('s') => self.toggle_status(Status::Doing),
            KeyCode::Char('-') => self.toggle_status(Status::Dropped),
            KeyCode::Char('d') => self.delete(),
            KeyCode::Char('z') => self.toggle_archived(),
            KeyCode::Char('u') => self.undo(),
            KeyCode::Char('.') => {
                self.show_closed = !self.show_closed;
                self.rebuild_rows();
            }
            _ => {}
        }
        false
    }

    fn move_by(&mut self, delta: isize) {
        let last = self.rows.len().saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(delta).min(last);
    }

    fn selected_row(&self) -> Option<Row> {
        self.rows.get(self.selected).copied()
    }

    fn selected_task(&self) -> Option<&Task> {
        match self.selected_row()? {
            Row::Task(id) => self.task(id),
            Row::Project(_) => None,
        }
    }

    fn task(&self, id: i64) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    fn project(&self, id: Option<i64>) -> Option<&Project> {
        self.projects.iter().find(|p| Some(p.id) == id)
    }

    /// The project the selection is in: a heading's, or a task's.
    fn selected_project(&self) -> Option<&Project> {
        match self.selected_row()? {
            Row::Project(id) => self.project(id),
            Row::Task(id) => self.project(self.task(id)?.project_id),
        }
    }

    fn open(&mut self, purpose: Purpose, text: String, cursor: usize) {
        self.input = Some(Input {
            purpose,
            text,
            cursor,
        });
    }

    /// In the selection's project: the line starts with its `p:`, the
    /// cursor before it for the title.
    fn open_add(&mut self) {
        let text = match self.selected_project() {
            Some(project) if project.name.contains(' ') => format!(" p:\"{}\"", project.name),
            Some(project) => format!(" p:{}", project.name),
            None => String::new(),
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
        match self.selected_row() {
            Some(Row::Task(id)) => {
                let Some(task) = self.task(id) else { return };
                // A subtask's project is its task's; quick add doesn't
                // take one for it.
                let project = match task.parent_id {
                    Some(_) => None,
                    None => self.project(task.project_id).map(|p| p.name.as_str()),
                };
                let text = quick_add::format(task, project);
                let cursor = text.chars().count();
                self.open(Purpose::Edit(id), text, cursor);
            }
            Some(Row::Project(Some(id))) => {
                let Some(project) = self.project(Some(id)) else {
                    return;
                };
                let text = project.name.clone();
                let cursor = text.chars().count();
                self.open(Purpose::Rename(id), text, cursor);
            }
            Some(Row::Project(None)) | None => {}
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
            Purpose::Rename(id) => self
                .db
                .rename_project(id, &input.text)
                .map(|change| (None, change, "Renamed.".to_string())),
        };
        match result {
            Ok((id, change, notice)) => {
                self.input = None;
                self.changed(change, notice);
                if let Some(id) = id {
                    self.select(Row::Task(id));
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
        let result = match self.selected_row() {
            Some(Row::Task(id)) => {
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
            Some(Row::Project(Some(id))) => {
                let Some(project) = self.project(Some(id)) else {
                    return;
                };
                let notice = format!(
                    "Deleted project {}; its tasks are kept, without a project.",
                    project.name
                );
                self.db.delete_project(id).map(|change| (change, notice))
            }
            Some(Row::Project(None)) | None => return,
        };
        match result {
            Ok((change, notice)) => self.changed(change, notice),
            Err(e) => self.error(e.to_string()),
        }
    }

    fn toggle_archived(&mut self) {
        let Some(Row::Project(Some(id))) = self.selected_row() else {
            return self.error("Select a project to archive.");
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

    /// After a change: kept for undo, the list reloaded, `notice` shown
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

    /// Copies what the list shows from the db.
    fn reload(&mut self) {
        self.today = Local::now().date_naive();
        match self.db.projects().and_then(|p| Ok((p, self.db.tasks()?))) {
            Ok((projects, tasks)) => {
                self.projects = projects;
                self.tasks = tasks;
            }
            Err(e) => self.error(e.to_string()),
        }
        self.rebuild_rows();
    }

    /// The list's rows from `projects` and `tasks`, keeping the selection
    /// on the same row when it's still there. Tasks without a project come
    /// first, then each project by name; in each, tasks being done, then
    /// to do, then closed, the soonest first.
    fn rebuild_rows(&mut self) {
        let was = self.selected_row();
        let shown = |t: &&Task| self.show_closed || !t.status.is_closed();
        let mut top = self
            .tasks
            .iter()
            .filter(|t| t.parent_id.is_none())
            .filter(shown)
            .collect::<Vec<_>>();
        top.sort_by_key(|t| {
            let rank = match t.status {
                Status::Doing => 0,
                Status::Todo => 1,
                Status::Done => 2,
                Status::Dropped => 3,
            };
            let soonest = [t.scheduled, t.due].into_iter().flatten().min();
            (rank, soonest.is_none(), soonest, t.id)
        });
        let groups = std::iter::once(None).chain(
            self.projects
                .iter()
                .filter(|p| self.show_closed || p.archived_at.is_none())
                .map(|p| Some(p.id)),
        );
        let mut rows = Vec::new();
        for group in groups {
            let in_group = top.iter().filter(|t| t.project_id == group);
            if group.is_none() && in_group.clone().next().is_none() {
                continue;
            }
            rows.push(Row::Project(group));
            for task in in_group {
                rows.push(Row::Task(task.id));
                rows.extend(
                    self.tasks
                        .iter()
                        .filter(|t| t.parent_id == Some(task.id))
                        .filter(shown)
                        .map(|t| Row::Task(t.id)),
                );
            }
        }
        self.rows = rows;
        match was {
            Some(row) => self.select(row),
            None => self.move_by(0),
        }
    }

    /// Selects `row` when the list has it; otherwise keeps the index, as
    /// near as the list allows (after a delete, the row that took its
    /// place).
    fn select(&mut self, row: Row) {
        match self.rows.iter().position(|r| *r == row) {
            Some(index) => self.selected = index,
            None => self.move_by(0),
        }
    }

    pub fn draw(&self, frame: &mut Frame) {
        let [title, body, input, status] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(u16::from(self.input.is_some())),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        frame.render_widget(Paragraph::new(Span::styled("Janner", theme::TITLE)), title);
        self.draw_list(frame, body);
        if let Some(line) = &self.input {
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(line.purpose.label(), theme::TITLE),
                    Span::raw(line.text.as_str()),
                ])),
                input,
            );
        }
        frame.render_widget(Paragraph::new(self.status_line()), status);
    }

    fn draw_list(&self, frame: &mut Frame, area: Rect) {
        if self.rows.is_empty() {
            let hint = match self.show_closed {
                false if !self.tasks.is_empty() => "Nothing left to do. . shows done tasks.",
                _ => "No tasks yet. a adds one, like: plan the week p:home on:mon every:week",
            };
            frame.render_widget(Paragraph::new(Span::styled(hint, theme::NONE)), area);
            return;
        }
        // Scrolled just enough to keep the selection in view.
        let height = usize::from(area.height).max(1);
        let first = self.selected.saturating_sub(height - 1);
        let lines = self.rows[first..]
            .iter()
            .take(height)
            .enumerate()
            .map(|(i, row)| {
                let line = self.row_line(*row);
                match first + i == self.selected {
                    true => line.style(theme::SELECTED),
                    false => line,
                }
            })
            .collect::<Vec<_>>();
        frame.render_widget(Paragraph::new(lines), area);
    }

    fn row_line(&self, row: Row) -> Line<'_> {
        match row {
            Row::Project(id) => {
                let open = self
                    .tasks
                    .iter()
                    .filter(|t| t.project_id == id && t.parent_id.is_none())
                    .filter(|t| !t.status.is_closed())
                    .count();
                let mut spans = match self.project(id) {
                    Some(project) => vec![Span::styled(project.name.as_str(), theme::HEADING)],
                    None => vec![Span::styled("No project", theme::NONE)],
                };
                spans.push(Span::styled(format!("  {open} open"), theme::DETAIL));
                if self.project(id).is_some_and(|p| p.archived_at.is_some()) {
                    spans.push(Span::styled("  archived", theme::DETAIL));
                }
                Line::from(spans)
            }
            Row::Task(id) => match self.task(id) {
                Some(task) => self.task_line(task),
                None => Line::default(),
            },
        }
    }

    /// `  [ ] title  on Mon · due Fri · 1h · every week · 1/3`
    fn task_line<'a>(&'a self, task: &'a Task) -> Line<'a> {
        let indent = match task.parent_id {
            Some(_) => "    ",
            None => "  ",
        };
        let mark = match task.status {
            Status::Todo => "[ ] ",
            Status::Doing => "[>] ",
            Status::Done => "[x] ",
            Status::Dropped => "[-] ",
        };
        let title_style = match task.status {
            _ if task.status.is_closed() => theme::CLOSED,
            Status::Doing => theme::VALUE,
            _ => Style::new(),
        };
        let mut details: Vec<Span> = Vec::new();
        if let Some(day) = task.scheduled {
            details.push(Span::styled(
                format!("on {}", fmt_day(day, self.today)),
                theme::DETAIL,
            ));
        }
        if let Some(day) = task.due {
            let style = match day.cmp(&self.today) {
                _ if task.status.is_closed() => theme::DETAIL,
                std::cmp::Ordering::Less => Style::new().fg(theme::BAD),
                std::cmp::Ordering::Equal => Style::new().fg(theme::WARN),
                std::cmp::Ordering::Greater => theme::DETAIL,
            };
            details.push(Span::styled(
                format!("due {}", fmt_day(day, self.today)),
                style,
            ));
        }
        if let Some(minutes) = task.estimate_minutes {
            details.push(Span::styled(
                quick_add::format_estimate(minutes),
                theme::DETAIL,
            ));
        }
        if let Some(rule) = task.repeat {
            details.push(Span::styled(format!("every {rule}"), theme::DETAIL));
        }
        let subtasks = self
            .tasks
            .iter()
            .filter(|t| t.parent_id == Some(task.id))
            .collect::<Vec<_>>();
        if !subtasks.is_empty() {
            let done = subtasks.iter().filter(|t| t.status.is_closed()).count();
            details.push(Span::styled(
                format!("{done}/{}", subtasks.len()),
                theme::DETAIL,
            ));
        }
        let mut spans = vec![
            Span::raw(indent),
            Span::styled(mark, theme::DETAIL),
            Span::styled(task.title.as_str(), title_style),
        ];
        for (i, detail) in details.into_iter().enumerate() {
            spans.push(Span::styled(
                if i == 0 { "  " } else { " · " },
                theme::DETAIL,
            ));
            spans.push(detail);
        }
        Line::from(spans)
    }

    fn status_line(&self) -> Line<'_> {
        match &self.message {
            Some(Message::Error(e)) => Line::from(Span::styled(e.as_str(), theme::ERROR)),
            Some(Message::Notice(n)) => Line::from(Span::styled(n.as_str(), theme::NOTICE)),
            None => {
                let hints = match (&self.input, self.selected_row()) {
                    (Some(_), _) => {
                        "Enter saves · Esc cancels · p: due: on: est: every: set fields"
                    }
                    (None, Some(Row::Task(_))) => {
                        "a add · A subtask · e edit · x done · s doing · - drop · d delete · u undo · . closed · q quit"
                    }
                    (None, Some(Row::Project(Some(_)))) => {
                        "a add · e rename · z archive · d delete · u undo · . closed · q quit"
                    }
                    (None, _) => "a add · u undo · . closed · q quit",
                };
                Line::from(Span::styled(hints, theme::HINT))
            }
        }
    }

    /// Where the terminal cursor belongs, if anywhere (the input line).
    pub fn cursor_position(&self, area: Rect) -> Option<Position> {
        let input = self.input.as_ref()?;
        let x = input.purpose.label().chars().count() + input.cursor;
        let x = u16::try_from(x)
            .unwrap_or(u16::MAX)
            .min(area.width.saturating_sub(1));
        Some(Position::new(
            area.x + x,
            area.y + area.height.checked_sub(2)?,
        ))
    }
}
