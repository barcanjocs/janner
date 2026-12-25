# Tasks and projects

## What a task has

- a **title** (required);
- a **project** (optional), shared by the tasks that belong together;
- a **status**: to do `[ ]`, in progress `[~]` (started, not finished),
  done `[x]` or dropped `[-]`
  (`[●]` while you're working on it). Working on it (`w`) puts it in
  progress; `~` does too, with no session, for a small task;
- a **due date**, the latest it must be done by, maybe with a time
  (optional);
- **bookings**: times you've set aside to work on it (any number; see
  *Bookings* below);
- an **estimate** (optional);
- an **activity** (optional): what kind of work it is, such as writing
  or programming;
- a **repeat rule** (optional);
- **subtasks** (optional);
- a **description** (optional): what it is and what done looks like, in
  Markdown, kept under its title in the details (`D` writes it), apart
  from its notes, which are a dated log and newest first. A repeating
  task's next one keeps it.

## Quick add

`a` opens a box in the top half of the screen to type a task in. Words
with a prefix set fields; the rest is the title:

```
write release notes p:jiary due:fri on:mon est:1h every:week @writing
```

| Prefix | Sets | Examples |
|--------|------|----------|
| `p:` | the project, made if there's none by that name; after a `/`, its section, made the same way | `p:jiary`, `p:"side project"`, `p:janner/docs` |
| `on:` | a booking: a day, maybe a time, maybe a length | `on:mon`, `on:mon 14:00`, `on:mon 14:00 45m`, `on:14:00` (today) |
| `due:` | the due date, maybe with a time | `due:fri`, `due:fri 17:00`, `due:2026-12-01` |
| `est:` | the estimate | `est:30m`, `est:1h`, `est:1h30` |
| `every:` | the repeat rule | see *Repeating tasks* |
| `@` | the activity | `@writing`, `@"deep work"` |

- Prefixes can go anywhere in the line, in any case.
- A weekday means the next one, never today: on a Monday, `on:mon` is
  next week's. Use `today` for today.
- Quotes make a phrase, for project names with spaces. A word that starts
  with a quote is title text even when it looks like a prefix: `be
  "on:call"` is titled *be on:call*, and `email "@team"` keeps its `@`.
- Words with any other prefix are title text, so links stay as they are.
- A mistake (`due:someday`) keeps the box open, with what's wrong at
  its foot.
- With no `p:`, and no `on:` or `due:`, the task goes to the Inbox (see
  [Views](views.md#inbox)).
- `Tab` on an `@` word completes it from the activities you've used
  before; again for the next one.

Under a project, `a` starts the line with that project's `p:`; under a
day, with its `on:`. The cursor is before it, for the title.

`e` edits the selected task on the same kind of line, filled in from the
task. To clear a field, delete its word.

In the line, `Enter` saves, `Esc` cancels and `Ctrl+U` clears it.

## Subtasks

`A` adds a subtask to the selected task (with a subtask selected, to its
task). Subtasks go one level deep: a subtask has no subtasks of its own.

- A subtask is in its task's project, so its line takes no `p:`; moving a
  task to another project moves its subtasks too.
- A subtask can't repeat; its task can.
- A task shows how many of its subtasks are finished, like `1/3`.
- In a list, a subtask is marked `└`, always under its own task: the
  task itself, or its dimmed name where only the subtask is listed.
- A subtask with its own day or due date shows on that day (Today,
  Tomorrow, Week, Month) and in the Overview's groups (Missed, Overdue,
  Needs booking, In progress), under its task, dimmed (its box and
  project too): there to say whose it is, not counted; a click shows the
  task's details. Where its task
  is listed too, it shows under it instead, once.
- A subtask's details have its task as a field, `parent`, then its
  `project`, its task's: `e` on either (or a double click) goes there,
  the task or the project's list. A subtask moves with its task, so its
  project isn't edited on its own.
- Finishing a task (`x`) finishes its open subtasks with it, and
  dropping it drops them; one `u` undoes it all. Reopening the task
  leaves them as they are.
- Deleting a task deletes its subtasks.

## Repeating tasks

`every:` makes a task repeat:

| Rule | Repeats |
|------|---------|
| `every:day` | every day |
| `every:weekday` | Monday to Friday |
| `every:week`, `every:month`, `every:year` | every week, month or year |
| `every:mon,thu` | on those weekdays |
| `every:2d`, `every:3w`, `every:6m` | every 2 days, 3 weeks, 6 months |

A repeating task needs a day. Without `on:` or `due:`, it's booked for
the rule's first day from today (`every:mon` added on a Sunday: tomorrow).

When you mark it done (or drop it, to skip one), the next one is made:
the same title, project, estimate and rule, with its subtasks set back to
to do. Its days (due date and bookings) move on to the rule's next day
after the old one that's also after today, so finishing late doesn't
leave missed ones to work through. The status line says when the next
one is.

## Bookings

A task is done when it's done, but it may take several sittings. A
booking sets time aside for one: a day, maybe a start time, and maybe a
length, in 15-minute steps (`on:fri`, `on:fri 14:00`, `on:fri 14:00 1h`).
Without one it's booked for the day, or from that time, with no length:
it doesn't count toward the time booked, and any work on it that day
meets it. A task can have as many
as it needs, and shows on each day it's booked, and on its due day.

- `on:` in quick add books it, as many times as you like:
  `write report due:fri est:4h on:mon 9:00 2h on:wed 14:00 2h`.
- `o` opens the booking picker for the selected task: the day's
  timeline with your other bookings, and the new slot on it, at the next
  free time that fits, as long as the task still needs (its estimate
  less the work and bookings so far, at most 2h; else 30m). `j` `k`
  move it by 15 minutes, `J` `K` make it longer or shorter, `h` `l`
  change the day, `g` and `n` jump to the day's first and the next free
  time it fits, and typing a time jumps there (`9`, `14`, `930`, `1415`
  or `14:15`), `Enter` books. It turns red where it overlaps another
  booking (you can still book it). With the mouse, click a row to move
  it there and drag to set its end.
- `:book-next` books it at the soonest free time today, as long as `o` would, in
  one key.
- Dragging across a timeline (Today's, Tomorrow's, or a day's in the
  Week) marks out a slot and asks what goes in it: an open task (the
  selected one first; type to find another) or a new one, typed as quick
  add takes it (`call mum p:home`), made in that slot.
- In the desktop app, drag a booking on a timeline to move it; drag its
  last row to make it longer or shorter (the pointer shows which). A
  click on it picks its task. `u` undoes a move.
- `t` books the selected task for today, `:schedule-tomorrow` for tomorrow (no time, no
  length); the same key again takes that day's booking off.
- In the details, the *on* field lists its bookings from today on,
  comma-separated (`mon 14:00 45m, wed`), to change or clear; the
  *Bookings* section lists them all with how each went.

A booking that's passed is:

- **met** when you worked on the task that day at least as long as you
  booked;
- **short** when you worked on it, but less (`short: 25m of 1h`);
- **missed** when you didn't work on it at all that day.

Work counts for the whole day, not only the booked time: moving your day
around isn't missing. Missed tasks show in the Overview's *Missed* group
until you decide what to do with them:

- **Still to do:** book it again, `t` for today, `o` for a slot, or a
  new `on:`. Any booking from today on takes it out of Missed.
- **Done, just not tracked:** `x`.
- **Not wanted any more:** `-` drops it, `d` deletes it.
- **Wanted, but not on a day yet:** `v` lets go of it (*Let go* in the
  desktop app's right-click menu). It stays open, back in its project
  or the Inbox, and the booking stays in its history as *missed, let go*.

Bookings are history: editing a task changes only those from today on.

A task with a due date and less booked than it still needs (its estimate
minus the work so far, or with no estimate, nothing booked at all) shows
in Today's *Needs booking* group, so nothing slips until it's late.

**Taking a task off a day:** `t` takes it off today, as it books it
(it toggles), and `:schedule-tomorrow` tomorrow; in the desktop app's
right-click menu they say *Take off today* and *Take off tomorrow* when
it's booked then. On a task in a day of the week or the month, the menu
also offers *Take off Thu 24 Dec* for that day. In the desktop app's
details, a ✕ beside each booking from today on takes that one away;
with the keyboard, edit the *on* field (`e` on it) and delete the day.
`u` undoes any of them.

The finished task stays in your history, without the rule, so reopening
it doesn't make a second next one. To stop a task repeating, edit it and
delete its `every:` word, or delete it.

Monthly on the 31st falls on the last day of shorter months, and stays
there afterwards.

## Calendars

Janner can show the meetings in your calendars, read only, as busy time
next to your bookings. Free time, the booking picker (`o`, and its `g`
and `n`) and the Overview's Today line count them, so a slot isn't
offered over a meeting. Nothing is ever written to your calendars.

`:calendars` takes each calendar's secret iCal (ICS) link, spaces
between; an empty line turns them off. Where to find the link:

- **Google Calendar**: Settings → the calendar → *Secret address in iCal
  format*.
- **iCloud**: in Calendar, the calendar's share menu → *Public Calendar*,
  then copy its `webcal://` link.
- **Outlook / Microsoft 365**: Settings → Calendar → Shared calendars →
  *Publish a calendar* → the ICS link.

The links are kept in `settings.conf` (`calendars`); treat them like
passwords, since anyone with one can read that calendar. Janner fetches
them with `curl` when it opens and every 10 minutes after, and keeps the
last copy in `calendars/` in its data folder, so meetings show at once
and offline; a new meeting can take those few minutes to appear. A link
that can't be fetched is said once.

On the timelines, a meeting is a tinted block with a coloured edge
(fainter when the calendar marks it *free*), its title where it starts;
a booking over it is drawn on top. All-day events are a line under the
day. In the month, each day's box lists its meetings, with their times,
above its tasks.

In the desktop app, a click on a meeting (on a timeline or in the
month) shows it in the details: its calendar, when, where, its
description, and a **Join** button when it has a video call's link
(Meet, Zoom, Teams, Webex, Whereby). `Esc` or a click elsewhere goes
back to what was there. Repeating meetings, moved or cancelled occurrences, and time zones
are read as your calendar has them.

## Projects

Projects head the list, by name, after the tasks without one. Each shows
how many open tasks it has.

- **Make** one with `:new-project` (or the `+` beside Projects in the desktop app): a line like a project's own, `garden @outdoors
  a:Home` (its activity and area are optional). From an area, or a
  project in one, the line starts with its `a:`. Naming a new project in
  a task's `p:` makes it too. Names ignore case: `p:Jiary` and `p:jiary`
  are the same project.
- **Rename** one with `e` on its heading. Its tasks follow. The same
  line takes an activity, `janner @programming`: the kind of work its
  tasks are unless they say otherwise. Deleting the `@` word clears it.
- **A due date**: `due:` on its line, as a task's due date is
  written (`garden due:2027-03-01`, `due:fri`), says when the project
  should be done by; deleting the word takes it away.
- **Archive** one with `z` on its heading: it and its tasks leave the
  list, nothing is deleted. `.` shows archived projects again, and `z`
  unarchives. Adding a task to an archived project unarchives it.
- **Delete** one with `d` on its heading. Its tasks are kept, without a
  project. A project with time tracked on its tasks can't be deleted,
  only archived, so the time keeps its project.

## A project's page

With a project picked in the sidebar, the details are its page, laid out
as a task's: its name, how many tasks it has open, its description, its
fields (area, due, activity), the time on it (estimated, spent, this
week, last worked, booked, done, added), then its notes (see
[Notes](views.md#notes)). As a task's, its name and each field are
picked on their own, in the order they're shown (`j` `k`, or a click),
and a double click (or `e`) opens just that one to edit; emptying a
field clears it. `e` in the sidebar still opens the whole line.

A project opens with no task selected, so its page stays in the details
in the list too, till `j` or `k` (or a click) picks a task; `Esc`, or a
click on the project's name at the top of the list, lets go of it
again. With no task selected, its name at the top is marked as the
selection, and the project's keys work on it as in the sidebar: `e`
renames it, `D` and `n` write on it, `z` archives it, `d` deletes it,
and `a` adds a task to it. The other task keys (`x`, `J`…) say to pick
one first. An area's list works the same way (areas aren't archived).

- `D` writes its **description**: what it's for, what done looks like,
  in Markdown, as a task's. Empty takes it away.
- `n` writes a **note** on it: progress and decisions about the project
  as a whole, kept under the day and time it was written.
- Its **due** date is `due:` on its line (`e`). Past it with tasks
  still open, the page says so in red.
- `Shift+Tab` from the sidebar focuses the page: `j` `k` pick its name,
  description, fields and notes, `e` opens the one picked, and an
  emptied note is deleted.
  A click picks one too, and a click on a `- [ ]` box ticks it.

In the desktop app, clicking a project in the sidebar shows its page
the same way; its right-click menu has *Description…* and *Add a
note…*.

An area has a page the same way, with its own description and notes.
In an area's list, each project's name is a row too: `j` `k` or a
click picks it and the details show that project's page, where `e`,
`D`, `n`, `z` and `d` work on it as in the sidebar; `Enter` or a double
click opens it.
All of it is in the [export](cli.md#export), and the
[commands](cli.md#describe) write it too.

## Project colours

Each project has a dot beside its name: in the sidebar, on its heading in
All projects, and beside its name on a task's row (in the terminal, the
name itself is coloured). A project with no colour has a faint grey dot.
To pick one, right-click the project in the desktop app's sidebar and
choose **Colour**, or put `c:` on its line (`e` on the project, or
`:color`): `janner @programming c:blue`. The colours are red, orange,
yellow, green, teal, blue, indigo, purple, pink and grey; `c:none` clears
it. `u` undoes it, like any change.

## Areas

Areas group projects by the part of life they belong to: Work, Home,
Health. Add one with `:new-area` (or **New area** at the foot of the desktop app's sidebar), or put a project in one with
`a:` on its line (`e` on the project:
`janner @programming a:Work`); the area is made if there's none by that
name, and deleting the `a:` word takes the project out again.

- In the sidebar, under Projects: each area, with its projects nested
  under it (in the desktop app, a folder whose arrow folds it), then the
  projects in no area. An area's entry lists all its projects' tasks, by
  project; the one in focus says `◉`.
- On an area in the sidebar, `e` renames it, `J` `K` move it up and down,
  and `d` deletes it: its projects stay, in no area. On a project there,
  `J` `K` move it among its area's. `u` undoes.
- In an area's own view, `a` (the **Add project** button) adds a project
  to it: tasks go in projects, not straight into an area.
- In the desktop app, drag projects in the sidebar: onto another project
  to take its place (and its area), onto an area to go last in it, or
  onto a project in no area (or **Drop here for no area**) to leave one.
  Areas drag onto each other to reorder, and a task dragged from the
  list onto a project moves there.
- **Focus:** `F` narrows the Overview, Today, Tomorrow, Week and Month to
  one area's tasks, and their counts in the sidebar with them; their
  titles say which (`Today · Work`). `F` again goes to the next area, and
  after the last, back to everything. On an area in the sidebar, `F`
  focuses that one (again: off). A task in no project is in no area, so
  focus doesn't hide it. The Inbox, projects, areas and the
  day's timeline stay whole: what's booked is your day, whatever the
  area. Janner remembers the focus.

## Sections

A big project splits into sections: named parts, like `v0.1.4`, `Docs`
or `Backlog`, each a heading over its tasks in the project's list (and
in Projects). Tasks in no section come first.

- **Add a task to one** with `p:janner/docs`; the section is made if the
  project has none by that name. `a` with a task or heading in a section
  selected starts the line with it.
- **Add an empty one** with `S`, in a project's list or on one of its
  tasks.
- `j` `k` stop on a section's heading as on a task. There, `Enter`
  **folds** it (its heading alone shows, `▸`) and unfolds it, `e`
  **renames** it, `J` `K` **move** it down and up, and `d` **deletes** it:
  its tasks stay in the project, in no section. `u` undoes any of them.
- Moving a task between sections: change the `/section` in its line
  (`e`, or its project field in the details), or `J` `K` past the end of
  its section.

## Putting tasks in order

In a project's list, tasks stay in the order you put them in. `J` and `K`
move the selected task down and up: a subtask among its task's, a task
within its section, and past the last or first of a section into the
next or previous one. A new task goes last. Done and dropped tasks sink
to the end.

In the desktop app, tasks can be dragged too. Drop one on another task
and it takes that task's place: after it when it came from above in the
same section, before it otherwise. Drop it on a section's heading and it
goes to the top of that section. Drop it on the project's heading (in
Projects) or the list's title (in a project's list) and it goes to the
top of the project's tasks in no section. A subtask is dragged among its
task's subtasks. `u` undoes a drop, and `p` moves a task to another
project.

The day views (Today, Tomorrow, Week, Month) and the Overview keep their
own order, by time and urgency.

Only the due date makes a task overdue; a booking that passes doesn't
(see *Bookings*).

A task with time tracked on it can't be deleted either: drop it (`-`)
instead. See [Tracking time](time.md).

## Where tasks show

Tasks show in the day views (Today, Tomorrow, Week and Month) and in
Projects, each
described in [Views](views.md). A due date shows in yellow on the day and
red once it's past.

## Undo

`u` undoes the last change: an add, an edit, a status change (with the
next repeat it made), a delete (with its subtasks), a project change, or
starting and stopping work. Again, it undoes the one before, and so on
back through the last 100 changes, newest first; it says what it took
back (`Undid: Finished call the bank.`) and how many are left.

`U` redoes: it puts back what `u` took, the last undone first, as many as
were undone (`Redid: Finished call the bank.`). In the desktop app, `⌘Z`
and `⇧⌘Z` do the same. A new change ends it: what was undone then stays
undone.

A change made from outside the open Janner (`janner add` in a terminal,
say) clears what there is to undo: undoing past it could undo it too.
