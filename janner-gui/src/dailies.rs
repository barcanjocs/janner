//! The Dailies view (core's dailies.rs): a day's dailies, each with five
//! dots to rate it, the TUI's keys, and the selected one's last two weeks
//! in the details.

use gpui_kit::component::{ActiveTheme as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use janner_core::dailies::{MOST, NOT_DONE};
use janner_core::describe::DAILY_HISTORY;
use janner_core::views::{Row, View};

use crate::app::{Janner, Key, Pane, Purpose};
use crate::style;

/// `today`, `yesterday`, or the day: the Dailies' title says which.
pub fn when(planner: &janner_core::planner::Planner, offset: i64) -> String {
    let day = planner.today() + chrono::TimeDelta::days(offset);
    match offset {
        0 => "Today".to_string(),
        -1 => "Yesterday".to_string(),
        _ => day.format("%a %-d %b").to_string(),
    }
}

impl Janner {
    /// The Dailies' own keys, on its list: 1–5 rate the selected daily on
    /// the day shown (and move on), h l [ ] the day, t today; a e d J K
    /// the list itself. False for the keys it leaves to the rest (the
    /// palette's commands go straight there, so its views pick views).
    pub fn dailies_key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.cursor.view != View::Dailies
            || self.pane != Pane::List
            || self.focus_shown()
            // Just after work ends, 1–5 rate its focus.
            || self.rating_open().is_some()
        {
            return false;
        }
        let selected = self.cursor.selected_daily();
        match key {
            Key::Char(c @ '0'..='5') => match selected {
                Some(id) => self.rate_daily(id, c as u8 - b'0', true, window, cx),
                None => self.error("Nothing to rate yet: a adds a daily.", window, cx),
            },
            Key::Left | Key::Char('h' | '[') => self.cursor.move_daily_day(-1),
            Key::Right | Key::Char('l' | ']') => self.cursor.move_daily_day(1),
            Key::Char('t') => self.cursor.daily_offset = 0,
            Key::Char('a') => self.open(Purpose::AddDaily, String::new(), 0, window, cx),
            Key::Char('e') | Key::Enter => {
                if let Some(daily) = selected.and_then(|id| self.planner.daily(id)) {
                    let (id, text) = (daily.id, daily.name.clone());
                    let end = text.chars().count();
                    self.open(Purpose::RenameDaily(id), text, end, window, cx);
                }
            }
            Key::Char('d') => {
                if let Some(id) = selected {
                    let result = self.planner.remove_daily(id);
                    self.act(result, window, cx);
                }
            }
            Key::Char(c @ ('J' | 'K')) => {
                if let Some(id) = selected {
                    let result = self.planner.move_daily(id, c == 'K');
                    self.act(result, window, cx);
                    self.cursor.select(Row::Daily(id), true);
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// Rates daily `id` on the day shown (the rating it has clears it);
    /// with `move_on`, the next daily is selected after.
    pub fn rate_daily(
        &mut self,
        id: i64,
        rating: u8,
        move_on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let day = self.cursor.daily_day(&self.planner);
        let result = self.planner.rate_daily(id, day, rating);
        self.act(result, window, cx);
        if move_on && self.planner.daily_rating(id, day) == Some(rating) {
            self.cursor.move_by(1);
        }
        cx.notify();
    }

    /// A daily's row: its name, five dots to click, the number.
    pub fn daily_row(&self, index: usize, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(daily) = self.planner.daily(id) else {
            return div().into_any_element();
        };
        let day = self.cursor.daily_day(&self.planner);
        let rating = self.planner.daily_rating(id, day);
        let selected = self.cursor.selected == index;
        let dots = (1..=MOST).map(|n| {
            let filled = rating.is_some_and(|r| n <= r);
            div()
                .id(ElementId::named_usize("dot", index * 10 + usize::from(n)))
                .size(px(16.))
                .rounded_full()
                .border_1()
                .border_color(match filled {
                    true => theme.primary,
                    false => theme.muted_foreground.opacity(0.6),
                })
                .when(filled, |dot| dot.bg(theme.primary))
                .hover(|dot| dot.border_color(theme.primary))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.click_row(None, index, cx);
                    this.rate_daily(id, n, false, window, cx);
                }))
        });
        let menu = self.daily_menu();
        let element = div()
            .id(ElementId::named_usize("row", index))
            .h_flex()
            .gap_3()
            .mx_2()
            .px_2()
            .py_1p5()
            .rounded_md()
            .when(selected, |row| match self.pane {
                Pane::List | Pane::Details => row.bg(theme.list_active),
                Pane::Sidebar => row.bg(theme.muted.opacity(0.6)),
            })
            .when(!selected, |row| row.hover(|row| row.bg(theme.list_hover)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.click_row(None, index, cx);
                if event.click_count() >= 2 {
                    this.dailies_key(Key::Char('e'), window, cx);
                }
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(daily.name.clone()),
            )
            // ✕: not done that day; the dots dim behind it.
            .child({
                let not_done = rating == Some(NOT_DONE);
                div()
                    .id(ElementId::named_usize("not-done", index))
                    .px_1()
                    .rounded_sm()
                    .text_sm()
                    .cursor_pointer()
                    .text_color(match not_done {
                        true => theme.foreground,
                        false => theme.muted_foreground.opacity(0.5),
                    })
                    .hover(|x| x.text_color(theme.foreground))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.click_row(None, index, cx);
                        this.rate_daily(id, NOT_DONE, false, window, cx);
                    }))
                    .child("✕")
            })
            .child(
                div()
                    .h_flex()
                    .flex_none()
                    .gap_1p5()
                    .when(rating == Some(NOT_DONE), |dots| dots.opacity(0.35))
                    .children(dots),
            )
            .child(
                div()
                    .w(px(16.))
                    .flex_none()
                    .text_sm()
                    .text_color(match rating {
                        Some(_) => theme.foreground,
                        None => theme.muted_foreground,
                    })
                    .child(janner_core::dailies::number(rating)),
            );
        self.with_menu(
            element,
            menu,
            crate::context::Place::Row { day: None, index },
            cx,
        )
    }

    /// The selected daily in the details: its rating that day, its last
    /// two weeks, their average.
    pub fn daily_details(&self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let day = self.cursor.daily_day(&self.planner);
        let said = self.planner.daily_details(id, day);
        let line = |i: usize, said: janner_core::describe::Said, cx: &mut Context<Self>| {
            div()
                .when(i == 0, |line| line.text_lg().font_semibold())
                .when(said.text.is_empty(), |line| line.h(px(8.)))
                .text_color(style::tone(said.tone, cx))
                .child(said.text)
        };
        // The text's day lines drawn as the list's dots instead: the
        // first four lines lead, the last says the average.
        let (history, _) = self.planner.daily_history(id, day, DAILY_HISTORY);
        let days = history.into_iter().rev().map(|(on, rating)| {
            let dots = (1..=MOST).map(|n| {
                let filled = rating.is_some_and(|r| n <= r);
                div()
                    .size(px(10.))
                    .rounded_full()
                    .border_1()
                    .border_color(match filled {
                        true => theme.primary,
                        false => theme.muted_foreground.opacity(0.5),
                    })
                    .when(filled, |dot| dot.bg(theme.primary))
            });
            div()
                .h_flex()
                .gap_3()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(div().w(px(56.)).child(on.format("%a %-d").to_string()))
                .child(div().h_flex().gap_1().children(dots))
                .child(janner_core::dailies::number(rating))
        });
        let count = said.len();
        let mut said = said.into_iter().enumerate();
        let head = said
            .by_ref()
            .take(4)
            .map(|(i, s)| line(i, s, cx).into_any_element())
            .collect::<Vec<_>>();
        let foot = said
            .skip(count.saturating_sub(4 + 2))
            .map(|(i, s)| line(i, s, cx).into_any_element())
            .collect::<Vec<_>>();
        div()
            .v_flex()
            .gap_1()
            .children(head)
            .child(div().v_flex().gap_0p5().pt_1().children(days))
            .children(foot)
            .into_any_element()
    }
}
