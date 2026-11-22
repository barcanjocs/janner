# Views

Janner is made to fill the screen, in three panes:

- **The sidebar**, on the left: Today, Upcoming and Week, then Projects
  with every project under it, each with how many open tasks it has.
  Tasks without a project get a *No project* entry.
- **The list**, in the middle: whatever is selected in the sidebar.
- **The details**, on the right: everything about the selected task, its
  subtasks and its notes. With the sidebar focused, a summary of what's
  selected there: how many tasks are open and the time estimated for
  them. On terminals narrower than 100 columns the details are hidden
  and the list gets their room.

Above the panes, a strip shows what you're working on and for how long
(see [Tracking time](time.md)).

Keys act on the focused pane, the one with the heavy, coloured border.
Janner opens on **Today**, with the list focused.

- `Ctrl+H` and `Ctrl+L` go to the sidebar and the list, as between
  Neovim windows; `Tab` switches between them.
- In the sidebar, `j` `k` move, and the list shows each entry as you go.
  `Enter` goes to its tasks, and `Backspace` back.
- `1` to `4` jump to Today, Upcoming, Week and Projects from anywhere.

Switching keeps the selected task selected when the new view lists it
too.

## Today

What's on now, in up to three groups:

- **Doing**: tasks you've worked on (`w`) and not finished, that have no day.
- **Overdue**: open tasks whose scheduled day or due date has passed,
  the longest overdue first.
- **Today**: tasks scheduled or due today.

Each task shows its project after its title. `a` adds a task for today.

## Upcoming

The days ahead: the next seven always, so each has a heading to add to,
then any later day that has tasks. `a` under a day adds a task for that
day.

## Week

A calendar week, a column a day, Monday first, with today's day in the
accent. It opens on this week, on the selected task's day (or today's).

- `h` `l` or `←` `→` move between days, `j` `k` within one.
- `]` and `[` go to the next and previous week.
- `a` adds a task for the selected day.

Unlike Today, a task stays on its day in the week after the day passes;
its mark turns red.

## Projects

The Projects entry lists every task, by project: the tasks without a
project first, then each project by name, with how many open tasks it
has. Each project under it in the sidebar lists only its own tasks.

Projects are renamed (`e`), archived (`z`) and deleted (`d`) from the
sidebar, or from a project's heading in Projects; see
[Tasks and projects](tasks.md#projects). `a` adds a task in the selected
project.

## Which day a task is on

The date views place a task on the earlier of its scheduled day and due
date, so a task due before the day you meant to do it shows when it's
due. Subtasks always show under their task, wherever that is.

When you add a task the current view doesn't list (say, one for next week
from Today), the status line says where it went.

## Notes

`n` writes the selected task's notes, shown in the details. Saving it
blank clears them.

## Order and closed tasks

Within a group: tasks being done, then to do, then closed; the soonest
first. Done and dropped tasks, and archived projects, are hidden; `.`
shows them in every view.

## The palette and help

`/` opens the command palette: type part of a command's name (`/proj`,
`/done`), pick with `↑` `↓`, and `Enter` runs it. `Tab` completes the
name; `Esc` closes. Every command also has a key, shown beside it.

`?` shows every key. Any key closes it.
