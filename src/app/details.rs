//! The details pane's selection: `j` `k` pick an item (a field, then the
//! notes; see `janner_core::details`) when the pane is focused, and `e`
//! (or `Enter`) opens it on its own line; empty clears a field and
//! deletes a note.
//!
//! With the sidebar on a project or an area, the pane is its page: its
//! summary, its description and its notes. Shift+Tab from the sidebar
//! focuses it there, to pick and open them the same way.

use janner_core::details::{Field, Item};
use janner_core::shown::Shown;
use janner_core::task::NoteOn;

use super::{App, Pane, Purpose};

impl App {
    /// The keys to `pane`; core keeps what the details show in step
    /// (`Cursor::enter_pane`: from the sidebar, a project's page).
    pub(super) fn set_focus(&mut self, pane: Pane) {
        self.cursor.enter_pane(self.focus, pane);
        self.focus = pane;
    }

    /// What the details show (core's `shown`).
    pub(super) fn shown(&self) -> Shown {
        self.cursor.shown(self.focus)
    }

    /// The project or area whose page the details show, if they do.
    pub(super) fn scope(&self) -> Option<NoteOn> {
        self.cursor.scope(self.focus)
    }

    /// The items the details list, to pick.
    fn detail_items(&self) -> Vec<Item> {
        match self.shown() {
            Shown::Task(id) => self
                .planner
                .task(id)
                .map(|task| self.planner.items(task))
                .unwrap_or_default(),
            Shown::Page(on) => self.planner.scope_items(on),
            _ => Vec::new(),
        }
    }

    /// The item the pane is on.
    pub(super) fn selected_item(&self) -> Option<Item> {
        let items = self.detail_items();
        let last = items.len().checked_sub(1)?;
        items.get(self.detail_item.min(last)).copied()
    }

    /// Where `item` is among the items, to pick it.
    pub(super) fn item_index(&self, item: Item) -> Option<usize> {
        self.detail_items().iter().position(|i| *i == item)
    }

    pub(super) fn move_item(&mut self, delta: isize) {
        let Some(last) = self.detail_items().len().checked_sub(1) else {
            return;
        };
        self.detail_item = self
            .detail_item
            .min(last)
            .saturating_add_signed(delta)
            .min(last);
    }

    /// `e` in the pane: the selected field on its own line, as it's
    /// written in quick add (a day as `2026-11-30`), or the selected note
    /// or description.
    pub(super) fn open_item(&mut self) {
        let Some(item) = self.selected_item() else {
            return;
        };
        let (purpose, text) = match (self.shown(), item) {
            (_, Item::Note(id)) => {
                let note = self.planner.notes().iter().find(|n| n.id == id);
                let text = note.map(|n| n.text.clone()).unwrap_or_default();
                (Purpose::EditNote(id), text)
            }
            (Shown::Page(on), Item::Page(field)) => {
                match janner_core::handle::edit_page_field(&self.planner, on, field) {
                    Some(line) => line,
                    None => return,
                }
            }
            (Shown::Page(on), _) => (Purpose::DescribeOn(on), self.planner.description_of(on)),
            (Shown::Task(_), Item::Page(_)) => return,
            // A subtask's task: opened, it goes there.
            (Shown::Task(id), Item::Field(Field::Parent)) => {
                if let Some(parent) = self.planner.task(id).and_then(|t| t.parent_id) {
                    self.go_to_found(parent);
                }
                return;
            }
            // A subtask's project, its task's: opened, it goes there, on
            // the subtask (it moves with its task, not on its own).
            (Shown::Task(id), Item::Field(Field::Project))
                if let Some(task) = self.planner.task(id)
                    && task.parent_id.is_some() =>
            {
                let project = self.planner.top_of(task).project_id;
                self.show_view(janner_core::views::View::Project(project));
                self.cursor.select(janner_core::views::Row::Task(id), false);
                self.set_focus(Pane::List);
                return;
            }
            (Shown::Task(id), Item::Field(field)) => {
                let Some(task) = self.planner.task(id) else {
                    return;
                };
                (
                    Purpose::Field(id, field),
                    self.planner.field_text(task, field),
                )
            }
            (Shown::Task(id), Item::Description) => (
                Purpose::Describe(id),
                self.planner.description_of(NoteOn::Task(id)),
            ),
            _ => return,
        };
        let cursor = text.chars().count();
        self.open(purpose, text, cursor);
    }

    /// Focus the details, when they're on screen: the selected task's.
    pub(super) fn focus_details(&mut self) {
        if self.details_shown.get() {
            self.set_focus(Pane::Details);
        }
    }
}
