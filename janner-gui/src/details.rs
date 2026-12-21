//! The details pane on a task: title, status and buttons, its fields,
//! the time on it, its subtasks, its bookings and how they went, its
//! sessions and its notes. The items (fields, notes) pick and open, as
//! the keys do (core's `details`).

use chrono::{Local, Utc};
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, StyledExt as _, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use janner_core::days::fmt_day;
use janner_core::describe::{fmt_booked, plural};
use janner_core::details::{Field, Item, fields};
use janner_core::quick_add;
use janner_core::task::{Status, Task};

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
            .children(self.details_fields(task, &picking, cx))
            .children(self.details_facts(task, cx))
            .children(self.details_subtasks(task, cx))
            .children(self.details_bookings(task, cx))
            .children(self.details_sessions(task, cx))
            .children(self.details_notes(task, &picking, cx))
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
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pane = Pane::Details;
                this.open_item(title_index, window, cx);
            }))
            .child(task.title.clone());
        // A subtask's parent, by name, takes you to it.
        let parent = task.parent_id.and_then(|p| self.planner.task(p));
        let status = div()
            .h_flex()
            .flex_wrap()
            .px_1()
            .text_sm()
            .text_color(theme.muted_foreground)
            .when_some(parent, |line, parent| {
                let parent_id = parent.id;
                line.child("subtask of\u{a0}")
                    .child(
                        div()
                            .id("parent-link")
                            .text_color(theme.foreground)
                            .cursor_pointer()
                            .hover(|name| name.underline())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.go_to_task(parent_id, window, cx)
                            }))
                            .child(parent.title.clone()),
                    )
                    .child("\u{a0}·\u{a0}")
            })
            .child(task.status.label());
        // The buttons wrap onto a second line when the pane is narrow.
        let buttons = div()
            .h_flex()
            .flex_wrap()
            .gap_2()
            .py_2()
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
                    .on_click(cx.listener(|this, _, window, cx| this.open_note(window, cx))),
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
        let today = self.planner.today();
        let id = task.id;
        let mut lines = Vec::new();
        for field in fields(task) {
            let value = match field {
                Field::Title => continue,
                Field::Project => self
                    .planner
                    .project(task.project_id)
                    .map(|p| p.name.clone()),
                Field::Booked => {
                    let slots = self
                        .planner
                        .bookings_of(id)
                        .filter(|b| b.day >= today)
                        .map(|b| fmt_booked(b.slot(), today))
                        .collect::<Vec<_>>();
                    (!slots.is_empty()).then(|| slots.join(", "))
                }
                Field::Due => task.due.map(|d| match task.due_time {
                    Some(time) => format!("{} {}", fmt_day(d, today), time.format("%H:%M")),
                    None => fmt_day(d, today),
                }),
                Field::Estimate => task.estimate_minutes.map(quick_add::format_estimate),
                Field::Repeat => task.repeat.map(|r| r.to_string()),
                Field::Activity => task.activity.clone(),
            };
            let index = picking.index(Item::Field(field));
            lines.push(
                div().child(
                    div()
                        .id(ElementId::named_usize("field", index))
                        .rounded_sm()
                        .px_1()
                        .when(picking.is(Item::Field(field)), |r| r.bg(theme.list_active))
                        .hover(|r| r.bg(theme.list_hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.pane = Pane::Details;
                            this.detail_item = index;
                            // The bookings by mouse: the booking picker, its
                            // day on a timeline; `e` writes them as text.
                            match field {
                                Field::Booked => this.open_booker(window, cx),
                                _ => this.open_item(index, window, cx),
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
        let today = self.planner.today();
        let now = self.planner.now();
        let id = task.id;
        let mut facts = Vec::new();
        let spent = self.planner.spent(id, now);
        if spent.num_minutes() > 0 {
            facts.push(row(
                &theme,
                "spent",
                Some(quick_add::format_estimate(spent.num_minutes())),
            ));
        }
        let series = task.series_id.unwrap_or(id);
        let occurrences = self
            .planner
            .tasks()
            .iter()
            .filter(|t| t.series_id == Some(series))
            .map(|t| t.id)
            .collect::<Vec<_>>();
        if occurrences.len() > 1 {
            let total: chrono::TimeDelta = occurrences
                .iter()
                .map(|&o| self.planner.spent(o, now))
                .sum();
            facts.push(row(
                &theme,
                "series",
                Some(format!(
                    "{} over {}",
                    quick_add::format_estimate(total.num_minutes()),
                    plural(occurrences.len(), "time")
                )),
            ));
        }
        let day = |at: chrono::DateTime<Utc>| fmt_day(at.with_timezone(&Local).date_naive(), today);
        facts.push(row(&theme, "added", Some(day(task.created_at))));
        if let Some(done) = task.done_at {
            let name = match task.status {
                Status::Dropped => "dropped",
                _ => "done",
            };
            facts.push(row(&theme, name, Some(day(done))));
        }
        facts.into_iter().map(|f| div().px_1().child(f)).collect()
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
            lines.push(
                div()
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
                            .text_color(style::tone(outcome.tone, cx))
                            .child(outcome.text),
                    ),
            );
        }
        lines
    }

    /// Its sessions, latest first, under the day of each.
    fn details_sessions(&self, task: &Task, cx: &mut Context<Self>) -> Vec<Div> {
        let theme = cx.theme().clone();
        let sessions = self
            .planner
            .sessions()
            .iter()
            .rev()
            .filter(|s| s.task_id == Some(task.id))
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
            lines.push(div().child(self.session_line(session, cx)));
        }
        lines
    }

    /// Its notes, under the day of each, each picked and opened.
    fn details_notes(&self, task: &Task, picking: &Picking, cx: &mut Context<Self>) -> Vec<Div> {
        let theme = cx.theme().clone();
        let notes = self
            .planner
            .task_notes(task.id)
            .cloned()
            .collect::<Vec<_>>();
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
                        .px_1()
                        .rounded_sm()
                        .text_sm()
                        .when(picking.is(Item::Note(note.id)), |n| n.bg(theme.list_active))
                        .hover(|n| n.bg(theme.list_hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.pane = Pane::Details;
                            this.open_item(index, window, cx);
                        }))
                        .child(
                            div()
                                .flex_none()
                                .text_color(theme.muted_foreground)
                                .child(written.format("%H:%M").to_string()),
                        )
                        // min_w_0: a flex item is otherwise as wide as its
                        // longest line, and the note ran off the pane.
                        .child(
                            div().v_flex().flex_1().min_w_0().children(
                                note.text
                                    .lines()
                                    .map(|l| div().w_full().min_w_0().child(l.to_string())),
                            ),
                        ),
                ),
            );
        }
        lines
    }
}
