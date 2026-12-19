//! The window: the sidebar of views and projects, the selected view's
//! list, and the selected task's details, as the TUI has them. What each
//! view lists, and every change, comes from janner-core; this only draws
//! it and turns clicks and keys into core's actions.

use std::time::Duration;

use chrono::Local;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::sidebar::{
    Sidebar, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem,
};
use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _, StyledExt as _, WindowExt as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use janner_core::actions::Done;
use janner_core::days::{day_heading, fmt_day};
use janner_core::db::DbError;
use janner_core::details::fields;
use janner_core::planner::Planner;
use janner_core::quick_add;
use janner_core::task::{Status, Task};
use janner_core::views::{Heading, Row, View, Views};

actions!(janner, [Undo]);

/// The key context the window's own keys work in.
const CONTEXT: &str = "Janner";

/// How often the window looks for what the CLI wrote.
const CATCH_UP_EVERY: Duration = Duration::from_millis(250);

pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("cmd-z", Undo, Some(CONTEXT))]);
}

pub struct Janner {
    planner: Planner,
    view: View,
    /// Done and dropped tasks, and archived projects, shown too.
    show_closed: bool,
    selected: Option<i64>,
    focus: FocusHandle,
    quick_add: Entity<InputState>,
    note: Entity<TextareaState>,
    _subscriptions: Vec<Subscription>,
    _catch_up: gpui_kit::Task<()>,
}

impl Janner {
    pub fn new(planner: Planner, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let quick_add = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Add a task: plan the week p:home on:mon est:1h @writing")
        });
        let note = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 10)
                .placeholder("A note: what you did, tried, or learned")
        });
        let subscriptions = vec![
            cx.subscribe_in(&quick_add, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.add_task(window, cx);
                }
            }),
            // Cmd+Enter saves a note; Enter is a new line.
            cx.subscribe_in(&note, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter {
                    secondary: true, ..
                } = event
                {
                    this.add_note(window, cx);
                }
            }),
        ];
        // What `janner add` and the like wrote, while the window is open.
        let catch_up = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(CATCH_UP_EVERY).await;
                let caught = this.update(cx, |this, cx| match this.planner.catch_up() {
                    Ok(true) => cx.notify(),
                    Ok(false) => {}
                    Err(e) => eprintln!("janner: {e}"),
                });
                if caught.is_err() {
                    break;
                }
            }
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            planner,
            view: View::Overview,
            show_closed: false,
            selected: None,
            focus,
            quick_add,
            note,
            _subscriptions: subscriptions,
            _catch_up: catch_up,
        }
    }

    fn views(&self) -> Views<'_> {
        Views::new(&self.planner, self.show_closed)
    }

    /// What the list shows: a list view's rows, or the calendar's days
    /// one after another (the month's only those with tasks).
    fn rows(&self) -> Vec<Row> {
        let views = self.views();
        match self.view {
            View::Week => views.build_columns(0).concat(),
            View::Month => views
                .build_month(0)
                .1
                .into_iter()
                .filter(|day| day.len() > 1)
                .flatten()
                .collect(),
            view => views.build_rows(view),
        }
    }

    /// An action's outcome: recorded, said, and its task selected; or
    /// its error, said.
    fn act(&mut self, result: Result<Done, DbError>, window: &mut Window, cx: &mut Context<Self>) {
        let done = match result {
            Ok(done) => done,
            Err(e) => {
                window.push_notification(Notification::error(e.to_string()), cx);
                return;
            }
        };
        let (task, summary) = (done.task, done.summary.clone());
        if let Err(e) = self.planner.record(done.change) {
            window.push_notification(Notification::error(e.to_string()), cx);
            return;
        }
        let mut summary = format!("{summary} ⌘Z undoes.");
        if let Some(id) = task {
            self.selected = Some(id);
            // An open task somewhere this view doesn't list (added for
            // next week from Today): say where it went. A closed one is
            // only out of sight.
            if !self.rows().contains(&Row::Task(id))
                && let Some(task) = self.planner.task(id)
                && !task.status.is_closed()
            {
                let where_to = self.planner.whereabouts(task);
                summary = format!("{} It's {where_to}. ⌘Z undoes.", done.summary);
            }
        }
        window.push_notification(summary, cx);
        cx.notify();
    }

    fn add_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let line = self.quick_add.read(cx).value().to_string();
        if line.trim().is_empty() {
            return;
        }
        let result = self.planner.add(&line, None);
        if result.is_ok() {
            self.quick_add
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.act(result, window, cx);
    }

    fn add_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected else { return };
        let text = self.note.read(cx).value().to_string();
        if text.trim().is_empty() {
            return;
        }
        let result = self.planner.note(id, &text);
        if result.is_ok() {
            self.note
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.act(result, window, cx);
    }

    fn toggle_done(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.planner.toggle_status(id, Status::Done);
        self.act(result, window, cx);
    }

    /// Work on task `id`; on the one that runs, stop.
    fn toggle_work(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let running = self
            .planner
            .running()
            .is_some_and(|s| s.task_id == Some(id));
        let result = match running {
            true => self.planner.stop(),
            false => self.planner.work_on(id),
        };
        self.act(result, window, cx);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        let said = match self.planner.undo() {
            Ok(true) => Notification::info("Undone."),
            Ok(false) => Notification::info("Nothing to undo."),
            Err(e) => Notification::error(e.to_string()),
        };
        window.push_notification(said, cx);
        cx.notify();
    }

    fn show(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        cx.notify();
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = self.views().build_sidebar();
        let item = |entry: janner_core::views::Entry, cx: &mut Context<Self>| {
            let view = entry.view;
            let count = match entry.open {
                0 => String::new(),
                n => n.to_string(),
            };
            let id = match view {
                View::Project(Some(id)) => format!("project-{id}"),
                _ => format!("view-{}", self.planner.view_name(view)),
            };
            let mut item = SidebarMenuItem::new(self.planner.view_name(view).to_string())
                .id(SharedString::from(id))
                .active(view == self.view)
                .suffix(move |_, cx| {
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(count.clone())
                })
                .on_click(cx.listener(move |this, _, _, cx| this.show(view, cx)));
            if let Some(icon) = view_icon(view) {
                item = item.icon(icon);
            }
            item
        };
        let fixed = entries
            .iter()
            .filter(|e| View::FIXED.contains(&e.view))
            .map(|e| item(*e, cx))
            .collect::<Vec<_>>();
        let projects = entries
            .iter()
            .filter(|e| !View::FIXED.contains(&e.view))
            .map(|e| item(*e, cx))
            .collect::<Vec<_>>();
        Sidebar::new("sidebar")
            .header(SidebarHeader::new().child("Janner"))
            .child(SidebarGroup::new("Plan").child(SidebarMenu::new().children(fixed)))
            .child(SidebarGroup::new("Projects").child(SidebarMenu::new().children(projects)))
    }

    /// A task's line under its title: its project (outside it), when
    /// it's booked or due, its estimate.
    fn task_meta(&self, task: &Task) -> String {
        let today = self.planner.today();
        let mut parts = Vec::new();
        if task.parent_id.is_none()
            && !matches!(self.view, View::Project(_))
            && let Some(project) = self.planner.project(task.project_id)
        {
            parts.push(project.name.clone());
        }
        if let Some(day) = self
            .planner
            .bookings_of(task.id)
            .map(|b| b.day)
            .find(|d| *d >= today)
        {
            parts.push(format!("on {}", fmt_day(day, today)));
        }
        if let Some(due) = task.due {
            parts.push(format!("due {}", fmt_day(due, today)));
        }
        if let Some(minutes) = task.estimate_minutes {
            parts.push(quick_add::format_estimate(minutes));
        }
        parts.join(" · ")
    }

    fn render_row(&self, row: Row, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let id = match row {
            Row::Heading(heading) => {
                return div()
                    .px_3()
                    .pt_4()
                    .pb_1()
                    .text_sm()
                    .font_semibold()
                    .text_color(match heading {
                        Heading::Overdue => theme.danger,
                        _ => theme.muted_foreground,
                    })
                    .child(self.planner.heading_name(heading))
                    .into_any_element();
            }
            Row::Task(id) => id,
        };
        let Some(task) = self.planner.task(id) else {
            return div().into_any_element();
        };
        let closed = task.status.is_closed();
        let running = self
            .planner
            .running()
            .is_some_and(|s| s.task_id == Some(id));
        let selected = self.selected == Some(id);
        let meta = self.task_meta(task);
        div()
            .id(ElementId::named_usize("task", id as usize))
            .h_flex()
            .gap_3()
            .mx_2()
            .px_2()
            .py_1p5()
            .rounded_md()
            .when(task.parent_id.is_some(), |row| row.ml_8())
            .when(selected, |row| row.bg(theme.list_active))
            .when(!selected, |row| row.hover(|row| row.bg(theme.list_hover)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(id);
                cx.notify();
            }))
            .child(
                Checkbox::new(ElementId::named_usize("done", id as usize))
                    .checked(task.status == Status::Done)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.toggle_done(id, window, cx)),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .child(
                        div()
                            .when(closed, |title| {
                                title.line_through().text_color(theme.muted_foreground)
                            })
                            .child(task.title.clone()),
                    )
                    .when(!meta.is_empty(), |col| {
                        col.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(meta),
                        )
                    }),
            )
            .when(running, |row| {
                row.child(div().text_xs().text_color(theme.primary).child("● working"))
            })
            .into_any_element()
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows();
        let empty = rows.iter().all(|r| matches!(r, Row::Heading(_)));
        div()
            .v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .px_4()
                    .pt_4()
                    .child(
                        div()
                            .text_xl()
                            .font_semibold()
                            .child(self.planner.view_name(self.view).to_string()),
                    )
                    .child(
                        Button::new("undo")
                            .ghost()
                            .small()
                            .icon(IconName::Undo)
                            .label("Undo")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.undo(&Undo, window, cx)),
                            ),
                    ),
            )
            .child(div().px_4().py_3().child(Input::new(&self.quick_add)))
            .child(
                div()
                    .id("rows")
                    .flex_1()
                    .overflow_y_scroll()
                    .pb_4()
                    .children(rows.into_iter().map(|row| self.render_row(row, cx)))
                    .when(empty, |list| {
                        list.child(
                            div()
                                .px_4()
                                .py_2()
                                .text_color(cx.theme().muted_foreground)
                                .child("Nothing here."),
                        )
                    }),
            )
    }

    fn render_details(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let panel = div()
            .id("details")
            .v_flex()
            .w(px(360.))
            .h_full()
            .flex_none()
            .border_l_1()
            .border_color(theme.border)
            .overflow_y_scroll()
            .p_4()
            .gap_3();
        let Some(task) = self.selected.and_then(|id| self.planner.task(id)) else {
            return panel.child(
                div()
                    .text_color(theme.muted_foreground)
                    .child("Select a task to see it here."),
            );
        };
        let id = task.id;
        let today = self.planner.today();
        let running = self
            .planner
            .running()
            .is_some_and(|s| s.task_id == Some(id));
        let fields = fields(task)
            .into_iter()
            .filter(|field| *field != janner_core::details::Field::Title)
            .map(|field| {
                let text = self.planner.field_text(task, field);
                div()
                    .h_flex()
                    .gap_3()
                    .text_sm()
                    .child(
                        div()
                            .w(px(64.))
                            .text_color(theme.muted_foreground)
                            .child(field.name()),
                    )
                    .child(match text.is_empty() {
                        true => div().text_color(theme.muted_foreground).child("—"),
                        false => div().child(text),
                    })
            })
            .collect::<Vec<_>>();
        let notes = self
            .planner
            .task_notes(id)
            .map(|note| {
                let written = note.created_at.with_timezone(&Local);
                div()
                    .v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{} {}",
                                day_heading(written.date_naive(), today),
                                written.format("%H:%M")
                            )),
                    )
                    .children(
                        note.text
                            .lines()
                            .map(|line| div().text_sm().child(line.to_string())),
                    )
            })
            .collect::<Vec<_>>();
        panel
            .child(div().text_lg().font_semibold().child(task.title.clone()))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(task.status.label()),
            )
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(
                        Button::new("done")
                            .small()
                            .outline()
                            .icon(IconName::Check)
                            .label(match task.status {
                                Status::Done => "Reopen",
                                _ => "Done",
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.toggle_done(id, window, cx)
                            })),
                    )
                    .child(
                        Button::new("work")
                            .small()
                            .outline()
                            .icon(match running {
                                true => IconName::Square,
                                false => IconName::Play,
                            })
                            .label(match running {
                                true => "Stop",
                                false => "Work on it",
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.toggle_work(id, window, cx)
                            })),
                    ),
            )
            .child(div().v_flex().gap_1p5().children(fields))
            .child(div().pt_2().text_sm().font_semibold().child("Notes"))
            .child(Textarea::new(&self.note))
            .child(
                div().h_flex().justify_end().child(
                    Button::new("add-note")
                        .small()
                        .primary()
                        .label("Add note  ⌘↩")
                        .on_click(cx.listener(|this, _, window, cx| this.add_note(window, cx))),
                ),
            )
            .children(notes)
    }
}

/// The fixed views' icons; projects have none.
fn view_icon(view: View) -> Option<IconName> {
    Some(match view {
        View::Overview => IconName::LayoutDashboard,
        View::Project(None) => IconName::Inbox,
        View::Today => IconName::Sun,
        View::Tomorrow | View::Upcoming | View::Week | View::Month => IconName::Calendar,
        View::Projects => IconName::FolderOpen,
        View::Project(Some(_)) => return None,
    })
}

impl Render for Janner {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("janner")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::undo))
            .h_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_sidebar(cx))
            .child(self.render_list(cx))
            .child(self.render_details(cx))
    }
}
