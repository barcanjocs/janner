use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A db in a throwaway dir. `db` is declared first so its connection
/// closes before the dir is removed.
struct TmpDb {
    db: Db,
    dir: PathBuf,
}

impl TmpDb {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "janner-db-test-{}-{}",
            std::process::id(),
            TEST_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open_at(&dir.join("janner.db")).unwrap();
        Self { db, dir }
    }

    fn add(&mut self, draft: Draft) -> i64 {
        self.db.add_task(&draft, None, today()).unwrap().0
    }

    fn task(&self, id: i64) -> Task {
        self.db
            .tasks()
            .unwrap()
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
    }
}

impl Drop for TmpDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A Sunday.
fn today() -> NaiveDate {
    date("2026-11-22")
}

fn date(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

/// A booking on `day`, with no time and the default length.
fn on(day: &str) -> Slot {
    Slot {
        day: date(day),
        start: None,
        minutes: crate::task::NO_LENGTH,
    }
}

/// The days task `id` is booked on.
fn booked(tmp: &TmpDb, id: i64) -> Vec<NaiveDate> {
    let bookings = tmp.db.bookings().unwrap();
    bookings
        .iter()
        .filter(|b| b.task_id == id)
        .map(|b| b.day)
        .collect()
}

fn draft(title: &str) -> Draft {
    Draft {
        title: title.to_string(),
        ..Draft::default()
    }
}

fn in_project(title: &str, project: &str) -> Draft {
    Draft {
        project: Some(project.to_string()),
        ..draft(title)
    }
}

fn user_version(db: &Db) -> i64 {
    db.conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn migrations_run_once_and_a_newer_db_is_refused() {
    let mut tmp = TmpDb::new();
    assert_eq!(user_version(&tmp.db), MIGRATIONS.len() as i64);
    let id = tmp.add(draft("survives a reopen"));

    let path = tmp.dir.join("janner.db");
    let reopened = Db::open_at(&path).unwrap();
    assert_eq!(reopened.tasks().unwrap()[0].id, id);

    reopened
        .conn
        .pragma_update(None, "user_version", 99)
        .unwrap();
    drop(reopened);
    assert!(matches!(Db::open_at(&path), Err(DbError::TooNew(99))));
}

#[test]
fn the_db_stays_one_plain_file() {
    let tmp = TmpDb::new();
    let mode: String = tmp
        .db
        .conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "delete");
}

#[test]
fn ids_are_never_reused() {
    let mut tmp = TmpDb::new();
    let first = tmp.add(draft("one"));
    tmp.db.delete_task(first).unwrap();
    let second = tmp.add(draft("two"));
    assert!(second > first);

    let (third, change) = tmp.db.add_task(&draft("three"), None, today()).unwrap();
    tmp.db.undo(&change).unwrap();
    assert!(tmp.add(draft("four")) > third);
}

#[test]
fn a_new_task_is_todo_with_what_the_draft_says() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(Draft {
        title: "  write notes ".to_string(),
        due: Some(date("2026-11-27")),
        bookings: vec![on("2026-11-23")],
        estimate_minutes: Some(90),
        ..Draft::default()
    });
    let task = tmp.task(id);
    assert_eq!(task.title, "write notes");
    assert_eq!(task.status, Status::Todo);
    assert_eq!(task.due, Some(date("2026-11-27")));
    assert_eq!(booked(&tmp, id), [date("2026-11-23")]);
    assert_eq!(task.estimate_minutes, Some(90));
    assert_eq!(task.done_at, None);

    let empty = tmp.db.add_task(&draft("  "), None, today());
    assert!(matches!(empty, Err(DbError::Invalid(_))));
}

#[test]
fn projects_are_found_by_name_in_any_case_or_made() {
    let mut tmp = TmpDb::new();
    let a = tmp.add(in_project("a", "Jiary"));
    let b = tmp.add(in_project("b", "jiary"));
    let projects = tmp.db.projects().unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].name, "Jiary");
    assert_eq!(tmp.task(a).project_id, Some(projects[0].id));
    assert_eq!(tmp.task(b).project_id, Some(projects[0].id));
}

#[test]
fn undoing_an_add_removes_the_project_it_made() {
    let mut tmp = TmpDb::new();
    let (_, change) = tmp
        .db
        .add_task(&in_project("a", "new"), None, today())
        .unwrap();
    tmp.db.undo(&change).unwrap();
    assert!(tmp.db.tasks().unwrap().is_empty());
    assert!(tmp.db.projects().unwrap().is_empty());
}

#[test]
fn an_archived_project_comes_back_when_a_task_names_it() {
    let mut tmp = TmpDb::new();
    tmp.add(in_project("a", "old"));
    let id = tmp.db.projects().unwrap()[0].id;
    tmp.db.set_archived(id, true).unwrap();
    assert!(tmp.db.projects().unwrap()[0].archived_at.is_some());

    let (_, change) = tmp
        .db
        .add_task(&in_project("b", "OLD"), None, today())
        .unwrap();
    assert!(tmp.db.projects().unwrap()[0].archived_at.is_none());
    tmp.db.undo(&change).unwrap();
    assert!(tmp.db.projects().unwrap()[0].archived_at.is_some());
}

#[test]
fn subtasks_follow_their_task() {
    let mut tmp = TmpDb::new();
    let parent = tmp.add(in_project("release", "jiary"));
    let (sub, _) = tmp
        .db
        .add_task(&draft("notes"), Some(parent), today())
        .unwrap();
    let project = tmp.task(parent).project_id;
    assert_eq!(tmp.task(sub).parent_id, Some(parent));
    assert_eq!(tmp.task(sub).project_id, project);

    // Moving the task moves its subtasks; undo moves them back.
    let change = tmp
        .db
        .edit_task(parent, &in_project("release", "janner"), today())
        .unwrap();
    assert_ne!(tmp.task(parent).project_id, project);
    assert_eq!(tmp.task(sub).project_id, tmp.task(parent).project_id);
    tmp.db.undo(&change).unwrap();
    assert_eq!(tmp.task(sub).project_id, project);
    assert_eq!(tmp.db.projects().unwrap().len(), 1);
}

#[test]
fn subtasks_are_one_level_and_dont_repeat() {
    let mut tmp = TmpDb::new();
    let parent = tmp.add(draft("parent"));
    let (sub, _) = tmp
        .db
        .add_task(&draft("sub"), Some(parent), today())
        .unwrap();
    for (draft, parent) in [
        (draft("subsub"), sub),
        (in_project("elsewhere", "x"), parent),
        (
            Draft {
                repeat: Repeat::parse("week"),
                ..draft("weekly")
            },
            parent,
        ),
    ] {
        let result = tmp.db.add_task(&draft, Some(parent), today());
        assert!(matches!(result, Err(DbError::Invalid(_))), "{draft:?}");
    }
    assert_eq!(tmp.db.tasks().unwrap().len(), 2);
}

#[test]
fn deleting_a_task_takes_its_subtasks_and_undo_brings_them_back() {
    let mut tmp = TmpDb::new();
    let parent = tmp.add(draft("parent"));
    let (sub, _) = tmp
        .db
        .add_task(&draft("sub"), Some(parent), today())
        .unwrap();
    let before = tmp.db.tasks().unwrap();

    let change = tmp.db.delete_task(parent).unwrap();
    assert!(tmp.db.tasks().unwrap().is_empty());
    tmp.db.undo(&change).unwrap();
    assert_eq!(tmp.db.tasks().unwrap(), before);
    assert_eq!(tmp.task(sub).parent_id, Some(parent));
}

#[test]
fn notes_are_dated_and_empty_deletes_one() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(draft("a"));
    let (first, _) = tmp.db.add_note(id, "  ring first \n", at(0)).unwrap();
    tmp.db.add_note(id, "asked", at(60)).unwrap();
    assert!(tmp.db.add_note(id, " ", at(61)).is_err());
    let notes = tmp.db.notes().unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(
        (notes[0].text.as_str(), notes[0].created_at),
        ("ring first", at(0))
    );
    // Rewritten, it keeps its date; the same again changes nothing.
    tmp.db.edit_note(first, "ring at nine").unwrap();
    assert_eq!(tmp.db.notes().unwrap()[0].created_at, at(0));
    assert!(tmp.db.edit_note(first, "ring at nine").unwrap().is_empty());
    let change = tmp.db.edit_note(first, " ").unwrap();
    assert_eq!(tmp.db.notes().unwrap().len(), 1);
    tmp.db.undo(&change).unwrap();
    assert_eq!(tmp.db.notes().unwrap()[0].text, "ring at nine");
}

#[test]
fn a_deleted_tasks_notes_come_back_with_undo() {
    let mut tmp = TmpDb::new();
    let parent = tmp.add(draft("parent"));
    let (sub, _) = tmp
        .db
        .add_task(&draft("sub"), Some(parent), today())
        .unwrap();
    tmp.db.add_note(parent, "one", at(0)).unwrap();
    tmp.db.add_note(sub, "two", at(1)).unwrap();
    let change = tmp.db.delete_task(parent).unwrap();
    assert!(tmp.db.notes().unwrap().is_empty());
    tmp.db.undo(&change).unwrap();
    assert_eq!(tmp.db.notes().unwrap().len(), 2);
}

#[test]
fn status_changes_set_done_at() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(draft("a"));
    tmp.db.set_status(id, Status::Doing, today()).unwrap();
    assert_eq!(tmp.task(id).done_at, None);
    tmp.db.set_status(id, Status::Done, today()).unwrap();
    assert!(tmp.task(id).done_at.is_some());
    let change = tmp.db.set_status(id, Status::Todo, today()).unwrap();
    assert_eq!(tmp.task(id).done_at, None);
    tmp.db.undo(&change).unwrap();
    assert_eq!(tmp.task(id).status, Status::Done);

    assert!(
        tmp.db
            .set_status(id, Status::Done, today())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_repeating_task_without_a_day_is_scheduled() {
    let mut tmp = TmpDb::new();
    let weekly = tmp.add(Draft {
        repeat: Repeat::parse("week"),
        ..draft("plan the week")
    });
    assert_eq!(booked(&tmp, weekly), [today()]);
    let mondays = tmp.add(Draft {
        repeat: Repeat::parse("mon"),
        ..draft("standup")
    });
    assert_eq!(booked(&tmp, mondays), [date("2026-11-23")]);
    let due = tmp.add(Draft {
        due: Some(date("2026-11-30")),
        repeat: Repeat::parse("month"),
        ..draft("invoice")
    });
    assert!(booked(&tmp, due).is_empty());
}

#[test]
fn finishing_a_repeating_task_makes_the_next_one() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(Draft {
        project: Some("home".to_string()),
        bookings: vec![on("2026-11-16")],
        due: Some(date("2026-11-18")),
        estimate_minutes: Some(30),
        repeat: Repeat::parse("week"),
        ..draft("plan the week")
    });
    let (sub, _) = tmp
        .db
        .add_task(&draft("check the calendar"), Some(id), today())
        .unwrap();
    tmp.db.set_status(sub, Status::Done, today()).unwrap();

    // Done a week late: the next one is still to come.
    tmp.db.set_status(id, Status::Done, today()).unwrap();
    let done = tmp.task(id);
    assert_eq!(done.status, Status::Done);
    assert_eq!(done.repeat, None);
    let tasks = tmp.db.tasks().unwrap();
    let next = tasks
        .iter()
        .find(|t| t.parent_id.is_none() && t.id != id)
        .unwrap();
    assert_eq!(next.title, "plan the week");
    assert_eq!(next.status, Status::Todo);
    assert_eq!(next.project_id, done.project_id);
    assert_eq!(next.estimate_minutes, Some(30));
    assert_eq!(next.repeat, Repeat::parse("week"));
    assert_eq!(booked(&tmp, next.id), [date("2026-11-23")]);
    assert_eq!(next.due, Some(date("2026-11-25")));
    let copy = tasks.iter().find(|t| t.parent_id == Some(next.id)).unwrap();
    assert_eq!(copy.title, "check the calendar");
    assert_eq!(copy.status, Status::Todo);

    // Reopening the finished one doesn't fork the series.
    tmp.db.set_status(id, Status::Todo, today()).unwrap();
    tmp.db.set_status(id, Status::Done, today()).unwrap();
    assert_eq!(tmp.db.tasks().unwrap().len(), 4);
}

#[test]
fn dropping_a_repeating_task_skips_one() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(Draft {
        repeat: Repeat::parse("day"),
        ..draft("water the plants")
    });
    tmp.db.set_status(id, Status::Dropped, today()).unwrap();
    let next = tmp.db.tasks().unwrap().pop().unwrap();
    assert_ne!(next.id, id);
    assert_eq!(booked(&tmp, next.id), [date("2026-11-23")]);
}

#[test]
fn undoing_a_repeat_restores_the_series() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(Draft {
        repeat: Repeat::parse("week"),
        ..draft("plan the week")
    });
    tmp.db.add_task(&draft("sub"), Some(id), today()).unwrap();
    let before = tmp.db.tasks().unwrap();
    let change = tmp.db.set_status(id, Status::Done, today()).unwrap();
    assert_eq!(tmp.db.tasks().unwrap().len(), 4);
    tmp.db.undo(&change).unwrap();
    assert_eq!(tmp.db.tasks().unwrap(), before);
}

#[test]
fn renaming_a_project() {
    let mut tmp = TmpDb::new();
    tmp.add(in_project("a", "jiary"));
    tmp.add(in_project("b", "janner"));
    let jiary = tmp
        .db
        .projects()
        .unwrap()
        .into_iter()
        .find(|p| p.name == "jiary")
        .unwrap();

    let taken = tmp
        .db
        .edit_project(jiary.id, "JANNER", None, None, None, None);
    assert!(matches!(taken, Err(DbError::Invalid(_))));
    // Its own name in another case is fine.
    tmp.db
        .edit_project(jiary.id, "Jiary", None, None, None, None)
        .unwrap();
    let change = tmp
        .db
        .edit_project(jiary.id, " diary ", None, None, None, None)
        .unwrap();
    let names = |db: &Db| {
        db.projects()
            .unwrap()
            .into_iter()
            .map(|p| p.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&tmp.db), ["diary", "janner"]);
    tmp.db.undo(&change).unwrap();
    assert_eq!(names(&tmp.db), ["Jiary", "janner"]);
}

#[test]
fn deleting_a_project_keeps_its_tasks() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(in_project("a", "jiary"));
    let before = tmp.db.tasks().unwrap();
    let project = tmp.db.projects().unwrap()[0].id;

    let change = tmp.db.delete_project(project).unwrap();
    assert!(tmp.db.projects().unwrap().is_empty());
    assert_eq!(tmp.task(id).project_id, None);
    tmp.db.undo(&change).unwrap();
    assert_eq!(tmp.db.projects().unwrap()[0].id, project);
    assert_eq!(tmp.db.tasks().unwrap(), before);
}

#[test]
fn occurrences_share_a_series_with_the_first() {
    let mut tmp = TmpDb::new();
    let first = tmp.add(Draft {
        repeat: Repeat::parse("day"),
        ..draft("water the plants")
    });
    let (step, _) = tmp
        .db
        .add_task(&draft("check the soil"), Some(first), today())
        .unwrap();
    let plain = tmp.add(draft("a one-off"));
    assert_eq!(tmp.task(first).series_id, None);

    tmp.db.set_status(first, Status::Done, today()).unwrap();
    let second = tmp
        .db
        .tasks()
        .unwrap()
        .into_iter()
        .rev()
        .find(|t| t.parent_id.is_none())
        .unwrap();
    tmp.db
        .set_status(second.id, Status::Dropped, today())
        .unwrap();
    let tasks = tmp.db.tasks().unwrap();
    let series = |series: i64, parent: bool| {
        tasks
            .iter()
            .filter(|t| t.series_id == Some(series) && t.parent_id.is_none() == parent)
            .count()
    };
    // Three occurrences of the task, three of its subtask, each series
    // named after its first.
    assert_eq!(series(first, true), 3);
    assert_eq!(series(step, false), 3);
    assert_eq!(tmp.task(plain).series_id, None);

    // Deleting the first occurrence leaves the others' series as it was.
    tmp.db.delete_task(first).unwrap();
    let left = tmp.db.tasks().unwrap();
    assert_eq!(
        left.iter().filter(|t| t.series_id == Some(first)).count(),
        2
    );
}

#[test]
fn undoing_the_first_repeat_clears_the_series() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(Draft {
        repeat: Repeat::parse("week"),
        ..draft("plan the week")
    });
    tmp.db.add_task(&draft("sub"), Some(id), today()).unwrap();
    let before = tmp.db.tasks().unwrap();
    let change = tmp.db.set_status(id, Status::Done, today()).unwrap();
    tmp.db.undo(&change).unwrap();
    assert_eq!(tmp.db.tasks().unwrap(), before);
}

/// `minutes` past 9:00 on a fixed day, for session times.
fn at(minutes: i64) -> DateTime<Utc> {
    "2026-11-22T09:00:00Z".parse::<DateTime<Utc>>().unwrap() + TimeDelta::minutes(minutes)
}

fn running(tmp: &TmpDb) -> Option<Session> {
    tmp.db
        .sessions()
        .unwrap()
        .into_iter()
        .find(|s| s.ended_at.is_none())
}

#[test]
fn work_takes_its_activity_from_the_task_its_parent_or_its_project() {
    let mut tmp = TmpDb::new();
    let plain = tmp.add(in_project("plain", "janner"));
    let janner = tmp.db.projects().unwrap()[0].id;
    tmp.db
        .edit_project(janner, "janner", Some("programming"), None, None, None)
        .unwrap();
    let writing = tmp.add(Draft {
        activity: Some("writing".to_string()),
        ..in_project("notes", "janner")
    });
    let (sub, _) = tmp
        .db
        .add_task(&draft("tag"), Some(writing), today())
        .unwrap();

    tmp.db.start_work(plain, at(0)).unwrap();
    assert_eq!(
        running(&tmp).unwrap().activity.as_deref(),
        Some("programming")
    );
    assert_eq!(tmp.task(plain).status, Status::Doing);
    tmp.db.start_work(sub, at(10)).unwrap();
    assert_eq!(running(&tmp).unwrap().activity.as_deref(), Some("writing"));
    tmp.db.start_work(writing, at(20)).unwrap();
    assert_eq!(running(&tmp).unwrap().activity.as_deref(), Some("writing"));
    // Each start ended the one before, there and then.
    let sessions = tmp.db.sessions().unwrap();
    assert_eq!(sessions.len(), 3);
    assert_eq!(sessions[0].ended_at, Some(at(10)));
    assert_eq!(sessions[1].ended_at, Some(at(20)));
}

#[test]
fn one_session_runs_and_sessions_are_work_or_detours() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(draft("a"));
    tmp.db.start_work(id, at(0)).unwrap();
    let insert = |sql: &str| tmp.db.conn.execute(sql, []);
    assert!(insert("INSERT INTO sessions (started_at, detour) VALUES ('x', 'break')").is_err());
    // Work has a task and no detour; a detour, neither task nor activity.
    let ended = "INSERT INTO sessions (started_at, ended_at";
    assert!(insert(&format!("{ended}) VALUES ('x', 'y')")).is_err());
    assert!(
        insert(&format!(
            "{ended}, task_id, detour) VALUES ('x', 'y', {id}, 'break')"
        ))
        .is_err()
    );
    assert!(
        insert(&format!(
            "{ended}, activity, detour) VALUES ('x', 'y', 'z', 'break')"
        ))
        .is_err()
    );
}

#[test]
fn detours_step_away_and_undo_puts_work_back() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(draft("a"));
    let nothing = tmp.db.start_detour(Detour::Interruption, at(0));
    assert_eq!(
        nothing.unwrap_err().to_string(),
        "Nothing is being worked on to step away from."
    );
    tmp.db.start_work(id, at(0)).unwrap();
    let change = tmp.db.start_detour(Detour::Interruption, at(30)).unwrap();
    assert_eq!(running(&tmp).unwrap().detour, Some(Detour::Interruption));
    // The same detour again changes nothing.
    assert!(
        tmp.db
            .start_detour(Detour::Interruption, at(31))
            .unwrap()
            .is_empty()
    );
    tmp.db.undo(&change).unwrap();
    let back = running(&tmp).unwrap();
    assert_eq!((back.task_id, back.started_at), (Some(id), at(0)));
    assert_eq!(tmp.db.sessions().unwrap().len(), 1);
    // A break needs nothing running.
    tmp.db.stop(at(40)).unwrap();
    tmp.db.start_detour(Detour::Break, at(45)).unwrap();
    assert_eq!(running(&tmp).unwrap().detour, Some(Detour::Break));
}

#[test]
fn done_or_dropped_its_work_stops() {
    let mut tmp = TmpDb::new();
    let parent = tmp.add(draft("parent"));
    let (sub, _) = tmp
        .db
        .add_task(&draft("sub"), Some(parent), today())
        .unwrap();
    tmp.db.start_work(sub, at(0)).unwrap();
    // Closing another task leaves it running; closing its parent stops it.
    let other = tmp.add(draft("other"));
    tmp.db.set_status(other, Status::Done, today()).unwrap();
    assert!(running(&tmp).is_some());
    let change = tmp.db.set_status(parent, Status::Done, today()).unwrap();
    assert!(running(&tmp).is_none());
    tmp.db.undo(&change).unwrap();
    assert_eq!(running(&tmp).unwrap().task_id, Some(sub));
    // A closed task can't be started.
    tmp.db.set_status(other, Status::Dropped, today()).unwrap();
    assert!(tmp.db.start_work(other, at(5)).is_err());
}

#[test]
fn tracked_time_keeps_its_task_and_project() {
    let mut tmp = TmpDb::new();
    let parent = tmp.add(in_project("release", "jiary"));
    let (sub, _) = tmp
        .db
        .add_task(&draft("notes"), Some(parent), today())
        .unwrap();
    tmp.db.start_work(sub, at(0)).unwrap();
    tmp.db.stop(at(10)).unwrap();
    assert_eq!(
        tmp.db.delete_task(parent).unwrap_err().to_string(),
        "release has time tracked on it; drop it (-) instead."
    );
    assert!(tmp.db.delete_task(sub).is_err());
    let jiary = tmp.db.projects().unwrap()[0].id;
    assert_eq!(
        tmp.db.delete_project(jiary).unwrap_err().to_string(),
        "jiary has time tracked on it; archive it (z) instead."
    );
}

#[test]
fn the_start_moves_and_a_switch_moves_with_it() {
    let mut tmp = TmpDb::new();
    let a = tmp.add(draft("a"));
    let b = tmp.add(draft("b"));
    tmp.db.start_work(a, at(0)).unwrap();
    tmp.db.start_work(b, at(30)).unwrap();
    // Started b earlier: a ended earlier too.
    tmp.db.shift_start(-5, at(40)).unwrap();
    let sessions = tmp.db.sessions().unwrap();
    assert_eq!(sessions[0].ended_at, Some(at(25)));
    assert_eq!(sessions[1].started_at, at(25));
    // a keeps a minute.
    tmp.db.shift_start(-60, at(40)).unwrap();
    assert_eq!(running(&tmp).unwrap().started_at, at(1));
    // Never past now.
    tmp.db.shift_start(60, at(40)).unwrap();
    assert_eq!(running(&tmp).unwrap().started_at, at(40));

    // After a gap, the start stops at the end before it.
    tmp.db.stop(at(50)).unwrap();
    tmp.db.start_work(a, at(70)).unwrap();
    tmp.db.shift_start(-60, at(80)).unwrap();
    assert_eq!(running(&tmp).unwrap().started_at, at(50));
}

#[test]
fn focus_is_rated_once_it_ends() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(draft("a"));
    tmp.db.start_work(id, at(0)).unwrap();
    let session = running(&tmp).unwrap().id;
    assert!(tmp.db.set_focus(session, 3).is_err());
    tmp.db.stop(at(10)).unwrap();
    tmp.db.set_focus(session, 5).unwrap();
    assert_eq!(tmp.db.sessions().unwrap()[0].focus, Some(5));
    assert!(tmp.db.set_focus(session, 6).is_err());
}

#[test]
fn absorbed_changes_undo_as_one() {
    let mut tmp = TmpDb::new();
    let (id, mut change) = tmp.db.add_task(&draft("new"), None, today()).unwrap();
    change.absorb(tmp.db.start_work(id, at(0)).unwrap());
    tmp.db.undo(&change).unwrap();
    assert!(tmp.db.tasks().unwrap().is_empty());
    assert!(tmp.db.sessions().unwrap().is_empty());
}

#[test]
fn editing_replaces_bookings_from_today_and_keeps_the_past() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(Draft {
        bookings: vec![on("2026-11-20"), on("2026-11-23")],
        ..draft("review")
    });
    let change = tmp
        .db
        .edit_task(
            id,
            &Draft {
                bookings: vec![on("2026-11-25")],
                ..draft("review")
            },
            today(),
        )
        .unwrap();
    assert_eq!(booked(&tmp, id), [date("2026-11-20"), date("2026-11-25")]);
    tmp.db.undo(&change).unwrap();
    assert_eq!(booked(&tmp, id), [date("2026-11-20"), date("2026-11-23")]);
    // The same bookings again are no change.
    let change = tmp
        .db
        .set_bookings(id, &[on("2026-11-23")], today())
        .unwrap();
    assert!(change.is_empty());
}

#[test]
fn a_day_toggles_and_lengths_go_in_steps() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(draft("a"));
    let (booked_now, _) = tmp.db.toggle_day(id, today()).unwrap();
    assert!(booked_now);
    let (booked_now, change) = tmp.db.toggle_day(id, today()).unwrap();
    assert!(!booked_now);
    assert!(booked(&tmp, id).is_empty());
    tmp.db.undo(&change).unwrap();
    assert_eq!(booked(&tmp, id), [today()]);
    // The db holds the steps too.
    let odd = Slot {
        minutes: 20,
        ..on("2026-11-23")
    };
    assert!(tmp.db.set_bookings(id, &[odd], today()).is_err());
}

#[test]
fn a_deleted_tasks_bookings_come_back_with_undo() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(Draft {
        bookings: vec![on("2026-11-23")],
        ..draft("a")
    });
    let change = tmp.db.delete_task(id).unwrap();
    assert!(tmp.db.bookings().unwrap().is_empty());
    tmp.db.undo(&change).unwrap();
    assert_eq!(booked(&tmp, id), [date("2026-11-23")]);
}

#[test]
fn a_due_time_needs_a_day() {
    let mut tmp = TmpDb::new();
    let timed = Draft {
        due_time: crate::quick_add::parse_time("17:00"),
        ..draft("a")
    };
    assert!(tmp.db.add_task(&timed, None, today()).is_err());
}

#[test]
fn time_away_becomes_a_detour_or_the_end_of_the_work() {
    let mut tmp = TmpDb::new();
    let id = tmp.add(Draft {
        activity: Some("writing".to_string()),
        ..draft("write")
    });
    tmp.db.start_work(id, at(0)).unwrap();
    // Away from 30 to 90, as a break: work, the break, work again.
    let change = tmp
        .db
        .count_away(at(30), at(90), Some(Detour::Break))
        .unwrap();
    let sessions = tmp.db.sessions().unwrap();
    let spans = sessions
        .iter()
        .map(|s| (s.started_at, s.ended_at, s.task_id, s.detour))
        .collect::<Vec<_>>();
    assert_eq!(
        spans,
        [
            (at(0), Some(at(30)), Some(id), None),
            (at(30), Some(at(90)), None, Some(Detour::Break)),
            (at(90), None, Some(id), None),
        ]
    );
    assert_eq!(sessions[2].activity.as_deref(), Some("writing"));
    // Undone: the work runs from the start again.
    tmp.db.undo(&change).unwrap();
    let sessions = tmp.db.sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(
        (sessions[0].started_at, sessions[0].ended_at),
        (at(0), None)
    );

    // Away since before it started: from its start. As no detour, the
    // work ends there.
    tmp.db.count_away(at(-10), at(90), None).unwrap();
    let sessions = tmp.db.sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].ended_at, Some(at(0)));
    // Nothing running, or a detour: nothing to count.
    assert!(tmp.db.count_away(at(0), at(10), None).is_err());
    tmp.db.start_detour(Detour::Break, at(100)).unwrap();
    assert!(tmp.db.count_away(at(100), at(130), None).is_err());
}

#[test]
fn dailies_are_added_renamed_moved_and_archived_with_undo() {
    let mut tmp = TmpDb::new();
    let names = |tmp: &TmpDb| {
        tmp.db
            .dailies()
            .unwrap()
            .into_iter()
            .filter(|d| d.archived_at.is_none())
            .map(|d| d.name)
            .collect::<Vec<_>>()
    };
    assert!(tmp.db.add_daily("  ", at(0)).is_err());
    let (gym, _) = tmp.db.add_daily("Gym", at(0)).unwrap();
    let (mood, made) = tmp.db.add_daily(" Mood ", at(0)).unwrap();
    let (work, _) = tmp.db.add_daily("Productivity", at(0)).unwrap();
    assert_eq!(names(&tmp), ["Gym", "Mood", "Productivity"]);

    // Up and down; nothing past either end.
    let up = tmp.db.move_daily(work, true).unwrap();
    assert_eq!(names(&tmp), ["Gym", "Productivity", "Mood"]);
    assert!(tmp.db.move_daily(gym, true).unwrap().is_empty());
    tmp.db.undo(&up).unwrap();
    assert_eq!(names(&tmp), ["Gym", "Mood", "Productivity"]);
    tmp.db.move_daily(gym, false).unwrap();
    assert_eq!(names(&tmp), ["Mood", "Gym", "Productivity"]);

    let renamed = tmp.db.rename_daily(mood, "Mood ").unwrap();
    assert!(renamed.is_empty(), "the same name");
    let renamed = tmp.db.rename_daily(mood, "Feeling").unwrap();
    assert_eq!(names(&tmp)[0], "Feeling");
    tmp.db.undo(&renamed).unwrap();
    assert_eq!(names(&tmp)[0], "Mood");

    // Archived: off the list, its ratings kept; undo brings it back.
    tmp.db.rate_daily(gym, today(), Some(4)).unwrap();
    let gone = tmp.db.archive_daily(gym, at(1)).unwrap();
    assert_eq!(names(&tmp), ["Mood", "Productivity"]);
    assert_eq!(tmp.db.daily_ratings().unwrap().len(), 1);
    // Moving past an archived one skips it.
    tmp.db.move_daily(work, true).unwrap();
    assert_eq!(names(&tmp), ["Productivity", "Mood"]);
    tmp.db.undo(&gone).unwrap();
    assert!(names(&tmp).contains(&"Gym".to_string()));

    // Undoing an add takes the daily away.
    tmp.db.undo(&made).unwrap();
    assert!(!names(&tmp).contains(&"Mood".to_string()));
}

#[test]
fn a_daily_is_rated_once_a_day_one_to_five() {
    let mut tmp = TmpDb::new();
    let (gym, _) = tmp.db.add_daily("Gym", at(0)).unwrap();
    let day = today();
    let rating = |tmp: &TmpDb, on: NaiveDate| {
        tmp.db
            .daily_ratings()
            .unwrap()
            .into_iter()
            .find(|r| r.daily_id == gym && r.day == on)
            .and_then(|r| r.rating)
    };
    // 0 is not done that day: kept, apart from no rating.
    tmp.db.rate_daily(gym, day, Some(0)).unwrap();
    assert_eq!(rating(&tmp, day), Some(0));
    tmp.db.rate_daily(gym, day, None).unwrap();
    assert!(tmp.db.rate_daily(gym, day, Some(6)).is_err());
    assert!(tmp.db.rate_daily(99, day, Some(3)).is_err());
    let first = tmp.db.rate_daily(gym, day, Some(3)).unwrap();
    let again = tmp.db.rate_daily(gym, day, Some(5)).unwrap();
    assert_eq!(rating(&tmp, day), Some(5));
    // Another day is its own.
    tmp.db.rate_daily(gym, date("2026-11-21"), Some(1)).unwrap();
    assert_eq!(rating(&tmp, day), Some(5));
    // Undo goes back a step at a time: 3, then none.
    tmp.db.undo(&again).unwrap();
    assert_eq!(rating(&tmp, day), Some(3));
    tmp.db.undo(&first).unwrap();
    assert_eq!(rating(&tmp, day), None);
    // Cleared, and the same twice changes nothing.
    tmp.db.rate_daily(gym, day, Some(2)).unwrap();
    tmp.db.rate_daily(gym, day, None).unwrap();
    assert_eq!(rating(&tmp, day), None);
    assert!(tmp.db.rate_daily(gym, day, None).unwrap().is_empty());
}

#[test]
fn bookings_can_have_no_length_and_keep_their_ids_through_step_7() {
    // A planner from before step 7: a booking made, the last one deleted.
    let dir = std::env::temp_dir().join(format!(
        "janner-db-test-{}-{}",
        std::process::id(),
        TEST_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("janner.db");
    {
        let conn = Connection::open(&path).unwrap();
        for step in &MIGRATIONS[..6] {
            conn.execute_batch(step).unwrap();
        }
        conn.pragma_update(None, "user_version", 6).unwrap();
        conn.execute_batch(
            "INSERT INTO tasks (title, status, created_at) VALUES ('t', 'todo', '2026-12-01T00:00:00Z');
             INSERT INTO bookings (task_id, day, minutes) VALUES (1, '2026-12-20', 30);
             INSERT INTO bookings (task_id, day, minutes) VALUES (1, '2026-12-21', 30);
             DELETE FROM bookings WHERE id = 2;",
        )
        .unwrap();
    }
    let mut db = Db::open_at(&path).unwrap();
    assert_eq!(user_version(&db), MIGRATIONS.len() as i64);
    // What was there stays.
    let kept = db.bookings().unwrap();
    assert_eq!((kept.len(), kept[0].id, kept[0].minutes), (1, 1, 30));
    // A day booked with no length; its id after the deleted one's.
    let slot = Slot {
        day: today(),
        start: None,
        minutes: NO_LENGTH,
    };
    let change = db.add_booking(1, slot).unwrap();
    assert_eq!(change.created_bookings, [3]);
    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn notes_keep_their_ids_through_step_10_and_projects_their_old_notes() {
    // A planner from before step 10: two notes on a task, the last one
    // deleted; a project with notes in its old column.
    let dir = std::env::temp_dir().join(format!(
        "janner-db-test-{}-{}",
        std::process::id(),
        TEST_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("janner.db");
    {
        let conn = Connection::open(&path).unwrap();
        for step in &MIGRATIONS[..9] {
            conn.execute_batch(step).unwrap();
        }
        conn.pragma_update(None, "user_version", 9).unwrap();
        conn.execute_batch(
            "INSERT INTO projects (name, notes, created_at) VALUES ('p', 'Old notes.', '2026-12-01T00:00:00Z');
             INSERT INTO projects (name, notes, created_at) VALUES ('q', '  ', '2026-12-01T00:00:00Z');
             INSERT INTO tasks (title, status, created_at, project_id) VALUES ('t', 'todo', '2026-12-01T00:00:00Z', 1);
             INSERT INTO notes (task_id, created_at, text) VALUES (1, '2026-12-01T10:00:00Z', 'kept');
             INSERT INTO notes (task_id, created_at, text) VALUES (1, '2026-12-01T11:00:00Z', 'gone');
             DELETE FROM notes WHERE id = 2;",
        )
        .unwrap();
    }
    let mut db = Db::open_at(&path).unwrap();
    assert_eq!(user_version(&db), MIGRATIONS.len() as i64);
    let notes = db.notes().unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(
        (notes[0].id, notes[0].on, notes[0].text.as_str()),
        (1, NoteOn::Task(1), "kept")
    );
    let projects = db.projects().unwrap();
    assert_eq!(projects[0].description.as_deref(), Some("Old notes."));
    assert_eq!(projects[1].description, None);
    // A new note's id comes after the deleted one's; on a project now.
    let (id, _) = db
        .add_note_on(NoteOn::Project(1), "about p", chrono::Utc::now())
        .unwrap();
    assert_eq!(id, 3);
    // A task going takes its notes, as before.
    db.delete_task(1).unwrap();
    let left = db.notes().unwrap();
    assert_eq!(left.iter().map(|n| n.id).collect::<Vec<_>>(), [3]);
    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn projects_and_areas_have_descriptions_targets_and_notes_undone_with_them() {
    let mut tmp = TmpDb::new();
    tmp.add(in_project("a task", "garden"));
    let (home, _) = tmp.db.add_area("Home").unwrap();
    let garden = tmp.db.projects().unwrap()[0].id;
    tmp.db
        .edit_project(garden, "garden", None, Some("Home"), None, None)
        .unwrap();

    let change = tmp
        .db
        .set_project_description(garden, " Grow things. ")
        .unwrap();
    let project = |db: &Db| db.projects().unwrap()[0].clone();
    assert_eq!(
        project(&tmp.db).description.as_deref(),
        Some("Grow things.")
    );
    tmp.db.undo(&change).unwrap();
    assert_eq!(project(&tmp.db).description, None);

    let target = NaiveDate::from_ymd_opt(2027, 3, 1);
    tmp.db.set_project_target(garden, target).unwrap();
    assert_eq!(project(&tmp.db).target, target);

    tmp.db.set_area_description(home, "Where I live.").unwrap();
    assert_eq!(
        tmp.db.areas().unwrap()[0].description.as_deref(),
        Some("Where I live.")
    );

    // Notes on each; deleting the project or the area takes its notes,
    // and undoing puts them back.
    let now = chrono::Utc::now();
    tmp.db
        .add_note_on(NoteOn::Project(garden), "seeds ordered", now)
        .unwrap();
    tmp.db
        .add_note_on(NoteOn::Area(home), "moving in May", now)
        .unwrap();
    assert!(tmp.db.add_note_on(NoteOn::Area(99), "x", now).is_err());
    let ons = |db: &Db| db.notes().unwrap().iter().map(|n| n.on).collect::<Vec<_>>();
    let both = vec![NoteOn::Project(garden), NoteOn::Area(home)];
    assert_eq!(ons(&tmp.db), both);
    let change = tmp.db.delete_project(garden).unwrap();
    assert_eq!(ons(&tmp.db), [NoteOn::Area(home)]);
    tmp.db.undo(&change).unwrap();
    assert_eq!(ons(&tmp.db), both);
    assert_eq!(project(&tmp.db).target, target);
    let change = tmp.db.delete_area(home).unwrap();
    assert_eq!(ons(&tmp.db), [NoteOn::Project(garden)]);
    tmp.db.undo(&change).unwrap();
    assert_eq!(ons(&tmp.db), both);
    assert_eq!(
        tmp.db.areas().unwrap()[0].description.as_deref(),
        Some("Where I live.")
    );
}
