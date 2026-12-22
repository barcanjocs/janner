//! The details pane's selection: `j` `k` pick an item (a field, then the
//! notes; see `janner_core::details`) when the pane is focused, and `e`
//! (or `Enter`) opens it on its own line; empty clears a field and
//! deletes a note.
//!
//! With the sidebar on a project or an area, the pane is its page: its
//! summary, its description and its notes. Shift+Tab from the sidebar
//! focuses it there, to pick and open them the same way.

use janner_core::details::Item;
use janner_core::task::NoteOn;

use super::{App, Pane, Purpose};

/// What the details show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Subject {
    Task(i64),
    /// A project's or an area's page.
    Scope(NoteOn),
}

impl App {
    /// The project or area whose page the details show: the one the
    /// sidebar is on, while it's focused or the details were reached from
    /// it, or the list's with no task selected.
    pub(super) fn scope(&self) -> Option<NoteOn> {
        match self.focus {
            Pane::Details if self.details_of_sidebar => self.cursor.scope(Pane::Sidebar),
            pane => self.cursor.scope(pane),
        }
    }

    /// What the details show: that page, else the selected task (none
    /// with the sidebar focused elsewhere).
    pub(super) fn subject(&self) -> Option<Subject> {
        if let Some(on) = self.scope() {
            return Some(Subject::Scope(on));
        }
        match self.focus {
            Pane::Sidebar => None,
            _ => self.selected_task().map(|t| Subject::Task(t.id)),
        }
    }

    /// The items the details list, to pick.
    fn detail_items(&self) -> Vec<Item> {
        match self.subject() {
            Some(Subject::Task(id)) => self
                .planner
                .task(id)
                .map(|task| self.planner.items(task))
                .unwrap_or_default(),
            Some(Subject::Scope(on)) => self.planner.scope_items(on),
            None => Vec::new(),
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
        let (Some(subject), Some(item)) = (self.subject(), self.selected_item()) else {
            return;
        };
        let (purpose, text) = match (subject, item) {
            (_, Item::Note(id)) => {
                let note = self.planner.notes().iter().find(|n| n.id == id);
                let text = note.map(|n| n.text.clone()).unwrap_or_default();
                (Purpose::EditNote(id), text)
            }
            (Subject::Scope(on), Item::Line) => {
                match janner_core::handle::edit_line(&self.planner, on) {
                    Some(line) => line,
                    None => return,
                }
            }
            (Subject::Scope(on), _) => (Purpose::DescribeOn(on), self.planner.description_of(on)),
            (Subject::Task(_), Item::Line) => return,
            (Subject::Task(id), Item::Field(field)) => {
                let Some(task) = self.planner.task(id) else {
                    return;
                };
                (
                    Purpose::Field(id, field),
                    self.planner.field_text(task, field),
                )
            }
            (Subject::Task(id), Item::Description) => (
                Purpose::Describe(id),
                self.planner.description_of(NoteOn::Task(id)),
            ),
        };
        let cursor = text.chars().count();
        self.open(purpose, text, cursor);
    }

    /// Focus the details, when they're on screen: the selected task's.
    pub(super) fn focus_details(&mut self) {
        if self.details_shown.get() {
            self.focus = Pane::Details;
            self.details_of_sidebar = false;
        }
    }
}
