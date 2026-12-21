//! Janner as a desktop app: GPUI, with GPUI Kit's components, on
//! janner-core. The planner, where you are in it, what it says and every
//! change are core's; this crate shows them and turns keys and clicks into
//! them, the TUI's keys, so the two work alike.
//!
//! It opens the planner the TUI opens, with the same settings, and takes
//! the same lock: one Janner at a time, the TUI or this. `janner add` and
//! the other commands still write while it's open; it picks their changes
//! up on a timer.

mod app;
mod away;
mod board;
mod calendar;
mod capture;
#[cfg(unix)]
mod cli;
mod context;
mod dailies;
mod details;
mod drag;
mod keys;
mod line;
mod markdown_edit;
mod menubar;
mod notify;
mod overlays;
mod panel;
mod pickers;
mod render;
mod sections;
mod sidebar;
mod status;
mod style;
mod themes;
mod ticking;
mod timeline_mouse;

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use janner_core::db::Db;
use janner_core::planner::Planner;
use janner_core::settings::Settings;
use janner_core::{files, lock};

fn main() {
    let Some(dir) = files::data_dir() else {
        eprintln!("janner: could not determine the application data directory");
        std::process::exit(1);
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("janner: could not create {}: {e}", dir.display());
        std::process::exit(1);
    }
    // Held until the app exits: the OS lets it go however that happens.
    let _lock = match lock::acquire(&dir.join(files::LOCK)) {
        Ok(lock) => lock,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let planner = match Db::open_at(&dir.join(files::DB)).and_then(Planner::new) {
        Ok(planner) => planner,
        Err(e) => {
            eprintln!("janner: {e}");
            std::process::exit(1);
        }
    };
    // `janner` in a terminal, with the app.
    #[cfg(unix)]
    if let Err(e) = cli::link() {
        eprintln!("janner: {e}");
    }
    let settings_path = dir.join(files::SETTINGS);
    let themes_dir = dir.join("themes");
    let settings = match Settings::load(&settings_path) {
        Ok(settings) => settings,
        Err(e) => {
            eprintln!("janner: couldn't read {}: {e}", settings_path.display());
            Settings::default()
        }
    };

    let app = gpui_kit::application().with_assets(gpui_kit::assets::Assets);
    // The Dock icon clicked while the window is hidden (closed, Janner
    // running on in the menu bar): the window back.
    app.on_reopen(|cx| {
        menubar::show_main_window();
        cx.activate(true);
    });
    app.run(move |cx| {
        gpui_kit::init(cx);
        app::init(cx);
        #[cfg(target_os = "macos")]
        dock_icon();
        // Janner draws its own title bar (the strip, in render.rs).
        let base = TitleBar::window_options();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1320.), px(820.)), cx)),
            titlebar: base.titlebar.map(|titlebar| TitlebarOptions {
                title: Some("Janner".into()),
                ..titlebar
            }),
            ..base
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| {
                app::Janner::new(
                    planner,
                    settings,
                    Some(settings_path),
                    themes_dir,
                    window,
                    cx,
                )
            })
        })
        .detach_and_log_err(cx);
    });
}

/// Janner's icon in the Dock (icon/icon.png; icon/make-icon.sh draws it).
#[cfg(target_os = "macos")]
fn dock_icon() {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    const ICON: &[u8] = include_bytes!("../icon/icon.png");
    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(ICON);
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        let app = NSApplication::sharedApplication(main_thread);
        unsafe { app.setApplicationIconImage(Some(&image)) };
    }
}
