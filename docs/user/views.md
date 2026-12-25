# Views

Janner is made to fill the screen, in three panes:

- **The sidebar**, on the left: the Dailies, the day's check-in, first;
  then the Overview and the Inbox, then Today, Tomorrow, Week and Month,
  then Projects with every project under it, each with how many open
  tasks it has (the Dailies: how many are left to rate today).
- **The list**, in the middle: whatever is selected in the sidebar.
- **The details**, on the right: everything about the selected task, its
  subtasks and its notes, where its fields are edited one at a time (see
  *Editing in the details* below). With the sidebar focused, a summary of what's
  selected there: how many tasks are open and the time estimated for
  them; for a project or an area, also its area and activity, the time
  worked on it (in all and since when, this week and last week), when it
  was last worked on, how many tasks are done and what's booked from
  today. On terminals narrower than 100 columns the details are hidden
  and the list gets their room.

Above the panes, a strip shows what you're working on and for how long
(see [Tracking time](time.md)).

Keys act on the focused pane, the one with the heavy, coloured border.
Janner opens on the **Overview**, with the list focused.

- `Ctrl+H` and `Ctrl+L` move one pane left and right, as between Neovim
  windows. `Tab` goes round them, sidebar, list, details;
  `Shift+Tab` the other way.
- In the sidebar, `j` `k` move, and the list shows each entry as you go.
  `Enter` goes to its tasks, and `Backspace` back.
- `Enter` goes in, `Esc` a level up: from the sidebar to the list, from
  a task to its details; and back, from the details to the list, from a
  task to its project's page (or in the week and month, to its day and
  then the period), then out to the sidebar.
- `1` to `8` jump to the Overview, the Inbox, Today, Tomorrow, Week,
  Month, Projects and the Dailies from anywhere (in the Dailies' list,
  `1` to `5` rate instead; the sidebar and the palette still switch).

Switching keeps the selected task selected when the new view lists it
too.

In the list, each group has a heading with a rule after it and a blank
line before it; a task's details (project, times, due date, estimate)
sit on the right, so titles line up on the left and details on the
right. Only tasks are picked: `j` `k` step over the headings. Projects
are renamed, archived and deleted from their entries in the sidebar.

`:hints` turns the explanations off (what headings mean, the key hints on
the status line, the hints in boxes) and on again; Janner remembers.
With them off, `?` still shows every key.

### The mouse

- A click selects what's under it, in the sidebar, the list (a week's
  day too) or the details, and focuses that pane.
- A double click opens it: a sidebar entry's tasks, a task's edit box, a
  field or note in the details.
- The wheel moves through the sidebar or the list it's over, and scrolls
  the details.
- A click on the strip at the top opens the focus view while you work.
- Dragging a border between two panes resizes them.

### Pane widths

`<` and `>` move the border to the right of the focused pane (from the
details, the one on their left) a step left or right; dragging a border
does it with the mouse. The list always keeps at least 30% of the width.
Janner remembers the widths in `settings.conf` (see [Your
data](data.md)).

The mouse does nothing while a box, the palette or the focus view is
open. While Janner has the mouse, selecting text in the terminal needs a
key held: `Option` in macOS's Terminal and iTerm2, `Shift` in most
others.

## Overview

What needs a decision, so the other views can stay about what they
show; and, first thing, the start of the day.

At the very top, a short header, each line left out when it has nothing
to say:

- **Yesterday**: what you worked against what was booked, how many tasks
  you finished, and how many bookings went untouched
  (`worked 5h20 of 6h booked · 3 done · 1 missed`).
- **Today**: what's booked, and the free time left before 22:00 (counted
  from now, or from 07:00), the next booking and how many tasks are due
  today (`4h30 booked · 6h free till 22:00 · next 14:00 release notes ·
  2 due`). When what's booked and still ahead won't fit before 22:00, it
  says by how much, in a warning colour.
- **Soon**: open tasks due in the next three days, soonest first.
- **Dailies**: how many of yesterday's dailies aren't rated.

Under it, a line with how many of each
(`2 overdue · 1 missed · 3 to book · 4 in the Inbox`), or that nothing
needs one; then the groups that have something:

- **Overdue**: open tasks whose due date (and time) has passed, the
  longest overdue first.
- **Missed**: tasks booked on a day that passed with no work on them,
  not booked again (`t` books today, `o` a slot, `x` if it's done, `v`
  lets it go: still open, on no day).
- **Needs booking**: tasks with a due date and less booked than they
  still need (`2h to book`; `o` books a slot).
- **In progress**: every task you've worked on (`w`) and not finished,
  whatever day it's on (one overdue is under Overdue instead).
- **Inbox**: all of it, what isn't filed yet, whatever area is in focus
  (`F`). To file one, `p` gives it a project, or, in the desktop app,
  drag it onto a project in the sidebar; a day or a due date files it
  too.

A task leaves its group once it's dealt with. Its count in the sidebar is
red while something's overdue. Janner opens here.

## Today

Today, and how it's going:

- How the day's going: `worked 3h10 of 4h30 booked · 1h05 unplanned · 2
  interruptions · focus 3.8`. (What needs a decision elsewhere, overdue
  or missed, is the Overview's; its count in the sidebar goes red.)
- Today's tasks, booked or due today, those with a time first, in order,
  each with its slot (`14:00–16:00`).
- Under them, centred, the day as a timeline, top to bottom, a row per
  half hour (an hour when there's less room), the whole day, from
  midnight to midnight: about half a day is in sight, from an hour
  before now on today and from 08:00 (or the first booking, when
  earlier) on other days; the desktop app's scrolls. Now is marked: `▶`
  in the terminal, a red line at the minute in the desktop app. The
  night (before 07:00, from 22:00) is shaded, so the day stands out.
  What's booked fills its rows, the task's name where each booking
  starts; beside them, a thin strip shows what you worked, when: work on
  a task booked today solid (`█`), unplanned work shaded (`▓`), breaks
  and meetings faint (`░`), an interruption red (`!`). A click on the
  strip shows that task. Every day's timeline has the strip: the
  week's, Tomorrow's, and a day's in the details. Then the time booked at no set time.

The timeline takes about half the pane; the tasks above it scroll to
keep the selected one in view. Each task shows its project after its
title. `a` adds a task for today. See [Bookings](tasks.md#bookings).

## Tomorrow

For planning the next day the evening before:

- **Tomorrow**: what's booked or due then, those with a time first, with
  tomorrow's timeline under them, as Today's.
- **Left from today**: tasks booked today that are still open and not
  booked tomorrow, to carry over (`t` books today, `:schedule-tomorrow` tomorrow
  as anywhere; `o` here opens on tomorrow).
- **Needs booking**: as in Today.

Here `a` adds a task for tomorrow, `o` opens the booking picker on
tomorrow, and `:book-next` books tomorrow's first free time.

## Week

A calendar week, a column a day, Monday first, with today's day in the
accent. It opens on this week with no day picked, its title marked as
the selection: the week itself.

- `h` `l` `j` or `k` (or the arrows) pick today first; then `h` `l`
  move between days, `j` `k` within one.
- `Esc` goes a level up: from a task to its day, from the day to the
  week. A click on the title goes straight to the week.
- `]` and `[` go to the next and previous week; with no day picked,
  none is picked there either.
- `a` adds a task for the selected day, or with none, for today (the
  week's Monday in another week).

With the week itself picked (or the sidebar on it), the details list
its tasks day by day, each day with tasks under its heading, to see the
week at once; a click on one selects it in its day. The month's do the
same for its own days.

Unlike Today, a task stays on its days in the week after they pass; past
its due date, its mark turns red. Each day is a column: the day at the
top with what's booked on it, its tasks under that, and the rest of the
column its timeline (08:00 to 20:00 unless `settings.conf` says), filled
where it's booked; the hours line up across the week. The details pane
shows the selected task, or, with the day itself selected (its heading),
that day and its timeline; the Month does the same.

## Month

A calendar month, a box a day, a row a week, Monday first: from the
Monday of its first week to the Sunday of its last, the days of the
months around it dimmed. Each box is titled with its day (today's in the
accent) and lists its tasks, each with its box as in the lists (in the
terminal, a short mark: `○` to do, `~` in progress, `✓` done, `–`
dropped, `●` being worked on), and `+N more` when they don't fit. It opens on this month with no day picked, as the week does: its
title marked, the details listing its tasks day by day. `h` `j` `k` or
`l` pick today first, a click any day, and `Esc` goes back up a level.

- `h` `l` or `←` `→` move between days.
- `j` `k` move through a day's tasks, and past the last or first to the
  same day in the week below or above.
- `]` and `[` go to the next and previous month, on its first day (with
  no day picked, none is picked there either).
- `a` adds a task for the selected day, or with none, for today (the
  1st in another month). A click picks a day or a task.

As in the Week, the details pane shows the selected task, or, with the
day itself selected, that day: how many tasks, its timeline (with its
worked strip), where dragging books a slot as anywhere, and its tasks under
it, a click on one showing it.

The boxes are narrow with the details beside them: `>` (from the list)
gives the month more room.

## Inbox

The tasks not filed yet: no project, no day booked and no due date.
Where a task goes when you're not sure where it belongs: one added with
neither `p:` nor `on:`/`due:` lands here, and the Overview shows its
first few. Giving it a project, a day or a due date files it, and it
leaves; one with a day but no project shows on its days (Today,
Tomorrow, Week, Month), whatever area is in focus. Once its days have
passed with it still open, it's under *Missed* on the Overview; let go
of there (`v`), it's back here, so it can't drop out of every list.

`c` captures a task to the Inbox from any view (the focus view too)
without leaving it: for what comes up while you're on something else,
to sort later.

From any app, the desktop app's capture shortcut, `⌃⌥Space`, opens a
small box near the top of the screen: type the task (quick add works:
plain goes to the Inbox, `p:home on:fri` where it says), `Enter`
captures it, `Esc` or a click elsewhere closes the box, and you're back
in the app you were in. `capture_shortcut` in `settings.conf` changes it
(`cmd+shift+k`, say) or, empty, turns it off; one another app already
has is said when Janner opens.

Going through it is a key or two a task:

- `p` moves the selected task to a project: type part of its name (`hm`
  finds *home*), `↑` `↓` to pick, `Enter`. A name no project has makes a
  new one; *Inbox* puts it back. A subtask moves with its task.
- `t` books it for today and `:schedule-tomorrow` for tomorrow; again takes
  that day's booking off.

Once it's filed, it leaves the Inbox, and the next task is selected.

## Projects

The Projects entry lists every project's tasks, by project, in their
order, with how many open tasks each has. The Inbox isn't a project and
isn't here, nor are tasks with no project: they're in the Inbox, or on
their days. Each
project under it in the sidebar lists only its own tasks.

Projects are renamed (`e`), archived (`z`) and deleted (`d`) from the
sidebar, or from a project's heading in Projects; see
[Tasks and projects](tasks.md#projects). `a` adds a task in the selected
project.

## Boards

`:board` shows a project's list (or the Inbox's) as a board: three columns,
**To do**, **Doing** and **Done**, its cards the project's tasks. Its
sections run across as bands, each with its heading, so a column shows
where every part of the project stands. Janner remembers which projects
are boards; `:board` again goes back to the list. In the desktop app, the
**Board** button in the list's header does the same.

- `h` `l` (or `←` `→`) go to the column before or after, in the same band;
  `j` `k` move down and up a column.
- `H` `L` move the selected card a column left or right. Its status
  follows: Doing is in progress, Done is done (a repeating task makes its
  next one, as with `x`), To do reopens it.
- `J` `K` move the card up and down its column, and past a band's end
  into the next.
- In the desktop app, drag a card: onto another card, it takes that
  card's place and column; onto a band's empty room, it goes to the top
  there. `u` undoes the whole move.
- `e`, `n`, `w`, `x` and the rest work on the selected card as on a task.

A card is a top-level task; its subtasks count on it (`1/3`). Done holds
every closed task, dropped ones too; with `.` hiding closed tasks, it
holds what was done in the last week.

## Dailies

Things you rate once a day, 1 to 5, a set of your own: gym, mood,
sleep, productivity. `8` shows today's, a row each, with five dots:

```
 Dailies · Sat 19 Dec · today
 Gym                     ●●●●○ 4
 Mood                    ●●●○○ 3
 Productivity            ○○○○○ –
```

- `1` to `5` rate the selected one and move on to the next, so a day's
  check-in is a few keys (`4` `3` `5`). The same rating again clears it.
  In the desktop app, clicking a dot rates it too.
- `0` marks it **not done** that day (`✕`): no gym, no study. That's
  apart from not rated at all (empty dots), which is what forgetting
  looks like. Not-done days stay out of the average.
- `h` `l` (or `←` `→`) go to the day before and after, to fill in a day
  you missed; `t` comes back to today. Never past today.
- `a` adds a daily, `e` renames it, `J` `K` move it down and up, and `d`
  removes it. A removed daily keeps its ratings; `u` brings it back.

The details show the selected daily's last two weeks, a line a day, and
a summary: how many days it was done and their average, how many it
wasn't, and how many are still unrated (`9 of 14 days, average 3.8 · 3
not done · 2 unrated`).

## Which day a task is on

The date views show a task on each day it's booked and on its due day.
Subtasks always show under their task, wherever that is.

When you add a task the current view doesn't list (say, one for next week
from Today), the status line says where it went.

## Editing in the details

Focus the details (`Tab` or `Ctrl+L` from the list) and each of the
task's fields is a row: title, project, on, due, est, every and
activity, with `—` for those it hasn't set. A subtask's project and
repeat are its task's, so it has neither. Its sessions follow, by day,
and its notes come last.

- `j` `k` pick a field or a note, `g` `G` the first and last.
- `e` or `Enter` opens it on its own line, filled in. Days and estimates
  are written as in quick add (`fri`, `2026-12-01`, `1h30`); `Tab`
  completes an activity. Saving a field empty clears it.
- In the desktop app, a due date's line (a task's or a project's) has
  its month under it: the day typed is picked and today is marked. A
  click on a day writes it in and keeps any time typed after it. `‹` `›`
  go to the month before or after.
- `Ctrl+D` and `Ctrl+U` scroll the details half a page, from any pane.
  Picking a field or note scrolls to it.
- `Esc` goes back to the list. The task keys (`x`, `w`, `n`, `d` and the
  rest) work here too.

## A task's description

Under a task's title in the details, its description: what it is, what
done looks like, links, in Markdown (the desktop app draws it; the
terminal shows it as typed). `D` writes or changes it, as does `e` (or a
click) on it in the details; saving it empty takes it away. A task
without one shows *Add a description* in its place, to click (or pick). Unlike notes,
it stays at the top however many notes come after. Search finds words in
it too.

## Notes

A task's notes are a log: `n` writes a new one, kept with when you wrote
it, from the list or the details. The details show them last, newest
first, under a heading for each day, each beside its time. Write them as
you work: what you tried, what's left, what someone said.

A note can run to several lines: `Shift+Enter` starts a new one, and a
paste keeps its line breaks. `Enter` saves. Some terminals send
`Shift+Enter` just as `Enter` (macOS's Terminal, for one); there,
`Alt+Enter` starts a new line (with Option set to act as Meta). kitty,
Ghostty, WezTerm and recent iTerm2 tell them apart.

In the desktop app, a note's text (and a description's) can be selected:
drag across it, then `Cmd+C` copies it. A double click still opens the
note to edit.

In the details, pick a note and `e` rewrites it (it keeps its date);
saving it empty deletes it. `u` undoes either.

In the desktop app, notes are shown as Markdown: `**bold**`, `*italic*`,
`` `code` ``, `[links](https://…)`, `#` headings, lists, `>` quotes and
code blocks. A `- [ ]` item is a checkbox: a click ticks it (or unticks
`- [x]`), saved into the note, and `u` undoes it. A link opens in your
browser. The terminal app shows a note as it was typed.

Writing or editing a note in the desktop app, the box highlights its
Markdown as you type (headings, `**bold**`, `code`, lists), and under it
the note shows as it will look, updating with each key. It helps as you
type, too:

- A new line (`Shift+Enter`) under a list item starts the next one:
  `- `, `* `, `2. `, or `- [ ] ` under a checkbox. Under an empty item,
  the list ends.
- `*` after a space closes itself (`*|*`), and again inside makes bold
  (`**|**`); typing the closing stars at a word's end steps over the ones
  already there, and Backspace in an empty pair takes both. Brackets and
  quotes close the same way.

## Order and closed tasks

In a project's list, and in Projects, tasks are in the order you put
them in (`J` `K`; see [Putting tasks in order](tasks.md#putting-tasks-in-order)),
under their sections' headings. In the other views, within a group:
tasks being done, then to do, then closed; the soonest first. Done and dropped tasks, and archived projects, are shown; `.`
hides them in every view, and shows them again.

## Search

`/` searches every task, closed ones too: its title, its project's name
and its notes. Each word typed must be in one of them, in any order and
case (`release notes`, `bank mortgage`). The results update as you type:
open tasks first, then closed ones, those matched by title or project
before those found in a note, which shows the part of the note that
matched.

`↑` `↓` pick, `Enter` goes to the task, selected in its project (or in
the view that shows it), and `Esc` closes. In the desktop app a click on
a result goes there too.

## The palette and help

`:` opens the command palette, as in Vim (in the desktop app, `⌘K`
too): type part of a command's name (`:proj`, `:done`), pick with `↑`
`↓`, and `Enter` runs it. `Tab` completes the name; `Esc` closes. Every
command also has a key, shown beside it.

`?` shows every key. Any key closes it.
