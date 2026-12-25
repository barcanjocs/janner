//! What the window shows, the TUI's way: the strip with what runs, the
//! sidebar, the view's list (or calendar), the details, and a line of
//! hints at the foot; the boxes and pickers over them (overlays.rs).

use chrono::Local;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::sidebar::{
    Sidebar, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem,
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, TitleBar,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use janner_core::days::day_heading;
use janner_core::quick_add;
use janner_core::session::{FOCUS, Session, fmt_clock};
use janner_core::settings::Divider;
use janner_core::shown::Shown;
use janner_core::task::{Status, Task};
use janner_core::views::{Heading, Row, View, week_start};

use crate::app::{Janner, Overlay, Pane};
use crate::sidebar::Part;
use crate::style;

impl Janner {
    /// A task's status as a box, the TUI's marks drawn: empty to do, a dot
    /// in progress (`[~]`), a tick done (`[x]`), a dash dropped (`[-]`).
    /// A click marks it done, or back to to do.
    pub fn status_mark(
        &self,
        name: &'static str,
        id: i64,
        status: Status,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.status_box(name, id, status, 16., false, cx)
    }

    /// A task's box, the same everywhere (the lists, the calendars' cells,
    /// the details' lists), `size` pixels square: empty to do, a dot in
    /// progress, ticked done, a dash dropped; a click ticks it. `late`
    /// (overdue, in the calendars): an open one's border in red.
    pub fn status_box(
        &self,
        name: impl Into<SharedString>,
        id: i64,
        status: Status,
        size: f32,
        late: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let box_ = div()
            .id(ElementId::NamedInteger(name.into(), id as u64))
            .size(px(size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(size / 4.))
            .border_1()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.toggle_status_of(id, Status::Done, window, cx)
            }));
        let open = match late {
            true => theme.danger,
            false => theme.muted_foreground.opacity(0.6),
        };
        match status {
            Status::Todo => box_.border_color(open),
            Status::Doing => box_
                .border_color(if late { theme.danger } else { theme.primary })
                .child(
                    div()
                        .size(px((size * 0.375).round()))
                        .rounded_full()
                        .bg(theme.primary),
                ),
            Status::Done => box_.border_color(theme.primary).bg(theme.primary).child(
                Icon::new(IconName::Check)
                    .size(px((size * 0.75).round()))
                    .text_color(theme.primary_foreground),
            ),
            Status::Dropped => box_
                .border_color(theme.muted_foreground)
                .child(div().w(px(size / 2.)).h(px(1.5)).bg(theme.muted_foreground)),
        }
        .into_any_element()
    }

    /// What runs, as `● 00:42:07  write the release notes · janner ·
    /// writing`; just after work ends, the focus question; with nothing
    /// running, how to start.
    fn render_strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        // The window's title bar, the system's hidden: white like the rest,
        // the traffic lights at its start, dragged to move the window.
        // Centred in the window: the title bar keeps 80px at its start for
        // the traffic lights, so as much at the end.
        let strip = div()
            .h_flex()
            .justify_center()
            .flex_1()
            .h_full()
            .pr(px(80.))
            .gap_3();
        if let Some(session) = self.rating_open() {
            let name = self
                .planner
                .sessions()
                .iter()
                .find(|s| s.id == session)
                .map_or("it".to_string(), |s| self.planner.session_name(s));
            let left = self
                .rating
                .as_ref()
                .and_then(|r| r.until.checked_duration_since(std::time::Instant::now()))
                .map_or(0.0, |d| d.as_secs_f32() / 5.0);
            // The question quiet, what it's about standing out.
            return strip
                .child(
                    div()
                        .h_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_color(theme.muted_foreground)
                                .child("How focused was"),
                        )
                        // The question mark with the name, not a gap away.
                        .child(
                            div()
                                .h_flex()
                                .child(div().font_semibold().child(name))
                                .child(div().text_color(theme.muted_foreground).child("?")),
                        ),
                )
                .children((1..=5u8).map(|focus| {
                    Button::new(ElementId::named_usize("rate", focus as usize))
                        .xsmall()
                        .outline()
                        .label(format!("{focus} {}", FOCUS[usize::from(focus - 1)]))
                        .on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.rate_now(focus, window, cx)
                            }),
                        )
                }))
                .child(
                    div()
                        .w(px(80.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(theme.muted)
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .w(relative(left))
                                .bg(theme.primary),
                        ),
                );
        }
        let Some(running) = self.planner.running() else {
            return strip
                .text_color(theme.muted_foreground)
                .child(match self.settings.hints {
                    true => "Not working. w works on the selected task, W on something new.",
                    false => "Not working.",
                });
        };
        let task = running.task_id.and_then(|id| self.planner.task(id));
        let project = task.and_then(|t| {
            let top = t.parent_id.and_then(|p| self.planner.task(p)).unwrap_or(t);
            self.planner.project(top.project_id)
        });
        let mut details = Vec::new();
        details.extend(project.map(|p| p.name.clone()));
        details.extend(running.activity.clone());
        if running.detour.is_some()
            && let Some(back) = self.planner.last_work_task()
        {
            details.push(format!("r goes back to {}", back.title));
        }
        // On the bar's accent while working (`working_colors`), quieter
        // details in the same colour.
        let (_, ink) = self.strip_colors(cx);
        let quiet = match self.working() {
            true => ink.opacity(0.75),
            false => theme.muted_foreground,
        };
        let accent = match self.working() {
            true => ink,
            false => theme.primary,
        };
        strip
            .text_color(ink)
            .child(div().text_color(accent).child("●"))
            .child(
                div()
                    .font_semibold()
                    .text_color(accent)
                    .child(fmt_clock(running.duration(self.planner.now()))),
            )
            .child(
                // A task's name takes you to it.
                div()
                    .id("strip-task")
                    .font_semibold()
                    .when(task.is_some(), |name| {
                        name.cursor_pointer()
                            .hover(|name| name.underline())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.go_to_running(window, cx)),
                            )
                    })
                    .child(self.planner.session_name(running)),
            )
            .children(
                details
                    .into_iter()
                    .map(|d| div().text_color(quiet).child(format!("· {d}"))),
            )
            // The pomodoro: a small bar filling as its stretch goes, the
            // time left (or past it) and what that is; the bar takes the
            // whole strip's colour once a break's earned or over.
            .children(self.pomodoro_phase().map(|phase| {
                let progress = phase.progress(&self.settings.pomodoro);
                div()
                    .h_flex()
                    .gap_2()
                    .ml_2()
                    .child(
                        div()
                            .w(px(56.))
                            .h(px(6.))
                            .rounded_full()
                            .bg(ink.opacity(0.2))
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .w(relative(progress))
                                    .bg(ink.opacity(0.85)),
                            ),
                    )
                    .child(div().font_semibold().child(phase.time()))
                    .child(
                        div()
                            .text_color(quiet)
                            .when(phase.due(), |word| word.font_semibold().text_color(ink))
                            .child(phase.word()),
                    )
            }))
    }

    /// Where the pomodoro is now, if they're on and one runs.
    pub fn pomodoro_phase(&self) -> Option<janner_core::pomodoro::Phase> {
        self.planner
            .pomodoro(&self.settings.pomodoro, self.planner.now())
    }

    /// Working on a task (not on a detour, not asking for focus).
    fn working(&self) -> bool {
        self.rating_open().is_none() && self.planner.running().is_some_and(|s| s.task_id.is_some())
    }

    /// The title bar's background and text: the accent while working,
    /// else the window's own.
    fn strip_colors(&self, cx: &mut Context<Self>) -> (Hsla, Hsla) {
        use janner_core::pomodoro::Phase;
        let theme = cx.theme();
        // A break earned turns the bar another colour (`earned`), one over
        // yellow: time to change what you're doing.
        match self.pomodoro_phase() {
            Some(Phase::Earned { .. }) if self.rating_open().is_none() => {
                return crate::style::earned(cx);
            }
            Some(Phase::Rested { .. }) if self.rating_open().is_none() => {
                return (theme.warning, theme.warning_foreground);
            }
            _ => {}
        }
        match self.working() {
            true => (theme.primary, theme.primary_foreground),
            false => (theme.background, theme.foreground),
        }
    }

    fn render_sidebar(&self, width: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = self.cursor.sidebar.clone();
        let item = |this: &Self, entry: janner_core::views::Entry, cx: &mut Context<Self>| {
            let view = entry.view;
            let count = match entry.open {
                0 => String::new(),
                n => n.to_string(),
            };
            let id = match view {
                View::Project(Some(id)) => format!("project-{id}"),
                _ => format!("view-{}", this.planner.view_name(view)),
            };
            let archived = match view {
                View::Project(id) => this
                    .planner
                    .project(id)
                    .is_some_and(|p| p.archived_at.is_some()),
                _ => false,
            };
            let mut name = match view {
                // Under Projects, it's every project's.
                View::Projects => "All projects".to_string(),
                _ => this.planner.view_name(view).to_string(),
            };
            // The area in focus says so beside its count.
            let focused = matches!(view, View::Area(id) if this.cursor.focus == Some(id));
            if archived {
                name.push_str("  (archived)");
            }
            let mut item = SidebarMenuItem::new(name)
                .id(SharedString::from(id))
                .active(view == this.cursor.view)
                .suffix(move |_, cx| {
                    let theme = cx.theme();
                    div()
                        .h_flex()
                        .gap_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .when(focused, |row| {
                            row.child(div().text_color(crate::style::accent(cx)).child("◉ focus"))
                        })
                        .child(count.clone())
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_pane(Pane::Sidebar);
                    this.show_view(view, cx);
                }));
            if let Some(icon) = view_icon(view) {
                item = item.icon(icon);
            }
            // A project's, the Inbox's or an area's menu on a right click.
            let entries = this.sidebar_menu(view);
            if !entries.is_empty() {
                let janner = cx.weak_entity();
                item = item.context_menu(move |menu, _, _| {
                    crate::context::build_flat(
                        menu,
                        &entries,
                        crate::context::Place::Sidebar(view),
                        &janner,
                    )
                });
            }
            item
        };
        let dailies = entries
            .iter()
            .filter(|e| e.view == View::Dailies)
            .map(|e| item(self, *e, cx))
            .collect::<Vec<_>>();
        let fixed = entries
            .iter()
            .filter(|e| View::FIXED.contains(&e.view))
            .filter(|e| !matches!(e.view, View::Dailies | View::Projects))
            .map(|e| item(self, *e, cx))
            .collect::<Vec<_>>();
        // Under Projects: all of them, then each area with its projects
        // folding under it, then the projects in none (the sidebar's
        // order, so j k go as they look).
        let all = entries
            .iter()
            .filter(|e| e.view == View::Projects)
            .map(|e| item(self, *e, cx))
            .collect::<Vec<_>>();
        let rows = self.project_rows(cx);
        // A group's `+`: a new project there (in that area).
        let janner = cx.weak_entity();
        let plus = move |area: Option<i64>| {
            let janner = janner.clone();
            move |_: &mut Window, _: &mut App| {
                let janner = janner.clone();
                Button::new(SharedString::from(format!(
                    "new-project-{}",
                    area.unwrap_or(0)
                )))
                .ghost()
                .xsmall()
                .icon(IconName::Plus)
                .tooltip("New project (P)")
                .on_click(move |_, window, cx| {
                    let _ =
                        janner.update(cx, |this, cx| this.open_add_project(Some(area), window, cx));
                })
            }
        };
        let new_area = Button::new("new-area")
            .ghost()
            .small()
            .icon(IconName::Plus)
            .label("New area")
            .on_click(cx.listener(|this, _, window, cx| {
                this.set_pane(Pane::Sidebar);
                this.open(crate::app::Purpose::AddArea, String::new(), 0, window, cx);
            }));
        div()
            .w(width)
            .h_full()
            .flex_none()
            .relative()
            .child(
                // Its own width, else it keeps GPUI Kit's 255px whatever
                // the pane's.
                Sidebar::new("sidebar")
                    .w(width)
                    .h_full()
                    .header(SidebarHeader::new().child("Janner"))
                    // The day's check-in, before the planning.
                    .child(
                        SidebarGroup::new("")
                            .child(Part::Menu(Box::new(SidebarMenu::new().children(dailies)))),
                    )
                    .child(
                        SidebarGroup::new("Plan")
                            .child(Part::Menu(Box::new(SidebarMenu::new().children(fixed)))),
                    )
                    .child(
                        SidebarGroup::new("Projects")
                            .suffix(plus(None))
                            .child(Part::Menu(Box::new(SidebarMenu::new().children(all))))
                            .child(rows),
                    )
                    .footer(div().px_2().pb_2().child(new_area)),
            )
            // Laid over the sidebar's top, not above it, so the sidebar
            // and its border run the pane's full height, as the details'.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(width)
                    .child(self.pane_mark(Pane::Sidebar, cx)),
            )
    }

    /// A thin line atop the pane that has the keys.
    fn pane_mark(&self, pane: Pane, cx: &mut Context<Self>) -> impl IntoElement {
        // A little below the title bar and in from the pane's sides, so
        // the two don't run together.
        div().w_full().flex_none().pt(px(4.)).px(px(8.)).child(
            div()
                .h(px(2.))
                .w_full()
                .rounded_full()
                .when(self.pane == pane, |mark| mark.bg(cx.theme().primary)),
        )
    }

    /// The list's title: the view, with which week or month for those.
    fn list_title(&self) -> String {
        let today = self.planner.today();
        let name = self.planner.view_name(self.cursor.view).to_string();
        match self.cursor.view {
            View::Week => {
                let monday = week_start(today, self.cursor.week_offset);
                format!("{name} of {}", monday.format("%-d %b"))
            }
            View::Month => {
                let (first, ..) = janner_core::views::month_grid(today, self.cursor.month_offset);
                first.format("%B %Y").to_string()
            }
            view if view.follows_focus() && self.planner.area(self.cursor.focus).is_some() => {
                let area = self
                    .planner
                    .area(self.cursor.focus)
                    .map_or("", |a| a.name.as_str());
                let title = match view {
                    View::Week => {
                        let monday = week_start(today, self.cursor.week_offset);
                        format!("{name} of {}", monday.format("%-d %b"))
                    }
                    View::Month => {
                        let (first, ..) =
                            janner_core::views::month_grid(today, self.cursor.month_offset);
                        first.format("%B %Y").to_string()
                    }
                    _ => name,
                };
                format!("{title} · {area}")
            }
            View::Dailies => format!(
                "{name} · {}",
                crate::dailies::when(&self.planner, self.cursor.daily_offset)
            ),
            _ => name,
        }
    }

    /// The lines a view puts before its rows: the Overview's summary;
    /// Today's, what needs attention and how the day's going.
    fn list_top(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let views = self.views();
        let morning = match self.cursor.view {
            View::Overview => views.morning(),
            _ => Vec::new(),
        };
        let lines: Vec<(String, Hsla)> = match self.cursor.view {
            // The groups say what needs a decision; with none, that.
            View::Overview => match views.attention().summary() {
                Some(_) => Vec::new(),
                None => vec![("Nothing needs a decision.".to_string(), theme.primary)],
            },
            // Today is about today: how it's going (what needs a decision
            // elsewhere is the Overview's, its count red in the sidebar).
            View::Today => vec![(
                views.day_summary(self.planner.today()),
                theme.muted_foreground,
            )],
            _ => return None,
        };
        Some(
            div()
                .v_flex()
                .px_4()
                .pb_2()
                .text_sm()
                // The Overview's morning header: label, then what it says.
                .when(!morning.is_empty(), |top| {
                    top.child(
                        div()
                            .v_flex()
                            .gap_0p5()
                            .pb_2()
                            .mb_1()
                            .border_b_1()
                            .border_color(theme.border.opacity(0.6))
                            .children(morning.into_iter().map(|line| {
                                let color = match line.said.tone {
                                    janner_core::describe::Tone::Plain => theme.foreground,
                                    tone => style::tone(tone, cx),
                                };
                                div()
                                    .h_flex()
                                    .items_start()
                                    .gap_3()
                                    .child(
                                        div()
                                            .w(px(76.))
                                            .flex_none()
                                            .text_color(theme.muted_foreground)
                                            .child(line.label),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_color(color)
                                            .child(line.said.text),
                                    )
                            })),
                    )
                })
                .children(
                    lines
                        .into_iter()
                        .map(|(text, color)| div().text_color(color).child(text)),
                )
                .into_any_element(),
        )
    }

    fn heading_row(&self, index: usize, heading: Heading, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let today = self.planner.today();
        let mut parts: Vec<(String, Hsla)> = Vec::new();
        let explain =
            |text: &str| (self.settings.hints).then(|| (text.to_string(), theme.muted_foreground));
        let name_color = match heading {
            Heading::Overdue => theme.danger,
            Heading::Missed => theme.warning,
            _ => theme.foreground,
        };
        parts.push((self.planner.heading_name(heading), name_color));
        match heading {
            Heading::Project(id) => {
                let open = self
                    .planner
                    .tasks()
                    .iter()
                    .filter(|t| {
                        t.project_id == id && t.parent_id.is_none() && !t.status.is_closed()
                    })
                    .filter(|t| id.is_some() || self.planner.in_inbox(t))
                    .count();
                parts.push((format!("{open} open"), theme.muted_foreground));
                if self
                    .planner
                    .project(id)
                    .is_some_and(|p| p.archived_at.is_some())
                {
                    parts.push(("archived".to_string(), theme.muted_foreground));
                }
            }
            Heading::Missed => parts.extend(explain(
                "booked, not worked on; t books today, v keeps it on no day",
            )),
            Heading::LeftFromToday => {
                parts.extend(explain("booked today, still open; t books tomorrow too"))
            }
            Heading::NeedsBooking => parts.extend(explain("due, with less booked than left to do")),
            Heading::Day(day) if (day - today).num_days() <= 1 => {
                parts.push((day.format("%a %-d %b").to_string(), theme.muted_foreground));
            }
            _ => {}
        }
        // In Projects, a task dropped on its project's heading goes to the
        // top of its tasks in no section.
        let drop_project = match (heading, self.cursor.view) {
            (Heading::Project(project), View::Projects) => Some(project),
            _ => None,
        };
        let over = theme.primary.opacity(0.18);
        // In an area, a project's heading is a row to select, as a
        // section's: its page in the details; a double click opens it.
        let pickable = match (heading, self.cursor.view) {
            (Heading::Project(Some(id)), View::Area(_)) => Some(id),
            _ => None,
        };
        let selected = pickable.is_some() && self.cursor.selected() == Some(index);
        div()
            .id(ElementId::named_usize("heading", index))
            .h_flex()
            .gap_3()
            .px_4()
            .pt_4()
            .pb_1()
            .border_b_1()
            .border_color(theme.border.opacity(0.6))
            .mx_2()
            .when_some(pickable, |row, id| {
                row.rounded_md()
                    .cursor_pointer()
                    .when(selected, |row| match self.pane {
                        Pane::List | Pane::Details => row.bg(theme.list_active),
                        Pane::Sidebar => row.bg(theme.muted.opacity(0.6)),
                    })
                    .when(!selected, |row| row.hover(|row| row.bg(theme.list_hover)))
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        this.click_row(None, index, cx);
                        if event.click_count() >= 2 {
                            this.show_view(View::Project(Some(id)), cx);
                        }
                    }))
            })
            .when_some(drop_project, |row, project| {
                row.drag_over::<crate::drag::DraggedTask>(move |style, _, _, _| style.bg(over))
                    .on_drop(cx.listener(
                        move |this, dragged: &crate::drag::DraggedTask, window, cx| {
                            this.dropped_in_section(dragged.id, project, None, window, cx)
                        },
                    ))
            })
            .when_some(
                match heading {
                    Heading::Project(Some(id)) => {
                        Some(self.planner.project(Some(id)).and_then(|p| p.color))
                    }
                    _ => None,
                },
                |row, color| row.child(style::project_dot(color, cx).ml_neg_1()),
            )
            .children(parts.into_iter().enumerate().map(|(i, (text, color))| {
                div()
                    .text_color(color)
                    .when(i == 0, |name| name.font_semibold())
                    .when(i > 0, |part| part.text_xs())
                    .child(text)
            }))
            .into_any_element()
    }

    fn task_row(
        &self,
        index: usize,
        task: &Task,
        under: Option<Heading>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let id = task.id;
        let running = self
            .planner
            .running()
            .is_some_and(|s| s.task_id == Some(id));
        let selected = self.cursor.selected() == Some(index) && !self.cursor.view.is_grid();
        let view = self.cursor.view;
        // A subtask under its task hangs off it; on its own (on its day,
        // under Missed), it's a task's row, its task named.
        let nested = self.planner.nested(&self.cursor.rows, index);
        let names_project = (view.by_day() || view == View::Overview) && !nested;
        let details = self.views().row_details(task, under, names_project);
        let menu = self.task_menu(task, None);
        let row = div()
            .id(ElementId::named_usize("row", index))
            .h_flex()
            .gap_3()
            .mx_2()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .when(nested, |row| row.pl_5())
            .when(selected, |row| match self.pane {
                // The details on a project's page, not on this task.
                Pane::Details if self.scope().is_some() => row.bg(theme.muted.opacity(0.6)),
                Pane::List | Pane::Details => row.bg(theme.list_active),
                Pane::Sidebar => row.bg(theme.muted.opacity(0.6)),
            })
            .when(!selected, |row| row.hover(|row| row.bg(theme.list_hover)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.click_row(None, index, cx);
                if event.click_count() >= 2 {
                    this.run_command(janner_core::control::Command::Edit, window, cx);
                }
            }))
            // Picked up: onto a project in the sidebar, it goes there (the
            // Overview's way of filing); in a project's list, into order.
            .when(
                self.orderable() || self.cursor.view == View::Overview,
                |row| {
                    let dragged = crate::drag::DraggedTask {
                        id,
                        title: task.title.clone().into(),
                    };
                    row.on_drag(dragged, Self::drag_ghost)
                },
            )
            .when(self.orderable(), |row| {
                let over = theme.primary.opacity(0.18);
                row.drag_over::<crate::drag::DraggedTask>(move |style, _, _, _| style.bg(over))
                    .on_drop(cx.listener(
                        move |this, dragged: &crate::drag::DraggedTask, window, cx| {
                            this.dropped_on_task(dragged.id, id, window, cx)
                        },
                    ))
            })
            // A subtask's mark, under its task or on its own.
            .when(task.parent_id.is_some(), |row| {
                row.child(
                    div()
                        .flex_none()
                        .mr_neg_1()
                        .text_color(theme.muted_foreground)
                        .child("└"),
                )
            })
            .child(self.status_mark("done", id, task.status, cx))
            // The title keeps room for a few words; the details give way
            // first, cut at their end.
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .when(task.status.is_closed(), |title| {
                        title.line_through().text_color(theme.muted_foreground)
                    })
                    .when(task.status == Status::Doing, |title| title.font_semibold())
                    .when(running, |title| title.text_color(crate::style::accent(cx)))
                    .child(task.title.clone()),
            )
            .child(
                div()
                    .h_flex()
                    .min_w_0()
                    .overflow_hidden()
                    .gap_1()
                    .text_xs()
                    .children(details.into_iter().enumerate().flat_map(|(i, said)| {
                        let sep =
                            (i > 0).then(|| div().text_color(theme.muted_foreground).child("·"));
                        let part = style::said(said, cx);
                        sep.into_iter().chain(std::iter::once(part))
                    })),
            );
        self.with_menu(
            row,
            menu,
            crate::context::Place::Row { day: None, index },
            cx,
        )
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let view = self.cursor.view;
        // In a project's list, a task dropped on the title goes to the top
        // of its tasks in no section.
        let over = theme.primary.opacity(0.18);
        let header = div()
            .h_flex()
            .justify_between()
            .px_4()
            .pt_3()
            .pb_2()
            .when_some(
                match view {
                    View::Project(project) => Some(project),
                    _ => None,
                },
                |header, project| {
                    header
                        .drag_over::<crate::drag::DraggedTask>(move |style, _, _, _| style.bg(over))
                        .on_drop(cx.listener(
                            move |this, dragged: &crate::drag::DraggedTask, window, cx| {
                                this.dropped_in_section(dragged.id, project, None, window, cx)
                            },
                        ))
                },
            )
            .child({
                let title = div()
                    .id("list-title")
                    .text_xl()
                    .font_semibold()
                    .child(self.list_title());
                // A project's or an area's name: a click shows its page;
                // the week's or the month's, its summary and tasks.
                match matches!(
                    view,
                    View::Project(Some(_)) | View::Area(_) | View::Week | View::Month
                ) {
                    // Its hover as a task's row has it, the padding for it
                    // taken back so the name stays where it was.
                    // With no row picked, it is what's picked: marked as
                    // a picked row is.
                    true => title
                        .px_2()
                        .mx_neg_2()
                        .rounded_md()
                        .when(
                            self.cursor.unselected() && self.pane == Pane::List,
                            |title| title.bg(theme.list_active),
                        )
                        .hover(|title| title.bg(theme.list_hover))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cursor.deselect();
                            this.set_pane(Pane::List);
                            cx.notify();
                        })),
                    false => title,
                }
            })
            .child(
                div()
                    .h_flex()
                    .gap_1()
                    .when(view.is_grid() || view == View::Dailies, |bar| {
                        bar.child(
                            Button::new("before")
                                .ghost()
                                .small()
                                .icon(IconName::ChevronLeft)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let key = crate::app::Key::Char('[');
                                    if this.cursor.view == View::Dailies {
                                        this.set_pane(Pane::List);
                                    }
                                    this.list_key(key, window, cx)
                                })),
                        )
                        .child(
                            Button::new("after")
                                .ghost()
                                .small()
                                .icon(IconName::ChevronRight)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let key = crate::app::Key::Char(']');
                                    if this.cursor.view == View::Dailies {
                                        this.set_pane(Pane::List);
                                    }
                                    this.list_key(key, window, cx)
                                })),
                        )
                    })
                    .when(matches!(view, View::Project(_)), |bar| {
                        bar.child(self.board_button(cx))
                    })
                    .child(
                        Button::new("add")
                            .ghost()
                            .small()
                            .icon(IconName::Plus)
                            .label(match view {
                                View::Area(_) => "Add project",
                                View::Dailies => "Add daily",
                                _ => "Add",
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.run_command(janner_core::control::Command::Add, window, cx)
                            })),
                    )
                    .child(
                        Button::new("undo")
                            .ghost()
                            .small()
                            .icon(IconName::Undo)
                            .label("Undo")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.run_command(janner_core::control::Command::Undo, window, cx)
                            })),
                    ),
            );
        // Today's or Tomorrow's timeline, under its tasks; filling what
        // they leave, as the week's does.
        let mut timeline = None;
        let week = view == View::Week && !self.cursor.is_board();
        let body = match view {
            _ if self.cursor.is_board() => self.render_board(cx),
            View::Week => self.render_week(cx),
            View::Month => self.render_month(cx),
            _ => {
                let rows = self.cursor.rows.clone();
                let mut under = None;
                let mut elements = Vec::new();
                for (index, row) in rows.iter().enumerate() {
                    elements.push(match row {
                        Row::Heading(Heading::Section(id)) => {
                            under = Some(Heading::Section(*id));
                            self.section_row(index, *id, cx)
                        }
                        Row::Heading(heading) => {
                            under = Some(*heading);
                            self.heading_row(index, *heading, cx)
                        }
                        Row::Task(id) => match self.planner.task(*id) {
                            Some(task) => self.task_row(index, task, under, cx),
                            None => div().into_any_element(),
                        },
                        Row::Daily(id) => self.daily_row(index, *id, cx),
                        Row::Parent(id) => self.parent_row(index, *id, cx),
                    });
                }
                // Empty: core's words for it (the same as the terminal's).
                let empty = self.cursor.list_is_empty();
                let first_run = self.planner.tasks().is_empty() && view != View::Dailies;
                if (empty && view != View::Overview) || first_run {
                    elements.push(
                        div()
                            .px_4()
                            .py_2()
                            .text_color(theme.muted_foreground)
                            .child(janner_core::describe::empty_list(
                                &self.planner,
                                view,
                                self.cursor.show_closed,
                                self.settings.hints,
                            ))
                            .into_any_element(),
                    );
                }
                // Today and Tomorrow: the day's timeline after its tasks.
                if let (View::Today | View::Tomorrow, Some(day)) = (view, self.list_day()) {
                    timeline = Some(
                        div()
                            .v_flex()
                            .flex_1()
                            .min_h_0()
                            .px_4()
                            .pt_4()
                            .pb_2()
                            .child(self.timeline(
                                day,
                                true,
                                None,
                                crate::calendar::Use::Day,
                                &self.list_timeline,
                                cx,
                            )),
                    );
                }
                div().v_flex().children(elements).into_any_element()
            }
        };
        div()
            .v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.pane_mark(Pane::List, cx))
            .child(header)
            .children(self.list_top(cx))
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_h_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.set_pane(Pane::List);
                            cx.notify();
                        }),
                    )
                    .map(|area| match (week, timeline) {
                        // The week lays out its own height.
                        (true, _) => area.child(body),
                        // The tasks as tall as they are, up to most of
                        // the pane (then scrolling); the timeline the rest.
                        (_, Some(timeline)) => area
                            .child(
                                div()
                                    .id("list")
                                    .flex_none()
                                    .max_h(relative(0.6))
                                    .overflow_y_scroll()
                                    .track_scroll(&self.list_scroll)
                                    .child(body),
                            )
                            .child(timeline),
                        // Right-clicked off its rows: the list's own menu.
                        (_, None) => area.child(
                            self.with_menu(
                                div()
                                    .id("list")
                                    .flex_1()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.list_scroll)
                                    .pb_4()
                                    .child(body),
                                self.list_menu(),
                                crate::context::Place::List,
                                cx,
                            ),
                        ),
                    }),
            )
    }

    /// The details: the selected task, all of it; the selected day in the
    /// calendars; else what the view holds.
    fn render_details(&self, width: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let panel = div()
            .id("details")
            .v_flex()
            .w(width)
            .h_full()
            .flex_none()
            .border_l_1()
            .border_color(theme.border)
            .child(self.pane_mark(Pane::Details, cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.set_pane(Pane::Details);
                    cx.notify();
                }),
            );
        let content = div()
            .id("details-scroll")
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&self.details_scroll)
            .p_4();
        if let Some(event) = self.shown_meeting().cloned() {
            return panel.child(content.child(self.meeting_details(&event, cx)));
        }
        // What they show is core's answer (janner_core::shown).
        let task = match self.shown() {
            Shown::Page(on) => return panel.child(content.child(self.scope_details(on, cx))),
            // A day: not one scroll for all, but its tasks and its
            // timeline each scrolling in the pane's height.
            Shown::Day => {
                return panel.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .v_flex()
                        .p_4()
                        .child(self.render_day(cx)),
                );
            }
            Shown::Section(id) => return panel.child(content.child(self.section_details(id, cx))),
            Shown::Daily(id) => return panel.child(content.child(self.daily_details(id, cx))),
            Shown::Task(id) => self.planner.task(id),
            Shown::Summary => None,
        };
        let Some(task) = task else {
            let rows = match self.cursor.view {
                View::Week | View::Month => self.cursor.columns.concat(),
                _ => self.cursor.rows.clone(),
            };
            let said = self.views().summary(self.cursor.view, &rows);
            let summary = div()
                .v_flex()
                .gap_1()
                .children(said.into_iter().enumerate().map(|(i, said)| {
                    div()
                        .when(i == 0, |line| line.text_lg().font_semibold())
                        .text_color(style::tone(said.tone, cx))
                        .child(said.text)
                }));
            return panel.child(content.child(summary).child(self.period_list(cx)));
        };
        panel.child(content.child(self.task_details(task, cx)))
    }

    /// A subtask's task above it, dimmed (`Row::Parent`): its title where
    /// a task's is, no box, its project at the end; a click picks it.
    fn parent_row(&self, index: usize, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(task) = self.planner.task(id) else {
            return div().into_any_element();
        };
        let selected = self.cursor.selected() == Some(index);
        let project = self.planner.project_said(task);
        div()
            .id(ElementId::named_usize("parent-row", index))
            .h_flex()
            .gap_3()
            .mx_2()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .text_color(theme.muted_foreground)
            .when(selected, |row| row.bg(theme.list_active))
            .when(!selected, |row| row.hover(|row| row.bg(theme.list_hover)))
            .on_click(cx.listener(move |this, _, _, cx| this.click_row(None, index, cx)))
            // Its box, faded with the rest.
            .child(self.faded_box(format!("parent-mark-{index}"), task, 16., cx))
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(task.title.clone()),
            )
            .when_some(project, |row, project| {
                row.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .opacity(0.7)
                        .child(style::said(project, cx)),
                )
            })
            .into_any_element()
    }

    /// A subtask's task's box where it's dimmed above it: as anywhere
    /// (a click ticks it), faded.
    pub fn faded_box(
        &self,
        name: impl Into<SharedString>,
        task: &janner_core::task::Task,
        size: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex_none()
            .opacity(0.5)
            .child(self.status_box(name, task.id, task.status, size, false, cx))
            .into_any_element()
    }

    /// The week's or the month's tasks in the details, day by day, to see
    /// at once (none in another view); a click selects one in its day.
    fn period_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut list = div().v_flex().pt_2();
        for day in self.cursor.period_days(&self.planner) {
            let column = self.cursor.columns[day].clone();
            let date = self.cursor.column_day(&self.planner, day);
            list = list.child(self.day_line(date, cx));
            for (index, row) in column.iter().enumerate().skip(1) {
                // A subtask's task above it, dimmed.
                let (Row::Task(id) | Row::Parent(id)) = row else {
                    continue;
                };
                let parent = matches!(row, Row::Parent(_));
                let Some(task) = self.planner.task(*id) else {
                    continue;
                };
                let nested = self.planner.nested(&column, index);
                let project = self.planner.project_said(task).filter(|_| !nested);
                let line = div()
                    .id(ElementId::named_usize(format!("period-{day}"), index))
                    .h_flex()
                    .gap_2()
                    .px_1()
                    .py_0p5()
                    .rounded_sm()
                    .text_sm()
                    .cursor_pointer()
                    .hover(|line| line.bg(theme.list_hover))
                    .when(nested, |line| line.pl_4())
                    .when(task.parent_id.is_some() && !parent, |line| {
                        line.child(div().text_color(theme.muted_foreground).child("└"))
                    })
                    .child(match parent {
                        // A subtask's task above it: faded, whose it is.
                        true => {
                            self.faded_box(format!("period-parent-{day}-{index}"), task, 14., cx)
                        }
                        false => self.status_box(
                            format!("period-mark-{day}-{index}"),
                            task.id,
                            task.status,
                            14.,
                            false,
                            cx,
                        ),
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .when(task.status.is_closed() || parent, |title| {
                                title.text_color(theme.muted_foreground)
                            })
                            .when(task.status.is_closed() && !parent, |title| {
                                title.line_through()
                            })
                            .child(task.title.clone()),
                    )
                    .when_some(project, |line, project| {
                        line.child(
                            div()
                                .flex_none()
                                .text_xs()
                                .when(parent, |p| p.opacity(0.7))
                                .child(style::said(project, cx)),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.click_row(Some(day), index, cx);
                    }));
                list = list.child(line);
            }
        }
        list
    }

    /// A day heading in the details: "Today", "Yesterday", "Sun 22 Nov".
    pub(crate) fn day_line(
        &self,
        day: chrono::NaiveDate,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let today = self.planner.today();
        let name = match (today - day).num_days() {
            0 => "Today".to_string(),
            1 => "Yesterday".to_string(),
            _ => day_heading(day, today),
        };
        div()
            .pt_2()
            .text_xs()
            .font_semibold()
            .text_color(cx.theme().muted_foreground)
            .child(name)
    }

    /// `10:02–10:30  28m  F4`.
    pub(crate) fn session_line(
        &self,
        session: &Session,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let start = session.started_at.with_timezone(&Local);
        let end = match session.ended_at {
            Some(end) => end.with_timezone(&Local).format("%H:%M").to_string(),
            None => "now".to_string(),
        };
        div()
            .h_flex()
            .gap_3()
            .text_sm()
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(format!("{}–{end}", start.format("%H:%M"))),
            )
            .child(div().child(quick_add::format_estimate(
                session.duration(self.planner.now()).num_minutes(),
            )))
            .when_some(session.focus, |line, focus| {
                line.child(
                    div()
                        .text_color(theme.muted_foreground)
                        .child(format!("F{focus}")),
                )
            })
    }

    /// The foot: what the keys do where the keys are.
    /// None with hints off (`H`): the window gets the room.
    fn render_hints(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.settings.hints {
            return None;
        }
        let theme = cx.theme().clone();
        let text = match (&self.line, &self.overlay) {
            (Some(line), _) => line.purpose.hint(),
            (None, Some(Overlay::Help)) => {
                "j k or ↓ ↑ scroll · Space a page · any other key closes"
            }
            (None, Some(Overlay::Slot { .. })) => {
                "↑↓ pick · type to find a task or name a new one · Enter puts it there · Esc"
            }
            (None, Some(Overlay::Book(_))) => {
                "Enter books it · Esc cancels · drag on its rows with the mouse"
            }
            (None, Some(Overlay::Projects { .. })) => {
                "↑↓ pick · Enter moves it · type a new name for a new project · Esc closes"
            }
            (None, Some(Overlay::Themes { .. })) => {
                "↑↓ pick · type to find one · Enter shows it · Esc closes"
            }
            (None, Some(Overlay::Palette { .. })) => {
                "↑↓ pick · Tab completes · Enter runs · Esc closes"
            }
            (None, Some(Overlay::Search { .. })) => {
                "type words to find · ↑↓ pick · Enter goes to it · Esc closes"
            }
            (None, None) if self.focus_shown() => {
                "n note · i b m step away · r back · s stop · x done · { } start · Esc leave"
            }
            (None, None) => {
                let project = self.cursor.selected_project(self.pane).is_some();
                match self.pane {
                    Pane::Sidebar if matches!(self.cursor.view, View::Area(_)) => {
                        "F focus on it · e rename · D describe · n note · J K move · d delete · ? help"
                    }
                    Pane::Sidebar if project => {
                        "Enter its tasks · e rename · D describe · n note · z archive · d delete · ? help"
                    }
                    Pane::List if self.cursor.selected_project_heading().is_some() => {
                        "Enter opens it · e edit · D describe · n note · z archive · d delete · Esc the area · ? help"
                    }
                    Pane::List if self.scope().is_some() => {
                        "j k pick a task · a add · D describe · n note · ? help"
                    }
                    Pane::Details if self.scope().is_some() => {
                        "j k pick · e edit · D describe · n note · Esc list · ? help"
                    }
                    Pane::Sidebar => {
                        "j k pick · Enter its tasks · a add a task · + new project · ? help"
                    }
                    Pane::Details => {
                        "j k pick · e edit · n note · x done · w work · Esc list · ? help"
                    }
                    Pane::List if self.cursor.is_board() => {
                        "h l column · H L move it along · J K up/down · drag cards · ? help"
                    }
                    Pane::List if self.cursor.view == View::Dailies => {
                        "1–5 rate · 0 not done · h l day · t today · a add · e rename · J K move · d remove"
                    }
                    Pane::List if project => {
                        "a add · e rename · z archive · d delete · u undo · / commands · ? help"
                    }
                    Pane::List => match self.cursor.selected_row() {
                        Some(Row::Heading(Heading::Section(_))) => {
                            "Enter fold · a add in it · e rename · J K move · S new section · d delete · ? help"
                        }
                        Some(Row::Task(_))
                            if matches!(
                                self.cursor.view,
                                View::Project(Some(_)) | View::Area(_)
                            ) =>
                        {
                            "w work · o book · a add · e edit · n note · x done · Esc its page · ? help"
                        }
                        Some(Row::Task(_)) => {
                            "w work · o book · a add · e edit · n note · x done · d delete · ? help"
                        }
                        _ => "W work on something new · a add · u undo · / commands · ? help",
                    },
                }
            }
        };
        Some(
            div()
                .h_flex()
                .h(px(28.))
                .px_4()
                .border_t_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text),
        )
    }
}

/// The fixed views' icons; projects have none.
fn view_icon(view: View) -> Option<IconName> {
    Some(match view {
        View::Overview => IconName::LayoutDashboard,
        View::Project(None) => IconName::Inbox,
        View::Today => IconName::Sun,
        View::Tomorrow | View::Week | View::Month => IconName::Calendar,
        View::Projects => IconName::FolderOpen,
        View::Dailies => IconName::Star,
        View::Area(_) => IconName::Folder,
        View::Project(Some(_)) => return None,
    })
}

impl Render for Janner {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // What waited for a window to be said in.
        if let Some(said) = self.to_say.take() {
            self.notice(said, window, cx);
        }
        let total = window.viewport_size().width;
        let sidebar = total * (f32::from(self.settings.sidebar_percent) / 100.);
        let details = total * (f32::from(self.settings.details_percent) / 100.);
        let theme = cx.theme().clone();
        let divider = |which: Divider, cx: &mut Context<Self>| {
            div()
                .id(match which {
                    Divider::Sidebar => "divider-sidebar",
                    Divider::Details => "divider-details",
                })
                .w(px(4.))
                .h_full()
                .flex_none()
                .cursor_col_resize()
                .hover(|d| d.bg(theme.border))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.dragging = Some(which);
                        cx.notify();
                    }),
                )
        };
        div()
            .id("janner")
            .key_context(crate::app::CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &crate::app::UndoChange, window, cx| {
                if this.overlay.is_none() && this.line.is_none() {
                    this.run_command(janner_core::control::Command::Undo, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &crate::app::RedoChange, window, cx| {
                if this.overlay.is_none() && this.line.is_none() {
                    this.run_command(janner_core::control::Command::Redo, window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &crate::app::OpenPalette, window, cx| {
                    if this.overlay.is_none() && this.line.is_none() {
                        this.open_palette(window, cx);
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &crate::app::NextPane, window, cx| {
                this.key_down(&Keystroke::parse("tab").unwrap_or_default(), window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &crate::app::PreviousPane, window, cx| {
                    this.key_down(
                        &Keystroke::parse("shift-tab").unwrap_or_default(),
                        window,
                        cx,
                    );
                }),
            )
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.key_down(&event.keystroke, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                    let Some(which) = this.dragging else { return };
                    if event.pressed_button != Some(MouseButton::Left) {
                        this.dragging = None;
                        return;
                    }
                    let width = f32::from(window.viewport_size().width).max(1.);
                    let x = f32::from(event.position.x) / width * 100.;
                    let percent = match which {
                        Divider::Sidebar => x,
                        Divider::Details => 100. - x,
                    };
                    this.set_width(which, percent.round() as i32, window, cx);
                }),
            )
            // A press starts afresh: no drag on a timeline left over from
            // one whose release went elsewhere.
            .capture_any_mouse_down(cx.listener(|this, _, _, _| {
                this.drag = None;
                this.moving = None;
                // A click elsewhere lets a meeting go (one on a meeting
                // shows it again, after this).
                this.meeting = None;
            }))
            // A timeline's rows finish its drags (calendar.rs); released
            // anywhere else, one's let go, not left to finish on the next
            // click.
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.dragging = None;
                    if this.drag.take().is_some() | this.moving.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                TitleBar::new()
                    .bg(self.strip_colors(cx).0)
                    .text_color(self.strip_colors(cx).1)
                    .border_color(theme.border)
                    .child(self.render_strip(cx)),
            )
            .child(
                div()
                    .h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_sidebar(sidebar, cx))
                    .child(divider(Divider::Sidebar, cx))
                    .child(self.render_list(cx))
                    .child(divider(Divider::Details, cx))
                    .child(self.render_details(details, cx))
                    // The focus view leaves only the session: the panes
                    // fade themselves, as a veil over them dims boxes
                    // but leaves text bright.
                    .when(self.focus_shown(), |panes| panes.opacity(0.4)),
            )
            .children(self.render_hints(cx))
            .children(self.render_overlay(window, cx))
    }
}
