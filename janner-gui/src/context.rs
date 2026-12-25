//! Right-click menus: on a task (in a list, on a board, in a day), a
//! section's heading, a daily, and a project or area in the sidebar.
//! Each item stands for a key: picking it selects what was clicked and
//! presses that key, so a menu does what the keys do, and the two never
//! drift apart.

use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use janner_core::task::{Status, Task};
use janner_core::views::View;

use crate::app::{Command, Janner, Key, Pane};

/// One line of a menu.
#[derive(Clone)]
pub enum Entry {
    /// Its label, the key it presses, and whether it's a dangerous one.
    Run(String, Key, bool),
    /// Its label, and the command it runs (one with no key).
    Named(String, Command),
    /// A project's colours, to pick from: the project, and its colour now.
    Colors(i64, Option<janner_core::color::ProjectColor>),
    Separator,
}

fn run(label: &str, key: char) -> Entry {
    Entry::Run(label.to_string(), Key::Char(key), false)
}

/// What was right-clicked, to select before the key.
#[derive(Clone, Copy)]
pub enum Place {
    /// A row of the list (or, with a day, a calendar's or board's column).
    Row { day: Option<usize>, index: usize },
    /// An entry of the sidebar.
    Sidebar(View),
    /// The list itself, off its rows: the selection left as it is.
    List,
}

/// `menu` with `entries`, each picked through `this`.
pub fn build(
    menu: PopupMenu,
    entries: &[Entry],
    place: Place,
    this: &WeakEntity<Janner>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let mut menu = menu;
    for entry in entries {
        menu = entry_in(menu, entry, place, this, Some((&mut *window, &mut *cx)));
    }
    menu
}

/// `build`, where a submenu can't open (no colours offered).
pub fn build_flat(
    menu: PopupMenu,
    entries: &[Entry],
    place: Place,
    this: &WeakEntity<Janner>,
) -> PopupMenu {
    entries
        .iter()
        .fold(menu, |menu, entry| entry_in(menu, entry, place, this, None))
}

/// A project's colours, each with its dot; the one it has ticked.
fn colors(
    menu: PopupMenu,
    project: i64,
    now: Option<janner_core::color::ProjectColor>,
    this: &WeakEntity<Janner>,
) -> PopupMenu {
    use janner_core::color::ProjectColor;
    let choices = std::iter::once(None).chain(ProjectColor::ALL.into_iter().map(Some));
    choices.fold(menu, |menu, color| {
        let this = this.clone();
        let label = color.map_or("None".to_string(), ProjectColor::name);
        let item = PopupMenuItem::element(move |_, cx| {
            div()
                .w_full()
                .h_flex()
                .gap_2()
                .child(crate::style::project_dot(color, cx))
                .child(div().flex_1().child(label.clone()))
                .when(color == now, |row| {
                    row.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("✓"),
                    )
                })
        })
        .on_click(move |_, window, cx| {
            let _ = this.update(cx, |janner, cx| {
                janner.set_project_color(project, color, window, cx)
            });
        });
        menu.item(item)
    })
}

fn entry_in(
    menu: PopupMenu,
    entry: &Entry,
    place: Place,
    this: &WeakEntity<Janner>,
    host: Option<(&mut Window, &mut Context<PopupMenu>)>,
) -> PopupMenu {
    match entry {
        Entry::Separator => menu.separator(),
        Entry::Colors(project, now) => match host {
            Some((window, cx)) => {
                let (project, now, this) = (*project, *now, this.clone());
                menu.submenu("Colour", window, cx, move |m, _, _| {
                    colors(m, project, now, &this)
                })
            }
            None => menu,
        },
        Entry::Named(label, command) => {
            let (this, command) = (this.clone(), *command);
            menu.item(
                PopupMenuItem::new(label.clone()).on_click(move |_, window, cx| {
                    let _ = this.update(cx, |janner, cx| {
                        janner.run_named_from_menu(place, command, window, cx)
                    });
                }),
            )
        }
        Entry::Run(label, key, danger) => {
            let (this, key, danger) = (this.clone(), *key, *danger);
            let label = label.clone();
            // The label, and the key that does the same, dimmed on the
            // right.
            let item = PopupMenuItem::element(move |_, cx| {
                let theme = cx.theme();
                div()
                    .w_full()
                    .h_flex()
                    .justify_between()
                    .gap_6()
                    .child(
                        div()
                            .when(danger, |label| label.text_color(theme.danger))
                            .child(label.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(key_name(key)),
                    )
            })
            .on_click(move |_, window, cx| {
                let _ = this.update(cx, |janner, cx| {
                    janner.run_from_menu(place, key, window, cx)
                });
            });
            menu.item(item)
        }
    }
}

/// How a key reads beside its menu item: `x`, `J`, `Enter`.
fn key_name(key: Key) -> String {
    match key {
        Key::Char(c) => c.to_string(),
        Key::Enter => "Enter".to_string(),
        Key::Esc => "Esc".to_string(),
        other => format!("{other:?}"),
    }
}

/// A project's or an area's menu item that saves it as Markdown
/// (export.rs).
const EXPORT: &str = "Export as Markdown";

impl Janner {
    /// `element`, with `entries` on a right click (none: no menu).
    pub fn with_menu<E>(
        &self,
        element: E,
        entries: Vec<Entry>,
        place: Place,
        cx: &mut Context<Self>,
    ) -> AnyElement
    where
        E: InteractiveElement + ParentElement + Styled + IntoElement + 'static,
    {
        if entries.is_empty() {
            return element.into_any_element();
        }
        let this = cx.weak_entity();
        element
            .context_menu(move |menu, window, cx| build(menu, &entries, place, &this, window, cx))
            .into_any_element()
    }

    /// A menu's item picked: what was clicked selected, then its key.
    pub fn run_from_menu(
        &mut self,
        place: Place,
        key: Key,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match place {
            Place::Row { day, index } => self.click_row(day, index, cx),
            Place::Sidebar(view) => {
                self.set_pane(Pane::Sidebar);
                self.show_view(view, cx);
            }
            Place::List => self.set_pane(Pane::List),
        }
        self.list_key(key, window, cx);
    }

    /// A menu's keyless item picked: what was clicked selected, then the
    /// command.
    pub fn run_named_from_menu(
        &mut self,
        place: Place,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match place {
            Place::Row { day, index } => self.click_row(day, index, cx),
            Place::Sidebar(view) => {
                self.set_pane(Pane::Sidebar);
                self.show_view(view, cx);
            }
            Place::List => self.set_pane(Pane::List),
        }
        self.run_command(command, window, cx);
    }

    /// A task's menu, as it stands: its session, its status, editing,
    /// when it's for, where it goes; moving it where the list is in order.
    /// `day`: the week's or month's day it was right-clicked on, to offer
    /// taking it off that day.
    pub fn task_menu(&self, task: &Task, day: Option<chrono::NaiveDate>) -> Vec<Entry> {
        let running = self
            .planner
            .running()
            .is_some_and(|s| s.task_id == Some(task.id));
        let mut entries = vec![
            run(if running { "Stop" } else { "Work on it" }, 'w'),
            run(
                match task.status {
                    Status::Done => "Reopen",
                    _ => "Done",
                },
                'x',
            ),
            run(
                match task.status {
                    Status::Dropped => "Reopen",
                    _ => "Drop",
                },
                '-',
            ),
            run(
                match task.status {
                    Status::Doing => "Back to to do",
                    _ => "Mark in progress",
                },
                '~',
            ),
            Entry::Separator,
            run("Edit…", 'e'),
            run(
                match task.description {
                    Some(_) => "Edit the description…",
                    None => "Add a description…",
                },
                'D',
            ),
            run("Write a note…", 'n'),
        ];
        if task.parent_id.is_none() {
            entries.push(run("Add a subtask…", 'A'));
        }
        // Booked then already: the same items take it off (they toggle).
        let today = self.planner.today();
        let tomorrow = today + chrono::Days::new(1);
        let booked_on = |d| self.planner.bookings_of(task.id).any(|b| b.day == d);
        entries.extend([
            Entry::Separator,
            run(
                match booked_on(today) {
                    true => "Take off today",
                    false => "For today",
                },
                't',
            ),
            Entry::Named(
                match booked_on(tomorrow) {
                    true => "Take off tomorrow",
                    false => "For tomorrow",
                }
                .to_string(),
                Command::Schedule(1),
            ),
        ]);
        // On another day of the week or month it's booked: off that one.
        if let Some(day) = day
            && day != today
            && day != tomorrow
            && booked_on(day)
        {
            entries.push(Entry::Named(
                format!("Take off {}", day.format("%a %-d %b")),
                Command::TakeOff(day),
            ));
        }
        entries.push(run("Book a slot…", 'o'));
        // Missed: kept open, but on no day.
        if !self.planner.missed(task).is_empty() {
            entries.push(run("Let go (keep it, no day)", 'v'));
        }
        entries.push(run("Move to project…", 'p'));
        if self.cursor.is_board() {
            entries.extend([
                Entry::Separator,
                run("Move left", 'H'),
                run("Move right", 'L'),
                run("Move up", 'K'),
                run("Move down", 'J'),
            ]);
        } else if self.orderable() {
            entries.extend([Entry::Separator, run("Move up", 'K'), run("Move down", 'J')]);
        }
        entries.extend([
            Entry::Separator,
            Entry::Run("Delete".to_string(), Key::Char('d'), true),
        ]);
        entries
    }

    /// A section's heading's menu.
    pub fn section_menu(&self, id: i64) -> Vec<Entry> {
        let folded = self.planner.section(Some(id)).is_some_and(|s| s.folded);
        vec![
            Entry::Run(
                if folded { "Unfold" } else { "Fold" }.to_string(),
                Key::Enter,
                false,
            ),
            run("Add a task here…", 'a'),
            run("Rename…", 'e'),
            Entry::Separator,
            run("Move up", 'K'),
            run("Move down", 'J'),
            run("New section…", 'S'),
            Entry::Separator,
            Entry::Run("Delete the section".to_string(), Key::Char('d'), true),
        ]
    }

    /// A daily's menu.
    pub fn daily_menu(&self) -> Vec<Entry> {
        let mut entries = (1..=5)
            .map(|n| run(&format!("Rate {n}"), char::from(b'0' + n)))
            .collect::<Vec<_>>();
        entries.push(run("Not done", '0'));
        entries.extend([
            Entry::Separator,
            run("Rename…", 'e'),
            run("Move up", 'K'),
            run("Move down", 'J'),
            Entry::Separator,
            Entry::Run("Remove".to_string(), Key::Char('d'), true),
        ]);
        entries
    }

    /// The list's menu, off its rows: in a project, a task or a section
    /// added, and the list as a board; in the Inbox, a task and the board;
    /// elsewhere, a task (or what `a` adds there).
    pub fn list_menu(&self) -> Vec<Entry> {
        let view = self.cursor.view;
        let board = match self.cursor.boards.contains(&match view {
            View::Project(project) => project,
            _ => None,
        }) {
            true => "Show as a list",
            false => "Show as a board",
        };
        match view {
            View::Project(Some(_)) => vec![
                run("Add a task…", 'a'),
                run("New section…", 'S'),
                Entry::Separator,
                Entry::Named(board.to_string(), Command::Board),
            ],
            View::Project(None) => vec![
                run("Add a task…", 'a'),
                Entry::Separator,
                Entry::Named(board.to_string(), Command::Board),
            ],
            View::Area(_) => vec![run("New project…", 'a')],
            View::Dailies => vec![run("Add a daily…", 'a')],
            _ => vec![run("Add a task…", 'a')],
        }
    }

    /// A sidebar entry's menu: a project's, the Inbox's, an area's; none
    /// for the fixed views.
    pub fn sidebar_menu(&self, view: View) -> Vec<Entry> {
        let mut entries = self.sidebar_entry_menu(view);
        if !entries.is_empty() {
            entries.push(Entry::Separator);
        }
        entries.extend([
            Entry::Named("New project…".to_string(), Command::NewProject),
            Entry::Named("New area…".to_string(), Command::NewArea),
        ]);
        entries
    }

    fn sidebar_entry_menu(&self, view: View) -> Vec<Entry> {
        let board = match view {
            View::Project(project) if self.cursor.boards.contains(&project) => "Show as a list",
            _ => "Show as a board",
        };
        match view {
            View::Project(None) => vec![
                Entry::Named(board.to_string(), Command::Board),
                Entry::Named(EXPORT.to_string(), Command::Export),
            ],
            View::Project(Some(id)) => {
                let archived = self
                    .planner
                    .project(Some(id))
                    .is_some_and(|p| p.archived_at.is_some());
                vec![
                    Entry::Named(board.to_string(), Command::Board),
                    run("New section…", 'S'),
                    Entry::Named(EXPORT.to_string(), Command::Export),
                    Entry::Separator,
                    run("Edit…", 'e'),
                    run("Description…", 'D'),
                    run("Add a note…", 'n'),
                    Entry::Colors(id, self.planner.project(Some(id)).and_then(|p| p.color)),
                    run(if archived { "Unarchive" } else { "Archive" }, 'z'),
                    Entry::Separator,
                    Entry::Run("Delete the project".to_string(), Key::Char('d'), true),
                ]
            }
            View::Area(id) => vec![
                run(
                    if self.cursor.focus == Some(id) {
                        "Stop focusing"
                    } else {
                        "Focus on it"
                    },
                    'F',
                ),
                run("Rename…", 'e'),
                run("Description…", 'D'),
                run("Add a note…", 'n'),
                Entry::Named(EXPORT.to_string(), Command::Export),
                Entry::Separator,
                run("Move up", 'K'),
                run("Move down", 'J'),
                Entry::Separator,
                Entry::Run("Delete the area".to_string(), Key::Char('d'), true),
            ],
            _ => Vec::new(),
        }
    }
}
