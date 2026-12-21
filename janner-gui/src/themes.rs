//! Themes: GPUI Kit's theme files, each a family of a light and a dark
//! theme. Janner has GPUI Kit's Default and its own (`themes/`, built in);
//! more are JSON files in the data dir's `themes/`, in GPUI Kit's format
//! (gpui-kit.com/docs/theme). The one picked, and light, dark or as the
//! system is, are kept in `settings.conf`.

use std::path::Path;
use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeConfig, ThemeMode, ThemeRegistry, ThemeSet};
use gpui_kit::*;
use janner_core::settings::Appearance;

/// The themes Janner comes with, besides GPUI Kit's Default.
const BUILT_IN: &[&str] = &[
    include_str!("../themes/arcanjo.json"),
    include_str!("../themes/pastel-pink.json"),
    include_str!("../themes/burgundy.json"),
];

/// A theme by name: its light and its dark.
#[derive(Clone)]
pub struct Family {
    pub name: SharedString,
    light: Rc<ThemeConfig>,
    dark: Rc<ThemeConfig>,
}

/// Every theme there is: GPUI Kit's Default, Janner's, then the files in
/// `dir` by name. A file that can't be read is left out, and said.
pub fn families(dir: &Path, cx: &App) -> (Vec<Family>, Vec<String>) {
    let registry = ThemeRegistry::global(cx);
    let mut families = vec![Family {
        name: janner_core::settings::THEME_DEFAULT.into(),
        light: registry.default_light_theme().clone(),
        dark: registry.default_dark_theme().clone(),
    }];
    let mut errors = Vec::new();
    for json in BUILT_IN {
        match parse(json) {
            Ok(family) => families.push(family),
            Err(e) => errors.push(format!("a built-in theme: {e}")),
        }
    }
    let mut files = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "json"))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    files.sort();
    for path in files {
        let read = std::fs::read_to_string(&path).map_err(|e| e.to_string());
        match read.and_then(|json| parse(&json)) {
            // A file by a taken name doesn't replace the theme.
            Ok(family) if families.iter().any(|f| f.name == family.name) => {
                errors.push(format!(
                    "{}: a theme is called {} already",
                    path.display(),
                    family.name
                ));
            }
            Ok(family) => families.push(family),
            Err(e) => errors.push(format!("{}: {e}", path.display())),
        }
    }
    (families, errors)
}

/// A theme file as a family: its light theme and its dark one, either
/// standing for both when it has only one.
fn parse(json: &str) -> Result<Family, String> {
    let set = serde_json::from_str::<ThemeSet>(json).map_err(|e| e.to_string())?;
    let find = |dark: bool| {
        set.themes
            .iter()
            .find(|t| t.mode.is_dark() == dark)
            .cloned()
    };
    let (light, dark) = match (find(false), find(true)) {
        (Some(light), Some(dark)) => (light, dark),
        (Some(one), None) | (None, Some(one)) => (one.clone(), one),
        (None, None) => return Err("it has no themes".to_string()),
    };
    Ok(Family {
        name: set.name.clone(),
        light: Rc::new(light),
        dark: Rc::new(dark),
    })
}

/// Shows `family`, light or dark as `appearance` says (the window's, for
/// the system's). A font the machine doesn't have gives way to the
/// system's.
pub fn apply(family: &Family, appearance: Appearance, window: &mut Window, cx: &mut App) {
    let fonts = cx.text_system().all_font_names();
    let fit = |config: &Rc<ThemeConfig>| match &config.font_family {
        Some(font) if !fonts.iter().any(|f| f == font.as_ref()) => {
            let mut config = (**config).clone();
            config.font_family = None;
            Rc::new(config)
        }
        _ => config.clone(),
    };
    let (light, dark) = (fit(&family.light), fit(&family.dark));
    let mode = match appearance {
        Appearance::System => ThemeMode::from(window.appearance()),
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark => ThemeMode::Dark,
    };
    Theme::update(cx, |theme| {
        theme.light_theme = light;
        theme.dark_theme = dark;
    });
    Theme::change(mode, Some(window), cx);
    // What an action says, out of the way: bottom right, above the hint
    // bar, not over the details.
    Theme::update(cx, |theme| {
        theme.notification.placement = Anchor::BottomRight;
        theme.notification.margins.bottom = px(28. + 12.);
        // A notice and an error at most: never a stack over the details.
        theme.notification.max_items = 2;
    });
}
