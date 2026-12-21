//! The details pane's selection: `j` `k` pick an item (a field, then the
//! notes; see `janner_core::details`) when the pane is focused, and `e`
//! (or `Enter`) opens it on its own line; empty clears a field and
//! deletes a note.

use janner_core::details::Item;

use super::{App, Pane, Purpose};

impl App {
    /// The item the pane is on, when it shows a task.
    pub(super) fn selected_item(&self) -> Option<Item> {
        let items = self.planner.items(self.selected_task()?);
        items.get(self.detail_item.min(items.len() - 1)).copied()
    }

    pub(super) fn move_item(&mut self, delta: isize) {
        let Some(task) = self.selected_task() else {
            return;
        };
        let last = self.planner.items(task).len() - 1;
        self.detail_item = self
            .detail_item
            .min(last)
            .saturating_add_signed(delta)
            .min(last);
    }

    /// `e` in the pane: the selected field on its own line, as it's
    /// written in quick add (a day as `2026-11-30`), or the selected note.
    pub(super) fn open_item(&mut self) {
        let (Some(task), Some(item)) = (self.selected_task(), self.selected_item()) else {
            return;
        };
        let (purpose, text) = match item {
            Item::Field(field) => (
                Purpose::Field(task.id, field),
                self.planner.field_text(task, field),
            ),
            Item::Note(id) => {
                let note = self.planner.notes().iter().find(|n| n.id == id);
                let text = note.map(|n| n.text.clone()).unwrap_or_default();
                (Purpose::EditNote(id), text)
            }
            Item::Description => (
                Purpose::Describe(task.id),
                task.description.clone().unwrap_or_default(),
            ),
        };
        let cursor = text.chars().count();
        self.open(purpose, text, cursor);
    }

    /// Focus the details, when they're on screen.
    pub(super) fn focus_details(&mut self) {
        if self.details_shown.get() {
            self.focus = Pane::Details;
        }
    }
}
