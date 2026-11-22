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

- State (2026-11-22): backlog 1–3 done. Tasks and projects live in the
  db (`src/db.rs`, migration step 1) with subtasks, repeat rules
  (`src/repeat.rs`) and undo; quick add is `src/quick_add.rs`. The TUI
  is one plain list of every task by project (`src/app/`), there to try
  the db on until the views replace it. User docs in `docs/user/`.
- Next, in order: backlog 4 (views: the list's keys carry over; add `?`
  help and the `/` palette from Jiary), then 5 (Jiary handoff, once
  Jiary's backlog L is released).
- Not yet: a task's notes have a column but no way to edit them (item 4,
  likely a multi-line modal like Jiary's notes); a long input line
  doesn't scroll sideways.
- The maintainer uses Outlook and Google Calendar (2026-11-01): both
  publish read-only ICS links, so item 7 covers reading them.
- Decided 2026-11-22: projects are a table, and subtasks and repeating
  tasks are in the first version (see *Tasks*). Tags stay a later
  addition (see *Growing the schema*).

## Design

### What it is

A ratatui TUI for tasks and a calendar, the counterpart of
[Jiary](../jiary) (`~/dev/jiary`): Janner holds what you mean to do,
Jiary records what happened. Each works alone; together, `j` on a task
starts a Jiary session on it, and Janner shows the time Jiary logged
against it.

### Working with Jiary

- **One contract: Jiary's command line.** Neither app opens the other's
  database. Jiary's side is its backlog item L, done on Jiary's `main` for
  1.2.0 (not yet released); `~/dev/jiary/docs/dev/cli.md` is the
  reference, stable within Jiary 1.x from 1.2.0. Commands Janner uses:
  - `jiary start --activity A --project P --task T --ref janner:<id>
    --json`: ends the running session and starts this one, with or
    without a running Jiary (it writes the db only), or leaves an
    identical one running; prints `{"started": bool, "session": {…}}`.
  - `jiary status --json`: what's running.
  - `jiary log --ref janner:<id> --json`: the sessions for a task.
- **`j` on a task:** if no Jiary runs (its lock, `jiary.lock` in Jiary's
  data dir, isn't held), run `jiary start …`, then suspend Janner's TUI
  and run `jiary` in the same terminal, resuming when it quits (like `git
  commit` opening an editor). If one runs, `jiary start …` alone; the
  running Jiary reloads when its db changes. Without `jiary` on the PATH,
  `j` is hidden.
- **The link is the ref**, `janner:<task id>`, stored on Jiary's session.
  Project and task names are passed too, for Jiary's own views, but
  Janner never matches on them: Jiary's `/rename` can change them.
- **Time spent:** `jiary log --ref …` per task gives actual time against
  the estimate. Cached in memory, refreshed when a task's view opens.
- **Projects are Janner's table, Jiary's text** (2026-11-22). Janner
  passes a project's current name as `--project`, and its task's title as
  `--task`; for a subtask, the subtask's title, its ref its own id.
  Nothing on Janner's side reads those names back, so:
  - A project's time is the sum over its tasks' refs, from one `jiary
    log --json` grouped by ref, not `log --project`, which a rename or a
    name typed differently in Jiary would split. A task's time includes
    its subtasks'.
  - Renaming a project or a task in Janner leaves Jiary's past sessions
    under the old name, so Jiary's own views show two names. Fine for
    Janner; for Jiary, its backlog N: `jiary rename --project FROM TO`,
    and `--task TO --ref janner:<id>` for a task (by ref, since titles
    repeat across a series), which Janner runs after a rename when the
    Jiary it finds has it. Until then, Jiary's `/rename` by hand.
  - Sessions started in Jiary itself have no ref, so Janner doesn't count
    them. Deliberate: matching on names is the fragile link the ref
    avoids.
  - Each repeat occurrence is its own task and ref; a series' time is
    the sum over the refs of the tasks sharing its `series_id`.
- **Versioning:** Janner checks `jiary --version` and needs the version
  that shipped L; an older Jiary means no `j`, with a hint why.

### Tasks

- Fields: title, project, parent (for subtasks), notes, status (todo,
  doing, done, dropped), due date, scheduled day (when you mean to do it,
  separate from when it's due), estimate (minutes), repeat rule, created
  and done times. No priorities at first: the scheduled day does most of
  their job.
- **Projects are a table** (decided 2026-11-22): `projects(id, name,
  notes, created_at, archived_at)`, names unique ignoring case. A rename
  is one row, so every task follows it; archiving hides a project and its
  tasks from the views without deleting anything. Deleting a project
  keeps its tasks, without a project. Quick add's `p:name` picks the
  project by name and creates it when there's none (unarchiving an
  archived one). Jiary still gets the name as text.
- **Subtasks, one level** (decided 2026-11-22): a subtask has a
  `parent_id` and no subtasks of its own. It's always in its parent's
  project (moving the parent moves them) and can't repeat. Deleting a
  task deletes its subtasks; undo brings both back.
- **Repeating tasks** (decided 2026-11-22): a `repeat` rule, written in
  quick add as `every:` with `day`, `weekday` (Mon–Fri), `week`, `month`,
  `year`, weekdays (`mon,thu`), or a count (`2d`, `3w`, `6m`). A repeating
  task needs a day: without `on:` or `due:` it's scheduled for the rule's
  first day from today. Marking it done or dropped (dropping skips an
  occurrence) creates the next one in the same transaction: the same
  title, project, notes, estimate and rule, with its subtasks reset to
  todo; scheduled moves to the rule's next day after the old one that is
  also after today (so a late finish doesn't pile up past occurrences);
  due keeps its distance from scheduled. The finished one keeps its id
  and loses its rule, so reopening it doesn't fork the series. Each
  occurrence is its own task (and Jiary ref); `series_id`, the first
  occurrence's id, ties them together (set on the first when the second
  is made; not a foreign key, so deleting the first keeps the series).
  Each subtask is a series of its own the same way. Monthly on the 31st falls
  back to the month's last day and stays there.
- **Undo** reverts the last change, like Jiary's `u`: the db layer
  returns what each change touched, and undo writes it back (task ids
  included, so refs stay valid).
- Quick add, in the style of Jiary's `/rewind` search, so the two read
  alike: `write release notes p:jiary due:fri on:mon est:1h every:week`.
  Words with a prefix set fields; the rest is the title. Quotes make a
  phrase (`p:"side project"`), and a quoted word is title text even when
  it looks like a prefix. Editing a task opens the same line, filled in
  from the task, so clearing a field is deleting its word.

### Views

- **Today:** scheduled for today, overdue, and today's calendar events.
- **Upcoming:** by day, the next weeks.
- **Week:** a calendar of events and scheduled tasks.
- **Projects:** tasks by project.
- Shared with Jiary in look and keys: the theme, the `/` palette, modals,
  status-line hints, `?` help. Copied from Jiary at first; a shared crate
  only once both apps change the same pieces the same way (then a git
  dependency at a pinned version).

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
configured. Jiary stays offline.

### Syncing between machines

The maintainer moves between two machines with `jsync` (`~/dev/jsync`),
a personal script outside both apps: quit, `jsync offload`, then on the
other machine `jsync pull`. It dumps Jiary's and Janner's databases as
SQL into one git commit, since Jiary's sessions point at Janner's tasks
and the two must move together. Janner has no sync of its own, but keeps
its data dir easy to sync:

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
- Task ids are permanent (never reused or renumbered): Jiary's sessions
  point at them as `janner:<id>`.
- Quick add grows by new prefixes (`#tag`) without changing the existing
  ones.

### Repos

Separate from Jiary: own version, tags, release workflow and install line,
so neither release can break the other. Same layout as Jiary: `src/`,
`docs/user/`, `docs/dev/`, `./check`, `install.sh`,
`.github/workflows/release.yml`. Testing the handoff: a fake `jiary`
script in tests records the commands it gets; a manual run against the
real `jiary` before each release.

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
      parent_id, notes, status, due, scheduled, estimate_minutes, repeat,
      created_at, done_at, series_id)` as migration step 1 (see *Growing the schema*;
      `id INTEGER PRIMARY KEY AUTOINCREMENT`, so ids are never reused).
      Add, edit, change status (with repeats rolling forward), delete;
      projects renamed, archived, deleted; undo for the last change. A
      plain task list in the TUI to try it on.
- [x] **3. Quick add.** The prefixes above, parsed in a pure module with
      unit tests; dates as `today`, `tomorrow`, weekday names (the next
      one, never today), `YYYY-MM-DD`; estimates as `30m`, `1h`, `1h30`;
      repeats as in *Tasks*.
- [ ] **4. Views.** Today, Upcoming and Projects, with the palette and
      help; then the Week calendar (tasks only until item 7).
- [ ] **5. Jiary handoff.** Needs Jiary 1.2.0 (L is done on Jiary's
      `main`; until it's released, test against a `cargo build` of it). `j` as above; the
      fake `jiary` in tests.
- [ ] **6. Time spent.** Actual against estimate per task, from `jiary log`.
- [ ] **7. ICS calendars.** URLs in `secrets.conf` (the maintainer's:
      Google and Outlook), fetched and cached in `cache/`; events in Today
      and Week;
      a clear message when a URL fails (say, publishing turned off).
- [ ] **8. Releases.** README with pictures, user manual, release workflow
      and `install.sh`, modeled on Jiary's.

## Conventions

Jiary's, unless a reason comes up: errors through one place and shown on
the status line; draw never queries the db; small commits, one concern
each; user-facing behavior documented in `docs/user/`; `./check` green
before every commit. Tags are pushed by the maintainer.
