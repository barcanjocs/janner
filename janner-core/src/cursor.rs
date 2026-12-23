//! Where a front end is: the view, what it lists (rows, or the calendar's
//! days), and the selection in it, kept on the same task across changes
//! and views. The TUI and the GUI move through Janner the same way.

use std::collections::BTreeSet;

use chrono::{Datelike, Days, NaiveDate};

use crate::planner::Planner;
use crate::task::Task;
use crate::views::{Entry, Heading, Row, View, Views, month_grid, week_start};

pub struct Cursor {
    pub view: View,
    /// Done and dropped tasks, and archived projects, shown too.
    pub show_closed: bool,
    /// The views and projects to pick from; `view` is always one of them.
    pub sidebar: Vec<Entry>,
    /// What a list view shows, in order; `selected` indexes it.
    pub rows: Vec<Row>,
    /// What the calendars show: a column a day (the week's seven, the
    /// month's weeks of them), each a heading and that day's tasks.
    /// `week_day` picks the day and `selected` the row in it.
    pub columns: Vec<Vec<Row>>,
    pub week_day: usize,
    /// The selected row of `current_rows`; none in a project or an area
    /// opened from the sidebar, or let go of with Esc, so the details
    /// show its page (`j` `k`, or a click, pick one).
    selected: Option<usize>,
    /// The details were focused from the sidebar on a project or an area,
    /// so they show its page while they have the keys (`enter_pane`).
    page_held: bool,
    /// Weeks from this one that the week shows.
    pub week_offset: i64,
    /// Months from this one that the month shows.
    pub month_offset: i64,
    /// The projects (`None`: the Inbox) whose list shows as a board
    /// (`v`): To do, Doing and Done side by side, the sections bands
    /// across them. The front end keeps it, in its settings.
    pub boards: BTreeSet<Option<i64>>,
    /// The area in focus: the day views and the Overview show its tasks
    /// alone (`F`). The front end keeps it, in its settings.
    pub focus: Option<i64>,
    /// Days from today that the Dailies show: today or before.
    pub daily_offset: i64,
    /// The task last selected when the view changed, selected again in
    /// the next view that lists it.
    pub view_task: Option<i64>,
}

/// Whether `view` opens with no row selected: a project's or an area's,
/// which has a page to show instead; the week or the month, their
/// summary.
fn opens_unselected(view: View) -> bool {
    matches!(
        view,
        View::Project(Some(_)) | View::Area(_) | View::Week | View::Month
    )
}

impl Cursor {
    /// The selected row's index in `current_rows`, if one is.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// No row selected (see `selected`).
    pub fn unselected(&self) -> bool {
        self.selected.is_none()
    }

    /// Row `index` selected: a click on it.
    pub fn select_at(&mut self, index: usize) {
        self.selected = Some(index);
    }

    /// The selection put back as `selected` gave it.
    pub fn restore(&mut self, selected: Option<usize>) {
        self.selected = selected;
    }

    /// Whether the details hold the view's page (see `enter_pane`).
    pub(crate) fn page_held(&self) -> bool {
        self.page_held
    }

    pub(crate) fn hold_page(&mut self, held: bool) {
        self.page_held = held;
    }

    /// Where the selection is for moving from it: the first row with none.
    fn at(&self) -> usize {
        self.selected.unwrap_or(0)
    }

    /// Esc in the list (or a click on its title): no row selected, in a
    /// project or an area, so the details show its page; in the week or
    /// the month, their summary and tasks day by day. False elsewhere
    /// (nothing done).
    pub fn deselect(&mut self) -> bool {
        if !opens_unselected(self.view) {
            return false;
        }
        self.selected = None;
        true
    }

    /// Esc in the list: a level up. In the week or the month, from a
    /// task to its day, from the day to the period; elsewhere as
    /// `deselect`.
    pub fn step_out(&mut self) -> bool {
        if !self.can_step_out() {
            return false;
        }
        self.selected = match self.selected {
            Some(at) if at > 0 && self.view.is_grid() => Some(0),
            _ => None,
        };
        true
    }

    /// Whether `step_out` has a level to go up in the list; with none,
    /// Esc leaves the list for the sidebar.
    pub fn can_step_out(&self) -> bool {
        match self.selected {
            Some(at) if at > 0 && self.view.is_grid() => true,
            Some(_) => opens_unselected(self.view),
            None => false,
        }
    }

    /// With none picked in the week or the month, the day the cursor
    /// waits on: today when it's shown, else the period's first day (the
    /// month's 1st, the week's Monday). h, j, k and l pick it first, and
    /// a adds there.
    fn rest_on_default_day(&mut self, planner: &Planner) {
        let today = planner.today();
        let first = match self.view {
            View::Month => month_grid(today, self.month_offset).0,
            _ => week_start(today, self.week_offset),
        };
        let start = self.column_day(planner, 0);
        let last = self.columns.len().saturating_sub(1);
        let day = match (today - start).num_days() {
            n if n >= 0
                && n as usize <= last
                && (self.view != View::Month || today.month() == first.month()) =>
            {
                n as usize
            }
            _ => (first - start).num_days().max(0) as usize,
        };
        self.week_day = day.min(last);
    }

    /// On the Overview, the Inbox first: what's new, before what's planned.
    pub fn new(planner: &Planner) -> Self {
        let mut cursor = Self {
            view: View::Overview,
            show_closed: true,
            sidebar: Vec::new(),
            rows: Vec::new(),
            columns: Vec::new(),
            week_day: 0,
            selected: Some(0),
            page_held: false,
            week_offset: 0,
            month_offset: 0,
            boards: BTreeSet::new(),
            daily_offset: 0,
            focus: None,
            view_task: None,
        };
        cursor.rebuild(planner, true);
        cursor
    }

    pub fn views<'a>(&self, planner: &'a Planner) -> Views<'a> {
        Views::new(planner, self.show_closed).focused(self.focus)
    }

    /// What the current view's calendar shows: the week's or the month's
    /// days; none for a list.
    pub fn build_grid(&self, planner: &Planner) -> Vec<Vec<Row>> {
        let views = self.views(planner);
        match self.view {
            View::Week => views.build_columns(self.week_offset),
            View::Month => views.build_month(self.month_offset).1,
            View::Project(project) if self.boards.contains(&project) => views.build_board(project),
            _ => Vec::new(),
        }
    }

    /// Whether a project's tasks show as a board.
    pub fn is_board(&self) -> bool {
        matches!(self.view, View::Project(project) if self.boards.contains(&project))
    }

    /// The current project's list as a board, or back to a list (`v`);
    /// what's selected stays so.
    pub fn toggle_board(&mut self, planner: &Planner) -> bool {
        let View::Project(project) = self.view else {
            return false;
        };
        let was = self.selected_row();
        if !self.boards.remove(&project) {
            self.boards.insert(project);
        }
        self.week_day = 0;
        self.selected = Some(0);
        self.rows = self.views(planner).build_rows(self.view);
        self.columns = self.build_grid(planner);
        match was {
            Some(row) => self.select(row, false),
            None => self.move_by(0),
        }
        true
    }

    /// Whether the view is columns (the calendars, a board) rather than a
    /// list.
    pub fn is_grid(&self) -> bool {
        self.view.is_grid() || self.is_board()
    }

    /// On a board, the column before or after, in the same band (the
    /// same section), as far down it as it goes there.
    pub fn move_column(&mut self, delta: isize) {
        let last = self.columns.len().saturating_sub(1);
        let to = self.week_day.saturating_add_signed(delta).min(last);
        if to == self.week_day {
            return;
        }
        let band = |column: &[Row], at: usize| {
            column[..(at + 1).min(column.len())]
                .iter()
                .rev()
                .find_map(|row| match row {
                    Row::Heading(Heading::Section(id)) => Some(*id),
                    _ => None,
                })
        };
        let at = self.at();
        let from = &self.columns[self.week_day];
        let here = band(from, at);
        let offset = match here {
            Some(id) => {
                at - from
                    .iter()
                    .position(|r| *r == Row::Heading(Heading::Section(id)))
                    .unwrap_or(0)
            }
            None => at,
        };
        let column = &self.columns[to];
        let (start, end) = match here {
            Some(id) => {
                let start = column
                    .iter()
                    .position(|r| *r == Row::Heading(Heading::Section(id)))
                    .unwrap_or(0);
                let end = column[start + 1..]
                    .iter()
                    .position(|r| matches!(r, Row::Heading(Heading::Section(_))))
                    .map_or(column.len(), |i| start + 1 + i);
                (start, end)
            }
            None => (
                0,
                column
                    .iter()
                    .position(|r| matches!(r, Row::Heading(_)))
                    .unwrap_or(column.len()),
            ),
        };
        self.week_day = to;
        self.selected = Some((start + offset).min(end.saturating_sub(1)).max(start));
        self.move_by(0);
    }

    /// Where `view` is in the sidebar.
    pub fn sidebar_index(&self) -> usize {
        self.sidebar
            .iter()
            .position(|e| e.view == self.view)
            .unwrap_or(0)
    }

    /// Lays out the sidebar and the current view, keeping the selection
    /// on the same row when it's still there. Otherwise, with
    /// `keep_index`, on the row that took its place (after a delete), or
    /// on the first row. A view that's gone from the sidebar (a deleted
    /// project) gives way to the entry in its place.
    pub fn rebuild(&mut self, planner: &Planner, keep_index: bool) {
        let index = self.sidebar_index();
        self.sidebar = self.views(planner).build_sidebar();
        let mut was = self.selected_row();
        if !self.sidebar.iter().any(|e| e.view == self.view) {
            let entry = self.sidebar[index.min(self.sidebar.len() - 1)];
            self.view = entry.view;
            self.selected = Some(0);
            was = None;
        }
        self.rows = self.views(planner).build_rows(self.view);
        self.columns = self.build_grid(planner);
        match was {
            Some(row) => self.select(row, keep_index),
            None => self.move_by(0),
        }
    }

    /// Selects `row` when the view has it (in a calendar, on whichever
    /// day); otherwise see `rebuild`.
    pub fn select(&mut self, row: Row, keep_index: bool) {
        let found = match self.is_grid() {
            true => self.columns.iter().enumerate().find_map(|(day, column)| {
                let index = column.iter().position(|r| *r == row)?;
                Some((day, index))
            }),
            false => self
                .rows
                .iter()
                .position(|r| *r == row)
                .map(|index| (self.week_day, index)),
        };
        match found {
            Some((day, index)) => {
                self.week_day = day;
                self.selected = Some(index);
            }
            None if keep_index => self.move_by(0),
            None => {
                self.selected = Some(0);
                self.move_by(0);
            }
        }
    }

    /// `.`: closed tasks and archived projects, shown or not.
    pub fn toggle_closed(&mut self, planner: &Planner) {
        self.show_closed = !self.show_closed;
        self.rebuild(planner, true);
    }

    /// Moves the sidebar's selection, showing what it lands on.
    pub fn move_in_sidebar(&mut self, planner: &Planner, delta: isize) {
        let index = self.sidebar_index();
        let last = self.sidebar.len().saturating_sub(1);
        let index = index.saturating_add_signed(delta).min(last);
        if let Some(entry) = self.sidebar.get(index) {
            self.show_view(planner, entry.view);
        }
    }

    /// Switches to `view`, on the selected task (or the one before, see
    /// `view_task`) when it's there too; the calendars open on today.
    pub fn show_view(&mut self, planner: &Planner, view: View) {
        if view == self.view {
            return;
        }
        if let Some(Row::Task(id)) = self.selected_row() {
            self.view_task = Some(id);
        }
        let today = planner.today();
        match view {
            View::Week => {
                self.week_offset = 0;
                self.week_day = (today - week_start(today, 0)).num_days() as usize;
            }
            View::Month => {
                self.month_offset = 0;
                let (_, start, _) = month_grid(today, 0);
                self.week_day = (today - start).num_days() as usize;
            }
            View::Dailies => self.daily_offset = 0,
            View::Project(project) if self.boards.contains(&project) => self.week_day = 0,
            _ => {}
        }
        self.view = view;
        self.selected = Some(0);
        self.rows = self.views(planner).build_rows(view);
        self.columns = self.build_grid(planner);
        match self.view_task {
            // A project or an area opens on itself, its page; the week
            // and the month on their summary, no day picked.
            _ if opens_unselected(view) => self.selected = None,
            Some(id) => self.select(Row::Task(id), false),
            None => self.move_by(0),
        }
    }

    /// The day the Dailies show.
    pub fn daily_day(&self, planner: &Planner) -> NaiveDate {
        planner.today() + chrono::TimeDelta::days(self.daily_offset)
    }

    /// The Dailies a day back or on; never past today.
    pub fn move_daily_day(&mut self, delta: i64) {
        self.daily_offset = (self.daily_offset + delta).min(0);
    }

    /// The section whose heading is selected.
    pub fn selected_section(&self) -> Option<i64> {
        match self.selected_row()? {
            Row::Heading(Heading::Section(id)) => Some(id),
            _ => None,
        }
    }

    /// The daily selected, in the Dailies.
    pub fn selected_daily(&self) -> Option<i64> {
        match self.selected_row()? {
            Row::Daily(id) => Some(id),
            _ => None,
        }
    }

    /// The day before or after in a calendar.
    pub fn move_day(&mut self, delta: isize) {
        // With none selected (the summary): the day waited on, first.
        if self.unselected() {
            self.selected = Some(0);
            return;
        }
        let last = self.columns.len().saturating_sub(1);
        self.week_day = self.week_day.saturating_add_signed(delta).min(last);
        self.move_by(0);
    }

    /// Down or up in the month: through the day's tasks, and past either
    /// end to the same day in the week below or above.
    pub fn move_in_month(&mut self, delta: isize) {
        if self.unselected() {
            self.selected = Some(0);
            return;
        }
        let last = self.row_count().saturating_sub(1);
        match (delta > 0, self.at()) {
            (true, at) if at >= last && self.week_day + 7 < self.columns.len() => {
                self.week_day += 7;
                self.selected = Some(0);
            }
            (false, 0) if self.week_day >= 7 => {
                self.week_day -= 7;
                self.selected = Some(self.row_count().saturating_sub(1));
            }
            _ => self.move_by(delta),
        }
    }

    /// The month before or after, on its first day; with none picked,
    /// still none (today's day waited on, if it's in it).
    pub fn move_month(&mut self, planner: &Planner, delta: i64) {
        self.month_offset += delta;
        let (first, start, _) = month_grid(planner.today(), self.month_offset);
        self.week_day = (first - start).num_days() as usize;
        self.columns = self.build_grid(planner);
        match self.unselected() {
            true => self.rest_on_default_day(planner),
            false => self.selected = Some(0),
        }
    }

    /// The week before or after; with none picked, still none.
    pub fn move_week(&mut self, planner: &Planner, delta: i64) {
        self.week_offset += delta;
        let unselected = self.unselected();
        self.selected = Some(0);
        self.rebuild(planner, false);
        if unselected {
            self.selected = None;
            self.rest_on_default_day(planner);
        }
    }

    /// The rows the selection moves through: the list's, or the
    /// calendar's selected day.
    pub fn current_rows(&self) -> &[Row] {
        match self.is_grid() {
            true => self.columns.get(self.week_day).map_or(&[], Vec::as_slice),
            false => &self.rows,
        }
    }

    /// Whether the current view lists task `id` (in a calendar, on any
    /// day).
    pub fn current_view_has(&self, id: i64) -> bool {
        let row = Row::Task(id);
        match self.is_grid() {
            true => self.columns.iter().any(|column| column.contains(&row)),
            false => self.rows.contains(&row),
        }
    }

    /// Whether the list has nothing in it to say "Nothing here" for: no
    /// task or daily, and no section or project heading (a folded
    /// section, an empty project in an area, are something).
    pub fn list_is_empty(&self) -> bool {
        !self.rows.iter().any(|row| {
            matches!(
                row,
                Row::Task(_)
                    | Row::Daily(_)
                    | Row::Heading(Heading::Section(_) | Heading::Project(Some(_)))
            )
        })
    }

    pub fn row_count(&self) -> usize {
        self.current_rows().len()
    }

    /// Moves the selection `delta` rows. In the lists only tasks are
    /// picked: headings are stepped over, and a selection left on one
    /// (after a change, a switch) goes to the nearest task. In the
    /// calendars a day's heading is the day, and stays pickable.
    pub fn move_by(&mut self, delta: isize) {
        let last = self.row_count().saturating_sub(1);
        // With none selected: down picks the first, up the last.
        if self.unselected() {
            if delta == 0 {
                return;
            }
            // In a calendar, either way: the day waited on, itself.
            if self.view.is_grid() {
                self.selected = Some(0);
                return;
            }
            self.selected = Some(if delta > 0 { 0 } else { last });
            self.move_by(0);
            if delta < 0 && !self.is_grid() {
                // move_by(0) looks down first: from the end, go up.
                self.select_end(true);
            }
            return;
        }
        if self.is_grid() {
            self.selected = Some(self.at().saturating_add_signed(delta).min(last));
            return;
        }
        let is_task = |cursor: &Self, i: usize| cursor.pickable(i);
        let mut at = self.at().min(last);
        for _ in 0..delta.unsigned_abs() {
            let next = match delta > 0 {
                true => (at + 1..=last).find(|&i| is_task(self, i)),
                false => (0..at).rev().find(|&i| is_task(self, i)),
            };
            match next {
                Some(i) => at = i,
                None => break,
            }
        }
        // Not on a task: the next one down, else up.
        if !is_task(self, at) {
            at = (at..=last)
                .find(|&i| is_task(self, i))
                .or_else(|| (0..at).rev().find(|&i| is_task(self, i)))
                .unwrap_or(at);
        }
        self.selected = Some(at);
    }

    /// The first or last task (in a calendar day, row).
    pub fn select_end(&mut self, last: bool) {
        self.selected = Some(match last {
            true => self.row_count().saturating_sub(1),
            false => 0,
        });
        let back = if last { -1 } else { 1 };
        self.move_by(0);
        // move_by(0) goes down first: from the end, go up instead.
        if last && !self.is_grid() && !self.pickable(self.at()) {
            self.move_by(back);
        }
    }

    /// Whether row `i` of a list can be selected: a task, a daily, a
    /// section's heading, and in an area a project's (its page).
    fn pickable(&self, i: usize) -> bool {
        match self.rows.get(i) {
            Some(
                Row::Task(_) | Row::Daily(_) | Row::Parent(_) | Row::Heading(Heading::Section(_)),
            ) => true,
            Some(Row::Heading(Heading::Project(Some(_)))) => matches!(self.view, View::Area(_)),
            _ => false,
        }
    }

    /// The project whose heading is selected, in an area's list.
    pub fn selected_project_heading(&self) -> Option<i64> {
        match (self.view, self.selected_row()?) {
            (View::Area(_), Row::Heading(Heading::Project(id))) => id,
            _ => None,
        }
    }

    pub fn selected_row(&self) -> Option<Row> {
        self.current_rows().get(self.selected?).copied()
    }

    pub fn selected_task<'a>(&self, planner: &'a Planner) -> Option<&'a Task> {
        match self.selected_row()? {
            // A subtask's task, dimmed above it: picked, it's that.
            Row::Task(id) | Row::Parent(id) => planner.task(id),
            Row::Heading(_) | Row::Daily(_) => None,
        }
    }

    /// The heading the selection is under (or on).
    pub fn current_heading(&self) -> Option<Heading> {
        let rows = self.current_rows();
        let at = self.selected?;
        rows[..(at + 1).min(rows.len())]
            .iter()
            .rev()
            .find_map(|row| match row {
                Row::Heading(heading) => Some(*heading),
                Row::Task(_) | Row::Daily(_) | Row::Parent(_) => None,
            })
    }

    /// Whether the details show the selected day rather than a task: in
    /// the week and the month, while the day (its heading) is selected;
    /// a task selected shows the task.
    pub fn shows_day(&self) -> bool {
        matches!(self.view, View::Week | View::Month) && self.selected == Some(0)
    }

    /// The week's or the month's days (by column) that hold tasks, for
    /// the details' list of them: the week's seven, the month's own (not
    /// the days of the months either side its grid shows).
    pub fn period_days(&self, planner: &Planner) -> Vec<usize> {
        let month = match self.view {
            View::Week => None,
            View::Month => Some(month_grid(planner.today(), self.month_offset).0.month()),
            _ => return Vec::new(),
        };
        (0..self.columns.len())
            .filter(|&i| month.is_none_or(|m| self.column_day(planner, i).month() == m))
            .filter(|&i| {
                self.columns[i]
                    .iter()
                    .any(|row| matches!(row, Row::Task(_)))
            })
            .collect()
    }

    /// The day selected in the week or the month.
    pub fn selected_day(&self, planner: &Planner) -> NaiveDate {
        self.column_day(planner, self.week_day)
    }

    /// The day the week's or the month's column `index` is.
    pub fn column_day(&self, planner: &Planner, index: usize) -> NaiveDate {
        let first = match self.view {
            View::Month => month_grid(planner.today(), self.month_offset).1,
            _ => week_start(planner.today(), self.week_offset),
        };
        first + Days::new(index as u64)
    }

    /// Goes to task `id`: selected where the view lists it, else in the
    /// first of Today, its project and Projects that does. False when
    /// none lists it (closed, with closed tasks hidden).
    pub fn go_to(&mut self, planner: &Planner, id: i64) -> bool {
        let row = Row::Task(id);
        if self.current_view_has(id) {
            self.select(row, false);
            return true;
        }
        let Some(task) = planner.task(id) else {
            return false;
        };
        let top = task.parent_id.and_then(|p| planner.task(p)).unwrap_or(task);
        for view in [View::Today, View::Project(top.project_id), View::Projects] {
            if !self.sidebar.iter().any(|e| e.view == view) {
                continue;
            }
            self.show_view(planner, view);
            if self.current_view_has(id) {
                self.select(row, false);
                return true;
            }
        }
        false
    }

    /// The day the view plans: tomorrow in Tomorrow, else today.
    pub fn planned_day(&self, planner: &Planner) -> NaiveDate {
        match self.view {
            View::Tomorrow => planner.today() + Days::new(1),
            _ => planner.today(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::db::Db;

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn planner() -> (Planner, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "janner-cursor-test-{}-{}",
            std::process::id(),
            TEST_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open_at(&dir.join("janner.db")).unwrap();
        (Planner::new(db).unwrap(), dir)
    }

    fn add(planner: &mut Planner, line: &str) -> i64 {
        let done = planner.add(line, None).unwrap();
        planner.record(done.change).unwrap();
        done.task.unwrap()
    }

    #[test]
    fn a_list_of_folded_sections_is_not_empty() {
        let (mut planner, dir) = planner();
        add(&mut planner, "call the bank p:home");
        let home = planner.projects()[0].id;
        let done = planner.add_section(home, "later").unwrap();
        planner.record(done.change).unwrap();
        let section = planner.sections_of(home).next().unwrap().id;
        let done = planner.toggle_folded(section).unwrap();
        planner.record(done.change).unwrap();
        let mut cursor = Cursor::new(&planner);
        cursor.show_view(&planner, View::Project(Some(home)));
        assert!(!cursor.list_is_empty(), "{:?}", cursor.rows);
        cursor.show_view(&planner, View::Project(None));
        assert!(cursor.list_is_empty(), "{:?}", cursor.rows);
        drop(planner);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn go_to_finds_a_view_that_lists_the_task() {
        let (mut planner, dir) = planner();
        // With projects: the Overview lists the Inbox's first few.
        let today = add(&mut planner, "call the bank p:home on:today");
        let later = add(&mut planner, "pay rent p:home");
        let mut cursor = Cursor::new(&planner);
        // On the Overview, which lists neither: Today has the first.
        assert!(cursor.go_to(&planner, today));
        assert_eq!(cursor.view, View::Today);
        assert_eq!(cursor.selected_row(), Some(Row::Task(today)));
        // Not in Today: its project.
        assert!(cursor.go_to(&planner, later));
        assert!(matches!(cursor.view, View::Project(Some(_))));
        assert_eq!(cursor.selected_row(), Some(Row::Task(later)));
        // Already listed: the view stays.
        let view = cursor.view;
        assert!(cursor.go_to(&planner, later));
        assert_eq!(cursor.view, view);
        drop(planner);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_project_opens_with_none_selected_and_j_or_k_pick_one() {
        let (mut planner, _dir) = planner();
        let first = add(&mut planner, "one p:garden");
        add(&mut planner, "two p:garden");
        let last = add(&mut planner, "three p:garden");
        let garden = planner.task(first).unwrap().project_id;
        let mut cursor = Cursor::new(&planner);
        cursor.show_view(&planner, View::Project(garden));
        assert!(cursor.unselected());
        assert_eq!(cursor.selected_row(), None);
        assert_eq!(cursor.current_heading(), None);
        // A rebuild (a change) leaves it so.
        cursor.rebuild(&planner, true);
        assert!(cursor.unselected());
        cursor.move_by(1);
        assert_eq!(cursor.selected_row(), Some(Row::Task(first)));
        assert!(cursor.deselect());
        cursor.move_by(-1);
        assert_eq!(cursor.selected_row(), Some(Row::Task(last)));
        // Elsewhere, a row stays selected.
        cursor.show_view(&planner, View::Today);
        cursor.show_view(&planner, View::Project(None));
        assert!(!cursor.deselect());
    }

    #[test]
    fn the_calendars_open_on_the_period_and_pick_today_first() {
        let (mut planner, _dir) = planner();
        let task = add(&mut planner, "water the plants on:today");
        let today = planner.today();
        for view in [View::Week, View::Month] {
            let mut cursor = Cursor::new(&planner);
            cursor.select(Row::Task(task), false);
            // On the task, in the period: the period still.
            cursor.show_view(&planner, view);
            assert!(cursor.unselected(), "{view:?}");
            // l, h, j or k: today, itself, not the day beside it.
            for pick in [
                Cursor::move_day as fn(&mut Cursor, isize),
                Cursor::move_by,
                Cursor::move_in_month,
            ] {
                for delta in [1, -1] {
                    assert!(cursor.deselect());
                    pick(&mut cursor, delta);
                    assert_eq!(cursor.selected(), Some(0), "{view:?}");
                    assert_eq!(cursor.selected_day(&planner), today, "{view:?}");
                }
            }
            // Esc: from the task to its day, from the day to the period.
            cursor.move_by(1);
            assert_eq!(cursor.selected_row(), Some(Row::Task(task)));
            assert!(cursor.step_out());
            assert_eq!(cursor.selected(), Some(0));
            assert!(cursor.step_out());
            assert!(cursor.unselected());
            // Another period, none picked: still none, on its first day;
            // back to this one, on today.
            match view {
                View::Week => cursor.move_week(&planner, 1),
                _ => cursor.move_month(&planner, 1),
            }
            assert!(cursor.unselected());
            let first = match view {
                View::Week => week_start(today, 1),
                _ => month_grid(today, 1).0,
            };
            assert_eq!(cursor.selected_day(&planner), first);
            match view {
                View::Week => cursor.move_week(&planner, -1),
                _ => cursor.move_month(&planner, -1),
            }
            assert!(cursor.unselected());
            assert_eq!(cursor.selected_day(&planner), today);
            // With a day picked, a period over picks its first day.
            cursor.move_day(1);
            match view {
                View::Week => cursor.move_week(&planner, 1),
                _ => cursor.move_month(&planner, 1),
            }
            assert_eq!(cursor.selected(), Some(0));
        }
    }
}
