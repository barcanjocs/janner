mod app;
mod db;
mod files;
mod lock;
mod quick_add;
mod repeat;
mod session;
mod task;
mod theme;

use std::io::{self, IsTerminal};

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
            println!("{USAGE}");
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

    let db = match db::Db::open_at(&dir.join(files::DB)) {
        Ok(db) => db,
        Err(e) => {
            eprintln!("janner: {e}");
            std::process::exit(1);
        }
    };

    // try_init() enters raw mode and the alternate screen, and installs a
    // panic hook that restores the terminal; ours chains onto it to also
    // show the cursor (hidden outside input lines). restore() covers every
    // other exit path, so an error never leaves the shell in raw mode.
    let mut terminal = match ratatui::try_init() {
        Ok(terminal) => terminal,
        Err(e) => {
            eprintln!("janner: could not set up the terminal: {e}");
            std::process::exit(1);
        }
    };
    let restore_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(io::stdout(), Show);
        restore_hook(info);
    }));

    let mut app = app::App::new(db);
    let result = run(&mut terminal, &mut app);
    let _ = terminal.show_cursor();
    ratatui::restore();

    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

const USAGE: &str = "Usage: janner [--version | --help]

Run without arguments to open the planner.";

fn run(terminal: &mut DefaultTerminal, app: &mut app::App) -> io::Result<()> {
    // Hidden at startup; cursor_position() says where the cursor belongs
    // each frame (only input lines show it).
    terminal.hide_cursor()?;
    loop {
        terminal.draw(|frame| app.draw(frame))?;
        // set_cursor_position moves the cursor but does not show it, so
        // show it explicitly.
        match app.cursor_position(terminal.size()?.into()) {
            Some(pos) => {
                terminal.show_cursor()?;
                terminal.set_cursor_position(pos)?;
            }
            None => terminal.hide_cursor()?,
        }

        if event::poll(std::time::Duration::from_millis(100))?
            && let Event::Key(key) = event::read()?
            && app.handle_key(key)
        {
            return Ok(());
        }
    }
}
