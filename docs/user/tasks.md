# Tasks and projects

## What a task has

- a **title** (required);
- a **project** (optional), shared by the tasks that belong together;
- a **status**: to do `[ ]`, doing `[>]`, done `[x]` or dropped `[-]`
  (`[●]` while you're working on it);
- a **scheduled day**, when you mean to do it, and a **due date**, when it
  must be done by (both optional, and separate);
- an **estimate** (optional);
- an **activity** (optional): what kind of work it is, such as writing
  or programming;
- a **repeat rule** (optional);
- **subtasks** (optional).

## Quick add

`a` opens a box in the top half of the screen to type a task in. Words
with a prefix set fields; the rest is the title:

```
write release notes p:jiary due:fri on:mon est:1h every:week @writing
```

| Prefix | Sets | Examples |
|--------|------|----------|
| `p:` | the project, made if there's none by that name | `p:jiary`, `p:"side project"` |
| `on:` | the scheduled day | `on:today`, `on:tomorrow`, `on:mon`, `on:2026-12-01` |
| `due:` | the due date | the same as `on:` |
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
- With no `p:`, the task goes to the Inbox (see [Views](views.md#inbox)).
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

A repeating task needs a day. Without `on:` or `due:`, it's scheduled for
the rule's first day from today (`every:mon` added on a Sunday: tomorrow).

When you mark it done (or drop it, to skip one), the next one is made:
the same title, project, estimate and rule, with its subtasks set back to
to do. Its scheduled day is the rule's next one after the old day that's
also after today, so finishing late doesn't leave missed ones to work
through. A due date keeps its distance from the scheduled day. The
status line says when the next one is.

The finished task stays in your history, without the rule, so reopening
it doesn't make a second next one. To stop a task repeating, edit it and
delete its `every:` word, or delete it.

Monthly on the 31st falls on the last day of shorter months, and stays
there afterwards.

## Projects

Projects head the list, by name, after the tasks without one. Each shows
how many open tasks it has.

- **Make** one by naming it in a task's `p:`. Names ignore case: `p:Jiary`
  and `p:jiary` are the same project.
- **Rename** one with `e` on its heading. Its tasks follow. The same
  line takes an activity, `janner @programming`: the kind of work its
  tasks are unless they say otherwise. Deleting the `@` word clears it.
- **Archive** one with `z` on its heading: it and its tasks leave the
  list, nothing is deleted. `.` shows archived projects again, and `z`
  unarchives. Adding a task to an archived project unarchives it.
- **Delete** one with `d` on its heading. Its tasks are kept, without a
  project. A project with time tracked on its tasks can't be deleted,
  only archived, so the time keeps its project.

A task with time tracked on it can't be deleted either: drop it (`-`)
instead. See [Tracking time](time.md).

## Where tasks show

Tasks show in four views (Today, Upcoming, Week and Projects), each
described in [Views](views.md). A due date shows in yellow on the day and
red once it's past.

## Undo

`u` undoes the last change: an add, an edit, a status change (with the
next repeat it made), a delete (with its subtasks), a project change, or
starting and stopping work. Only the last one.
