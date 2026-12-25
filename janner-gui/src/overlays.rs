//! What opens over the panes, the TUI's: the box a line or a note is
//! typed in, the palette, the project and slot pickers, the help, the
//! booking picker, and the focus view.

use chrono::Local;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use janner_core::booking::clock;
use janner_core::commands::{Group, HELP_LEFT, HELP_RIGHT, QUIT_KEYS};
use janner_core::days::day_heading;
use janner_core::describe::plural;
use janner_core::quick_add;
use janner_core::session::fmt_clock;

use crate::app::{Booker, Editor, Janner, LineBox, Overlay, PALETTE_TOTAL, Run, palette_entries};
use crate::calendar::Use;

/// The note box's height, and its preview's most.
/// The note box's most, on a tall window: past it, it scrolls.
const NOTE_EDITOR_HEIGHT: f32 = 300.;
/// A line of the box's (monospace) text, and how many characters fit on
/// one, for the box's height as it's typed.
const NOTE_LINE: f32 = 20.;
const NOTE_LINE_CHARS: usize = 76;

/// The note box as tall as its text, three lines at least, then growing
/// as it's typed up to `NOTE_EDITOR_HEIGHT`: a one-line note isn't a big
/// empty box. Long lines count as the rows they wrap to.
fn note_editor_height(text: &str, tall: f32) -> f32 {
    let rows: usize = text
        .split('\n')
        .map(|line| line.chars().count().div_ceil(NOTE_LINE_CHARS).max(1))
        .sum();
    // One to spare below the cursor, so a new line has room.
    let rows = (rows + 1).max(3) as f32;
    (rows * NOTE_LINE + 12.).min(NOTE_EDITOR_HEIGHT.min(tall * NOTE_EDITOR_SHARE))
}
/// The most of the window's height the note box and its preview take.
const NOTE_EDITOR_SHARE: f32 = 0.35;
const NOTE_PREVIEW_SHARE: f32 = 0.3;

impl Janner {
    /// A panel over the dimmed window, `width` wide, a fifth down.
    pub(crate) fn panel(
        &self,
        width: f32,
        content: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let veil = cx.theme().overlay;
        self.panel_over(veil, width, content, cx)
    }

    /// The focus view's panel: the window all but gone behind it, so the
    /// session is what's left to look at.
    fn focus_panel(
        &self,
        width: f32,
        content: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let veil = cx.theme().background.opacity(0.5);
        self.panel_over(veil, width, content, cx)
    }

    fn panel_over(
        &self,
        veil: Hsla,
        width: f32,
        content: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(veil)
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .pt(relative(0.06))
            .child(
                div()
                    .id("panel")
                    .w(px(width))
                    // Never past the window's sides, however narrow it is.
                    .max_w(relative(0.92))
                    .max_h(relative(0.9))
                    .overflow_y_scroll()
                    .track_scroll(&self.panel_scroll)
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .shadow_lg()
                    .child(content),
            )
            .into_any_element()
    }

    pub fn render_overlay(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // The window's height: the note box and its preview take shares
        // of it, so a small window isn't all box.
        let tall = f32::from(window.viewport_size().height);
        if let Some(line) = &self.line {
            return Some(self.render_line(line, tall, cx));
        }
        if let Some(away) = &self.away {
            return Some(self.render_away(away, cx));
        }
        if self.focus_shown() {
            return Some(self.render_focus(cx));
        }
        let overlay = self.overlay.as_ref()?;
        let element = match overlay {
            Overlay::Help => self.render_help(cx),
            Overlay::Themes { input, selection } => {
                let names = self
                    .theme_choices(&input.read(cx).value())
                    .into_iter()
                    .map(|name| match name.as_ref() == self.settings.theme {
                        true => format!("{name}  (in use)"),
                        false => name.to_string(),
                    })
                    .collect();
                self.picker("Theme", input, *selection, names, cx)
            }
            Overlay::Palette { input, selection } => self.render_palette(input, *selection, cx),
            Overlay::Search { input, selection } => self.render_search(input, *selection, cx),
            Overlay::Projects {
                input, selection, ..
            } => {
                let choices = self.planner.project_choices(&input.read(cx).value());
                self.picker(
                    "Move to",
                    input,
                    *selection,
                    choices.into_iter().map(|(_, name)| name).collect(),
                    cx,
                )
            }
            Overlay::Slot {
                day,
                start,
                minutes,
                input,
                selection,
            } => {
                let title = format!(
                    "{} {}–{}",
                    day_heading(*day, self.planner.today()),
                    clock(*start),
                    clock(start + minutes)
                );
                let choices = self.slot_choices(&input.read(cx).value());
                self.picker(
                    &title,
                    input,
                    *selection,
                    choices.into_iter().map(|(_, name)| name).collect(),
                    cx,
                )
            }
            Overlay::Book(booker) => self.render_booker(booker, cx),
        };
        Some(element)
    }

    /// The input box: its title, the line (or, for a note, the text), what's
    /// wrong with it, and its hint.
    fn render_line(&self, line: &LineBox, tall: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let editor = match &line.editor {
            Editor::Line(state) => Input::new(state).into_any_element(),
            // Its own background off (white in light mode): a quiet tint
            // and a border instead, as the panel's.
            Editor::Text(state) => {
                let text = state.read(cx).value().to_string();
                div()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.muted.opacity(0.35))
                    .px_1()
                    .child(
                        gpui_kit::component::input::Editor::new(state)
                            .appearance(false)
                            .h(px(note_editor_height(&text, tall))),
                    )
                    .into_any_element()
            }
        };
        // A note: drawn as it will show, under the box, as it's typed.
        let preview = match &line.editor {
            Editor::Text(state) => {
                let text = state.read(cx).value().to_string();
                (!text.trim().is_empty()).then(|| self.note_preview(text, tall, cx))
            }
            Editor::Line(_) => None,
        };
        let content = div()
            .v_flex()
            .gap_2()
            .child(div().font_semibold().child(line.purpose.title()))
            .child(editor)
            .when(line.purpose.takes_day(), |col| {
                col.child(self.due_month(&self.line_text(cx), line.month_shift, cx))
            })
            .when_some(preview, |col, preview| col.child(preview))
            .when_some(line.error.clone(), |col, error| {
                col.child(div().text_sm().text_color(theme.danger).child(error))
            })
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(line.purpose.hint()),
            );
        self.panel(640., content, cx)
    }

    /// A due date's month, under its box: the day typed picked, today
    /// marked, a click on a day writing it in; ‹ › browse.
    fn due_month(&self, text: &str, shift: i64, cx: &mut Context<Self>) -> AnyElement {
        use chrono::Datelike as _;
        let theme = cx.theme().clone();
        let today = self.planner.today();
        let picked = janner_core::input::typed_day(text, today);
        let (first, start, weeks) = janner_core::views::month_grid(picked.unwrap_or(today), shift);
        let browse = |id: &'static str, label: &'static str, by: i64| {
            Button::new(id).xsmall().ghost().label(label).on_click(
                cx.listener(move |this, _, window, cx| this.shift_due_month(by, window, cx)),
            )
        };
        let header = div()
            .h_flex()
            .justify_between()
            .items_center()
            .child(browse("due-month-before", "‹", -1))
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(first.format("%B %Y").to_string()),
            )
            .child(browse("due-month-after", "›", 1));
        let cell = || {
            div()
                .w(relative(1. / 7.))
                .h(px(26.))
                .flex()
                .items_center()
                .justify_center()
        };
        let names = div()
            .h_flex()
            .text_xs()
            .text_color(theme.muted_foreground)
            .children(["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"].map(|name| cell().child(name)));
        let rows = (0..weeks).map(|week| {
            div().h_flex().children((0..7).map(|weekday| {
                let n = week * 7 + weekday;
                let day = start + chrono::Days::new(n as u64);
                let is_picked = picked == Some(day);
                cell().child(
                    div()
                        .id(ElementId::named_usize("due-day", n))
                        .size(px(26.))
                        .rounded_md()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .cursor_pointer()
                        .when(day.month() != first.month(), |d| {
                            d.text_color(theme.muted_foreground)
                        })
                        .when(day == today && !is_picked, |d| {
                            d.border_1().border_color(theme.primary).font_semibold()
                        })
                        .map(|d| match is_picked {
                            true => d.bg(theme.primary).text_color(theme.primary_foreground),
                            false => d.hover(|d| d.bg(theme.list_hover)),
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.pick_due_day(day, window, cx)
                        }))
                        .child(day.day().to_string()),
                )
            }))
        });
        div()
            .v_flex()
            .gap_1()
            .px_2()
            .child(header)
            .child(names)
            .children(rows)
            .into_any_element()
    }

    /// A note being written, drawn as it will show: under a quiet
    /// heading, scrolling once it's long.
    fn note_preview(&self, text: String, tall: f32, cx: &mut Context<Self>) -> AnyElement {
        use gpui_kit::component::text::{TextView, TextViewStyle};
        let theme = cx.theme().clone();
        let style = TextViewStyle {
            paragraph_gap: rems(0.4),
            highlight_theme: theme.highlight_theme.clone(),
            is_dark: theme.is_dark(),
            ..TextViewStyle::default()
        }
        .heading_font_size(|level, base| match level {
            1 => base * 1.2,
            2 => base * 1.1,
            _ => base,
        });
        div()
            .v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("As it will show"),
            )
            .child(
                div()
                    .id("note-preview")
                    .max_h(px(tall * NOTE_PREVIEW_SHARE))
                    .overflow_y_scroll()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border.opacity(0.6))
                    .text_sm()
                    .child(
                        TextView::markdown("note-preview-text", text)
                            .style(style)
                            .selectable(false),
                    ),
            )
            .into_any_element()
    }

    /// The help: every key, in two columns of groups.
    fn render_help(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let accent = crate::style::accent(cx);
        let column = |groups: &[Group]| {
            div()
                .v_flex()
                .flex_1()
                .gap_3()
                .children(groups.iter().map(|(heading, keys)| {
                    div()
                        .v_flex()
                        .gap_0p5()
                        .child(div().font_semibold().pb_1().child(heading.to_string()))
                        .children(keys.iter().map(|(key, what)| {
                            div()
                                .h_flex()
                                .gap_3()
                                .text_sm()
                                .child(
                                    div()
                                        .w(px(120.))
                                        .flex_none()
                                        .text_color(accent)
                                        // The window quits on ⌘Q alone.
                                        .child(match *key {
                                            QUIT_KEYS => "⌘Q".to_string(),
                                            key => key.to_string(),
                                        }),
                                )
                                .child(
                                    div()
                                        .text_color(theme.muted_foreground)
                                        .child(what.to_string()),
                                )
                        }))
                }))
        };
        let content = div()
            .v_flex()
            .gap_3()
            .child(div().text_lg().font_semibold().child("Keys"))
            .child(
                div()
                    .h_flex()
                    .items_start()
                    .gap_6()
                    .child(column(HELP_LEFT))
                    .child(column(HELP_RIGHT)),
            );
        self.panel(860., content, cx)
    }

    /// The palette: the line, how many commands match, and the matches,
    /// each with the key that does the same.
    fn render_palette(
        &self,
        input: &Entity<InputState>,
        selection: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let query = input.read(cx).value().to_string();
        let matches = palette_entries(&query);
        let count = match matches.len() {
            n if n == PALETTE_TOTAL => plural(n, "command"),
            n => format!("{n} of {}", plural(PALETTE_TOTAL, "command")),
        };
        let rows = matches.iter().enumerate().map(|(i, command)| {
            let run = command.run;
            div()
                .id(ElementId::named_usize("command", i))
                .h_flex()
                .gap_3()
                .px_2()
                .py_1()
                .rounded_md()
                .text_sm()
                .when(i == selection, |row| row.bg(theme.list_active))
                .hover(|row| row.bg(theme.list_hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.close_overlay(window, cx);
                    this.run(run, window, cx);
                }))
                .child(
                    div()
                        .w(px(150.))
                        .flex_none()
                        .font_semibold()
                        .child(command.name),
                )
                .child(
                    div()
                        .flex_1()
                        .text_color(theme.muted_foreground)
                        .child(command.description),
                )
                // The key it stands for; the window's own have none.
                .when_some(
                    match run {
                        Run::Command(_, Some(key)) => Some(key.to_string()),
                        Run::Quit => Some("⌘Q".to_string()),
                        _ => None,
                    },
                    |row, key| {
                        row.child(
                            div()
                                .px_1p5()
                                .rounded_sm()
                                .border_1()
                                .border_color(theme.border)
                                .text_xs()
                                .child(key),
                        )
                    },
                )
        });
        let content = div()
            .v_flex()
            .gap_2()
            .child(Input::new(input))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(count),
            )
            .child(div().v_flex().children(rows));
        self.panel(560., content, cx)
    }

    /// Search: what's typed, how many found, then each task: its mark,
    /// title and project (with its dot), and under a note's find, the
    /// part that matched. A click goes to it.
    fn render_search(
        &self,
        input: &Entity<InputState>,
        selection: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let query = input.read(cx).value().to_string();
        let hits = self.planner.search(&query);
        let count = janner_core::search::count_line(&query, hits.len());
        let rows = hits.iter().enumerate().map(|(i, hit)| {
            let id = hit.task.id;
            let closed = hit.task.status.is_closed();
            let mark = match hit.task.status {
                janner_core::task::Status::Todo => "○",
                janner_core::task::Status::Doing => "◐",
                janner_core::task::Status::Done => "✓",
                janner_core::task::Status::Dropped => "–",
            };
            let project = hit.project.map(|p| (p.name.clone(), p.color));
            div()
                .id(ElementId::named_usize("found", i))
                .v_flex()
                .px_2()
                .py_1()
                .rounded_md()
                .text_sm()
                .when(i == selection, |row| row.bg(theme.list_active))
                .hover(|row| row.bg(theme.list_hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.close_overlay(window, cx);
                    this.go_to_found(id, window, cx);
                }))
                .child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_none()
                                .text_color(theme.muted_foreground)
                                .child(mark),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .when(closed, |t| {
                                    t.text_color(theme.muted_foreground).line_through()
                                })
                                .child(hit.task.title.clone()),
                        )
                        .child(match project {
                            Some((name, color)) => div()
                                .flex_none()
                                .h_flex()
                                .gap_1()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(crate::style::project_dot(color, cx))
                                .child(name),
                            None => div()
                                .flex_none()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("Inbox"),
                        }),
                )
                .when_some(hit.note.clone(), |row, note| {
                    row.child(
                        div()
                            .pl_5()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(note),
                    )
                })
        });
        let content = div()
            .v_flex()
            .gap_2()
            .child(Input::new(input))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(count),
            )
            .child(
                div()
                    .id("found-list")
                    .v_flex()
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .children(rows),
            );
        self.panel(620., content, cx)
    }

    /// The booking picker: the task, the slot (the day a click either
    /// side), the day's timeline with the slot on it, its keys, and Book.
    fn render_booker(&self, booker: &Booker, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let title = self
            .planner
            .task(booker.task)
            .map_or(String::new(), |t| t.title.clone());
        let slot = format!(
            "{} {}–{}  ({})",
            day_heading(booker.day, self.planner.today()),
            clock(booker.start),
            clock(booker.start + booker.minutes),
            quick_add::format_estimate(booker.minutes)
        );
        let content = div()
            .v_flex()
            .gap_2()
            .child(
                div()
                    .text_lg()
                    .font_semibold()
                    .child(format!("Book {title}")),
            )
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(
                        Button::new("day-before")
                            .xsmall()
                            .ghost()
                            .label("←")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.key_down(
                                    &Keystroke::parse("left").unwrap_or_default(),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(div().font_semibold().child(slot))
                    .child(
                        Button::new("day-after")
                            .xsmall()
                            .ghost()
                            .label("→")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.key_down(
                                    &Keystroke::parse("right").unwrap_or_default(),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .when(!booker.typed.is_empty(), |row| {
                        row.child(
                            div()
                                .text_color(theme.muted_foreground)
                                .child(format!("typed {}", booker.typed)),
                        )
                    }),
            )
            .child(self.timeline(
                booker.day,
                false,
                Some((booker.start, booker.start + booker.minutes)),
                Use::Booker,
                &self.booker_timeline,
                cx,
            ))
            .child(div().text_xs().text_color(theme.muted_foreground).child(
                "j k move · type 930 to go · J K length · h l day · g n free · Enter books · Esc",
            ))
            .child(
                div().h_flex().justify_end().child(
                    Button::new("book-it")
                        .primary()
                        .small()
                        .label("Book")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.key_down(
                                &Keystroke::parse("enter").unwrap_or_default(),
                                window,
                                cx,
                            );
                        })),
                ),
            );
        self.panel(520., content, cx)
    }

    /// A search line and its choices, the pick highlighted; a click picks.
    fn picker(
        &self,
        title: &str,
        input: &Entity<gpui_kit::component::input::InputState>,
        selection: usize,
        names: Vec<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let rows = names.into_iter().enumerate().map(|(i, name)| {
            div()
                .id(ElementId::named_usize("choice", i))
                .px_2()
                .py_1()
                .rounded_md()
                .text_sm()
                .when(i == selection, |row| row.bg(theme.list_active))
                .hover(|row| row.bg(theme.list_hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    match &mut this.overlay {
                        Some(Overlay::Projects { selection, .. })
                        | Some(Overlay::Slot { selection, .. })
                        | Some(Overlay::Themes { selection, .. }) => *selection = i,
                        _ => {}
                    }
                    this.pick(window, cx);
                }))
                .child(name)
        });
        let content = div()
            .v_flex()
            .gap_2()
            .child(div().font_semibold().child(title.to_string()))
            .child(Input::new(input))
            .child(div().v_flex().children(rows));
        self.panel(480., content, cx)
    }

    /// The session that runs, alone and large: the clock, what it's on,
    /// its time against the estimate, and its notes.
    fn render_focus(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        // Just after work ends, the question alone, its bar draining.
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
            let content =
                div()
                    .v_flex()
                    .items_center()
                    .gap_4()
                    .py_8()
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .text_xl()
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
                    .child(div().h_flex().gap_2().children((1..=5u8).map(|focus| {
                        Button::new(ElementId::named_usize("focus-rate", focus as usize))
                            .outline()
                            .label(format!(
                                "{focus} {}",
                                janner_core::session::FOCUS[usize::from(focus - 1)]
                            ))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.rate_now(focus, window, cx)
                            }))
                    })))
                    .child(
                        div()
                            .w(px(200.))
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
            return self.focus_panel(760., content, cx);
        }
        let running = self.planner.running();
        let clock_text = running.map_or("00:00:00".to_string(), |s| {
            fmt_clock(s.duration(self.planner.now()))
        });
        let name = running.map_or(String::new(), |s| self.planner.session_name(s));
        let task = running
            .and_then(|s| s.task_id)
            .and_then(|id| self.planner.task(id));
        let against = task.map(|t| {
            let spent = quick_add::format_estimate(
                self.planner.spent(t.id, self.planner.now()).num_minutes(),
            );
            match t.estimate_minutes {
                Some(estimate) => format!("{spent} of {}", quick_add::format_estimate(estimate)),
                None => format!("{spent} on it"),
            }
        });
        let notes = task
            .map(|t| self.planner.task_notes(t.id).cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        let content = div()
            .v_flex()
            .items_center()
            .gap_3()
            .py_6()
            .child(
                div()
                    .text_size(px(96.))
                    .font_semibold()
                    .text_color(crate::style::accent(cx))
                    .child(clock_text),
            )
            .child(div().text_xl().font_semibold().child(name))
            .children(against.map(|a| div().text_color(theme.muted_foreground).child(a)))
            .child(
                div()
                    .v_flex()
                    .w_full()
                    .gap_2()
                    .pt_4()
                    .children(notes.into_iter().map(|note| {
                        let written = note.created_at.with_timezone(&Local);
                        div()
                            .h_flex()
                            .items_start()
                            .gap_3()
                            .text_sm()
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(theme.muted_foreground)
                                    .child(written.format("%H:%M").to_string()),
                            )
                            // min_w_0, so a long note wraps.
                            .child(
                                div().v_flex().flex_1().min_w_0().children(
                                    note.text
                                        .lines()
                                        .map(|l| div().min_w_0().child(l.to_string())),
                                ),
                            )
                    })),
            )
            .child(div().text_xs().text_color(theme.muted_foreground).child(
                "n note · i b m step away · r back · s stop · x done · { } start · Esc leave",
            ));
        self.focus_panel(760., content, cx)
    }
}
