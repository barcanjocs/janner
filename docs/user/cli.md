# Commands

Besides the planner, `janner` takes a few commands for scripts and AI
agents: add tasks and subtasks, rename them, write notes and rewrite
them, finish tasks, book time, track the time worked, look tasks up,
and export a project or an area as Markdown. They work while Janner is
open, and the open planner shows what they did within a moment, with no
key pressed.

Nothing here moves or deletes a task or a note.

```
janner agent                     how an AI agent should use these commands
janner current                   the task being worked on
janner find [--all] <words>      tasks whose title or project has every word
janner show <id>                 a task, its subtasks and its notes
janner show --project <name>     a project's description and notes (--area: an area's)
janner export [--area] <name>    a project, or an area's projects, as Markdown
janner add [--under <id>] <line>...
                                 a task per line, in quick add's syntax
janner rename <id> <title>       a task's new title, nothing else changed
janner describe <id> <text>      a task's description, replaced
janner note [<id>] <text>        a note on the task, else the current one
janner note --edit <note> <text> rewrite a note, keeping its date
janner due <project> <day>       when a project should be done by
janner done [<id>]...            mark tasks done, else the current one
janner book <id> <when>          book time for a task, as on: takes it
janner work <id>                 start tracking time on a task
janner stop                      stop tracking time
```

## How tasks print

One line each: the id, the status, and the task as you'd type it in
quick add.

```
$ janner find release
12  [~] write the release notes p:janner due:2026-12-22 est:1h
```

The status is as in the planner: `[ ]` to do, `[~]` in progress, `[x]`
done, `[-]` dropped. An id can be written `12` or `#12`.

## current

The task you're working on: the running session's. During an
interruption or another detour, it's the task you stepped away from.
With nothing running, or a detour that didn't follow work, it says so
and fails.

## find

Open tasks whose title or project contains every word, in any case. A
subtask matches by its task's project too. `--all` includes done and
dropped tasks. When nothing matches, nothing is printed (and a line on
stderr says so).

## show

The task, then:

- `Under:` its task and `Project:` its project, for a subtask;
- `Subtasks:`, one line each;
- `Notes:`, oldest first, each under its id and the time it was
  written (`note 7 · 2026-12-21 13:22`); `note --edit` takes the id.

`show --project <name>` (or `--area <name>`) prints a project's area,
due date and open tasks, or an area's projects; then its description and
its notes, each under its id.

```
$ janner show --project garden
project garden
  in Home
  due 2027-03-01
  4 open tasks
Description:
  Grow our own vegetables by summer.
Notes:
  note 9 · 2026-12-22 14:02
    Seeds ordered; beds ready in March.
```

## export

A whole project as Markdown, on stdout: every task, open, done and
dropped, in its sections and in the planner's order, each with its
fields, its description, its subtasks, its bookings, the time worked on
it (each session) and its notes. The project is named in any case, or
by part of its name when only one project has it; `inbox` exports the
Inbox. The same file `:export` saves in the apps.

An area's name exports the area: each of its projects, as above, under
the area's title, in the sidebar's order, archived ones last. A project
named like an area wins; `--area` looks among the areas alone.

```
$ janner export janner > janner.md
$ janner export "home office" | pbcopy
$ janner export --area home > home.md
```

Open tasks are `- [ ]` (in progress says so under it), done ones
`- [x]`, dropped ones struck through, without a box. Dates are written
in full (`Tue 22 Dec 2026`), since the file is read later.

## add

Each argument is a task, written as in [quick add](tasks.md#quick-add),
so `p:`, `due:`, `on:`, `est:`, `every:` and `@` work. It prints the new
ids, one per line.

```
$ janner add "write the release notes p:janner due:mon est:1h"
12
$ janner add --under 12 "draft" "ask for review" "publish"
13
14
15
```

`--under <id>` makes them subtasks of that task, which follow the usual
rules (see [Subtasks](tasks.md#subtasks)): no `p:` and no `every:`, and
a subtask can't have subtasks. Every line is checked before any task is
added, so a typo in one adds none.

## rename

A task's new title. Only the title changes: its project, dates,
estimate and bookings stay. The words after the id are the title as
written, so it needn't be quoted, and `p:` or `due:` in it are just
words (to change those, edit the task in the planner). It prints the
old title and the task.

```
$ janner rename 12 write the release notes for 0.2.6
Renamed from: write the release notes
12  [~] write the release notes for 0.2.6 p:janner due:2026-12-22 est:1h
```

## describe

A task's description: what it is, what done looks like, in Markdown,
shown under its title in the planner and apart from its notes. It
replaces the description there, so read it with `show` first; `-`
reads the text from stdin. It can't be emptied here: do that in the
planner. `show` prints it under the task, after `Description:`.

```
$ janner describe 12 "Notes for 0.2.6: calendars, search, the palette on :."
Described 12  [~] write the release notes p:janner due:2026-12-22 est:1h
```

`--project <name>` or `--area <name>` in place of the id describes a
project or an area instead, the same way. A name is matched in any
case, or by part of it when only one project (or area) has it.

```
$ janner describe --project garden "Grow our own vegetables by summer."
Described project garden
```

## note

A note on the task given, or on the current task (see *current*) when
only the text is given. It prints the task it went on.

```
$ janner note 12 "Draft done; waiting on the numbers."
Noted (note 7) on 12  [~] write the release notes p:janner due:2026-12-22 est:1h
```

With `-` as the text, the note is read from stdin, line breaks and
all, for longer summaries:

```
$ pbpaste | janner note -
```

The planner shows a note's lines as they were written, and edits them
as lines too (see [Notes](views.md#notes)).

`--project <name>` or `--area <name>` in place of the id puts the note
on a project or an area: progress and decisions about it as a whole.

```
$ janner note --project garden "Seeds ordered; beds ready in March."
Noted (note 9) on project garden
```

`--edit` rewrites a note instead, by the id `show` prints for it (and
`note` printed when it was written); it keeps its date. `-` reads the
new text from stdin. A note can't be emptied this way: delete it in the
planner.

```
$ janner note --edit 7 "Draft done; numbers in."
Rewrote note 7 on 12  [~] write the release notes p:janner due:2026-12-22 est:1h
```

## due

When a project should be done by: a day as `due:` takes it (`fri`,
`2027-03-01`), or `none` to take it away. The project's name comes
first, quoted or not; the day is the last word. The same as `due:` on
the project's line in the planner. (`janner target` is its old name, and
still works.)

```
$ janner due garden 2027-03-01
garden is due 2027-03-01
```

## done

Marks the tasks given done, or the current task (see *current*) when no
id is given, as `x` does: work running on one stops, and a repeating
task's next one is made and printed after a `Next:`. A task's open
subtasks are done with it, each printed under it. Every id is checked
first, so a typo marks none.

```
$ janner done 12
Done: 12  [x] write the release notes p:janner
$ janner done 7
Done: 7  [x] water plants due:2026-12-16
Next: 31  [ ] water plants due:2026-12-23 every:week
```

## book

Books time to work on a task, written as quick add's `on:` takes it: a
day, maybe a time, maybe a length. Several go with commas. The words can
be one argument or several. A booking adds to the task's others.

```
$ janner book 12 mon 14:00 45m
Booked: 12  [ ] write the release notes p:janner on:2026-12-21 14:00 45m
$ janner book 12 "tomorrow, fri 9:00"
```

## work and stop

`janner work <id>` starts tracking time on a task, as `w` does: what was
running ends there, and the task is marked in progress. On the task
already running it changes nothing. `janner stop` stops what runs, work
or a detour, as `s` does. Neither asks for your focus rating.

## For AI agents

`janner agent` prints instructions written for an AI agent: the
commands, what they print, quick add's syntax, and how to do the usual
asks (log a summary on the current task, split a task into subtasks, add
tasks, finish them, book and track time). It tells the agent to finish a
task or track time only when you ask. So an agent needs one line to know about Janner, for example in
a project's `CLAUDE.md` or your global `~/.claude/CLAUDE.md`:

```
I plan my work in Janner. When I ask you to log progress, split a task
or add tasks there, run `janner agent` first and follow it.
```

## When something's wrong

A command that fails says why on stderr and exits with status 1. It
changes nothing, except `add`, which stops at the line the database
refused and names the tasks it added before it.
