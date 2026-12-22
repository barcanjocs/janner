//! The sidebar's projects and areas, drawn here rather than by GPUI Kit's
//! menu (which can't be dragged): an area a folder of its projects,
//! folding on its arrow; then the projects in none. Projects drag into
//! order, into an area or out of one; areas drag into order; a task
//! dropped on a project moves there.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::component::Collapsible;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::sidebar::{SidebarItem, SidebarMenu};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use janner_core::actions::ProjectDrop;
use janner_core::views::View;

use crate::app::{Janner, Pane};
use crate::context::{Place, build};
use crate::drag::{DraggedTask, Ghost};

/// A part of the sidebar's groups: GPUI Kit's menu, or rows of our own.
#[derive(Clone)]
pub enum Part {
    Menu(Box<SidebarMenu>),
    Rows(Rows),
}

/// What draws rows, when the sidebar is drawn.
type DrawRows = dyn Fn(&mut Window, &mut App) -> AnyElement;

/// Rows drawn when the sidebar is.
#[derive(Clone)]
pub struct Rows(Rc<DrawRows>);

impl Collapsible for Part {
    fn collapsed(self, collapsed: bool) -> Self {
        match self {
            Part::Menu(menu) => Part::Menu(Box::new(menu.collapsed(collapsed))),
            rows => rows,
        }
    }

    fn is_collapsed(&self) -> bool {
        match self {
            Part::Menu(menu) => menu.is_collapsed(),
            Part::Rows(_) => false,
        }
    }
}

impl SidebarItem for Part {
    fn render(
        self,
        id: impl Into<ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        match self {
            Part::Menu(menu) => (*menu).render(id, window, cx).into_any_element(),
            Part::Rows(rows) => (rows.0)(window, cx),
        }
    }
}

/// A project being dragged in the sidebar.
#[derive(Clone)]
pub struct DraggedProject {
    pub id: i64,
    pub name: SharedString,
}

/// An area being dragged in the sidebar.
#[derive(Clone)]
pub struct DraggedArea {
    pub id: i64,
    pub name: SharedString,
}

/// One row: what it shows and does.
#[derive(Clone)]
struct Line {
    view: View,
    name: String,
    count: usize,
    /// Under an area.
    nested: bool,
    active: bool,
    focused: bool,
    folded: bool,
    /// A project's dot: its colour, if it has one.
    dot: Option<Option<janner_core::color::ProjectColor>>,
    menu: Vec<crate::context::Entry>,
}

impl Janner {
    /// The projects' rows: each area and (unless folded) its projects,
    /// then the projects in none, from the sidebar's entries.
    pub fn project_rows(&self, cx: &mut Context<Self>) -> Part {
        let mut lines = Vec::new();
        let mut folded_area = false;
        let mut loose = 0;
        for entry in self
            .cursor
            .sidebar
            .iter()
            .filter(|e| !View::FIXED.contains(&e.view))
        {
            let nested = match entry.view {
                View::Area(id) => {
                    folded_area = self.folded_areas.contains(&id);
                    false
                }
                View::Project(id) => {
                    let in_area = self
                        .planner
                        .project(id)
                        .is_some_and(|p| p.area_id.is_some());
                    if in_area && folded_area {
                        continue;
                    }
                    loose += usize::from(!in_area);
                    in_area
                }
                _ => false,
            };
            let mut name = self.planner.view_name(entry.view).to_string();
            if let View::Project(id) = entry.view
                && self
                    .planner
                    .project(id)
                    .is_some_and(|p| p.archived_at.is_some())
            {
                name.push_str("  (archived)");
            }
            lines.push(Line {
                view: entry.view,
                name,
                count: entry.open,
                nested,
                active: entry.view == self.cursor.view,
                focused: matches!(entry.view, View::Area(id) if self.cursor.focus == Some(id)),
                folded: matches!(entry.view, View::Area(id) if self.folded_areas.contains(&id)),
                dot: match entry.view {
                    View::Project(Some(id)) => {
                        Some(self.planner.project(Some(id)).and_then(|p| p.color))
                    }
                    _ => None,
                },
                menu: self.sidebar_menu(entry.view),
            });
        }
        // Somewhere to drop a project out of its area, when no project in
        // none shows to drop it on.
        let drop_out = !self.planner.areas().is_empty() && loose == 0;
        let janner = cx.weak_entity();
        Part::Rows(Rows(Rc::new(move |_, cx| {
            let theme = cx.theme().clone();
            let over = theme.primary.opacity(0.18);
            let rows = lines.iter().enumerate().map(|(index, line)| {
                let view = line.view;
                let janner = janner.clone();
                let count = match line.count {
                    0 => String::new(),
                    n => n.to_string(),
                };
                let mut row = div()
                    .id(ElementId::named_usize("side-row", index))
                    .h_7()
                    .px_2()
                    .h_flex()
                    .gap_2()
                    .rounded(theme.radius)
                    .text_sm()
                    .when(line.nested, |row| {
                        row.ml(px(14.))
                            .border_l_1()
                            .border_color(theme.sidebar_border)
                    })
                    .hover(|row| row.bg(theme.sidebar_accent.opacity(0.8)))
                    .when(line.active, |row| {
                        row.font_medium().bg(theme.sidebar_accent)
                    })
                    .on_click({
                        let janner = janner.clone();
                        move |_, _, cx| {
                            let _ = janner.update(cx, |this, cx| {
                                this.set_pane(Pane::Sidebar);
                                this.show_view(view, cx);
                            });
                        }
                    });
                if let View::Area(id) = view {
                    let janner = janner.clone();
                    row = row.child(
                        div()
                            .id(ElementId::named_usize("side-fold", index))
                            .child(
                                Icon::new(match line.folded {
                                    true => IconName::ChevronRight,
                                    false => IconName::ChevronDown,
                                })
                                .size_4()
                                .text_color(theme.muted_foreground),
                            )
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let _ = janner.update(cx, |this, cx| {
                                    if !this.folded_areas.remove(&id) {
                                        this.folded_areas.insert(id);
                                    }
                                    cx.notify();
                                });
                            }),
                    );
                    row = row.child(Icon::new(IconName::Folder).size_4());
                }
                if let Some(color) = line.dot {
                    row = row.child(crate::style::project_dot(color, cx));
                }
                row = row
                    .child(div().flex_1().min_w_0().truncate().child(line.name.clone()))
                    .child(
                        div()
                            .h_flex()
                            .gap_1()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .when(line.focused, |r| {
                                r.child(div().text_color(crate::style::accent(cx)).child("◉ focus"))
                            })
                            .child(count),
                    );
                // Dragged, and dropped on.
                row = match view {
                    View::Project(Some(id)) => {
                        let dragged = DraggedProject {
                            id,
                            name: line.name.clone().into(),
                        };
                        let (j1, j2) = (janner.clone(), janner.clone());
                        row.on_drag(dragged, |d, _, _, cx| cx.new(|_| Ghost(d.name.clone())))
                            .drag_over::<DraggedProject>(move |s, _, _, _| s.bg(over))
                            .drag_over::<DraggedTask>(move |s, _, _, _| s.bg(over))
                            .on_drop(move |d: &DraggedProject, window, cx| {
                                let _ = j1.update(cx, |this, cx| {
                                    this.dropped_project(d.id, ProjectDrop::Project(id), window, cx)
                                });
                            })
                            .on_drop(move |d: &DraggedTask, window, cx| {
                                let _ = j2.update(cx, |this, cx| {
                                    this.task_to_project(d.id, id, window, cx)
                                });
                            })
                    }
                    View::Area(id) => {
                        let dragged = DraggedArea {
                            id,
                            name: line.name.clone().into(),
                        };
                        let (j1, j2) = (janner.clone(), janner.clone());
                        row.on_drag(dragged, |d, _, _, cx| cx.new(|_| Ghost(d.name.clone())))
                            .drag_over::<DraggedProject>(move |s, _, _, _| s.bg(over))
                            .drag_over::<DraggedArea>(move |s, _, _, _| s.bg(over))
                            .on_drop(move |d: &DraggedProject, window, cx| {
                                let _ = j1.update(cx, |this, cx| {
                                    this.dropped_project(d.id, ProjectDrop::Area(id), window, cx)
                                });
                            })
                            .on_drop(move |d: &DraggedArea, window, cx| {
                                let _ = j2
                                    .update(cx, |this, cx| this.dropped_area(d.id, id, window, cx));
                            })
                    }
                    _ => row,
                };
                let menu = line.menu.clone();
                let janner = janner.clone();
                row.context_menu(move |m, window, cx| {
                    build(m, &menu, Place::Sidebar(view), &janner, window, cx)
                })
                .into_any_element()
            });
            let janner = janner.clone();
            div()
                .v_flex()
                .gap_1()
                .children(rows)
                .when(drop_out, |list| {
                    list.child(
                        div()
                            .id("side-no-area")
                            .h_7()
                            .px_2()
                            .h_flex()
                            .rounded(theme.radius)
                            .border_1()
                            .border_dashed()
                            .border_color(theme.sidebar_border)
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("Drop here for no area")
                            .drag_over::<DraggedProject>(move |s, _, _, _| s.bg(over))
                            .on_drop(move |d: &DraggedProject, window, cx| {
                                let _ = janner.update(cx, |this, cx| {
                                    this.dropped_project(d.id, ProjectDrop::NoArea, window, cx)
                                });
                            }),
                    )
                })
                .into_any_element()
        })))
    }

    /// A project dropped in the sidebar.
    pub fn dropped_project(
        &mut self,
        id: i64,
        onto: ProjectDrop,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.planner.drop_project(id, onto);
        self.act(result, window, cx);
        self.cursor.rebuild(&self.planner, true);
        cx.notify();
    }

    /// An area dropped on another.
    pub fn dropped_area(
        &mut self,
        id: i64,
        onto: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if id == onto {
            return;
        }
        let result = self.planner.drop_area(id, onto);
        self.act(result, window, cx);
        self.cursor.rebuild(&self.planner, true);
        cx.notify();
    }

    /// A task dropped on a project in the sidebar: moved there.
    pub fn task_to_project(
        &mut self,
        id: i64,
        project: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = self.planner.project(Some(project)).map(|p| p.name.clone()) else {
            return;
        };
        let result = self.planner.move_to(id, Some(&name));
        self.act(result, window, cx);
        cx.notify();
    }
}

/// Which areas are folded in the sidebar (this run).
pub type Folded = HashSet<i64>;
