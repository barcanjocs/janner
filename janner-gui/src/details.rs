//! The details pane on a task: title, status and buttons, its fields,
//! the time on it, its subtasks, its bookings and how they went, its
//! sessions and its notes. The items (fields, notes) pick and open, as
//! the keys do (core's `details`). On a project or an area picked in the
//! sidebar, its page: its summary, its description and its notes.

use chrono::Local;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, StyledExt as _, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use janner_core::describe::fmt_booked;
use janner_core::details::{Field, Item, PageField, fields};
use janner_core::task::{NoteOn, Status, Task};

use crate::app::{Janner, Pane};
use crate::style;

/// Which of the task's items is picked (the pane focused), and where each
/// is among them.
struct Picking {
    items: Vec<Item>,
    picked: Option<Item>,
}

impl Picking {
    fn index(&self, item: Item) -> usize {
        self.items.iter().position(|i| *i == item).unwrap_or(0)
    }

    fn is(&self, item: Item) -> bool {
        self.picked == Some(item)
    }
}

/// A section's heading: its name and a count beside it.
fn section(theme: &Theme, name: &str, count: String) -> Div {
    div()
        .h_flex()
        .gap_2()
        .pt_4()
        .pb_1()
        .border_b_1()
        .border_color(theme.border.opacity(0.6))
        .child(div().font_semibold().child(name.to_string()))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(count),
        )
}

/// A field's line: its name, and its value or a dash.
fn row(theme: &Theme, name: &str, value: Option<String>) -> Div {
    div()
        .h_flex()
        .gap_3()
        .text_sm()
        .child(
            div()
                .w(px(72.))
                .flex_none()
                .text_color(theme.muted_foreground)
                .child(name.to_string()),
        )
        // min_w_0, so a long value wraps in the pane.
        .child(match value {
            Some(value) => div().flex_1().min_w_0().child(value),
            None => div().text_color(theme.muted_foreground).child("—"),
        })
}

impl Janner {
    /// A click on the details' item `index`: picked (the details
    /// focused); a double click opens it, as a row in the list does.
    pub fn pick_item(
        &mut self,
        index: usize,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_pane(Pane::Details);
        self.detail_item = index;
        if clicks >= 2 {
            self.open_item(index, window, cx);
        }
        cx.notify();
    }

    /// The selected task, all of it, part by part.
    pub fn task_details(&self, task: &Task, cx: &mut Context<Self>) -> AnyElement {
        let items = self.planner.items(task);
        let picked = (self.pane == Pane::Details)
            .then(|| {
                items
                    .get(self.detail_item.min(items.len().saturating_sub(1)))
                    .copied()
            })
            .flatten();
        let picking = Picking { items, picked };
        div()
            .v_flex()
            .gap_1()
            .children(self.details_header(task, &picking, cx))
            .children(self.details_description(
                NoteOn::Task(task.id),
                task.description.clone(),
                &picking,
                cx,
            ))
            .children(self.details_fields(task, &picking, cx))
            .children(self.details_facts(task, cx))
            // The sections, inset as the rows above are (theirs is the
            // padding their highlight needs), so every text lines up.
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .px_1()
                    .children(self.details_subtasks(task, cx))
                    .children(self.details_bookings(task, cx))
                    .children(self.details_sessions(task, cx))
                    .children(self.details_notes(
                        self.planner.task_notes(task.id).cloned().collect(),
                        &picking,
                        cx,
                    )),
            )
            .into_any_element()
    }

    /// A project's or an area's page, laid out as a task's details
    /// (janner_core::page): its name and status, its description, its
    /// fields and facts, its notes. Its name and each field are items, as
    /// a task's: a click picks one, a double click (or `e`) opens it.
    pub fn scope_details(&self, on: NoteOn, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(page) = self.planner.page(on) else {
            return div().into_any_element();
        };
        let items = self.planner.scope_items(on);
        let picked = (self.pane == Pane::Details)
            .then(|| {
                items
                    .get(self.detail_item.min(items.len().saturating_sub(1)))
                    .copied()
            })
            .flatten();
        let picking = Picking { items, picked };
        let name = Item::Page(PageField::Name);
        let name_index = picking.index(name);
        let title = div()
            .id("title")
            .text_lg()
            .font_semibold()
            .rounded_sm()
            .px_1()
            .when(picking.is(name), |t| t.bg(theme.list_active))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.pick_item(name_index, event.click_count(), window, cx)
            }))
            .child(page.title);
        let status = div()
            .px_1()
            .pb_3()
            .text_sm()
            .text_color(style::tone(page.status.tone, cx))
            .child(page.status.text);
        let description = match self.planner.description_of(on) {
            text if text.is_empty() => None,
            text => Some(text),
        };
        // The fields, set or not, each picked (and opened) on its own.
        let fields = page
            .fields
            .into_iter()
            .enumerate()
            .map(|(i, (field, value))| {
                let tone = value.as_ref().map(|said| said.tone);
                let item = Item::Page(field);
                let index = picking.index(item);
                div().child(
                    div()
                        .id(ElementId::named_usize("page-field", i))
                        .rounded_sm()
                        .px_1()
                        .when(picking.is(item), |r| r.bg(theme.list_active))
                        .hover(|r| r.bg(theme.list_hover))
                        .when_some(tone, |r, tone| r.text_color(style::tone(tone, cx)))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            this.pick_item(index, event.click_count(), window, cx)
                        }))
                        .child(row(&theme, field.name(), value.map(|said| said.text))),
                )
            })
            .collect::<Vec<_>>();
        let facts = page
            .facts
            .into_iter()
            .map(|(name, value)| div().px_1().child(row(&theme, name, Some(value))))
            .collect::<Vec<_>>();
        div()
            .v_flex()
            .gap_1()
            .child(title)
            .child(status)
            .children(self.details_description(on, description, &picking, cx))
            .children(fields)
            .children(facts)
            .child(div().v_flex().gap_1().px_1().children(self.details_notes(
                self.planner.notes_on(on).cloned().collect(),
                &picking,
                cx,
            )))
            .into_any_element()
    }

    /// The title (the title field, picked and opened), whose subtask it
    /// is and its status, and the buttons.
    fn details_header(&self, task: &Task, picking: &Picking, cx: &mut Context<Self>) -> Vec<Div> {
        let theme = cx.theme().clone();
        let id = task.id;
        let running = self
            .planner
            .running()
            .is_some_and(|s| s.task_id == Some(id));
        let title_index = picking.index(Item::Field(Field::Title));
        let title = div()
            .id("title")
            .text_lg()
            .font_semibold()
            .rounded_sm()
            .px_1()
            .when(picking.is(Item::Field(Field::Title)), |t| {
                t.bg(theme.list_active)
            })
            .when(task.status.is_closed(), |t| {
                t.line_through().text_color(theme.muted_foreground)
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.pick_item(title_index, event.click_count(), window, cx)
            }))
            .child(task.title.clone());
        // A subtask's parent, by name, takes you to it. One run of text,
        // so a long name wraps as the words do.
        let parent = task.parent_id.and_then(|p| self.planner.task(p));
        let status = div()
            .px_1()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(match parent {
                Some(parent) => {
                    let parent_id = parent.id;
                    let start = "subtask of ".len();
                    let name = start..start + parent.title.len();
                    let text = format!("subtask of {} · {}", parent.title, task.status.label());
                    let styled = StyledText::new(text).with_highlights([(
                        name.clone(),
                        HighlightStyle {
                            color: Some(theme.foreground),
                            ..Default::default()
                        },
                    )]);
                    let janner = cx.entity().downgrade();
                    InteractiveText::new("parent-link", styled)
                        .on_click(vec![name], move |_, window, cx| {
                            let _ = janner
                                .update(cx, |this, cx| this.go_to_task(parent_id, window, cx));
                        })
                        .into_any_element()
                }
                None => task.status.label().into_any_element(),
            });
        // The buttons wrap onto a second line when the pane is narrow;
        // a little apart from the title above and what follows.
        let buttons = div()
            .h_flex()
            .flex_wrap()
            .gap_2()
            .pt_2()
            .pb_3()
            .child(
                Button::new("work")
                    .small()
                    .outline()
                    .icon(if running {
                        IconName::Square
                    } else {
                        IconName::Play
                    })
                    .label(if running { "Stop" } else { "Work on it" })
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.toggle_work(id, window, cx)),
                    ),
            )
            .child(
                Button::new("done")
                    .small()
                    .outline()
                    .icon(IconName::Check)
                    .label(if task.status == Status::Done {
                        "Reopen"
                    } else {
                        "Done"
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_status_of(id, Status::Done, window, cx)
                    })),
            )
            .child(
                Button::new("note")
                    .small()
                    .outline()
                    .label("Note")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.run_command(janner_core::control::Command::Note, window, cx)
                    })),
            )
            .child(
                Button::new("book")
                    .small()
                    .outline()
                    .label("Book")
                    .on_click(cx.listener(|this, _, window, cx| this.open_booker(window, cx))),
            );
        vec![div().child(title), status, buttons]
    }

    /// Every field, set or not: the TUI shows only what's set until its
    /// pane is focused, but here a click focuses it, and fields appearing
    /// under the pointer would take the click elsewhere.
    fn details_fields(&self, task: &Task, picking: &Picking, cx: &mut Context<Self>) -> Vec<Div> {
        let theme = cx.theme().clone();
        let mut lines = Vec::new();
        for field in fields(task) {
            if field == Field::Title {
                continue;
            }
            let value = self.planner.field_value(task, field);
            let index = picking.index(Item::Field(field));
            lines.push(
                div().child(
                    div()
                        .id(ElementId::named_usize("field", index))
                        .rounded_sm()
                        .px_1()
                        .when(picking.is(Item::Field(field)), |r| r.bg(theme.list_active))
                        .hover(|r| r.bg(theme.list_hover))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            // The bookings by mouse: the booking picker, its
                            // day on a timeline; `e` writes them as text.
                            match (field, event.click_count() >= 2) {
                                (Field::Booked, true) => {
                                    this.pick_item(index, 1, window, cx);
                                    this.open_booker(window, cx);
                                }
                                _ => this.pick_item(index, event.click_count(), window, cx),
                            }
                        }))
                        .child(row(&theme, field.name(), value)),
                ),
            );
        }
        lines
    }

    /// The time on it (and on its series, repeating), when it was added,
    /// and when it was done or dropped.
    fn details_facts(&self, task: &Task, cx: &mut Context<Self>) -> Vec<Div> {
        let theme = cx.theme().clone();
        self.planner
            .task_facts(task)
            .into_iter()
            .map(|(name, value)| div().px_1().child(row(&theme, name, Some(value))))
            .collect()
    }

    /// Its subtasks, how many done; each name takes you to it.
    fn details_subtasks(&self, task: &Task, cx: &mut Context<Self>) -> Vec<Div> {
        let theme = cx.theme().clone();
        let subtasks = self
            .planner
            .tasks()
            .iter()
            .filter(|t| t.parent_id == Some(task.id))
            .collect::<Vec<_>>();
        if subtasks.is_empty() {
            return Vec::new();
        }
        let done = subtasks.iter().filter(|t| t.status.is_closed()).count();
        let mut lines = vec![section(
            &theme,
            "Subtasks",
            format!("{done}/{}", subtasks.len()),
        )];
        for sub in subtasks {
            let sub_id = sub.id;
            lines.push(
                div()
                    .h_flex()
                    .gap_2()
                    .text_sm()
                    .child(self.status_mark("sub-done", sub_id, sub.status, cx))
                    .child(
                        div()
                            .id(ElementId::named_usize("sub-link", sub_id as usize))
                            .min_w_0()
                            .cursor_pointer()
                            .hover(|t| t.underline())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.go_to_task(sub_id, window, cx)
                            }))
                            .when(sub.status.is_closed(), |t| {
                                t.line_through().text_color(theme.muted_foreground)
                            })
                            .child(sub.title.clone()),
                    ),
            );
        }
        lines
    }

    /// Its bookings, latest first, and how each went.
    fn details_bookings(&self, task: &Task, cx: &mut Context<Self>) -> Vec<Div> {
        let theme = cx.theme().clone();
        let today = self.planner.today();
        let bookings = self.planner.bookings_of(task.id).collect::<Vec<_>>();
        if bookings.is_empty() {
            return Vec::new();
        }
        let mut lines = vec![section(&theme, "Bookings", bookings.len().to_string())];
        for booking in bookings.iter().rev() {
            let outcome = self.planner.booking_outcome(task.id, booking);
            // From today on, a ✕ takes it away (past ones are what
            // happened; z lets go of a missed one).
            let removable = booking.day >= today;
            let id = booking.id;
            lines.push(
                div()
                    .group("booking")
                    .h_flex()
                    .gap_2()
                    .text_sm()
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(fmt_booked(booking.slot(), today)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_color(style::tone(outcome.tone, cx))
                            .child(outcome.text),
                    )
                    .when(removable, |line| {
                        line.child(
                            div()
                                .id(ElementId::named_usize("unbook", id as usize))
                                .px_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_color(theme.muted_foreground.opacity(0.0))
                                .group_hover("booking", |x| x.text_color(theme.muted_foreground))
                                .hover(|x| x.text_color(theme.danger).bg(theme.list_hover))
                                .tooltip(|window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(
                                        "Take it off this day",
                                    )
                                    .build(window, cx)
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let result = this.planner.remove_booking(id);
                                    this.act(result, window, cx);
                                }))
                                .child("✕"),
                        )
                    }),
            );
        }
        lines
    }

    /// Its sessions, latest first, under the day of each.
    fn details_sessions(&self, task: &Task, cx: &mut Context<Self>) -> Vec<Div> {
        let theme = cx.theme().clone();
        // Its subtasks' too, each saying which: they're in its time spent.
        let sessions = self
            .planner
            .task_sessions(task.id)
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        if sessions.is_empty() {
            return Vec::new();
        }
        let mut lines = vec![section(&theme, "Sessions", sessions.len().to_string())];
        let mut on = None;
        for session in &sessions {
            let date = session.started_at.with_timezone(&Local).date_naive();
            if on != Some(date) {
                on = Some(date);
                lines.push(div().child(self.day_line(date, cx)));
            }
            let subtask = self
                .planner
                .session_subtask(session, task.id)
                .map(str::to_string);
            lines.push(
                div()
                    .h_flex()
                    .gap_3()
                    .child(self.session_line(session, cx))
                    .when_some(subtask, |line, subtask| {
                        line.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(format!("└ {subtask}")),
                        )
                    }),
            );
        }
        lines
    }

    /// A note's text as Markdown (the terminal draws it alike: its
    /// markdown.rs). Its `- [ ]` boxes tick with a click, saved back
    /// into the note; its links open in the browser.
    fn note_text(&self, note: &janner_core::task::Note, cx: &mut Context<Self>) -> AnyElement {
        let id = note.id;
        self.markdown(
            ElementId::named_usize("note-text", id as usize),
            note.text.clone(),
            move |planner, text| planner.edit_note(id, text),
            cx,
        )
    }

    /// `text` drawn as Markdown, as notes and descriptions are: headings
    /// modest, its `- [ ]` boxes ticked with a click and saved with `save`.
    fn markdown(
        &self,
        id: ElementId,
        text: String,
        save: impl Fn(
            &mut janner_core::planner::Planner,
            &str,
        ) -> Result<janner_core::actions::Done, janner_core::db::DbError>
        + Send
        + Sync
        + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use gpui_kit::component::text::{TextView, TextViewStyle};
        let theme = cx.theme();
        let style = TextViewStyle {
            paragraph_gap: rems(0.4),
            highlight_theme: theme.highlight_theme.clone(),
            is_dark: theme.is_dark(),
            ..TextViewStyle::default()
        }
        // Headings stay modest: a step or two above the text.
        .heading_font_size(|level, base| match level {
            1 => base * 1.2,
            2 => base * 1.1,
            _ => base,
        });
        let janner = cx.weak_entity();
        TextView::markdown(id, text.clone())
            .style(style)
            .selectable(false)
            .on_task_toggle(move |event, window, cx| {
                let marker = event.marker_range();
                let Some((before, after)) = text.get(..marker.start).zip(text.get(marker.end..))
                else {
                    return;
                };
                let mark = if event.checked() { "[x]" } else { "[ ]" };
                let ticked = format!("{before}{mark}{after}");
                cx.stop_propagation();
                let _ = janner.update(cx, |this, cx| {
                    let result = save(&mut this.planner, &ticked);
                    this.act(result, window, cx);
                    cx.notify();
                });
            })
            .into_any_element()
    }

    /// Its description, under the title: drawn as Markdown, picked and
    /// opened like a field; with none, a quiet line to add one, always
    /// there to click (`D` too).
    fn details_description(
        &self,
        on: NoteOn,
        description: Option<String>,
        picking: &Picking,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let theme = cx.theme().clone();
        let index = picking.index(Item::Description);
        let picked = picking.is(Item::Description);
        let has = description.is_some();
        let body = match description {
            Some(text) => {
                let id = match on {
                    NoteOn::Task(id) | NoteOn::Project(id) | NoteOn::Area(id) => id,
                };
                self.markdown(
                    ElementId::named_usize("description", id as usize),
                    text,
                    move |planner, text| match on {
                        NoteOn::Task(id) => planner.describe(id, text),
                        NoteOn::Project(id) => planner.describe_project(id, text),
                        NoteOn::Area(id) => planner.describe_area(id, text),
                    },
                    cx,
                )
            }
            None => div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(match self.settings.hints {
                    true => "Add a description (D)",
                    false => "Add a description",
                })
                .into_any_element(),
        };
        // Its own group, with the same gap before the fields as the
        // buttons leave before it.
        Some(
            div().pb_3().child(
                div()
                    .id("description")
                    .px_1()
                    .py_1()
                    .rounded_sm()
                    .text_sm()
                    .cursor_pointer()
                    .when(picked, |d| d.bg(theme.list_active))
                    .hover(|d| d.bg(theme.list_hover))
                    // Its text picks on a click, opens on a double one; the
                    // line to add one opens at once (it's an action).
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        let clicks = match has {
                            true => event.click_count(),
                            false => 2,
                        };
                        this.pick_item(index, clicks, window, cx)
                    }))
                    .child(body),
            ),
        )
    }

    /// Its notes, under the day of each, each picked and opened.
    fn details_notes(
        &self,
        notes: Vec<janner_core::task::Note>,
        picking: &Picking,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let theme = cx.theme().clone();
        let count = match notes.len() {
            0 => String::new(),
            n => n.to_string(),
        };
        let mut lines = vec![section(&theme, "Notes", count)];
        if notes.is_empty() {
            lines.push(div().text_sm().text_color(theme.muted_foreground).child(
                match self.settings.hints {
                    true => "None yet: n writes one.",
                    false => "None yet.",
                },
            ));
        }
        let mut on = None;
        for note in notes {
            let written = note.created_at.with_timezone(&Local);
            if on != Some(written.date_naive()) {
                on = Some(written.date_naive());
                lines.push(div().child(self.day_line(written.date_naive(), cx)));
            }
            let index = picking.index(Item::Note(note.id));
            lines.push(
                div().child(
                    div()
                        .id(ElementId::named_usize("note", note.id as usize))
                        .h_flex()
                        .items_start()
                        .gap_3()
                        // Its highlight reaches the edge; its text lines up.
                        .mx_neg_1()
                        .px_1()
                        .rounded_sm()
                        .text_sm()
                        .when(picking.is(Item::Note(note.id)), |n| n.bg(theme.list_active))
                        .hover(|n| n.bg(theme.list_hover))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            this.pick_item(index, event.click_count(), window, cx)
                        }))
                        .child(
                            div()
                                .flex_none()
                                .text_color(theme.muted_foreground)
                                .child(written.format("%H:%M").to_string()),
                        )
                        // min_w_0: a flex item is otherwise as wide as its
                        // longest line, and the note ran off the pane.
                        .child(div().flex_1().min_w_0().child(self.note_text(&note, cx))),
                ),
            );
        }
        lines
    }
}

impl Janner {
    /// A meeting clicked on a timeline: its title, which calendar, when,
    /// where, a button to join its call, and its description.
    pub fn meeting_details(
        &self,
        event: &janner_core::calendar::Event,
        cx: &mut Context<Self>,
    ) -> Div {
        use janner_core::calendar::When;
        let theme = cx.theme().clone();
        let today = self.planner.today();
        let day = |d: chrono::NaiveDate| {
            let near = janner_core::days::fmt_day(d, today);
            match (d - today).num_days().abs() <= 1 {
                true => format!("{} {}", capitalised(&near), d.format("%-d %b")),
                false => d.format("%a %-d %b").to_string(),
            }
        };
        let when = match event.when {
            When::Timed { start, end } => {
                let (start, end) = (start.with_timezone(&Local), end.with_timezone(&Local));
                let length = janner_core::quick_add::format_estimate((end - start).num_minutes());
                match start.date_naive() == end.date_naive() {
                    true => format!(
                        "{}, {}–{} · {length}",
                        day(start.date_naive()),
                        start.format("%H:%M"),
                        end.format("%H:%M")
                    ),
                    false => format!(
                        "{} {} – {} {} · {length}",
                        day(start.date_naive()),
                        start.format("%H:%M"),
                        day(end.date_naive()),
                        end.format("%H:%M")
                    ),
                }
            }
            When::AllDay { first, last } if first == last => format!("All day, {}", day(first)),
            When::AllDay { first, last } => format!("All day, {} – {}", day(first), day(last)),
        };
        let kind = match event.busy {
            true => "meeting",
            false => "free (doesn't take time)",
        };
        let from = match &event.calendar {
            Some(name) => format!("{kind} · {name}"),
            None => kind.to_string(),
        };
        let join = event.join_link().map(str::to_string);
        let location = event
            .location
            .clone()
            .filter(|l| join.as_deref() != Some(l.as_str()));
        let description = event.description.as_deref().map(plain_text);
        div()
            .v_flex()
            .gap_1()
            .child(div().text_lg().font_semibold().child(event.title.clone()))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(from),
            )
            .child(div().pt_2().text_sm().child(when))
            .when_some(location, |col, location| {
                col.child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(location),
                )
            })
            .when_some(join, |col, link| {
                col.child(
                    div().pt_2().h_flex().child(
                        Button::new("join-meeting")
                            .label("Join")
                            .small()
                            .on_click(move |_, _, cx| cx.open_url(&link)),
                    ),
                )
            })
            .when_some(description.filter(|d| !d.is_empty()), |col, text| {
                col.child(section(&theme, "Description", String::new()))
                    .child(
                        div().v_flex().text_sm().children(
                            text.lines()
                                .map(|l| div().min_h(px(16.)).child(l.to_string())),
                        ),
                    )
            })
            .child(
                div()
                    .pt_4()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        "From your calendar; change it there. Esc or a click elsewhere closes it.",
                    ),
            )
    }
}

/// `today` as `Today`.
fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or(String::new(), |c| c.to_uppercase().chain(chars).collect())
}

/// A description as plain text: HTML's line breaks kept, its tags
/// dropped, its common entities read, blank runs closed up.
fn plain_text(text: &str) -> String {
    let text = text
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("</p>", "\n")
        .replace("</li>", "\n")
        .replace("<li>", "- ");
    let mut out = String::new();
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    let mut lines: Vec<&str> = Vec::new();
    for line in out.lines().map(str::trim_end) {
        if line.is_empty() && lines.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        lines.push(line);
    }
    lines.join("\n").trim().to_string()
}
