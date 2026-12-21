# Janner

A planner for the terminal: your tasks and the time you spend on them,
in one place, so you can see what's on today, what's coming, and where
your time went.

**It is** a local-first task manager with time tracking built in. Tasks,
projects and the time logged on them are kept in one SQLite file on your
computer. It has no accounts and no sync, and it never touches the
network. Calendars you already use (Google, Outlook and others) are
planned, to show beside your tasks.

**If you only want time tracking**, because you already manage your work
somewhere else, use [Jiary](https://github.com/barcanjocs/jiary). Janner's
time tracking started from Jiary's, but the two are separate apps and
don't need each other.

## Install

On macOS or Linux (x86_64 or ARM):

```sh
curl -fsSL https://raw.githubusercontent.com/barcanjocs/janner/main/install.sh | sh
```

This downloads the latest release for your system, checks it against its
published checksum, and puts `janner` in `~/.local/bin` (set
`JANNER_INSTALL_DIR` to put it elsewhere). Run it again to update.

With a Rust toolchain, you can build it from source instead:

```sh
cargo install --git https://github.com/barcanjocs/janner
```

### The desktop app (macOS)

Janner also comes as a desktop app, Janner.app, with the same planner,
views and keys. To install it too, put `--app` after the command above:

```sh
curl -fsSL https://raw.githubusercontent.com/barcanjocs/janner/main/install.sh | sh -s -- --app
```

It goes in `/Applications` (or `~/Applications`), so it opens from
Spotlight and Launchpad. It shares the terminal app's planner and
settings; one of the two is open at a time. It's signed ad hoc, not by
Apple: installed this way it opens as is, but a copy downloaded with a
browser needs a right-click → Open the first time.

The app carries the `janner` command too: when it starts, it links
`~/.local/bin/janner` to its own copy, so `janner` works in a terminal
(with `~/.local/bin` on your PATH) without installing it separately. A
`janner` already there that isn't such a link, like the installer's copy,
is left alone.

From source, in a clone, with Rust 1.100 or newer:

```sh
janner-gui/bundle.sh --install
```

## Getting started

Run `janner` in a terminal. Your planner is created on first run.

1. **`a` to add a task**, as one line: `write release notes p:janner
   due:fri on:mon 14:00 est:1h`. Words with a prefix set the project, the
   due date, a time booked to work on it, the estimate; the rest is the
   title. `A` adds a subtask, and `c` captures a task to the Inbox from
   anywhere.
2. **Plan the days**: `t` books a task for today (`:schedule-tomorrow` for tomorrow), and
   `o` books a time slot on the day's timeline. Today, Tomorrow, Week and
   Month show what's booked and due.
3. **`w` to work on a task.** The strip at the top shows what's running
   and for how long. `i`, `b` and `m` step away for an interruption, a
   break or a meeting, `r` goes back, and `s` stops. Rate your focus with
   `1`–`5` right after.
4. **`n` to write a note** on a task, and **`x` to mark it done**. `u`
   undoes the last change.

Press `/` to search, `:` for the command palette, `?` for every key, and `q` to quit.

## With an AI agent

Janner takes a few commands that work while it's open, so an agent such
as Claude Code can write a summary of your work as a note on the task
you're on, split a task into subtasks, add tasks, finish them, book time
for them, or start and stop tracking time for you:

```sh
janner current                        # the task you're working on
janner add --under 12 "draft" "review"
echo "Parser done; docs next." | janner note -
```

`janner agent` prints instructions written for an agent, so one line in
your `CLAUDE.md` is enough:

```
I plan my work in Janner. When I ask you to log progress, split a task
or add tasks there, run `janner agent` first and follow it.
```

See [Commands](docs/user/cli.md).

## More

- **[User manual](docs/user/README.md)**: tasks, views, time tracking,
  every key, and where your data lives.
- **[DEVELOPMENT.md](DEVELOPMENT.md)**: how Janner is built and what's
  next.
