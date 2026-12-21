# Your data

Janner keeps everything in one folder:

- macOS: `~/Library/Application Support/janner`
- Linux: `~/.local/share/janner` (or `$XDG_DATA_HOME/janner`)

In it:

- `janner.db`: your tasks, projects, time, notes and dailies, one SQLite file.
- `settings.conf`: what Janner remembers between runs: how wide the
  sidebar and the details are (in percent of the screen), whether hints
  show (`hints`, `/hints`), and after how many
  minutes away the desktop app asks about it (`away_minutes`), and which
  projects show as boards (`boards`, by id), and the area in focus
  (`focus_area`), the pomodoros (`pomodoro`, `pomodoro_work`,
  `pomodoro_break`, `pomodoro_since`, `pomodoro_sound`; see
  [Pomodoros](time.md#pomodoros)), and the desktop app's shortcut from
  any app to the capture box (`capture_shortcut`; see
  [Inbox](views.md#inbox)), and the calendars shown as busy time
  (`calendars`, their ICS links; see [Calendars](tasks.md#calendars)).
  Plain `key=value` lines; delete it to go back to the defaults.
- `calendars/`: the last copy of each calendar, so its meetings show
  offline. Safe to delete; they're fetched again.
- `backups/`: copies of `janner.db`, made the first time Janner opens
  it each day (the last 14 days kept), and one before a newer Janner
  changes how it's stored (kept until you delete it). To go back to one,
  quit Janner and copy it over `janner.db`.
- `last_active`: when you last used the computer with a task running,
  so a timer left going can be asked about (see
  [Time away](time.md#time-away-desktop-app-macos)).
- `janner.lock`: held while Janner runs, so only one runs at a time.
  [Commands](cli.md) such as `janner add` don't need it: they work
  while Janner is open.

Janner never sends your tasks anywhere.

If something goes wrong saving a change, Janner says so on the status
line and leaves your data as it was.
