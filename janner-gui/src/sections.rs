//! Sections in the desktop app: a section's heading in a project's list
//! (selectable, folding on a click of its arrow), its keys (`S` `e` `d`
//! `J` `K`, Enter folds) and its summary in the details; and `J` `K`
//! putting tasks in order.

use gpui_kit::component::{ActiveTheme as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use janner_core::views::{Heading, Row};

use crate::app::{Janner, Pane, Purpose};
use crate::drag::DraggedTask;
use crate::style;

impl Janner {
    /// Section `id`'s tasks hidden, or shown; its heading stays selected.
    pub fn toggle_folded(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.planner.toggle_folded(id);
        self.act(result, window, cx);
        self.cursor.select(Row::Heading(Heading::Section(id)), true);
        cx.notify();
    }

    /// `e` on a section's heading: its name, to change.
    pub fn open_rename_section(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(section) = self.planner.section(Some(id)) {
            let text = section.name.clone();
            let end = text.chars().count();
            self.open(Purpose::RenameSection(id), text, end, window, cx);
        }
    }

    /// A section's heading in a list: `▾ docs  3 open`, `▸` folded (a
    /// click on it folds); a click elsewhere selects it, twice renames.
    pub fn section_row(&self, index: usize, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(section) = self.planner.section(Some(id)) else {
            return div().into_any_element();
        };
        let selected = self.cursor.selected() == Some(index);
        let project = section.project_id;
        let menu = self.section_menu(id);
        let element = div()
            .id(ElementId::named_usize("section", index))
            .h_flex()
            .gap_2()
            .mx_2()
            .mt_3()
            .px_2()
            .py_1()
            .rounded_md()
            .border_b_1()
            .border_color(theme.border.opacity(0.6))
            .when(selected, |row| match self.pane {
                Pane::List | Pane::Details => row.bg(theme.list_active),
                Pane::Sidebar => row.bg(theme.muted.opacity(0.6)),
            })
            .when(!selected, |row| row.hover(|row| row.bg(theme.list_hover)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.click_row(None, index, cx);
                if event.click_count() >= 2 {
                    this.open_rename_section(id, window, cx);
                }
            }))
            // A task dropped here goes to the top of the section.
            .drag_over::<DraggedTask>({
                let over = theme.primary.opacity(0.18);
                move |style, _, _, _| style.bg(over)
            })
            .on_drop(cx.listener(move |this, dragged: &DraggedTask, window, cx| {
                this.dropped_in_section(dragged.id, Some(project), Some(id), window, cx)
            }))
            .child(
                div()
                    .id(ElementId::named_usize("fold", index))
                    .w(px(14.))
                    .text_color(theme.muted_foreground)
                    .cursor_pointer()
                    .child(if section.folded { "▸" } else { "▾" })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.click_row(None, index, cx);
                        this.toggle_folded(id, window, cx);
                    })),
            )
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(theme.foreground.opacity(0.85))
                    .child(section.name.clone()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("{} open", self.planner.section_open(id))),
            );
        self.with_menu(
            element,
            menu,
            crate::context::Place::Row {
                day: self.cursor.is_board().then_some(self.cursor.week_day),
                index,
            },
            cx,
        )
    }

    /// A section in the details: what it holds.
    pub fn section_details(&self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .gap_1()
            .children(
                self.planner
                    .section_details(id)
                    .into_iter()
                    .enumerate()
                    .map(|(i, said)| {
                        div()
                            .when(i == 0, |line| line.text_lg().font_semibold())
                            .text_color(style::tone(said.tone, cx))
                            .child(said.text)
                    }),
            )
            .into_any_element()
    }
}
