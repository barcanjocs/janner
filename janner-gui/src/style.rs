//! How core's tones look in the window: the theme's colours, so light
//! and dark both work.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Hsla};
use janner_core::describe::Tone;

pub fn tone(tone: Tone, cx: &App) -> Hsla {
    let theme = cx.theme();
    match tone {
        Tone::Plain => theme.foreground,
        Tone::Detail => theme.muted_foreground,
        Tone::Notice => accent(cx),
        Tone::Warn => theme.warning,
        Tone::Bad => theme.danger,
        Tone::Project(_) => theme.muted_foreground,
    }
}

/// A project's colour in the window.
pub fn project_color(color: janner_core::color::ProjectColor) -> Hsla {
    gpui_kit::rgb(color.rgb()).into()
}

/// A project's dot: its colour, or faint with none picked.
pub fn project_dot(color: Option<janner_core::color::ProjectColor>, cx: &App) -> gpui_kit::Div {
    use gpui_kit::{Styled as _, div, px};
    div()
        .flex_none()
        .size(px(8.))
        .rounded_full()
        .bg(match color {
            Some(color) => project_color(color),
            None => cx.theme().muted_foreground.opacity(0.35),
        })
}

/// What a row says, drawn: its text in its tone; a project's name after
/// its dot.
pub fn said(said: janner_core::describe::Said, cx: &App) -> gpui_kit::Div {
    use gpui_kit::component::StyledExt as _;
    use gpui_kit::{ParentElement as _, Styled as _, div};
    match said.tone {
        Tone::Project(color) => div()
            .h_flex()
            .gap_1()
            .text_color(tone(said.tone, cx))
            .child(project_dot(color, cx))
            .child(said.text),
        _ => div().text_color(tone(said.tone, cx)).child(said.text),
    }
}

/// The accent, as text: the theme's primary, or its link colour where
/// the primary's too close to the background to read (a pastel on a pale
/// ground); bars and fills keep the primary.
pub fn accent(cx: &App) -> Hsla {
    let theme = cx.theme();
    match (theme.primary.l - theme.background.l).abs() < 0.25 {
        true => theme.link,
        false => theme.primary,
    }
}

/// Booked time on a timeline.
pub fn booked(cx: &App) -> Hsla {
    cx.theme().primary.opacity(0.75)
}

/// Unplanned work, and a slot being dragged out.
pub fn unplanned(cx: &App) -> Hsla {
    cx.theme().warning.opacity(0.7)
}

/// A pomodoro's break earned: the theme's success colour and the text on
/// it; its info colour where success is the accent's (Arcanjo's green
/// both), as the working bar is the accent already.
pub fn earned(cx: &App) -> (Hsla, Hsla) {
    let theme = cx.theme();
    let (a, b) = (theme.success, theme.primary);
    let same = (a.h - b.h).abs().min(1. - (a.h - b.h).abs()) < 0.05
        && (a.s - b.s).abs() < 0.15
        && (a.l - b.l).abs() < 0.15;
    match same {
        true => (theme.info, theme.info_foreground),
        false => (theme.success, theme.success_foreground),
    }
}
