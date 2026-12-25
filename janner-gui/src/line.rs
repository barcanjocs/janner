//! The input box: opened for a purpose, its activity completion, and
//! saved (core's `save_input`), or its settings lines kept.

use chrono::NaiveDate;
use gpui_kit::component::input::{EditorState, InputEvent, InputState};
use gpui_kit::*;
use janner_core::details::{Field, Item};
use janner_core::quick_add;
use janner_core::views::View;

use crate::app::*;

/// The text of the open box: a line, or a note's text.
pub enum Editor {
    Line(Entity<InputState>),
    /// A note's: several lines, its Markdown highlighted as it's typed,
    /// and drawn as it will show under it (overlays.rs).
    Text(Entity<EditorState>),
}

pub struct LineBox {
    pub purpose: Purpose,
    pub editor: Editor,
    /// What was wrong with the last try; the box stays open.
    pub error: Option<String>,
    /// The `@` word Tab last completed, so the next Tab cycles on.
    completion: Option<Completion>,
    /// A due date's box: months browsed from the one its day is in
    /// (today's, with none typed); typing goes back to it.
    pub month_shift: i64,
}

struct Completion {
    /// Where its `@` is, in chars.
    start: usize,
    typed: String,
    next: usize,
    /// Where the cursor was left, in chars: a Tab anywhere else starts over.
    end: usize,
}

impl Janner {
    /// Opens the box for `purpose` with `text`, the cursor `cursor` chars
    /// in.
    pub fn open(
        &mut self,
        purpose: Purpose,
        text: String,
        cursor: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = text
            .char_indices()
            .nth(cursor)
            .map_or(text.len(), |(i, _)| i);
        let editor = match purpose.multiline() {
            true => {
                let state = cx.new(|cx| {
                    EditorState::new(window, cx)
                        .language("markdown")
                        .line_number(false)
                        .folding(false)
                        .soft_wrap(true)
                        .submit_on_enter(true)
                        .placeholder(purpose.placeholder())
                });
                state.update(cx, |state, cx| {
                    state.set_value(text.clone(), window, cx);
                    state.set_selected_range(at..at, cx);
                    state.focus(window, cx);
                });
                self.note_text = text.clone();
                let sub = cx.subscribe_in(&state, window, |this, state, event, window, cx| {
                    match event {
                        InputEvent::PressEnter { shift: false, .. } => this.submit(window, cx),
                        // Lists go on (markdown_edit.rs); the preview under
                        // it follows.
                        InputEvent::Change => {
                            let (after, cursor) = {
                                let s = state.read(cx);
                                (s.value().to_string(), s.cursor())
                            };
                            let before = std::mem::replace(&mut this.note_text, after.clone());
                            if let Some(fix) = crate::markdown_edit::fix(&before, &after, cursor) {
                                state.update(cx, |s, cx| {
                                    use gpui_kit::EntityInputHandler as _;
                                    s.set_selected_range(fix.range, cx);
                                    s.replace_text_in_range(None, &fix.text, window, cx);
                                    s.set_selected_range(fix.cursor..fix.cursor, cx);
                                });
                                // The fix's own Change comes next: with the
                                // text as it left it, it reads as no edit.
                                // Else its `*` looks typed and doubles again,
                                // forever.
                                this.note_text = state.read(cx).value().to_string();
                            }
                            cx.notify();
                        }
                        _ => {}
                    }
                });
                self._subscriptions.push(sub);
                Editor::Text(state)
            }
            false => {
                let state =
                    cx.new(|cx| InputState::new(window, cx).placeholder(purpose.placeholder()));
                state.update(cx, |state, cx| {
                    state.set_value(text.clone(), window, cx);
                    state.set_selected_range(at..at, cx);
                    state.focus(window, cx);
                });
                let sub =
                    cx.subscribe_in(&state, window, |this, _, event, window, cx| match event {
                        InputEvent::PressEnter { .. } => this.submit(window, cx),
                        InputEvent::Change => {
                            if let Some(line) = this.line.as_mut() {
                                line.month_shift = 0;
                            }
                        }
                        _ => {}
                    });
                self._subscriptions.push(sub);
                Editor::Line(state)
            }
        };
        self.line = Some(LineBox {
            purpose,
            editor,
            error: None,
            completion: None,
            month_shift: 0,
        });
        cx.notify();
    }

    /// A day clicked on a due date's month: the box's line says it, a
    /// time it had kept, ready to save.
    pub fn pick_due_day(&mut self, day: NaiveDate, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Editor::Line(state)) = self.line.as_ref().map(|l| &l.editor) else {
            return;
        };
        let state = state.clone();
        let text = janner_core::input::with_day(&state.read(cx).value(), day);
        state.update(cx, |s, cx| {
            s.set_value(text, window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    /// The due date's month a month on (`1`) or back (`-1`), the box
    /// still taking keys.
    pub fn shift_due_month(&mut self, by: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.line.as_mut() else {
            return;
        };
        line.month_shift += by;
        if let Editor::Line(state) = &line.editor {
            state.update(cx, |s, cx| s.focus(window, cx));
        }
        cx.notify();
    }

    pub fn close_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.line = None;
        self._subscriptions.clear();
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn line_text(&self, cx: &App) -> String {
        match self.line.as_ref().map(|l| &l.editor) {
            Some(Editor::Line(state)) => state.read(cx).value().to_string(),
            Some(Editor::Text(state)) => state.read(cx).value().to_string(),
            None => String::new(),
        }
    }

    /// Saves the box; on a mistake it stays open, saying what's wrong.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.line.as_ref() else {
            return;
        };
        let purpose = line.purpose;
        let text = self.line_text(cx);
        if purpose == Purpose::Pomodoro {
            return self.set_pomodoro(&text, window, cx);
        }
        if purpose == Purpose::Calendars {
            return self.set_calendars(&text, window, cx);
        }
        let done = match self.planner.save_input(purpose, &text) {
            Ok(done) => done,
            Err(e) => {
                if let Some(line) = self.line.as_mut() {
                    line.error = Some(e.to_string());
                }
                return cx.notify();
            }
        };
        self.close_line(window, cx);
        let selected = (self.cursor.week_day, self.cursor.selected());
        let (task, note) = (done.task, done.note);
        // Recorded and said, its task selected (`done`); then what the
        // box says to select (core's `after_input`).
        self.done(done, window, cx);
        match self.planner.after_input(purpose, task, note) {
            After::Keep => {
                self.cursor.week_day = selected.0;
                self.cursor.restore(selected.1);
            }
            After::LastRow => self.cursor.select_end(true),
            After::Show(view) => {
                self.show_view(view, cx);
                self.set_pane(Pane::Sidebar);
            }
            After::Select(row) => self.cursor.select(row, true),
            After::Task { .. } | After::Nothing => {}
        }
    }

    /// Tab on an `@` word: the activities used before that start with
    /// what's typed (in any case), the most recent first, then those that
    /// only contain it; each Tab the next.
    pub(crate) fn complete_activity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let activities = self.planner.activities();
        let Some(line) = self.line.as_mut() else {
            return;
        };
        let Editor::Line(state) = &line.editor else {
            return;
        };
        let text = state.read(cx).value().to_string();
        let byte = state.read(cx).cursor();
        let cursor = text[..byte.min(text.len())].chars().count();
        let (start, typed, next) = match &line.completion {
            Some(c) if c.end == cursor => (c.start, c.typed.clone(), c.next),
            _ => match quick_add::activity_at(&text, cursor) {
                Some((start, typed)) => (start, typed, 0),
                None => return,
            },
        };
        let lower = typed.to_lowercase();
        let starts = activities
            .iter()
            .filter(|a| a.to_lowercase().starts_with(&lower));
        let contains = activities.iter().filter(|a| {
            let a = a.to_lowercase();
            !a.starts_with(&lower) && a.contains(&lower)
        });
        let matches = starts.chain(contains).collect::<Vec<_>>();
        if matches.is_empty() {
            let error = format!("No activity used yet matches @{typed}.");
            line.error = Some(error);
            cx.notify();
            return;
        }
        let word = quick_add::format_activity(matches[next % matches.len()]);
        let chars = text.chars().collect::<Vec<_>>();
        let mut new: String = chars[..start].iter().collect();
        new.push_str(&word);
        new.extend(&chars[cursor.min(chars.len())..]);
        let end = start + word.chars().count();
        let at = new.char_indices().nth(end).map_or(new.len(), |(i, _)| i);
        line.completion = Some(Completion {
            start,
            typed,
            next: next + 1,
            end,
        });
        state.update(cx, |state, cx| {
            state.set_value(new, window, cx);
            state.set_selected_range(at..at, cx);
        });
        cx.notify();
    }

    /// `P`: a new project's line: in the area the view is in, or (from a
    /// sidebar group's `+`, `Some`) in that group's area, or none.
    pub fn open_add_project(
        &mut self,
        group: Option<Option<i64>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = match group {
            None => self.planner.new_project_line(self.cursor.view),
            Some(Some(area)) => self.planner.new_project_line(View::Area(area)),
            Some(None) => String::new(),
        };
        self.open(Purpose::AddProject, text, 0, window, cx);
    }

    /// The details' item `index` on its own line, as it's written in quick
    /// add, or the note.
    pub fn open_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.detail_items();
        let Some(item) = items.get(index.min(items.len().saturating_sub(1))).copied() else {
            return;
        };
        self.detail_item = index;
        let scope = self.scope();
        let task = self.details_task().cloned();
        let (purpose, text) = match (item, scope, task) {
            (Item::Note(id), _, _) => {
                let note = self.planner.notes().iter().find(|n| n.id == id);
                (
                    Purpose::EditNote(id),
                    note.map(|n| n.text.clone()).unwrap_or_default(),
                )
            }
            (Item::Page(field), Some(on), _) => {
                match janner_core::handle::edit_page_field(&self.planner, on, field) {
                    Some(line) => line,
                    None => return,
                }
            }
            (Item::Description, Some(on), _) => {
                (Purpose::DescribeOn(on), self.planner.description_of(on))
            }
            // A subtask's project, its task's: opened, it goes there, on
            // the subtask (it moves with its task, not on its own).
            (Item::Field(Field::Project), None, Some(task)) if task.parent_id.is_some() => {
                let project = self.planner.top_of(&task).project_id;
                self.show_view(janner_core::views::View::Project(project), cx);
                self.cursor
                    .select(janner_core::views::Row::Task(task.id), false);
                self.set_pane(Pane::List);
                self.scroll_to_selection();
                cx.notify();
                return;
            }
            // A subtask's task: opened, it goes there.
            (Item::Field(Field::Parent), None, Some(task)) => {
                if let Some(parent) = task.parent_id {
                    self.go_to_task(parent, window, cx);
                }
                return;
            }
            (Item::Field(field), None, Some(task)) => (
                Purpose::Field(task.id, field),
                self.planner.field_text(&task, field),
            ),
            (Item::Description, None, Some(task)) => (
                Purpose::Describe(task.id),
                task.description.clone().unwrap_or_default(),
            ),
            _ => return,
        };
        let cursor = text.chars().count();
        self.open(purpose, text, cursor, window, cx);
    }

    /// `:pomodoro`'s line saved: the settings as it says, or the box
    /// kept open saying what's wrong.
    pub(crate) fn set_pomodoro(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        match self.settings.pomodoro.parse(text, self.planner.now()) {
            Ok(pomodoro) => {
                self.close_line(window, cx);
                if pomodoro.mode != janner_core::pomodoro::Mode::Off
                    && let Some(notifier) = &self.notifier
                {
                    notifier.ask();
                }
                self.settings.pomodoro = pomodoro;
                self.save_settings(window, cx);
                self.notice(pomodoro.describe(), window, cx);
            }
            Err(e) => {
                if let Some(line) = self.line.as_mut() {
                    line.error = Some(e);
                }
            }
        }
        cx.notify();
    }

    /// `:calendars`' line saved: the links kept, and read at once.
    pub(crate) fn set_calendars(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_line(window, cx);
        let links = janner_core::calendar::links(text);
        self.settings.calendars = links.join(" ");
        self.save_settings(window, cx);
        if let Some(sync) = self.calendars.as_mut() {
            sync.refresh();
        }
        self.calendars_tick();
        let said = match links.len() {
            0 => "No calendars.".to_string(),
            n => format!(
                "Reading {n} calendar{}; their meetings show as busy time in a moment.",
                if n == 1 { "" } else { "s" }
            ),
        };
        self.notice(said, window, cx);
        cx.notify();
    }

    /// Project `id`'s dot coloured (from its sidebar menu).
    pub fn set_project_color(
        &mut self,
        id: i64,
        color: Option<janner_core::color::ProjectColor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.planner.set_project_color(id, color);
        self.act(result, window, cx);
        cx.notify();
    }
}
