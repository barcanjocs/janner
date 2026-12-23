//! What the details pane shows, worked out once for both apps from the
//! cursor and the pane with the keys: a project's or an area's page, the
//! selected task, section or daily, the week's or the month's day, or
//! else the view's summary. Core's commands ask it too (`scope`), so `n`
//! and `D` write on whatever the details show.

use crate::control::Pane;
use crate::cursor::Cursor;
use crate::task::NoteOn;
use crate::views::{Heading, Row, View};

/// What the details show (see the module).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// A project's or an area's page.
    Page(NoteOn),
    Task(i64),
    /// A section's heading, selected.
    Section(i64),
    /// A daily, in the Dailies.
    Daily(i64),
    /// The week's or the month's selected day (its heading selected).
    Day,
    /// Nothing picked: what the view's list comes to.
    Summary,
}

impl Cursor {
    /// What the details show while `pane` has the keys.
    pub fn shown(&self, pane: Pane) -> Shown {
        let page = self.view_page();
        let view_page = || page.map_or(Shown::Summary, Shown::Page);
        match pane {
            // The sidebar's entry; the details reached from it, still so.
            Pane::Sidebar => view_page(),
            Pane::Details if self.page_held() && page.is_some() => view_page(),
            Pane::List | Pane::Details => {
                if self.shows_day() {
                    return Shown::Day;
                }
                match self.selected_row() {
                    None => view_page(),
                    // A subtask's task, dimmed above it: picked, its own.
                    Some(Row::Task(id) | Row::Parent(id)) => Shown::Task(id),
                    Some(Row::Heading(Heading::Section(id))) => Shown::Section(id),
                    Some(Row::Daily(id)) if self.view == View::Dailies => Shown::Daily(id),
                    Some(Row::Heading(Heading::Project(Some(id))))
                        if matches!(self.view, View::Area(_)) =>
                    {
                        Shown::Page(NoteOn::Project(id))
                    }
                    Some(_) => Shown::Summary,
                }
            }
        }
    }

    /// The project or area whose page the details show, if they show
    /// one: what `n` and `D` write on.
    pub fn scope(&self, pane: Pane) -> Option<NoteOn> {
        match self.shown(pane) {
            Shown::Page(on) => Some(on),
            _ => None,
        }
    }

    /// The view's own page: a project's, an area's.
    pub fn view_page(&self) -> Option<NoteOn> {
        match self.view {
            View::Project(Some(id)) => Some(NoteOn::Project(id)),
            View::Area(id) => Some(NoteOn::Area(id)),
            _ => None,
        }
    }

    /// The keys moving from pane `from` to `to`. The details reached from
    /// the sidebar on a project or an area keep its page; reached from
    /// the list (or a click on a task), they're the list's.
    pub fn enter_pane(&mut self, from: Pane, to: Pane) {
        if to == Pane::Details && from != Pane::Details {
            self.hold_page(from == Pane::Sidebar && self.view_page().is_some());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::Command;
    use crate::db::Db;
    use crate::handle::{Effect, Here, handle};
    use crate::input::Purpose;
    use crate::planner::Planner;
    use crate::settings::Settings;

    #[test]
    fn the_details_show_a_page_from_the_sidebar_and_the_lists_pick_from_it() {
        let dir = std::env::temp_dir().join(format!("janner-shown-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut planner = Planner::new(Db::open_at(&dir.join("janner.db")).unwrap()).unwrap();
        let done = planner.add("plant bulbs p:garden", None).unwrap();
        planner.record(done.change).unwrap();
        let task = done.task.unwrap();
        let garden = planner.projects()[0].id;
        let page = Shown::Page(NoteOn::Project(garden));
        let mut cursor = Cursor::new(&planner);
        cursor.show_view(&planner, View::Project(Some(garden)));
        // The sidebar's project; the list with none picked: its page.
        assert_eq!(cursor.shown(Pane::Sidebar), page);
        assert_eq!(cursor.shown(Pane::List), page);
        cursor.move_by(1);
        assert_eq!(cursor.shown(Pane::List), Shown::Task(task));
        // The details from the sidebar hold the page; from the list, the
        // task.
        cursor.enter_pane(Pane::Sidebar, Pane::Details);
        assert_eq!(cursor.shown(Pane::Details), page);
        assert_eq!(cursor.scope(Pane::Details), Some(NoteOn::Project(garden)));
        cursor.enter_pane(Pane::List, Pane::Details);
        assert_eq!(cursor.shown(Pane::Details), Shown::Task(task));
        assert_eq!(cursor.scope(Pane::Details), None);
        // Elsewhere, no page: the Inbox's summary from the sidebar.
        cursor.show_view(&planner, View::Project(None));
        assert_eq!(cursor.shown(Pane::Sidebar), Shown::Summary);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_week_with_none_picked_shows_its_summary_and_a_subtasks_task_its_own() {
        let dir = std::env::temp_dir().join(format!("janner-shown-week-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut planner = Planner::new(Db::open_at(&dir.join("janner.db")).unwrap()).unwrap();
        let done = planner.add("plan the garden", None).unwrap();
        planner.record(done.change).unwrap();
        let parent = done.task.unwrap();
        let today = planner.today();
        let done = planner
            .add(&format!("order seeds on:{today}"), Some(parent))
            .unwrap();
        planner.record(done.change).unwrap();
        let seeds = done.task.unwrap();
        let mut cursor = Cursor::new(&planner);
        cursor.show_view(&planner, View::Week);
        // Esc, or a click on the title: the summary, the list keeping
        // the keys; a day picked again with h or l.
        assert!(cursor.deselect());
        assert_eq!(cursor.shown(Pane::List), Shown::Summary);
        cursor.move_day(0);
        assert_eq!(cursor.shown(Pane::List), Shown::Day);
        // Today's column: its heading, the subtask's task dimmed, the
        // subtask; the dimmed one picked shows that task.
        let column = cursor.week_day;
        assert_eq!(
            cursor.columns[column][1..],
            [Row::Parent(parent), Row::Task(seeds)]
        );
        cursor.move_by(1);
        assert_eq!(cursor.shown(Pane::List), Shown::Task(parent));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_month_opens_with_no_day_picked() {
        let dir = std::env::temp_dir().join(format!("janner-shown-month-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut planner = Planner::new(Db::open_at(&dir.join("janner.db")).unwrap()).unwrap();
        let today = planner.today();
        let done = planner
            .add(&format!("water the plants on:{today}"), None)
            .unwrap();
        planner.record(done.change).unwrap();
        let mut cursor = Cursor::new(&planner);
        // Even on a task that's in the month: the month, not its day.
        cursor.select(Row::Task(done.task.unwrap()), false);
        cursor.show_view(&planner, View::Month);
        assert!(cursor.unselected());
        assert_eq!(cursor.shown(Pane::List), Shown::Summary);
        // j picks today, its heading.
        cursor.move_by(1);
        assert_eq!(cursor.selected_day(&planner), today);
        assert_eq!(cursor.shown(Pane::List), Shown::Day);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What `e` opens: what it acts on, as `d` and `z` do.
    fn edits(planner: &mut Planner, cursor: &mut Cursor, pane: Pane) -> Option<Purpose> {
        let mut settings = Settings::default();
        let here = Here {
            planner,
            cursor,
            settings: &mut settings,
            pane,
        };
        handle(here, Command::Edit)
            .into_iter()
            .find_map(|effect| match effect {
                Effect::Open { purpose, .. } => Some(purpose),
                _ => None,
            })
    }

    #[test]
    fn with_none_picked_a_projects_and_an_areas_keys_are_theirs_and_esc_climbs_out() {
        use crate::control::{Key, command_for};
        let dir = std::env::temp_dir().join(format!("janner-shown-title-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut planner = Planner::new(Db::open_at(&dir.join("janner.db")).unwrap()).unwrap();
        let done = planner.add_project("garden a:home").unwrap();
        planner.record(done.change).unwrap();
        let done = planner.add("plant bulbs p:garden", None).unwrap();
        planner.record(done.change).unwrap();
        let garden = planner.projects()[0].id;
        let home = planner.areas()[0].id;
        let mut cursor = Cursor::new(&planner);
        // The project's list, no task picked: e renames the project.
        cursor.show_view(&planner, View::Project(Some(garden)));
        assert!(cursor.unselected());
        assert_eq!(
            edits(&mut planner, &mut cursor, Pane::List),
            Some(Purpose::Rename(garden))
        );
        // The area's: the area.
        cursor.show_view(&planner, View::Area(home));
        assert_eq!(
            edits(&mut planner, &mut cursor, Pane::List),
            Some(Purpose::RenameArea(home))
        );
        // Enter on a task goes into its details; Esc climbs back out:
        // the task let go, then the sidebar.
        cursor.show_view(&planner, View::Project(Some(garden)));
        cursor.move_by(1);
        let key = |cursor: &Cursor, key| command_for(key, Pane::List, cursor);
        assert_eq!(key(&cursor, Key::Enter), Some(Command::PaneRight));
        assert_eq!(key(&cursor, Key::Esc), Some(Command::Deselect));
        assert!(cursor.step_out());
        assert_eq!(key(&cursor, Key::Esc), Some(Command::ToSidebar));
        // Where the list has no level above its rows: straight out.
        cursor.show_view(&planner, View::Today);
        assert_eq!(key(&cursor, Key::Esc), Some(Command::ToSidebar));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_details_keys_act_on_the_page_they_show() {
        let dir = std::env::temp_dir().join(format!("janner-shown-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut planner = Planner::new(Db::open_at(&dir.join("janner.db")).unwrap()).unwrap();
        let done = planner.add_project("garden a:home").unwrap();
        planner.record(done.change).unwrap();
        let done = planner.add("plant bulbs p:garden", None).unwrap();
        planner.record(done.change).unwrap();
        let task = done.task.unwrap();
        let garden = planner.projects()[0].id;
        let home = planner.areas()[0].id;
        let mut cursor = Cursor::new(&planner);
        // In the area, the project's heading picked: its page, in the
        // details too; e there is the project's, not the area's.
        cursor.show_view(&planner, View::Area(home));
        cursor.move_by(1);
        assert_eq!(cursor.selected_project_heading(), Some(garden));
        cursor.enter_pane(Pane::List, Pane::Details);
        assert_eq!(
            edits(&mut planner, &mut cursor, Pane::Details),
            Some(Purpose::Rename(garden))
        );
        // The project's page held from the sidebar, a task picked in its
        // list: the project's, not the task's.
        cursor.show_view(&planner, View::Project(Some(garden)));
        cursor.move_by(1);
        cursor.enter_pane(Pane::Sidebar, Pane::Details);
        assert_eq!(
            edits(&mut planner, &mut cursor, Pane::Details),
            Some(Purpose::Rename(garden))
        );
        // From the list, the task's.
        cursor.enter_pane(Pane::List, Pane::Details);
        assert_eq!(
            edits(&mut planner, &mut cursor, Pane::Details),
            Some(Purpose::Edit(task))
        );
        // The area's page held from the sidebar: the area's.
        cursor.show_view(&planner, View::Area(home));
        cursor.enter_pane(Pane::Sidebar, Pane::Details);
        assert_eq!(
            edits(&mut planner, &mut cursor, Pane::Details),
            Some(Purpose::RenameArea(home))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
