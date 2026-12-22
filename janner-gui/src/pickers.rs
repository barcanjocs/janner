//! The pickers: the palette, search, the project, slot and theme
//! pickers; their choices, moving among them and picking.

use chrono::NaiveDate;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use janner_core::choices::{ProjectChoice, SlotChoice};
use janner_core::commands::palette_matches;
use janner_core::settings::Appearance;

use crate::app::*;

/// What a palette entry does: a key's work (the TUI's commands), or one of
/// the window's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    /// One of core's commands (control.rs), and the key that does the
    /// same, shown beside it.
    Command(Command, Option<char>),
    /// Pick a theme.
    Theme,
    /// Light, dark, or as the system is, round.
    Appearance,
    /// Quit: ⌘Q here, not the TUI's `q`, which the window leaves alone.
    Quit,
}

pub struct PaletteEntry {
    pub name: &'static str,
    pub description: &'static str,
    pub run: Run,
}

/// Whether `query`'s letters are in `name`, in order (any case).
pub fn subsequence(name: &str, query: &str) -> bool {
    let mut chars = name.chars().flat_map(char::to_lowercase);
    query
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !c.is_whitespace())
        .all(|q| chars.any(|c| c == q))
}

/// The palette's entries for `query`: the TUI's commands that match, best
/// first, then the window's own.
pub fn palette_entries(query: &str) -> Vec<PaletteEntry> {
    let mut entries = palette_matches(query)
        .into_iter()
        .map(|c| PaletteEntry {
            name: c.name,
            description: c.description,
            run: match c.run {
                Command::Quit => Run::Quit,
                command => Run::Command(command, c.key),
            },
        })
        .collect::<Vec<_>>();
    entries.extend(
        WINDOW_COMMANDS
            .iter()
            .filter(|(name, ..)| subsequence(name, query.trim()))
            .map(|&(name, description, run)| PaletteEntry {
                name,
                description,
                run,
            }),
    );
    entries
}

impl Janner {
    pub(crate) fn picker_input(
        &mut self,
        placeholder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let placeholder = placeholder.to_string();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        input.update(cx, |state, cx| state.focus(window, cx));
        let sub = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Change => {
                this.reset_selection();
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.pick(window, cx),
            _ => {}
        });
        self._subscriptions.push(sub);
        input
    }

    pub(crate) fn reset_selection(&mut self) {
        match &mut self.overlay {
            Some(Overlay::Palette { selection, .. })
            | Some(Overlay::Search { selection, .. })
            | Some(Overlay::Projects { selection, .. })
            | Some(Overlay::Slot { selection, .. })
            | Some(Overlay::Themes { selection, .. }) => *selection = 0,
            _ => {}
        }
    }

    pub fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.picker_input("words in a task's title, project or notes", window, cx);
        self.overlay = Some(Overlay::Search {
            input,
            selection: 0,
        });
        cx.notify();
    }

    /// Task `id`, found: selected where it shows (closed tasks shown, if
    /// they were hidden and it's one).
    pub fn go_to_found(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if !self.cursor.go_to(&self.planner, id) {
            self.cursor.show_closed = true;
            self.cursor.rebuild(&self.planner, true);
            if !self.cursor.go_to(&self.planner, id) {
                return self.error("It's in no view shown.", window, cx);
            }
            self.notice("Closed tasks are shown now; . hides them.", window, cx);
        }
        self.set_pane(Pane::List);
        self.detail_item = 0;
        self.scroll_to_selection();
        cx.notify();
    }

    pub fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.picker_input("a command", window, cx);
        self.overlay = Some(Overlay::Palette {
            input,
            selection: 0,
        });
        cx.notify();
    }

    pub fn open_project_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.selected_task() else {
            return self.error("Select a task to move to a project.", window, cx);
        };
        if task.parent_id.is_some() {
            return self.error(
                "A subtask is in its task's project; p on the task moves both.",
                window,
                cx,
            );
        }
        let task = task.id;
        let input = self.picker_input("a project, or a new one's name", window, cx);
        self.overlay = Some(Overlay::Projects {
            task,
            input,
            selection: 0,
        });
        cx.notify();
    }

    pub fn open_slot_picker(
        &mut self,
        day: NaiveDate,
        start: i64,
        minutes: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.picker_input("a task, or a new one to make", window, cx);
        self.overlay = Some(Overlay::Slot {
            day,
            start,
            minutes,
            input,
            selection: 0,
        });
        cx.notify();
    }

    pub fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay = None;
        self._subscriptions.clear();
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// How many choices the open picker has.
    pub fn choice_count(&self, cx: &App) -> usize {
        match &self.overlay {
            Some(Overlay::Palette { input, .. }) => palette_entries(&input.read(cx).value()).len(),
            Some(Overlay::Search { input, .. }) => {
                self.planner.search(&input.read(cx).value()).len()
            }
            Some(Overlay::Themes { input, .. }) => {
                self.theme_choices(&input.read(cx).value()).len()
            }
            Some(Overlay::Projects { input, .. }) => {
                self.planner.project_choices(&input.read(cx).value()).len()
            }
            Some(Overlay::Slot { input, .. }) => self.slot_choices(&input.read(cx).value()).len(),
            _ => 0,
        }
    }

    pub fn slot_choices(&self, query: &str) -> Vec<(SlotChoice, String)> {
        let selected = self.selected_task().map(|t| t.id);
        self.views().slot_choices(query, selected)
    }

    pub(crate) fn move_choice(&mut self, delta: isize, cx: &App) {
        let last = self.choice_count(cx).saturating_sub(1);
        match &mut self.overlay {
            Some(Overlay::Palette { selection, .. })
            | Some(Overlay::Search { selection, .. })
            | Some(Overlay::Projects { selection, .. })
            | Some(Overlay::Slot { selection, .. })
            | Some(Overlay::Themes { selection, .. }) => {
                *selection = selection.saturating_add_signed(delta).min(last);
            }
            _ => {}
        }
    }

    /// Enter in a picker: what it's on.
    pub fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(overlay) = self.overlay.as_ref() else {
            return;
        };
        match overlay {
            Overlay::Palette { input, selection } => {
                let query = input.read(cx).value().to_string();
                let Some(run) = palette_entries(&query).get(*selection).map(|e| e.run) else {
                    return;
                };
                self.close_overlay(window, cx);
                self.run(run, window, cx);
            }
            Overlay::Search { input, selection } => {
                let query = input.read(cx).value().to_string();
                let Some(id) = self
                    .planner
                    .search(&query)
                    .get(*selection)
                    .map(|h| h.task.id)
                else {
                    return;
                };
                self.close_overlay(window, cx);
                self.go_to_found(id, window, cx);
            }
            Overlay::Projects {
                task,
                input,
                selection,
            } => {
                let task = *task;
                let choices = self.planner.project_choices(&input.read(cx).value());
                let Some((choice, _)) = choices.get(*selection).cloned() else {
                    return;
                };
                self.close_overlay(window, cx);
                let name = match choice {
                    ProjectChoice::Inbox => None,
                    ProjectChoice::Project(p) => {
                        self.planner.project(Some(p)).map(|p| p.name.clone())
                    }
                    ProjectChoice::New(name) => Some(name),
                };
                let result = self.planner.move_to(task, name.as_deref());
                self.act(result, window, cx);
            }
            Overlay::Slot {
                day,
                start,
                minutes,
                input,
                selection,
            } => {
                let (day, start, minutes) = (*day, *start, *minutes);
                let choices = self.slot_choices(&input.read(cx).value());
                let Some((choice, _)) = choices.get(*selection).cloned() else {
                    return;
                };
                self.close_overlay(window, cx);
                let result = match choice {
                    SlotChoice::Task(id) => self.planner.book(id, day, start, minutes),
                    SlotChoice::New(line) => self.planner.add_in_slot(&line, day, start, minutes),
                };
                self.act(result, window, cx);
            }
            Overlay::Themes { input, selection } => {
                let choices = self.theme_choices(&input.read(cx).value());
                let Some(name) = choices.get(*selection).cloned() else {
                    return;
                };
                self.close_overlay(window, cx);
                self.choose_theme(name, window, cx);
            }
            Overlay::Book(_) | Overlay::Help => {}
        }
    }

    /// A palette entry's work.
    pub fn run(&mut self, run: Run, window: &mut Window, cx: &mut Context<Self>) {
        match run {
            Run::Command(command, _) => {
                self.run_command(command, window, cx);
                self.scroll_to_selection();
            }
            Run::Theme => self.open_themes(window, cx),
            Run::Appearance => self.cycle_appearance(window, cx),
            Run::Quit => cx.quit(),
        }
    }

    /// The themes' names for what's typed, the one in use first.
    pub fn theme_choices(&self, query: &str) -> Vec<SharedString> {
        let mut names = self
            .families
            .iter()
            .map(|f| f.name.clone())
            .filter(|name| subsequence(name, query.trim()))
            .collect::<Vec<_>>();
        names.sort_by_key(|name| name.as_ref() != self.settings.theme);
        names
    }

    pub(crate) fn open_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.picker_input("a theme", window, cx);
        self.overlay = Some(Overlay::Themes {
            input,
            selection: 0,
        });
        cx.notify();
    }

    /// Shows the theme in the settings, light or dark as they say; the
    /// Default when there's none by its name.
    pub fn apply_theme(&self, window: &mut Window, cx: &mut App) {
        let family = self
            .families
            .iter()
            .find(|f| f.name.as_ref() == self.settings.theme)
            .or(self.families.first());
        if let Some(family) = family {
            crate::themes::apply(family, self.settings.appearance, window, cx);
        }
    }

    pub(crate) fn choose_theme(
        &mut self,
        name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.theme = name.to_string();
        self.save_settings(window, cx);
        self.apply_theme(window, cx);
        self.notice(format!("Theme: {name}."), window, cx);
        cx.notify();
    }

    pub(crate) fn cycle_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.appearance = self.settings.appearance.next();
        self.save_settings(window, cx);
        self.apply_theme(window, cx);
        let said = match self.settings.appearance {
            Appearance::System => "Light or dark as the system is.",
            Appearance::Light => "Light.",
            Appearance::Dark => "Dark.",
        };
        self.notice(said, window, cx);
        cx.notify();
    }

    /// Tab in the palette: the picked command's name.
    pub(crate) fn complete_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Palette { input, selection }) = &mut self.overlay else {
            return;
        };
        let query = input.read(cx).value().to_string();
        if let Some(entry) = palette_entries(&query).get(*selection) {
            let name = entry.name.to_string();
            *selection = 0;
            input.update(cx, |state, cx| {
                let end = name.len();
                state.set_value(name, window, cx);
                state.set_selected_range(end..end, cx);
            });
        }
    }
}
