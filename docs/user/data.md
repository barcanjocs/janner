# Your data

Janner keeps everything in one folder:

- macOS: `~/Library/Application Support/janner`
- Linux: `~/.local/share/janner` (or `$XDG_DATA_HOME/janner`)

In it:

- `janner.db`: your tasks and projects, one SQLite file.
- `janner.lock`: held while Janner runs, so only one runs at a time.

Janner never sends your tasks anywhere.

If something goes wrong saving a change, Janner says so on the status
line and leaves your data as it was.
