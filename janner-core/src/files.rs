//! Where Janner keeps its files: one data dir, laid out for `jsync` (see
//! DEVELOPMENT.md, *Syncing between machines*):
//!
//! - `janner.db`: synced, as an SQL dump.
//! - `settings.conf`: synced; the pane widths (see settings.rs).
//! - `last_seen`: synced, once Janner has it.
//! - `secrets.conf`: not synced; calendar URLs and, later, OAuth tokens,
//!   so each machine is set up once.
//! - `cache/`: not synced; each machine fetches its own calendars.
//! - `janner.lock`: not synced; held while Janner runs (see lock.rs).
//! - `last_active`: not synced; when someone last used this machine
//!   while work ran, so a timer left going can be asked about.
//! - `backups/`: not synced; copies of the planner (see backup.rs).
//!
//! Anything else in the data dir stays on its machine too.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

pub const DB: &str = "janner.db";
pub const LOCK: &str = "janner.lock";
pub const SETTINGS: &str = "settings.conf";
pub const ACTIVE: &str = "last_active";

/// When someone last used this machine while work ran (`last_active` in
/// `dir`), if it's been noted.
pub fn last_active(dir: &Path) -> Option<DateTime<Utc>> {
    let text = std::fs::read_to_string(dir.join(ACTIVE)).ok()?;
    DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

/// Notes `at` as the last use while work ran.
pub fn note_active(dir: &Path, at: DateTime<Utc>) -> std::io::Result<()> {
    std::fs::write(dir.join(ACTIVE), at.to_rfc3339())
}

/// The data dir, or `None` when the system has no place for app data.
pub fn data_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("janner"))
}
