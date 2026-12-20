//! Copies of the planner, beside it in `backups/`: one a day, the first
//! time Janner opens it that day (the last `KEEP` days kept), and one
//! before a newer Janner changes its tables (kept until deleted). Each is
//! a whole SQLite file: to go back to one, quit Janner and put it in
//! place of `janner.db`.
//!
//! A copy that fails never stops Janner opening; the planner is the
//! thing, the copies a safety net.

use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use rusqlite::Connection;

use crate::db::DbError;

/// The folder, beside the planner.
pub const DIR: &str = "backups";
/// How many days' copies are kept.
pub const KEEP: usize = 14;

/// Where `db`'s copies go.
pub fn dir_for(db: &Path) -> PathBuf {
    db.parent().unwrap_or(Path::new(".")).join(DIR)
}

/// The day's copy's name: `janner-2026-12-20.db`.
fn daily_name(day: NaiveDate) -> String {
    format!("janner-{day}.db")
}

/// Whether `name` is a day's copy (not one from before a change).
fn is_daily(name: &str) -> bool {
    name.strip_prefix("janner-")
        .and_then(|rest| rest.strip_suffix(".db"))
        .is_some_and(|day| NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok())
}

/// `conn`'s database copied whole to `to`, consistent even mid-use
/// (`VACUUM INTO`), by way of a temporary name so a copy cut short never
/// looks finished.
fn copy(conn: &Connection, to: &Path) -> Result<(), DbError> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let partial = to.with_extension("db.partial");
    let _ = std::fs::remove_file(&partial);
    conn.execute("VACUUM INTO ?1", [partial.to_string_lossy()])?;
    std::fs::rename(&partial, to).map_err(io)
}

fn io(e: std::io::Error) -> DbError {
    DbError::Invalid(format!("Couldn't back the planner up: {e}"))
}

/// `today`'s copy of the planner at `db`, unless there is one; then only
/// the last `KEEP` days' kept. Whether it made one.
pub fn daily(conn: &Connection, db: &Path, today: NaiveDate) -> Result<bool, DbError> {
    let dir = dir_for(db);
    let to = dir.join(daily_name(today));
    if to.exists() {
        return Ok(false);
    }
    copy(conn, &to)?;
    prune(&dir)?;
    Ok(true)
}

/// A copy before the tables change from `version` (a newer Janner's
/// first open): `janner-before-v7-2026-12-20.db`.
pub fn before_change(
    conn: &Connection,
    db: &Path,
    version: i64,
    today: NaiveDate,
) -> Result<(), DbError> {
    let name = format!("janner-before-v{}-{today}.db", version + 1);
    copy(conn, &dir_for(db).join(name))
}

/// All but the newest `KEEP` days' copies gone.
fn prune(dir: &Path) -> Result<(), DbError> {
    let mut days = std::fs::read_dir(dir)
        .map_err(io)?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| is_daily(name))
        .collect::<Vec<_>>();
    // The date in the name sorts as text.
    days.sort();
    let old = days.len().saturating_sub(KEEP);
    for name in &days[..old] {
        std::fs::remove_file(dir.join(name)).map_err(io)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_a_day_the_last_fourteen_kept() {
        let dir = std::env::temp_dir().join(format!("janner-backup-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("janner.db");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch("CREATE TABLE t (x); INSERT INTO t VALUES (42);")
            .unwrap();
        let day = |d: u32| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        // Once a day.
        assert!(daily(&conn, &db, day(1)).unwrap());
        assert!(!daily(&conn, &db, day(1)).unwrap());
        // The copy is the planner, whole.
        let copy = Connection::open(dir_for(&db).join("janner-2026-12-01.db")).unwrap();
        let x: i64 = copy.query_row("SELECT x FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(x, 42);
        // A copy before a change stays, whatever the days do.
        before_change(&conn, &db, 6, day(1)).unwrap();
        for d in 2..=20 {
            daily(&conn, &db, day(d)).unwrap();
        }
        let mut names = std::fs::read_dir(dir_for(&db))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect::<Vec<_>>();
        names.sort();
        assert_eq!(names.len(), KEEP + 1);
        assert_eq!(names[0], "janner-2026-12-07.db");
        assert!(names.contains(&"janner-before-v7-2026-12-01.db".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
