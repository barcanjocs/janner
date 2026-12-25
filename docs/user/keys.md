# Keys

Press `?` in Janner to see these keys, `/` to search your tasks, or `:` to find an action by name.
The mouse works too: see [Views](views.md#the-mouse).

## Time

| Key | Action |
|-----|--------|
| `w` | Work on the selected task; on the one running, stop |
| `W` | Work on something new: a line like quick add's |
| `s` | Stop |
| `f` | The focus view: the session alone, large; `f` or `Esc` leaves |
| `i` `b` `m` | An interruption, a break, a meeting |
| `r` | Back to the task last worked on |
| `{` / `}` | The running session started 5 minutes earlier / later |
| `1` … `5` | Rate focus, in the 5 seconds after work ends |

See [Tracking time](time.md).

## Tasks

| Key | Action |
|-----|--------|
| `a` | Add a task (in the selected project, or on the selected day) |
| `A` | Add a subtask to the selected task |
| `c` | Capture a task to the Inbox, from anywhere, without leaving where you are |
| `e` | Edit the selected task; rename the selected project (or, with no task picked in its list, the project or area itself) |
| `n` | Write a note on the selected task, dated now |
| `D` | Write or change the selected task's description (empty takes it away) |
| `t` | Book it for today; again takes the day off (`:schedule-tomorrow` for tomorrow) |
| `o` | Book a time slot, on the day's timeline (see [Bookings](tasks.md#bookings)) |
| `p` | Move it to a project (or a new one, or the Inbox) |
| `x` | Mark done, or back to to do |
| `-` | Drop, or back to to do |
| `~` | In progress without working on it (no session), or back to to do |
| `d` | Delete the selected task (and its subtasks) or project (keeping its tasks) |
| `z` | Archive or unarchive the selected project |
| `v` | Let go of a missed task: it stays open, on no day (see [Bookings](tasks.md#bookings)) |
| `J` / `K` | Move it down / up in its project (past a section's end, into the next) |
| `S` | Add a section to the project |
| `F` | Focus the Overview and the days on an area (the next; after the last, none) |
| `H` / `L` | On a board: move the card a column left / right (its status follows) |
| `Enter` | On a section's heading: fold / unfold it (`e` renames, `d` deletes, `J` `K` move it) |
| `u` | Undo the last change; again, the one before (the last 100) |
| `U` | Redo: put back what `u` took (in the desktop app, `⌘Z` and `⇧⌘Z` undo and redo too) |

See [Tasks and projects](tasks.md).

In the sidebar, `a`, `e`, `z`, `d` and `u` work on the selected project;
`n` writes a note on it and `D` its description (an area's too, on an
area). The details show its page meanwhile, and `Shift+Tab` focuses it,
to pick its description and notes with `j` `k` and open one with `e`.
The other task keys need the list.

## Panes and views

| Key | Action |
|-----|--------|
| `Ctrl+H` / `Ctrl+L` | One pane left / right, as between Neovim windows |
| `Tab` / `Shift+Tab` | Next / previous pane: sidebar, list, details |
| `Enter` | Go in: from the sidebar to its tasks, from a task to its details |
| `Backspace` | Back to the sidebar |
| `Esc` | A level up: from a task to its project's or area's page (in the week or the month, to its day, then the period), then out to the sidebar |
| `1` … `8` | Overview, Inbox, Today, Tomorrow, Week, Month, Projects, Dailies |
| `j` `k` or `↓` `↑` | Move down / up |
| `g` `G` or `Home` `End` | First / last row |
| `h` `l` or `←` `→` | Previous / next day (Week, Month) |
| `[` / `]` | Previous / next week (Week) or month (Month) |
| `.` | Show or hide done and dropped tasks and archived projects |
| `<` / `>` | Move the focused pane's border left / right (remembered) |
| `/` | Search tasks: titles, projects and notes (see [Search](views.md#search)) |
| `:` | Command palette (in the desktop app, `⌘K` too) |
| `?` | All keys (`j` `k` or `Space` scroll them in the desktop app) |
| `q` or `Ctrl+C` | Quit (in the desktop app, `⌘Q` alone) |

See [Views](views.md).

## Dailies

In the Dailies' list (see [Views](views.md#dailies)):

| Key | Action |
|-----|--------|
| `1` … `5` | Rate the selected daily on the day shown, and move to the next; the same again clears it |
| `0` | Not done that day (`✕`), apart from not rated; kept out of the average |
| `h` `l` or `←` `→` | The day before / after (never past today) |
| `t` | Back to today |
| `a` | Add a daily |
| `e` or `Enter` | Rename it |
| `J` / `K` | Move it down / up |
| `d` | Remove it (its ratings are kept; `u` undoes) |

## In the details

| Key | Action |
|-----|--------|
| `j` `k` or `↓` `↑` | Pick a field or a note |
| `e` or `Enter` | Edit it (empty clears a field, deletes a note) |
| `Ctrl+D` / `Ctrl+U` | Scroll the details half a page (from any pane) |
| `Esc` | Back to the list |

## Typing a line

| Key | Action |
|-----|--------|
| `Enter` | Save |
| `Shift+Enter` | In a note, a new line (`Alt+Enter` in terminals that can't tell it from `Enter`) |
| `Esc` | Cancel |
| `←` `→` `Home` `End` | Move the cursor; in a note, `Home` `End` go to the row's start and end |
| `↑` `↓` | In a note, up and down a row |
| `Backspace` `Delete` | Delete a character |
| `Ctrl+U` | Clear the line |
| `Tab` | Complete the `@` activity being typed; again for the next |

Pasting puts the text in the open box, as one piece: in a note its line
breaks stay, anywhere else they become spaces. With no box open, a paste
does nothing.

## In the palette only

Some commands are used too rarely to take a key. `:` and their name run
them (a few letters do: `:boa`):

| Command | Action |
|---------|--------|
| `:board` | The project as a board (To do, Doing, Done), or back to its list |
| `:new-project` | Add a project (in the area you're in) |
| `:new-area` | Add an area |
| `:export` | The project or area shown (else the selected task's project), all of it, as Markdown in your Downloads folder; see [export](cli.md#export) |
| `:book-next` | Book the soonest free slot today (tomorrow, in Tomorrow) |
| `:schedule-tomorrow` | Book it for tomorrow; again takes the day off |
| `:hints` | Explanations and key hints on or off, remembered |
| `:pomodoro` | Pomodoros off, hard or soft, and their minutes (`soft 25/5`); see [Pomodoros](time.md#pomodoros) |

## Right-click menus (desktop app)

A right click on a task (in a list, on a board, in a week or month day),
a section's heading, a daily, or a project, the Inbox or an area in the
sidebar opens a menu of what fits it there: working on it, done, edit,
note, today, book, move, delete and the rest. Each item is the key beside
it on this page, done to what was clicked.

A right click on the list itself, off its rows, adds: a task, and in a
project a section too (`S`), or shows the project or the Inbox as a
board.

