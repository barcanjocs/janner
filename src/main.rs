mod app;
mod cli;
mod theme;

#[cfg(debug_assertions)]
use janner_core::demo;
use janner_core::planner::Planner;
use janner_core::{db, files, lock};

use std::io::{self, IsTerminal};

use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{self, BeginSynchronizedUpdate, EndSynchronizedUpdate};
use crossterm::{cursor::Show, event, event::Event, execute};
use ratatui::DefaultTerminal;

fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.first().map(String::as_str) {
        None => {}
        Some("--version" | "-V") => {
            println!("janner {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--help" | "-h") => {
            println!("{USAGE}\n\n{}", cli::USAGE);
            return;
        }
        // Made-up data to try Janner on, into an empty db; not in a
        // release build.
        #[cfg(debug_assertions)]
        Some("--demo") => {
            let Some(dir) = files::data_dir() else {
                eprintln!("janner: could not determine the application data directory");
                std::process::exit(1);
            };
            if let Err(e) = std::fs::create_dir_all(&dir) {
                eprintln!("janner: could not create {}: {e}", dir.display());
                std::process::exit(1);
            }
            let _lock = match lock::acquire(&dir.join(files::LOCK)) {
                Ok(lock) => lock,
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            };
            let result = db::Db::open_at(&dir.join(files::DB))
                .and_then(|mut db| demo::fill(&mut db))
                .map_err(|e| e.to_string());
            match result {
                Ok(made) => println!("{made}"),
                Err(e) => {
                    eprintln!("janner: {e}");
                    std::process::exit(1);
                }
            }
            return;
        }
        // Before the db is opened: it only prints.
        Some("agent") => {
            println!("{}", cli::AGENT_GUIDE);
            return;
        }
        Some(command) if cli::COMMANDS.contains(&command) || cli::OLD_NAMES.contains(&command) => {
            let Some(dir) = files::data_dir() else {
                eprintln!("janner: could not determine the application data directory");
                std::process::exit(1);
            };
            if let Err(e) = std::fs::create_dir_all(&dir) {
                eprintln!("janner: could not create {}: {e}", dir.display());
                std::process::exit(1);
            }
            // No janner.lock: a command is one transaction, and SQLite's
            // own locks keep it apart from a running Janner's writes.
            let result = db::Db::open_at(&dir.join(files::DB))
                .map_err(|e| e.to_string())
                .and_then(|mut db| {
                    cli::run(
                        &mut db,
                        &args,
                        &mut io::stdin(),
                        &mut io::stdout(),
                        chrono::Utc::now(),
                        chrono::Local::now().date_naive(),
                    )
                });
            if let Err(e) = result {
                eprintln!("janner: {e}");
                std::process::exit(1);
            }
            return;
        }
        Some(other) => {
            eprintln!("janner: unknown argument '{other}'\n\n{USAGE}");
            std::process::exit(2);
        }
    }
    // A full-screen app needs a terminal to draw in; say so rather than
    // fail deep in the terminal setup (say, run from a script or a pipe).
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("janner: needs to run in a terminal");
        std::process::exit(1);
    }

    let Some(dir) = files::data_dir() else {
        eprintln!("janner: could not determine the application data directory");
        std::process::exit(1);
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("janner: could not create {}: {e}", dir.display());
        std::process::exit(1);
    }
    // One janner at a time, checked before the db is touched; held until
    // this one exits (see lock.rs).
    let _lock = match lock::acquire(&dir.join(files::LOCK)) {
        Ok(lock) => lock,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };

    // Loaded before the terminal is taken, so an error prints plainly.
    let planner = match db::Db::open_at(&dir.join(files::DB)).and_then(Planner::new) {
        Ok(planner) => planner,
        Err(e) => {
            eprintln!("janner: {e}");
            std::process::exit(1);
        }
    };

    // try_init() enters raw mode and the alternate screen, and installs a
    // panic hook that restores the terminal; ours chains onto it to also
    // show the cursor (hidden outside input lines) and give the mouse back,
    // which ratatui's doesn't know it took. restore() covers every other
    // exit path, so an error never leaves the shell in raw mode.
    let mut terminal = match ratatui::try_init() {
        Ok(terminal) => terminal,
        Err(e) => {
            eprintln!("janner: could not set up the terminal: {e}");
            std::process::exit(1);
        }
    };
    // Pastes as one piece (App::paste), not as keys.
    if let Err(e) = execute!(io::stdout(), EnableMouseCapture, EnableBracketedPaste) {
        ratatui::restore();
        eprintln!("janner: could not set up the mouse: {e}");
        std::process::exit(1);
    }
    // Where the terminal can tell Shift+Enter from Enter (kitty's keyboard
    // protocol: kitty, Ghostty, WezTerm, recent iTerm2), Shift+Enter
    // breaks a note's line; elsewhere Alt+Enter does (App::input_key).
    // Only escape codes that were ambiguous change: Ctrl+H and the like
    // still read as Ctrl plus the letter.
    let enhanced = matches!(terminal::supports_keyboard_enhancement(), Ok(true))
        && execute!(
            io::stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )
        .is_ok();
    let restore_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(
            io::stdout(),
            Show,
            DisableMouseCapture,
            DisableBracketedPaste
        );
        if enhanced {
            let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
        }
        restore_hook(info);
    }));

    let mut app = app::App::new(planner);
    app.use_settings(dir.join(files::SETTINGS));
    let result = run(&mut terminal, &mut app);
    let _ = execute!(io::stdout(), DisableMouseCapture, DisableBracketedPaste);
    if enhanced {
        let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
    }
    let _ = terminal.show_cursor();
    ratatui::restore();

    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

const USAGE: &str = "Usage: janner [--version | --help | <command> ...]

Run without arguments to open the planner.";

fn run(terminal: &mut DefaultTerminal, app: &mut app::App) -> io::Result<()> {
    loop {
        // What `janner add` and the like wrote since the last tick.
        app.catch_up();
        // The frame says where the cursor goes (only input boxes show it),
        // so ratatui shows or hides it once per frame; hiding it here and
        // showing it again after made it flicker. A synchronized update
        // has the terminal show the frame at once, so the cursor doesn't
        // jump to the clock and back each second.
        execute!(terminal.backend_mut(), BeginSynchronizedUpdate)?;
        terminal.draw(|frame| app.draw(frame))?;
        execute!(terminal.backend_mut(), EndSynchronizedUpdate)?;

        if event::poll(std::time::Duration::from_millis(100))? {
            let event = event::read()?;
            app.note_active();
            match event {
                Event::Key(key) if app.handle_key(key) => return Ok(()),
                Event::Mouse(mouse) => app.handle_mouse(mouse, std::time::Instant::now()),
                Event::Paste(text) => app.paste(&text),
                _ => {}
            }
        }
    }
}
