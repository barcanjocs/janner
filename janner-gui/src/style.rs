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
        Tone::Notice => theme.primary,
        Tone::Warn => theme.warning,
        Tone::Bad => theme.danger,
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
