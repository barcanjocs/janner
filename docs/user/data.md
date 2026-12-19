# Your data

Janner keeps everything in one folder:

- macOS: `~/Library/Application Support/janner`
- Linux: `~/.local/share/janner` (or `$XDG_DATA_HOME/janner`)

In it:

- `janner.db`: your tasks, projects, time, notes and dailies, one SQLite file.
- `settings.conf`: what Janner remembers between runs: how wide the
  sidebar and the details are (in percent of the screen), and your
  working day (`day_start`, `day_end`, in hours) that booked time shows
  against, whether hints show (`hints`, `/hints`), and after how many
  minutes away the desktop app asks about it (`away_minutes`), and which
  projects show as boards (`boards`, by id), and the area in focus
  (`focus_area`). Plain `key=value` lines; delete it to go back to the
  defaults.
- `janner.lock`: held while Janner runs, so only one runs at a time.
  [Commands](cli.md) such as `janner add` don't need it: they work
  while Janner is open.

Janner never sends your tasks anywhere.

If something goes wrong saving a change, Janner says so on the status
line and leaves your data as it was.
