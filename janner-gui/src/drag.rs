//! Dragging tasks into order, beside `J` `K`: in a project's list (and
//! Projects), a task picked up and dropped on another goes where that one
//! is; on a section's heading, to the top of the section; on a project's
//! heading, to the top of its tasks in none (core's `drop_on_task`,
//! `drop_in_section`).

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use janner_core::views::{Row, View};

use crate::app::Janner;

/// The task being dragged.
#[derive(Clone)]
pub struct DraggedTask {
    pub id: i64,
    pub title: SharedString,
}

/// What follows the pointer while dragging: the task's title on a card.
pub struct Ghost(pub SharedString);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(theme.primary)
            .bg(theme.background)
            .shadow_md()
            .text_color(theme.foreground)
            .child(self.0.clone())
    }
}

impl Janner {
    /// Whether the list puts tasks in the order given: a project's, and
    /// Projects.
    pub fn orderable(&self) -> bool {
        matches!(self.cursor.view, View::Project(_) | View::Projects)
    }

    /// A row's drag: the task picked up, its card following the pointer.
    pub fn drag_ghost(
        dragged: &DraggedTask,
        _: Point<Pixels>,
        _: &mut Window,
        cx: &mut App,
    ) -> Entity<Ghost> {
        cx.new(|_| Ghost(dragged.title.clone()))
    }

    /// Task `id` dropped on task `onto`.
    pub fn dropped_on_task(
        &mut self,
        id: i64,
        onto: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.planner.drop_on_task(id, onto);
        self.landed(id, result, window, cx);
    }

    /// Task `id` dropped on a heading: section `section` of project
    /// `project` (`None`, the tasks in none).
    pub fn dropped_in_section(
        &mut self,
        id: i64,
        project: Option<i64>,
        section: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same = self
            .planner
            .task(id)
            .is_some_and(|t| t.project_id == project);
        if !same {
            let title = self
                .planner
                .task(id)
                .map_or(String::new(), |t| t.title.clone());
            return self.error(
                format!("{title} is in another project: p moves it there."),
                window,
                cx,
            );
        }
        let result = self.planner.drop_in_section(id, section);
        self.landed(id, result, window, cx);
    }

    /// After a drop: done, and the task selected where it landed.
    fn landed(
        &mut self,
        id: i64,
        result: Result<janner_core::actions::Done, janner_core::db::DbError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.act(result, window, cx);
        self.cursor.select(Row::Task(id), true);
        self.set_pane(crate::app::Pane::List);
        cx.notify();
    }
}
