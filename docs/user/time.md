# Tracking time

Janner records the time you spend on your tasks: when you started and
stopped, what kind of work it was, and how focused you were. It's
[Jiary](https://github.com/barcanjocs/jiary)'s time tracking, built in.

## Working on a task

Select a task and press `w`. The strip at the top shows what's running
and for how long:

```
 ● 00:42:07  write the release notes · janner · writing
```

The task shows `[●]` in the list while it runs, and is marked in
progress (`[~]` once you stop: started, not finished). Its time spent shows beside its estimate, like `1h10/2h`.

- `w` on another task switches to it: the first one ends there and then.
- `w` on the task that's running stops it, and so does `s`, from
  anywhere.
- Marking a task done (`x`) or dropped (`-`) stops its work too.

Quitting Janner leaves the session running; it's there when you come
back.

## Pomodoros

Work in set stretches with a break after each. `:pomodoro` opens a line
with what's set (`off 25/5`); type the mode, the minutes of work and
break, or both:

- `off`: work runs as long as it runs (the default).
- `hard`: when work has run its stretch (25 minutes, say), Janner stops
  it there and starts a break; when the break's up, it ends that too. `r`
  gets back to the task, `w` starts on another.
- `soft`: nothing stops. Past its stretch, the bar at the top turns
  green (blue in a theme whose accent is green already) and says `break
  earned`; take one with `b`, and the bar counts
  it down, turning yellow (`break's over`) once it's up.

`50/10` sets 50 minutes of work and 10 of break, keeping the mode;
`hard 45` sets the work alone.

While one runs:

- The top bar shows a small bar filling as the stretch goes, the time
  left and what it is (`24:57 left`); past it, `+02:10 break earned`.
- The menu bar item shows the time left after a pie that fills by
  quarters (`◔ 18:32`), `✓ +02:10` once a break's earned, `! +01:05`
  once one's over.
- The menu bar's panel has a card with the time large, a bar across, and
  a dot for each pomodoro done today.

The desktop app (macOS) also sends a notification at each turn, with a
sound: in hard, when work stops for a break and when the break ends; in
soft, when a break's earned and when one taken is over. macOS asks once
whether Janner may; System Settings → Notifications changes it later.
`silent` in the line drops the sound (`soft 25/5 silent`), `sound`
brings it back. A turn Janner catches up on after being closed isn't
told.

A stretch counts from when that work started: `w` on another task
starts a new one. Only work started after pomodoros were turned on
counts, so turning `hard` on doesn't cut short what's already run longer.
A hard step happens in whichever Janner is open (the desktop app or the
terminal one), and catches up when one opens: work left running is
stopped where its stretch ended. `u` undoes a step.

## The focus view

`f` brings the session to the middle of the screen, over the rest of
Janner, which dims behind it: a large clock at the top, its time spent
against the estimate, the task with its project and activity, and below
them, filling the rest, its notes, newest first by day.
It's for diving into the work, with nothing else asking for attention.

The session's keys work there, on the task being worked on whatever is
selected in the list: `n` notes it, `x` finishes it, `i` `b` `m` step
away and `r` comes back, `s` stops, `{` `}` fix the start, `u` undoes.
The focus question shows in the panel when work ends. `f` or `Esc`
goes back to Janner.

## The menu bar (desktop app, macOS)

The desktop app puts the session in the menu bar, so it's in sight with
Janner's window closed or behind other windows:

```
[J] 00:42:07 write the release notes
```

Janner's logo, the J, is always there; with nothing running it's the
logo alone. `◌` marks a step away (`◌ 00:05:12 Break`).

A click on it opens Janner's panel under it:

- The session large: its clock, the task, its project and time against
  the estimate, with a bar that fills (yellow once past it).
- Its moves as buttons: **Stop**, **Break**, **Meeting**, **Interrupted**
  and **Note…** (which brings Janner forward with the note box open).
  Stepped away, **Back to** the task; with nothing running, **Resume**
  the last one.
- The away question, when one is waiting (see *Time away*).
- How today is going: worked against booked, interruptions, focus.
- What's booked now, each to start with a click; else what's next today.
- **Open Janner** and **Quit**.

It closes when you click anywhere else, or the J again.

Closing Janner's window hides it rather than quitting: Janner carries on
in the menu bar, and its Dock icon or **Open Janner** brings the window
back. **Quit** (or `Cmd+Q`) ends it, which you'll need before running
`janner` in a terminal, since one of the two is open at a time.

## Time away (desktop app, macOS)

Left for lunch with the clock running? When the computer has gone
untouched (or asleep) for 10 minutes while you work on a task, the
desktop app asks, once you're back, what that time was:

```
You were away 1h02
From 12:03 to 13:05, with write the release notes running.
k Work   b A break   m A meeting   s Stopped at 12:03
```

- `k` (or `Esc`): work after all; nothing changes.
- `b` or `m`: a break or a meeting from when you left to when you came
  back, and the work carries on from there.
- `s`: the work ended when you left.

`u` undoes the answer. The question waits until it's answered, or the
work ends some other way. With the window hidden, it's at the top of the
menu bar's panel, and a `?` shows before the clock.

Janner closed can't watch, so while a task runs it notes when you last
used the computer (in `last_active`, see [Your data](data.md)). Opened
again with the work still running long after that, a timer left going
overnight, say, it asks the same question about the time since: `s`
ends the work when you were last there.

`away_minutes` in `settings.conf` sets how long counts as away; `0`
turns the question off.

## Something new

`W` opens a `Work on:` line, the same as quick add's: `fix the printer
p:home @admin` makes the task and starts working on it at once. What you
did unplanned is then a task like any other, in its project.

## Activities

Each session records what kind of work it was. It comes from the task's
activity (`@writing` in quick add), else its parent task's, else its
project's (`janner @programming` on the project's line), else none.
A session keeps the activity it started with, so changing a task's later
doesn't rewrite your history.

`Tab` on an `@` word completes it from the activities you've used, the
most recent first: `@wr` `Tab` gives `@writing`. Activities that start
with what you typed come before those that only contain it, and more
`Tab`s go through the rest.

## Rating your focus

For 5 seconds after work ends, the strip asks how focused it was, with a
bar that drains:

- `1`: bad (fragmented, many switches)
- `2`: poor
- `3`: ok
- `4`: good
- `5`: great (deep flow)

While the question shows, `1` to `5` rate rather than pick views. Ignore
it and the session stays unrated. Undoing (`u`) takes the rating back
with whatever ended the work.

## Stepping away

Three keys step you out of your work:

- `i`: an interruption (a colleague, a call, a message you had to answer).
- `b`: a break, on purpose. It works with nothing running too.
- `m`: a meeting. It counts as work time.

`r` goes back to the task you last worked on. So an interruption is a
round trip of two keys, `i` … `r`. Interruptions are counted per day:
the details pane shows today's when Today is selected in the sidebar.

## Fixing the start

Started late? `{` moves the running session's start 5 minutes earlier,
`}` 5 minutes later, never into the future. If it began by switching
from another session, that one's end moves with it (keeping at least a
minute). After a gap, the start stops at the end of the session before.

## What the details show

The details pane lists all of a task's sessions, newest first, under a
heading for each day (when, how long, and its focus as `F1` to `F5`), its time spent with its subtasks', and, for a repeating
task, the time across all its occurrences. With Today selected in the
sidebar, the day's work time and interruptions.
