//! The menu bar's panel: what a click on Janner's J opens under it. The
//! session large (its clock, the task, its time against the estimate),
//! its moves as buttons, the away question when it's waiting, how the day
//! is going, what's booked now or next to start, and Janner itself. It
//! follows Janner as it changes, and closes when it's clicked away from.

use chrono::{Local, Utc};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use janner_core::describe::fmt_slot;
use janner_core::pomodoro::Phase;
use janner_core::quick_add;
use janner_core::session::{Detour, fmt_clock};

use crate::app::Janner;
use crate::away::{Answer, hm};
use crate::menubar::Click;
use crate::status::MenuAction;

/// The panel's width, in points.
const WIDTH: f32 = 340.;

pub struct Panel {
    janner: WeakEntity<Janner>,
    /// Janner's main window, where its actions run.
    main: AnyWindowHandle,
    /// Its keys: Esc closes it.
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Panel {
    fn new(
        janner: Entity<Janner>,
        main: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![
            // Janner ticks (the clock) and changes: drawn again.
            cx.observe(&janner, |_, _, cx| cx.notify()),
            // Clicked away from: gone.
            cx.observe_window_activation(window, |_, window, _| {
                if !window.is_window_active() {
                    window.remove_window();
                }
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            janner: janner.downgrade(),
            main,
            focus,
            _subscriptions: subscriptions,
        }
    }

    /// A button: the panel closes, and Janner does it.
    fn run(&mut self, action: MenuAction, window: &mut Window, cx: &mut Context<Self>) {
        window.remove_window();
        let janner = self.janner.clone();
        let _ = self.main.update(cx, |_, window, cx| {
            let _ = janner.update(cx, |janner, cx| janner.menu_run(action, window, cx));
        });
    }

    fn button(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        icon: Option<IconName>,
        action: MenuAction,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .small()
            .outline()
            .label(label)
            .when_some(icon, |button, icon| button.icon(icon))
            .on_click(cx.listener(move |this, _, window, cx| this.run(action, window, cx)))
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let Some(janner) = self.janner.upgrade() else {
            return div().into_any_element();
        };
        let janner = janner.read(cx);
        let planner = &janner.planner;
        let now = Utc::now();
        let running = planner.running().cloned();
        let task = running
            .as_ref()
            .and_then(|s| planner.task(s.task_id?))
            .cloned();
        let last = planner.last_work_task().cloned();
        let away = janner.away;
        let phase = janner.pomodoro_phase();
        let pomodoro = janner.settings.pomodoro;
        let done_today = planner.pomodoros_on(&pomodoro, planner.today(), now);
        let today = janner.views().day_summary(planner.today());
        let clock = Local::now().time();
        let booked = planner
            .booked_now(clock)
            .into_iter()
            .filter(|(t, _)| Some(t.id) != task.as_ref().map(|t| t.id))
            .take(3)
            .map(|(t, b)| (t.id, t.title.clone(), fmt_slot(b.slot())))
            .collect::<Vec<_>>();
        let next = planner
            .booked_next(clock)
            .map(|(t, b)| (t.id, t.title.clone(), fmt_slot(b.slot())));

        let muted = theme.muted_foreground;
        let mut header = div().v_flex().gap_1();
        let mut actions = div().h_flex().flex_wrap().gap_1p5();
        match (&running, &task) {
            // Working: the clock large, the task, its time and estimate.
            (Some(session), Some(task)) => {
                let spent = planner.spent(task.id, now).num_minutes();
                let against = match task.estimate_minutes {
                    Some(estimate) => format!(
                        "{} of {}",
                        quick_add::format_estimate(spent),
                        quick_add::format_estimate(estimate)
                    ),
                    None => format!("{} on it", quick_add::format_estimate(spent)),
                };
                let line = match planner.project(task.project_id) {
                    Some(project) => format!("{} · {against}", project.name),
                    None => against,
                };
                let share = task
                    .estimate_minutes
                    .filter(|&e| e > 0)
                    .map(|e| (spent as f32 / e as f32).min(1.0));
                let over = task.estimate_minutes.is_some_and(|e| spent > e);
                header = header
                    .child(
                        div()
                            .text_3xl()
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child(fmt_clock(session.duration(now))),
                    )
                    .child(div().text_base().font_semibold().child(task.title.clone()))
                    .child(div().text_sm().text_color(muted).child(line))
                    .when_some(share, |header, share| {
                        header.child(
                            div()
                                .mt_1()
                                .h(px(4.))
                                .w_full()
                                .rounded_full()
                                .bg(theme.muted)
                                .child(div().h_full().w(relative(share)).rounded_full().bg(
                                    match over {
                                        true => theme.warning,
                                        false => theme.primary,
                                    },
                                )),
                        )
                    });
                actions = actions
                    .child(self.button(
                        "stop",
                        "Stop",
                        Some(IconName::Square),
                        MenuAction::Stop,
                        cx,
                    ))
                    .child(self.button(
                        "break",
                        "Break",
                        Some(IconName::Pause),
                        MenuAction::StepAway(Detour::Break),
                        cx,
                    ))
                    .child(self.button(
                        "meeting",
                        "Meeting",
                        None,
                        MenuAction::StepAway(Detour::Meeting),
                        cx,
                    ))
                    .child(self.button(
                        "interruption",
                        "Interrupted",
                        None,
                        MenuAction::StepAway(Detour::Interruption),
                        cx,
                    ))
                    .child(self.button(
                        "note",
                        "Note…",
                        Some(IconName::FileText),
                        MenuAction::Note(task.id),
                        cx,
                    ));
            }
            // Stepped away: what, since when; back, or stop.
            (Some(session), None) => {
                header = header
                    .child(
                        div()
                            .text_3xl()
                            .font_semibold()
                            .text_color(muted)
                            .child(fmt_clock(session.duration(now))),
                    )
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .child(planner.session_name(session)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(format!("since {}", hm(session.started_at))),
                    );
                if let Some(last) = &last {
                    actions = actions.child(
                        self.button(
                            "back",
                            format!("Back to {}", crate::status::cut(&last.title, 28)),
                            Some(IconName::Play),
                            MenuAction::Resume,
                            cx,
                        )
                        .primary(),
                    );
                }
                actions = actions.child(self.button(
                    "stop",
                    "Stop",
                    Some(IconName::Square),
                    MenuAction::Stop,
                    cx,
                ));
            }
            // Nothing running.
            _ => {
                header = header.child(
                    div()
                        .text_lg()
                        .font_semibold()
                        .text_color(muted)
                        .child("Not working"),
                );
                if let Some(last) = last.filter(|t| !t.status.is_closed()) {
                    actions = actions.child(
                        self.button(
                            "resume",
                            format!("Resume {}", crate::status::cut(&last.title, 30)),
                            Some(IconName::Play),
                            MenuAction::Resume,
                            cx,
                        )
                        .primary(),
                    );
                }
            }
        }

        // The away question, while it waits.
        let away_box = away.map(|away| {
            div()
                .v_flex()
                .gap_2()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(theme.warning)
                .child(
                    div()
                        .text_sm()
                        .child(format!("You were away {}. What was it?", away.span())),
                )
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap_1p5()
                        .child(self.button(
                            "away-work",
                            "Work",
                            None,
                            MenuAction::Away(Answer::Work),
                            cx,
                        ))
                        .child(self.button(
                            "away-break",
                            "A break",
                            None,
                            MenuAction::Away(Answer::Was(Detour::Break)),
                            cx,
                        ))
                        .child(self.button(
                            "away-meeting",
                            "A meeting",
                            None,
                            MenuAction::Away(Answer::Was(Detour::Meeting)),
                            cx,
                        ))
                        .child(self.button(
                            "away-stopped",
                            format!("Stopped at {}", hm(away.since)),
                            None,
                            MenuAction::Away(Answer::Stopped),
                            cx,
                        )),
                )
        });

        // What's booked now, else next, each to start.
        let start_row = |id: i64, title: String, slot: String, cx: &mut Context<Self>| {
            div()
                .id(SharedString::from(format!("start-{id}")))
                .h_flex()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .text_sm()
                .hover(|row| row.bg(theme.list_hover))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.run(MenuAction::Start(id), window, cx)
                }))
                .child(div().text_color(theme.primary).child("▶"))
                .child(div().flex_1().min_w_0().truncate().child(title))
                .child(div().text_xs().text_color(muted).child(slot))
                .into_any_element()
        };
        let mut plan = div().v_flex().gap_1();
        if !booked.is_empty() {
            plan = plan.child(div().text_xs().text_color(muted).child("BOOKED NOW"));
            for (id, title, slot) in booked {
                plan = plan.child(start_row(id, title, slot, cx));
            }
        } else if let Some((id, title, slot)) = next {
            plan = plan.child(div().text_xs().text_color(muted).child("NEXT"));
            plan = plan.child(start_row(id, title, slot, cx));
        }

        // The pomodoro: its time large, what that is, a bar across as it
        // goes, and a dot for each done today; tinted in its colour (the
        // break's, earned, over).
        let pomodoro_card = phase.map(|phase| {
            let colour = match phase {
                Phase::Working { .. } => theme.primary,
                Phase::Resting { .. } => theme.info,
                Phase::Earned { .. } => crate::style::earned(cx).0,
                Phase::Rested { .. } => theme.warning,
            };
            let dots = match done_today {
                0 => String::new(),
                n if n <= 8 => "●".repeat(n),
                n => format!("●×{n}"),
            };
            div()
                .v_flex()
                .gap_2()
                .p_3()
                .rounded_lg()
                .bg(colour.opacity(0.12))
                .child(
                    div()
                        .h_flex()
                        .justify_between()
                        .child(
                            div()
                                .h_flex()
                                .items_baseline()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xl()
                                        .font_semibold()
                                        .text_color(colour)
                                        .child(phase.time()),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(match phase.due() {
                                            true => colour,
                                            false => muted,
                                        })
                                        .when(phase.due(), |word| word.font_semibold())
                                        .child(match phase.resting() {
                                            true => phase.word().to_string(),
                                            false => format!("{} · pomodoro", phase.word()),
                                        }),
                                ),
                        )
                        .when(!dots.is_empty(), |row| {
                            row.child(
                                div()
                                    .text_xs()
                                    .text_color(colour)
                                    .child(format!("{dots} today")),
                            )
                        }),
                )
                .child(
                    div()
                        .h(px(6.))
                        .w_full()
                        .rounded_full()
                        .bg(colour.opacity(0.2))
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .w(relative(phase.progress(&pomodoro)))
                                .bg(colour),
                        ),
                )
        });
        let rule = || div().h(px(1.)).w_full().bg(theme.border);
        // As tall as what it shows (not the window: the window's fitted to
        // it, after each layout, so nothing's cut off).
        let fit = canvas(
            |bounds, window, cx| {
                let height = f32::from(bounds.size.height);
                let handle = window.window_handle();
                if (f32::from(window.bounds().size.height) - height).abs() >= 1. {
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, _| {
                            crate::menubar::fit_height(window, height)
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div()
            .id("panel-root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, _| {
                if event.keystroke.key == "escape" {
                    window.remove_window();
                }
            }))
            .relative()
            .w_full()
            .child(fit)
            .v_flex()
            .gap_3()
            .p_4()
            .bg(theme.background)
            .border_1()
            .border_color(theme.border)
            .rounded_lg()
            .text_color(theme.foreground)
            .child(header)
            .children(pomodoro_card)
            .children(away_box)
            .child(actions)
            .child(rule())
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .text_sm()
                    .child(div().text_xs().text_color(muted).child("TODAY"))
                    .child(div().flex_1().min_w_0().text_color(muted).child(today)),
            )
            .child(plan)
            .child(div().flex_1())
            .child(rule())
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .child(
                        Button::new("open")
                            .ghost()
                            .small()
                            .label("Open Janner")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.run(MenuAction::Open, window, cx)
                            })),
                    )
                    .child(Button::new("quit").ghost().small().label("Quit").on_click(
                        cx.listener(|this, _, window, cx| this.run(MenuAction::Quit, window, cx)),
                    )),
            )
            .into_any_element()
    }
}

impl Janner {
    /// How tall the panel needs to be for what it shows, in points: its
    /// parts' heights (a long title on two lines), and the gaps between.
    fn panel_height(&self) -> f32 {
        let planner = &self.planner;
        let running = planner.running();
        let task = running.and_then(|s| planner.task(s.task_id?));
        let header = match (running, task) {
            (Some(_), Some(task)) => {
                let title = if task.title.chars().count() > 30 {
                    48.
                } else {
                    24.
                };
                let bar = if task.estimate_minutes.is_some() {
                    12.
                } else {
                    0.
                };
                36. + title + 20. + bar + 12.
            }
            (Some(_), None) => 36. + 24. + 20. + 8.,
            _ => 28.,
        };
        let header = header
            + if self.pomodoro_phase().is_some() {
                84.
            } else {
                0.
            };
        // Working: two rows of buttons; else one.
        let actions = if task.is_some() { 64. } else { 30. };
        let away = if self.away.is_some() { 96. + 12. } else { 0. };
        let clock = Local::now().time();
        let rows = planner.booked_now(clock).len().min(3);
        let plan = match (rows, planner.booked_next(clock)) {
            (0, None) => 0.,
            (0, Some(_)) => 20. + 30.,
            (n, _) => 20. + 30. * n as f32,
        };
        let today = 42.;
        let rules_and_footer = 1. + 1. + 30.;
        // p_4 around, gap_3 between the seven parts.
        32. + header + away + actions + today + plan + rules_and_footer + 12. * 6.
    }

    /// The logo clicked: the panel under it, or (open) closed.
    pub fn toggle_panel(&mut self, click: Click, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.panel.take()
            && open
                .update(cx, |_, window, _| window.remove_window())
                .is_ok()
        {
            return;
        }
        let height = self.panel_height();
        let bounds = Bounds {
            origin: point(px(click.x - WIDTH / 2.), px(click.y + 6.)),
            size: size(px(WIDTH), px(height)),
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            kind: WindowKind::PopUp,
            is_movable: false,
            focus: true,
            show: true,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let janner = cx.entity();
        let main = window.window_handle();
        cx.activate(true);
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| Panel::new(janner, main, window, cx))
        });
        cx.spawn(async move |this, cx| match opening.await {
            Ok((handle, _)) => {
                let _ = this.update(cx, |this, _| this.panel = Some(handle));
            }
            Err(e) => eprintln!("janner: couldn't open the panel: {e}"),
        })
        .detach();
    }
}
