# Development notes

Handoff document for work sessions (human or agent). The repo is the source of
truth for state — this file plus `git log` is all that is needed to resume.

## Session protocol

**Starting a session** (when asked to read this file and continue):

1. Read this file in full, then run `git log --oneline -15`.
2. Check *Now* below for state and next step; confirm the worktree is clean
   (`git status`).
3. Run `./check` (once it exists) to confirm the tree is green before
   changing anything.
4. State briefly what you found and what you will do, then proceed.

**Finishing a session** (when told the session is ending):

1. Update *Now* below (state, next step, blockers).
2. Run `./check` — must be green.
3. Commit everything, including this file's update.

## Now

- State (2026-11-22): backlog 1–5 and 4b done. Tasks, projects and
  sessions live in the db (`janner-core/src/db.rs`, migration step 1) with subtasks,
  repeat rules (`janner-core/src/repeat.rs`) and undo; sessions and detours are
  `janner-core/src/session.rs`; quick add is `janner-core/src/quick_add.rs`. The TUI
  (`src/app/`) is three panes, foldly's way (see *Views*): core's
  `views.rs` decides what the sidebar and each view list, `draw.rs` draws, and the
  `:` palette (once `/`; `/` is search now) and `?` help are copied from Jiary. User docs in
  `docs/user/`.
- `cargo run -- --demo` (debug builds only, `janner-core/src/demo.rs`) fills an
  empty db with made-up projects, tasks, bookings, sessions and notes,
  today's laid out around now, to try the views on (and, later, for
  screenshots). It refuses a db that has tasks.
- Commands for scripts and agents (asked for 2026-12-19, `src/cli.rs`,
  `docs/user/cli.md`): `current`, `find`, `show`, `add [--under]`,
  `note [id] text|-`, `done [id]...`, `book <id> <when>`, `work <id>`,
  `stop` (added 2026-12-19, after v0.1.0), and `agent` (instructions
  for an agent, printed without opening the db; tests check it names
  every command, keeps its escapes and fits 80 columns), so Claude Code
  can log summaries, split tasks and track time straight into Janner.
  Nothing renames, moves or deletes. They run while the TUI is open: no `janner.lock`, one transaction each. The TUI checks
  `PRAGMA data_version` every tick (`App::catch_up`), reloads when
  another connection wrote, and forgets its undo then (undoing could put
  back rows written since). Agent and user don't edit at the same
  moment, so edits needn't merge. Notes from stdin can have line breaks.
- What both front ends share lives in core, so a feature is written once
  (refactored 2026-12-21; before, the TUI and the GUI each kept a copy):
  - `control.rs`: `Key`, `Pane`, `Command`, and `command_for`, the one
    key map. Each front end turns its keys into `Key` and runs the
    `Command` (`App::run`, `Janner::run_command`), its own way (status
    line, notifications). The palette's commands (`commands.rs`,
    `PaletteCommand::run`) and the GUI's right-click menus are
    `Command`s too; a test checks each palette command with a key runs
    what that key does. The front ends keep only what's theirs: the input
    box's and overlays' own keys, the focus view, rating focus 1–5.
  - `handle.rs` (2026-12-21): what each command does, once. `handle`
    takes a `Command` where the selection is (`Here`: planner, cursor,
    settings, focused pane) and returns `Effect`s for the front end to
    carry out in order: `Act` (record and say a change: its own `act`),
    `Open` the box, `Notice`/`Error`, `SaveSettings`, `Select` a row,
    `Undone`, `Then` (more, on the planner after the change), and
    `Front` for what only it does (panes, overlays, scrolling, its
    pickers). Each front end's `run` is `handle` plus an `apply` and a
    `front`; a new shared command goes in `handle`, not in both apps.
    `Cursor::selected_project`/`selected_area`/`add_context` live there.
  - `input.rs`: the input box's `Purpose` (title, placeholder, hint),
    `Planner::save_input` and `after_input` (what to select after,
    `After`), once the change is recorded.
  - `booker.rs`: the booking picker (`Booker`: where it opens, its keys
    → `Step`, its rows' clicks) and `Planner::book_next`. Free time is
    found against every booking, not the focused area's alone.
  - `describe.rs`: what a task's details say (`field_value`,
    `task_facts`).
  - `planner.rs`'s `Clock`: every read of the time goes through
    `Planner::now`/`local_now` (Views too), so tests set the time
    (`Clock::At`); the db's timestamps, the away watch (the machine's idle
    time) and the CLI keep the system's.
- The GUI draws in parts, not 200–400-line functions: `details.rs`
  (the details pane), the panel's `Shown` snapshot and its parts,
  `render_overlay`'s `render_line`/`render_help`/`render_palette`/
  `render_booker`, the timeline's `DayRows` and `timeline_row` cells.
- A workspace (asked for 2026-12-19, toward a GUI, maybe GPUI): the
  `janner-core` library (`janner-core/`) has what doesn't draw or read
  keys (db, tasks, sessions, repeat, quick add, settings, files, lock,
  demo); the `janner` crate at the root is the TUI and the CLI on it.
  One version, `[workspace.package]`. `./check` covers the workspace.
  The front end's state is core's too: `planner::Planner` holds the db,
  everything loaded from it, `today` and the last change (`record`
  after a change through `planner.db`, `undo`, `catch_up`), with the
  lookups (`task`, `running`, `spent`, `missed`, `to_book`, ...);
  `views` has `View`, `Row`, `Heading` and what each view lists, through
  `Views::new(&planner, show_closed)`; `details` a task's fields, as
  text and saved from it. `actions` is every change a front end
  makes (add, edit, note, toggle_status, work_on, stop, book, move_to,
  delete, ...), each returning a `Done`: the change, a summary to show
  ("Deleted x and its 2 subtasks."), the task it was about. The front
  end records it (`planner.record`, or `record_with_last` for a focus
  rating) and adds its own hints ("u undoes"). `booking` finds room for
  a slot (`first_free`, `next_free`, `slot_length`), `days` writes days
  ("tomorrow", "Wed 25 Nov"). The TUI's `App` keeps only UI state: focus,
  selection, the input box, overlays, the mouse. Nothing in core may
  depend on ratatui or crossterm (its Cargo.toml has neither). A GUI
  (GPUI was asked about) would be another crate on core.
- A desktop app, `janner-gui` (asked for 2026-12-19; at parity with the
  TUI the same day, not yet released): GPUI with GPUI Kit's components
  (`gpui-kit = "1"`, longbridge/gpui-kit, once gpui-component), on
  janner-core. Everything it shows and does is core's (`Cursor` for
  where it is, `actions`, `describe`, `booking`, `choices`, `commands`),
  so it and the TUI can't drift; it holds only what a window has:
  `app.rs` (state, startup, saying things, recording changes, running
  commands through core's `handle`), `keys.rs` (a keystroke to a key,
  where it goes: `list_key`, `key_down`), `line.rs` (the input box:
  open, submit, completion, the settings' lines), `pickers.rs` (palette,
  search, project, slot and theme pickers), `timeline_mouse.rs` (the
  booking picker, slots dragged out, bookings moved, a meeting clicked),
  `ticking.rs` (the tick: catch up, pomodoros, calendars, focus rating,
  starting and stopping work), `render.rs` (strip, sidebar, list, details, hints),
  `calendar.rs` (timelines, week, month; dragging books a slot),
  `overlays.rs` (boxes, palette, help, pickers, booking picker, focus
  view), `style.rs` (core's tones in the theme's colours). Typing is
  only ever in a box, so single-letter keys never meet an input; keys
  go through `capture_key_down`, Tab and Shift+Tab through actions in
  the `Janner` key context (GPUI Kit binds Tab to moving focus). Notes:
  Enter saves, Shift+Enter breaks the line (the textarea's
  `submit_on_enter`). The mouse too: click to select, double-click to
  edit, the checkbox for done, buttons, drag the pane borders, drag down
  a timeline to book. It takes `janner.lock` (one Janner at a time) and
  shares `settings.conf`. GPUI needs Rust 1.100 (the maintainer updated
  stable); shaders compile at runtime, so the Command Line Tools are
  enough. `cargo run -p janner-gui`. To see it: the driver (feature
  `driver`) clicks, types and takes screenshots; with HOME set elsewhere
  for demo data, run the built binary, not cargo (rustup lives in HOME):
  `cargo build -p janner-gui --features driver`, then
  `HOME=/tmp/x GPUI_KIT_DRIVER=stdin GPUI_KIT_DRIVER_SIZE=1400x860
  target/debug/janner-gui < script`, lines like `type 3`, `key tab`,
  `click label:Today`, `drag 600 650 600 730`, `screenshot /tmp/a.png`,
  `quit` (gpui-kit.com/docs/driver.md). The hint bar at the foot shows
  only with hints on (`H`). A task's status is a box with
  the TUI's marks drawn (`status_mark`): empty, a dot in progress, a
  tick done, a dash dropped; a click toggles done. The details list every field,
  set or not (a click focuses the pane, and the TUI's way, more fields
  once focused, moved them under the pointer and lost the click);
  clicking `on` opens the booking picker, `e` on it the text. Themes (`themes.rs`, asked for
  2026-12-19): GPUI Kit theme files, each a family of a light and a dark
  theme; GPUI Kit's Default, Janner's Arcanjo (`janner-gui/themes/`,
  built in: the maintainer's brunoarcanjo.com, from `~/dev/personal_blog`
  — Duckquill's variables and `sass/custom.scss`: cream `#fcf5e4` and
  green `#26a269` light, `#202020` and `#8ff0a4` dark, Libron), and any
  in the data dir's `themes/`. `theme` and `appearance`
  (system, light, dark) are in `settings.conf` (core keeps them, so the
  TUI writes them back as they were); the palette's own `theme` and
  `appearance` set them. A theme's font the machine lacks gives way to
  the system's. While working on a task the title
  bar takes the theme's primary (`strip_colors`); detours and the focus
  question keep it white. The question is quiet, the task's name bold.
  The strip is the window's title
  bar (GPUI Kit's `TitleBar`, the system's hidden: white, traffic lights
  at its start, it moves the window). The strip's task name selects the running task in a view that lists it
  (`Cursor::go_to`: the view, else Today, its project, Projects). In
  the calendars, a selected day's details list its tasks under its
  schedule, booked or only due (both front ends). The sidebar takes its pane's
  width explicitly (GPUI Kit's `Sidebar` is 255px unless told). Long notes
  and field values wrap (`min_w_0` on the flex item: otherwise it is as
  wide as its longest line). A subtask's name, and a subtask's parent in
  its status line, select that task (`go_to_task`, as the strip's name).
  The focus view fades the panes to 12% (a veil over them dims boxes
  but GPUI leaves their text bright). Clocks are `00:42:07`. The
  icon (`janner-gui/icon/`, 2026-12-19): a J on Arcanjo's cream, a green
  block over an ink one in its open side, squared off with its hook; `make-icon.sh` draws `icon.png` (AppKit,
  `make-icon.swift`) and `Janner.icns` for a bundle, none yet. The app
  sets the PNG as its Dock icon at start (`dock_icon`), as `cargo run`
  has no bundle to carry it. Janner.app (2026-12-19): `janner-gui/bundle.sh` builds
  it (the release binary, `icon/Janner.icns`, an Info.plist with the
  workspace version, signed ad hoc; `--install` puts it in Applications);
  the release's `app` job zips it per Mac CPU, and the release goes out
  without it if it fails; `install.sh --app` installs it. Not notarized.
  The menu bar item (2026-12-19, the first of the "work companion"
  ideas: menu bar, the away prompt, a day log, nudges): `menubar.rs` is
  AppKit's side (an `NSStatusItem`; an Objective-C target class sends a
  clicked item's tag down an async channel), `status.rs` what it says
  (`title`, `menu`: functions of the planner and the time, tested) and
  does (`Janner::menu_pick`); refreshed on the tick, AppKit touched only
  on change. `Planner::booked_now` (core) feeds Booked now. With it,
  closing the window hides the app (`on_window_should_close`). Its
  clicks weren't driven live (menus need accessibility access): the
  tests cover what each item does.
  Not yet looked at: the dark theme, Linux.
- Next: backlog 6 (looking back): Jiary's week and month views and
  rewind over Janner's sessions, with interruptions per period.
- Typing happens in a box in the top half of the screen (asked for
  2026-11-22), wrapped to up to 6 rows, its hints and errors at its
  foot; the frame sets the cursor, which stopped it flickering.
- Notes are multi-line (asked for 2026-12-19): `Shift+Enter` breaks the
  line, chosen over Alt+Enter by the maintainer (Ghostty). It needs
  kitty's keyboard protocol, pushed in `main.rs` only where
  `supports_keyboard_enhancement` says so, with just
  DISAMBIGUATE_ESCAPE_CODES (Ctrl+letters still read as before);
  Alt+Enter does it elsewhere. `modal::text_rows` wraps each line on its
  own rows; Up, Down, Home, End move by them, using the width
  `draw` recorded (`input_width`). Bracketed paste (`App::paste`): into
  the open box whole (line breaks kept in a note, spaces elsewhere),
  into a picker as typed, else nowhere, since as keys a paste's line
  break saved the box and its letters ran as commands.
- Settings (asked for 2026-11-22, `janner-core/src/settings.rs`): `settings.conf`
  in the data dir, Jiary's `key=value` format, junk ignored, written via
  a temp file. For now the sidebar and details widths in percent
  (10–40, 15–50; the list keeps 30%), set with `<` `>` or by dragging a
  border, saved as they change. In percent so they carry across screens
  when the file is synced.
- The mouse (asked for 2026-11-22, `app/mouse.rs`): `draw` records in
  `App::hits` what's on each line of each pane, scrolling included, and
  clicks and the wheel act on that. Click selects and focuses, a double
  click (400 ms) opens, the wheel moves the selection (scrolls the
  details), the strip opens the focus view. Capture is on from start;
  the panic hook gives it back. List rows no longer wrap, so a line is a
  row.
- The maintainer uses Outlook and Google Calendar (2026-11-01): both
  publish read-only ICS links, so item 7 covers reading them.
- Decided 2026-11-22: projects are a table, and subtasks and repeating
  tasks are in the first version (see *Tasks*). Tags stay a later
  addition (see *Growing the schema*).
- Decided 2026-11-22: **Janner tracks time itself** instead of handing
  off to Jiary (see *What it is* and *Time tracking*). Jiary stays a
  standalone app with no knowledge of Janner.

## Design

### What it is

A ratatui TUI for planning and doing: tasks, projects and a calendar,
with time tracking on the tasks, for people who need both. Its time
tracking is the core of [Jiary](../jiary) (`~/dev/jiary`), built in.

The two apps are independent (decided 2026-11-22). Jiary stays a
standalone time tracker, for people who already have their own way of
managing work. Janner doesn't run, read or depend on it, and Jiary
doesn't know about Janner. Janner's code starts as a copy of Jiary's
where it fits (sessions, forms, period views, search, theme, palette)
and is free to diverge; fixes are ported by hand when they matter to
both. There's no import from a Jiary db.

### Time tracking

What Janner takes from Jiary, adapted to sessions that belong to tasks
(settled with the maintainer 2026-11-22):

- **Sessions:** `sessions(id, started_at, ended_at, task_id, activity,
  detour, focus)`, with at most one running (a trigger, as in Jiary).
  A session is either **work**, on a task, or a **detour**:
  `detour` is `interruption`, `break` or `meeting`, with no task and no
  activity. A check constraint keeps them apart (`task_id IS NULL` exactly
  when `detour IS NOT NULL`), so `detour` can't turn into a second
  activity field: it only says which kind of step away it was. A work
  session's project is its task's, read through the task, so time
  follows a task that moves.
- **Activities** are free text, as in Jiary, and optional (nullable)
  everywhere. A task has one (`tasks.activity`), set with quick add's
  `@writing`; a project can have a default (`projects.activity`, set on
  its rename line, `janner @programming`). A work session copies its
  activity when it starts, from the task, else its parent, else its
  project, else none; so changing a task's activity later doesn't
  rewrite its history. `Tab` completes an `@` word from the activities
  used before, most recent first.
  Looking back shows sessions without one as "no activity".
- **Keys:**
  - `w` on a task starts work on it and marks it doing (shown as *in
    progress*, `[~]`, so it doesn't read as running). Pressed while
    something else runs, it ends that and starts this (chaining, with
    the focus window for the one ended); on the task that's running,
    it stops.
  - `W` anywhere opens a `Work on:` line, quick add's: `fix the printer
    p:home @admin` makes the task and starts on it at once, ending what
    was running. There's no session without a task; impromptu work is a
    task too, so it's there afterwards in its project. (`w` on a heading
    does nothing: one key, one meaning.)
  - `s` stops the running session, from anywhere. Marking doing by hand
    goes: starting work does it.
  - `x` on the running task marks it done and stops.
  - `i`, `b`, `m`: an interruption, a break, a meeting (detours), each
    ending what runs; `r` resumes the last work session's task. Jiary's
    interruption counter (its `i`) and its Disruption are gone: an
    interruption is a detour, and counting them is counting those.
  - `[` `]` (moving the running session's start) clash with the week's;
    `{` `}` instead, unless something better comes up.
- **Focus:** a 1–5 rating (Jiary's 1–3 was too coarse, the maintainer
  found; 2026-11-22) in the 5 seconds after a work session ends, shown
  as a draining bar in the strip. During that window `1`–`5` rate and
  don't pick views (decided 2026-11-22); after it, they pick views
  again.
- **Notes are the task's**, nothing per session (decided 2026-11-22):
  a log, `notes(id, task_id, created_at, text)`, so the details show
  them by day (asked for 2026-11-22). `n` writes one, during a session
  on the task or any time; in the details `e` rewrites one (keeping its
  date), empty deletes it. They stay last in the details, which scroll
  (`Ctrl+D` `Ctrl+U`); a task's sessions show above them, all of them,
  by day. Both newest first (the maintainer's choice, 2026-11-22).
- **Undo** is the one `u`, for task and session changes alike.
- **Focus view** (asked for 2026-11-22, `app/focus.rs`): `f` puts the
  running session in a panel over a dimmed Janner, 70% of the width and
  90% of the height so nothing in it is cut off (every
  cell redrawn dark grey, then the panel): a large clock at the top (a
  3×5 block font), time against the estimate, the task, and its notes
  in the rest, by day, newest first. Only
  the session's keys work there, on the running task; `f`/`Esc` leave.
- Clarity (asked for 2026-11-22): headings can't be picked in the lists
  (`move_by` steps over them; a day stays pickable in the calendars);
  groups have a rule and a blank line before them; a task's details are
  right-aligned (`list_row_line`), the title keeping 20 columns before
  they're cut. `H` toggles the explanations (`settings.hints`). The
  details show only set fields until focused, sections ruled.
- Behind any box or picker (the input box, the palette, the project
  picker, the booking picker, help), Janner fades as it does behind the
  focus view (`draw::dim`), so only the box stands out.
- **Shown:** a strip above the panes with the running session
  (`● 0:42  write the release notes · janner · Programming`), then the
  focus bar; a `●` on the running task in the list; time spent beside
  the estimate (`1h10/2h`); the task's sessions and totals in the
  details pane.
- **Time spent**, by summing sessions: per task (with its subtasks)
  against its estimate, per project, and per repeat series (the tasks
  sharing a `series_id`).
- **Interruptions** are counted and timed per day, week and month in
  looking back, from the interruption detours; not per task.
- **Time is never lost to a delete:** a task or project with sessions
  can't be deleted, only dropped or archived. Without sessions, deletes
  work as now.
- **Looking back:** Jiary's week and month views and its `/rewind`
  search over past days, with Janner's tasks and projects in place of
  Jiary's free-text names.
- **Left out for now:** the Pomodoro, sleep and mood, the cat, and
  Jiary's question after time away from the keyboard. Any of them can be
  copied over later.

### Pomodoros

- Asked for 2026-12-20 (`janner-core/src/pomodoro.rs`): off, hard or
  soft, with work and break minutes, in settings.conf and set by
  `:pomodoro`'s line (`soft 25/5`, `hard`, `50/10`). Nothing is kept
  but the settings: the phase is read off the sessions
  (`Planner::pomodoro`), a stretch counting from its work session's
  start, a break being the pomodoro's when it began as a stretch ended.
  `pomodoro_since` (set when the mode changes, in whole seconds as the
  db keeps times) leaves out work from before. Hard steps
  (`pomodoro_step`) run on each front end's tick, from when they were
  due, so a closed Janner catches up; they're recorded, so `u` undoes
  them. Soft only shows: the GUI's strip turns `success` once earned (`info` where
  success is the accent's, as in Arcanjo: `style::earned`),
  `warning` once the break's over; the menu bar marks `✓`/`!`.

### Bookings

- No default length (2026-12-20, migration step 7): a booking with no
  length given has `minutes = 0` (`task::NO_LENGTH`; it was 30). It
  adds nothing to time booked, shows on its start's row on a timeline
  (or only in the day's list, untimed), and is met by any work that day.
  The picker (`o`) still offers `SLOT_DEFAULT`, 30 minutes, when the
  task doesn't say how long it needs.

- On the GUI's timelines (2026-12-20): drag a booking to move it, its
  last row to resize (`Janner::moving`, core's `move_booking`, undoable;
  a click without a move picks its task); now is a red line at the
  minute; the night (`booking::is_night`, before 07:00 and from 22:00)
  is tinted, its hours dimmer in the TUI too.
- A timer left running (2026-12-20): while work runs, the GUI and the
  TUI note the last input at most a minute apart in `last_active`;
  the GUI, opening with that work still running `away_minutes` past it,
  puts up the away question for the stretch since (away.rs's
  `ask_about_left_running`), so `s` ends it at the last use.

Decided with the maintainer 2026-11-22. A task has one due date, the
latest it must be done by, and any number of bookings: time set aside
to work on it, as a task may take several sittings before it's done.

- `bookings(id, task_id, day, start, minutes, dismissed)`: a day, an
  optional start time, a length in 15-minute steps (30 by default, 15
  at least; the db checks it). They go with their task (cascade, undone
  with it).
- Booked with quick add's `on:` (repeatable: `on:mon 14:00 45m`), `t` /
  `T` (today, tomorrow; again takes it off), or the details' *on* field
  (comma-separated). Editing replaces the bookings from today on; the
  past ones are history and stay.
- How a passed booking went, by the work on the task (and its subtasks)
  that whole day, not only in the slot: **met** (at least as long),
  **short** (some), **missed** (none). Today's *Missed* lists tasks with
  missed bookings until they're booked again from today or let go
  (`z`, `dismissed`). *Needs booking* lists open tasks with a due date
  and less booked from today than their estimate still lacks (or
  nothing booked, with no estimate).
- Seen at a glance: a vertical timeline of the day (a row per half
  hour, an hour when short of room; booked rows filled, the task's name
  where it starts, now marked), beside Today's tasks and under each day
  of the Week (`draw::timeline`). The whole day, midnight to midnight
  (the `day_start`/`day_end` setting went, 2026-12-20: an arbitrary
  range hid evening bookings); half a day in sight, opening where
  `Views::timeline_opens` says: an hour before now on today, else 08:00
  (`DAY_OPENS`) or the first booking. Book next searches from now on
  today, from `DAY_OPENS` on other days, up to midnight.
- Booking a slot (asked for 2026-11-22, `app/booker.rs`): `o` opens a
  picker on the day's timeline, the slot at the next free time, as long
  as the task still needs (capped at 2h); `O` books that at once, today;
  dragging across a timeline (Today's, the week's) books the selected
  task there. Overlaps are allowed, shown red. In the picker, typed
  digits jump to a time (`booker::typed_time`; kept while they can still
  become one, so `93` waits for `930`).
- Next, asked for: a view of how the day is actually going (sessions
  against bookings, as it happens).

### Tasks

- Fields: title, project, parent (for subtasks), status (todo,
  doing, done, dropped), due date (and an optional due time), estimate
  (minutes), repeat rule, created and done times; and its bookings (see
  *Bookings*). No priorities at first: bookings do most of their job.
- **Projects are a table** (decided 2026-11-22): `projects(id, name,
  notes, created_at, archived_at)`, names unique ignoring case. A rename
  is one row, so every task follows it; archiving hides a project and its
  tasks from the views without deleting anything. Deleting a project
  keeps its tasks, without a project. Quick add's `p:name` picks the
  project by name and creates it when there's none (unarchiving an
  archived one).
- **Subtasks, one level** (decided 2026-11-22): a subtask has a
  `parent_id` and no subtasks of its own. It's always in its parent's
  project (moving the parent moves them) and can't repeat. Deleting a
  task deletes its subtasks; undo brings both back.
- **Repeating tasks** (decided 2026-11-22): a `repeat` rule, written in
  quick add as `every:` with `day`, `weekday` (Mon–Fri), `week`, `month`,
  `year`, weekdays (`mon,thu`), or a count (`2d`, `3w`, `6m`). A repeating
  task needs a day: without `on:` or `due:` it's booked for the rule's
  first day from today. Marking it done or dropped (dropping skips an
  occurrence) creates the next one in the same transaction: the same
  title, project, estimate and rule (not its notes, which are the
  history of the one done), with its subtasks reset to
  todo; its due date and bookings move by the same shift, to the rule's
  next day after the earliest of them that is also after today (so a
  late finish doesn't pile up past occurrences). The finished one keeps its id
  and loses its rule, so reopening it doesn't fork the series. Each
  occurrence is its own task; `series_id`, the first
  occurrence's id, ties them together (set on the first when the second
  is made; not a foreign key, so deleting the first keeps the series).
  Each subtask is a series of its own the same way. Monthly on the 31st falls
  back to the month's last day and stays there.
- **Undo** reverts the last change, like Jiary's `u`: the db layer
  returns what each change touched, and undo writes it back, task ids
  included.
- Quick add, in the style of Jiary's `/rewind` search, so the two read
  alike: `write release notes p:jiary due:fri on:mon est:1h every:week`.
  Words with a prefix set fields; the rest is the title. Quotes make a
  phrase (`p:"side project"`), and a quoted word is title text even when
  it looks like a prefix. Editing a task opens the same line, filled in
  from the task, so clearing a field is deleting its word.

### Views

- **Today:** doing (with no day), overdue, and today's tasks; today's
  calendar events with item 7.
- **Overview** (decided 2026-11-22: Today was doing too much): what
  needs a decision, `App::attention`: overdue, missed, needs booking, in
  progress with no day, the Inbox's first few; a summary line; its
  sidebar count red while something's overdue. Janner opens on it.
- **Today** is only today: its tasks, a line pointing to the Overview
  when it has something, and how the day's going (`day_summary`), with
  what was worked shown as a thin strip beside the bookings in its
  timeline (`worked_spans`; a Worked lane until 2026-12-21, when it went:
  it halved the timeline and was mostly empty while planning; the full
  worked picture is for a review view, to come). The strip is on every
  day's timeline (the week's columns, a day's in the details), not
  Today's alone; the booking picker's has none. Today's and Tomorrow's
  timelines sit under their tasks, centred (40 wide in the TUI), the
  tasks above scrolling on their own.
  This is the "how the day is going" view; there's no separate Day.
- **Tomorrow** (asked for 2026-11-22: the maintainer plans the next day
  at the end of the one before): tomorrow's tasks and timeline, what's
  left from today, what needs booking; `a`, `o`, `O` plan for tomorrow.
- **Upcoming** went (2026-12-19): the Week shows the days ahead
  better; `1`–`7` are the views now.
- **Week:** a column a day, `[` `]` for other weeks; events with item 7.
  Each column is the day, its tasks (the same room in every column, so
  the hours line up), then its timeline. The details: in the Week, the
  selected task, or the day with its timeline while the day itself is
  selected; in the Month, always the day (`draw_day`, not focusable),
  to book on. Dragging on any timeline opens the slot picker
  (`app/slotpick.rs`): an open task, or a new one made in the slot.
- **Month** (asked for 2026-11-22): a box a day, 4–6 weeks of them
  (`views::month_grid`), `[` `]` for other months. Its days are
  `columns` like the week's, so selection, `a`, the mouse and the
  details work the same; `j` `k` go on to the next or previous week.
- **Inbox** (asked for 2026-11-22): the tasks with no project yet,
  `View::INBOX` (`Project(None)`), first in the sidebar and `1`. New
  tasks land there unless they say `p:`; the Overview shows its first few. Sorting
  it: `p` a fuzzy project picker (`app/picker.rs`, a new name makes a
  project), `t` / `T` today / tomorrow (again: no day). `a` stays add.
  `c` captures (asked for 2026-11-22): a task into the Inbox from
  anywhere, the view and selection left as they are.
- **Projects:** tasks by project; each project has its own entry too.
- **Panes** (decided 2026-11-22, Janner being made for a full screen),
  copied from foldly (`~/dev/foldly`): a sidebar of the views and the
  projects with open counts, the list of whichever is selected (moving
  in the sidebar shows each as it goes), and a details pane for the
  selected task (a summary of the view when the sidebar is focused),
  hidden under 100 columns. `Ctrl+H`/`Ctrl+L` move focus left and right,
  as the maintainer does between Neovim windows (in raw mode crossterm
  reads Ctrl+H as itself, not Backspace); `Tab` switches, `Enter` opens
  the sidebar's entry, `Backspace` goes back. The focused pane has the
  heavy accent border. The details are focusable too (asked for
  2026-11-22): `j` `k` pick a field (`janner-core/src/details.rs`, the
  pane's selection in `app/details.rs`), `e` edits it
  alone on the input line, empty clears it; a field is saved through
  `edit_task` with the rest of the task as it was. They can't be
  focused while hidden (`draw` records whether they were shown).
- The date views show a top-level task on each day it's booked and on
  its due day (`App::days_of`); subtasks show under their task. Only the
  due date makes a task overdue (`views::overdue`).
- The running session, once there is time tracking, in a strip above
  the panes, as on Jiary's main screen.
- Jiary's look and keys where they fit: the theme, the palette (`:`),
  modals, status-line hints, `?` help. Copied, not shared (see *What it
  is*).

### Calendars

The maintainer's calendars are Google and Outlook.

1. ICS subscription URLs, read-only. Google: Settings → the calendar →
   *Integrate calendar* → "Secret address in iCal format". Outlook:
   Settings → Calendar → *Shared calendars* → *Publish a calendar* → the
   ICS link (a work or school Microsoft 365 admin can turn publishing off;
   then only the Graph API reaches it). One HTTP request and parsing;
   repeating events expanded with the `rrule` crate. Fetched on start and
   every few minutes, cached on disk.
2. Writing (tasks shown as events, events created from Janner): the
   Google Calendar API and Microsoft Graph, with OAuth (device-code
   sign-in, tokens kept on disk). Neither offers plain CalDAV, so there's
   no simpler middle step for these two. Only if reading falls short.

Janner touches the network only for calendars, and only when one is
configured.

### Syncing between machines

The maintainer moves between two machines with `jsync` (`~/dev/jsync`),
a personal script outside both apps: quit, `jsync offload`, then on the
other machine `jsync pull`. It dumps the apps' databases as SQL into a
git commit. Janner has no sync of its own, but keeps its data dir easy
to sync:

- **Secrets in a file of their own**, `secrets.conf` in the data dir: ICS
  "secret address" URLs and, later, OAuth tokens. Never in the settings
  file or the db, which are synced; `jsync` skips it, so each machine is
  set up once.
- **The calendar cache in its own folder** (`cache/`), which isn't
  synced: each machine fetches its own.
- **What's synced is a fixed list:** `janner.db` (as a dump),
  `settings.conf` and `last_seen` if Janner keeps one, the names Jiary
  uses. Anything else in the data dir stays on its machine.
- **The db stays one plain file** while Janner is closed: SQLite's default
  rollback journal, not WAL (or WAL checkpointed and removed on exit).
- **Migrations by `PRAGMA user_version`** (see *Growing the schema*).
  `.dump` doesn't carry `user_version`, so `jsync` records it beside the
  dump and sets it on restore; keep the version the only schema state
  outside the tables.

### Growing the schema

Tags aren't in the first version, and later features like them must be
addable without disturbing what's there:

- Migrations from day one: numbered steps, each run once, the database's
  `PRAGMA user_version` recording how far it got. A new feature is a new
  step; an old database runs the steps it hasn't had.
- Each later feature is an addition: tags a `task_tags(task_id, tag)`
  table, say. (Subtasks, `parent_id`, and repeating tasks, `repeat`, were
  pulled into step 1 before any release.)
- Task ids are permanent (never reused or renumbered): sessions point at
  them, and a reused id would hand one task's time to another.
- Quick add grows by new prefixes (`#tag`) without changing the existing
  ones.
- Backups (2026-12-20, `janner-core/src/backup.rs`): `Db::open_at`
  copies the db (`VACUUM INTO`, by way of a `.partial` name) into
  `backups/` before running migration steps on an existing db
  (`janner-before-vN-DATE.db`, kept), and once a day
  (`janner-DATE.db`, the last 14 kept); the GUI also on its first tick
  past midnight. A failed copy never stops the open. `backups/` and
  `last_active` stay on the machine (files.rs).

### Repos

Separate from Jiary: own version, tags, release workflow and install line.
Same layout as Jiary: `src/`, `docs/user/`, `docs/dev/`, `./check`,
`install.sh`, `.github/workflows/release.yml`.

## Backlog

Each item should be startable from its scope note alone.

- [x] **1. Scaffold.** `cargo init` (edition 2024), ratatui + crossterm +
      rusqlite (bundled) + chrono, a main loop like Jiary's (`main.rs`:
      init/restore, panic hook, 100 ms poll), `./check` (fmt, clippy -D
      warnings, build, test) and the single-instance lock, copied from
      Jiary. A data dir of its own (`dirs::data_dir()/janner`), laid out
      for `jsync` (see *Syncing between machines*).
- [x] **2. Tasks and projects in the db.** `projects(id, name, notes,
      created_at, archived_at)` and `tasks(id, title, project_id,
      parent_id, status, due, due_time, estimate_minutes, repeat,
      created_at, done_at, series_id)` as migration step 1 (see *Growing the schema*;
      `id INTEGER PRIMARY KEY AUTOINCREMENT`, so ids are never reused).
      Add, edit, change status (with repeats rolling forward), delete;
      projects renamed, archived, deleted; undo for the last change. A
      plain task list in the TUI to try it on.
- [x] **3. Quick add.** The prefixes above, parsed in a pure module with
      unit tests; dates as `today`, `tomorrow`, weekday names (the next
      one, never today), `YYYY-MM-DD`; estimates as `30m`, `1h`, `1h30`;
      repeats as in *Tasks*.
- [x] **4. Views.** Today, Upcoming and Projects, with the palette and
      help; then the Week calendar (tasks only until item 7).
- [x] **4b. Panes.** The single view became sidebar, list and details,
      foldly's navigation; notes written with `n`.
- [x] **5. Time tracking.** Sessions as in *Time tracking*: the table
      (in migration step 1 while the maintainer's db is still disposable,
      else a new step), with `tasks.activity`, `projects.activity` and
      quick add's `@`; Jiary's `db.rs` session code and `session.rs`
      copied over and adapted (its start form isn't needed). `w`, `W`,
      `s`, detours and resume, focus, undo; the strip above the panes;
      time spent against the estimate on tasks, projects and series.
      Tasks and projects with sessions can't be deleted.
- [ ] **6. Looking back.** Jiary's week and month views and `/rewind`
      (`period.rs`, `summary.rs`, `search.rs`, `app/period_view.rs`,
      `app/rewind.rs`, `app/graphs.rs`), copied and adapted to tasks and
      projects.
- [ ] **7. ICS calendars.** URLs in `secrets.conf` (the maintainer's:
      Google and Outlook), fetched and cached in `cache/`; events in Today
      and Week;
      a clear message when a URL fails (say, publishing turned off).
- [ ] **8. Releases.** README with pictures, user manual, release workflow
      and `install.sh`, modeled on Jiary's. Done but the pictures
      (2026-12-19, v0.1.0): `install.sh` and
      `.github/workflows/release.yml` are Jiary's, renamed; the workflow
      also checks the tag against `Cargo.toml`'s version. Release notes
      in `docs/releases/<tag>.md`. To release: bump `Cargo.toml`, write
      the notes, `./check`, commit, push, then the maintainer tags.

## Conventions

Jiary's, unless a reason comes up: errors through one place and shown on
the status line; draw never queries the db; small commits, one concern
each; user-facing behavior documented in `docs/user/`; `./check` green
before every commit. Tags are pushed by the maintainer.
