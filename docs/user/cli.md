# Commands

Besides the planner, `janner` takes a few commands for scripts and AI
agents: add tasks and subtasks, write notes, and look tasks up. They
work while Janner is open, and the open planner shows what they did
within a moment, with no key pressed.

They only add and read. Nothing here edits, finishes or deletes a task.

```
janner agent                     how an AI agent should use these commands
janner current                   the task being worked on
janner find [--all] <words>      tasks whose title or project has every word
janner show <id>                 a task, its subtasks and its notes
janner add [--under <id>] <line>...
                                 a task per line, in quick add's syntax
janner note [<id>] <text>        a note on the task, else the current one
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
- `Notes:`, oldest first, each under the time it was written.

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

## note

A note on the task given, or on the current task (see *current*) when
only the text is given. It prints the task it went on.

```
$ janner note 12 "Draft done; waiting on the numbers."
Noted on 12  [~] write the release notes p:janner due:2026-12-22 est:1h
```

With `-` as the text, the note is read from stdin, line breaks and
all, for longer summaries:

```
$ pbpaste | janner note -
```

The planner shows a note's lines as they were written. Editing one
(`e` in the details) still shows it as one line: the line breaks are
kept but not shown.

## For AI agents

`janner agent` prints instructions written for an AI agent: the
commands, what they print, quick add's syntax, and how to do the usual
asks (log a summary on the current task, split a task into subtasks, add
tasks). So an agent needs one line to know about Janner, for example in
a project's `CLAUDE.md` or your global `~/.claude/CLAUDE.md`:

```
I plan my work in Janner. When I ask you to log progress, split a task
or add tasks there, run `janner agent` first and follow it.
```

## When something's wrong

A command that fails says why on stderr and exits with status 1. It
changes nothing, except `add`, which stops at the line the database
refused and names the tasks it added before it.
