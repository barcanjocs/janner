//! Janner as a desktop app: GPUI, with GPUI Kit's components, on
//! janner-core. The planner, its views and every change are core's; this
//! crate only shows them and turns clicks and keys into core's actions.
//!
//! It opens the planner the TUI opens, and takes the same lock: one
//! Janner at a time, the TUI or this. `janner add` and the other commands
//! still write while it's open; it picks their changes up on a timer.

mod janner;

use gpui_kit::*;
use janner_core::db::Db;
use janner_core::planner::Planner;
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

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            janner::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1200.), px(780.)), cx)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Janner".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| janner::Janner::new(planner, window, cx))
            })
            .detach_and_log_err(cx);
        });
}
