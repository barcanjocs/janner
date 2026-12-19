//! A project's board in the desktop app (`v`): To do, Doing and Done side
//! by side, its sections bands across them (core's `Views::build_board`).
//! Cards pick on a click, open on a double one, and drag: onto a card,
//! where it is and in its column; onto a band's empty room, to its top.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use janner_core::views::{BOARD_COLUMNS, Heading, Row};

use crate::app::{Janner, Pane};
use crate::drag::DraggedTask;

/// A band of a column: its section (`None`, the tasks in none) and its
/// cards, each with its index in the column.
type Band = (Option<i64>, Vec<(usize, Row)>);

impl Janner {
    /// `v`: the project's list as a board, or back; remembered.
    pub fn toggle_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.cursor.toggle_board(&self.planner) {
            return self.error(
                "A board is a project's: pick one in the sidebar.",
                window,
                cx,
            );
        }
        self.settings.set_boards(&self.cursor.boards);
        self.save_settings(window, cx);
        cx.notify();
    }

    /// `H` `L`: the selected card a column left or right (its status).
    pub fn move_card_along(&mut self, right: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_task().map(|t| t.id) else {
            return;
        };
        let column = self.cursor.week_day;
        let to = match right {
            true => (column + 1).min(2),
            false => column.saturating_sub(1),
        };
        let result = self.planner.move_to_column(id, to);
        self.act(result, window, cx);
        self.cursor.select(Row::Task(id), true);
        cx.notify();
    }

    /// A card dropped: onto card `onto` (where it is), else the top of
    /// band `section`; then into `column`. One undo for both.
    fn drop_card(
        &mut self,
        id: i64,
        column: usize,
        onto: Option<i64>,
        section: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let placed = match onto {
            Some(onto) => self.planner.drop_on_task(id, onto),
            None => self.planner.drop_in_section(id, section),
        };
        let placed = match placed {
            Ok(placed) => placed,
            Err(e) => return self.error(e.to_string(), window, cx),
        };
        let had_place = !placed.change.is_empty();
        let summary = placed.summary.clone();
        if had_place && let Err(e) = self.planner.record(placed.change) {
            return self.error(e.to_string(), window, cx);
        }
        match self.planner.move_to_column(id, column) {
            Ok(moved) if !moved.change.is_empty() => {
                let said = moved.summary.clone();
                let recorded = match had_place {
                    true => self.planner.record_with_last(moved.change),
                    false => self.planner.record(moved.change).map(|_| ()),
                };
                if let Err(e) = recorded {
                    return self.error(e.to_string(), window, cx);
                }
                self.notice(format!("{said} u undoes."), window, cx);
            }
            Ok(_) if had_place => self.notice(format!("{summary} u undoes."), window, cx),
            Ok(_) => {}
            Err(e) => self.error(e.to_string(), window, cx),
        }
        self.cursor.rebuild(&self.planner, true);
        self.cursor.select(Row::Task(id), true);
        self.pane = Pane::List;
        cx.notify();
    }

    /// The board: the columns' names along the top, then a band a
    /// section (its heading across, its cards in each column).
    pub fn render_board(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let columns = self.cursor.columns.clone();
        // Each column's bands: its tasks in no section, then each
        // section's, by the heading's index.
        let split = |column: &[Row]| {
            let mut bands: Vec<Band> = vec![(None, Vec::new())];
            for (i, row) in column.iter().enumerate() {
                match row {
                    Row::Heading(Heading::Section(id)) => bands.push((Some(*id), Vec::new())),
                    Row::Task(_) => {
                        if let Some(band) = bands.last_mut() {
                            band.1.push((i, *row));
                        }
                    }
                    _ => {}
                }
            }
            bands
        };
        let banded = columns.iter().map(|c| split(c)).collect::<Vec<_>>();
        let heads = div()
            .h_flex()
            .gap_3()
            .px_4()
            .pb_1()
            .children((0..3).map(|c| {
                let count = columns.get(c).map_or(0, |col| {
                    col.iter().filter(|r| matches!(r, Row::Task(_))).count()
                });
                div()
                    .flex_1()
                    .min_w_0()
                    .h_flex()
                    .gap_2()
                    .child(div().font_semibold().child(BOARD_COLUMNS[c]))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(count.to_string()),
                    )
            }));
        let band_count = banded.first().map_or(0, Vec::len);
        let bands = (0..band_count).map(|b| {
            let section = banded[0][b].0;
            // A section's band: its heading across, selectable as on the
            // list; folded, the heading alone.
            let heading = section.map(|id| {
                let index = columns[self.cursor.week_day]
                    .iter()
                    .position(|r| *r == Row::Heading(Heading::Section(id)))
                    .unwrap_or(0);
                self.section_row(index, id, cx)
            });
            let folded = section
                .and_then(|id| self.planner.section(Some(id)))
                .is_some_and(|s| s.folded);
            let cells = (!folded).then(|| {
                div()
                    .h_flex()
                    .items_start()
                    .gap_3()
                    .px_4()
                    .pt_1()
                    .children((0..3).map(|c| {
                        let cards = banded[c][b].1.clone();
                        let over = theme.primary.opacity(0.12);
                        div()
                            .id(ElementId::named_usize("cell", b * 3 + c))
                            .flex_1()
                            .min_w_0()
                            .min_h(px(40.))
                            .v_flex()
                            .gap_1p5()
                            .p_1()
                            .rounded_md()
                            .bg(theme.muted.opacity(0.25))
                            .drag_over::<DraggedTask>(move |style, _, _, _| style.bg(over))
                            .on_drop(cx.listener(move |this, dragged: &DraggedTask, window, cx| {
                                this.drop_card(dragged.id, c, None, section, window, cx)
                            }))
                            .children(cards.into_iter().map(|(i, row)| self.card(c, i, row, cx)))
                    }))
            });
            div().v_flex().pb_2().children(heading).children(cells)
        });
        div()
            .v_flex()
            .pt_1()
            .child(heads)
            .children(bands)
            .into_any_element()
    }

    /// A card: its mark, title and what's said about it; selected, in the
    /// accent. Dropped on, it takes the card there.
    fn card(&self, column: usize, index: usize, row: Row, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Row::Task(id) = row else {
            return div().into_any_element();
        };
        let Some(task) = self.planner.task(id) else {
            return div().into_any_element();
        };
        let selected = self.cursor.week_day == column && self.cursor.selected == index;
        let details = self.views().row_details(task, None, false);
        let over = theme.primary.opacity(0.18);
        let dragged = DraggedTask {
            id,
            title: task.title.clone().into(),
        };
        let menu = self.task_menu(task);
        let element = div()
            .id(ElementId::named_usize("card", id as usize))
            .v_flex()
            .gap_0p5()
            .px_2()
            .py_1p5()
            .rounded_md()
            .border_1()
            .border_color(match selected {
                true => theme.primary,
                false => theme.border,
            })
            .bg(match selected && self.pane != Pane::Sidebar {
                true => theme.list_active,
                false => theme.background,
            })
            .hover(|card| card.border_color(theme.primary.opacity(0.6)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.cursor.week_day = column;
                this.cursor.selected = index;
                this.pane = Pane::List;
                if event.click_count() >= 2 {
                    this.open_edit(window, cx);
                }
                cx.notify();
            }))
            .on_drag(dragged, Self::drag_ghost)
            .drag_over::<DraggedTask>(move |style, _, _, _| style.bg(over))
            .on_drop(cx.listener(move |this, dragged: &DraggedTask, window, cx| {
                cx.stop_propagation();
                this.drop_card(dragged.id, column, Some(id), None, window, cx)
            }))
            .child(
                div()
                    .text_sm()
                    .when(task.status.is_closed(), |t| {
                        t.line_through().text_color(theme.muted_foreground)
                    })
                    .child(task.title.clone()),
            )
            .when(!details.is_empty(), |card| {
                card.child(div().h_flex().flex_wrap().gap_x_2().text_xs().children(
                    details.into_iter().map(|said| {
                        div()
                            .text_color(crate::style::tone(said.tone, cx))
                            .child(said.text)
                    }),
                ))
            });
        self.with_menu(
            element,
            menu,
            crate::context::Place::Row {
                day: Some(column),
                index,
            },
            cx,
        )
    }

    /// The header's button: the board, or back to the list.
    pub fn board_button(&self, cx: &mut Context<Self>) -> Button {
        let board = self.cursor.is_board();
        Button::new("board")
            .ghost()
            .small()
            .label(if board { "List" } else { "Board" })
            .on_click(cx.listener(|this, _, window, cx| this.toggle_board(window, cx)))
    }
}
