# Views

Janner opens on **Today**. The header lists the four views; `1` to `4`
pick one, and `Tab` / `Shift+Tab` go to the next or previous. Switching
keeps the selected task selected when the new view lists it too.

## Today

What's on now, in up to three groups:

- **Doing**: tasks you've marked doing (`s`) that have no day.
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

Every task, by project: the tasks without a project first, then each
project by name, with how many open tasks it has. This is where projects
are renamed (`e`), archived (`z`) and deleted (`d`); see
[Tasks and projects](tasks.md#projects). `a` adds a task in the selected
project.

## Which day a task is on

The date views place a task on the earlier of its scheduled day and due
date, so a task due before the day you meant to do it shows when it's
due. Subtasks always show under their task, wherever that is.

When you add a task the current view doesn't list (say, one for next week
from Today), the status line says where it went.

## Order and closed tasks

Within a group: tasks being done, then to do, then closed; the soonest
first. Done and dropped tasks, and archived projects, are hidden; `.`
shows them in every view.

## The palette and help

`/` opens the command palette: type part of a command's name (`/proj`,
`/done`), pick with `↑` `↓`, and `Enter` runs it. `Tab` completes the
name; `Esc` closes. Every command also has a key, shown beside it.

`?` shows every key. Any key closes it.
