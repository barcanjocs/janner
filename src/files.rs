//! Where Janner keeps its files: one data dir, laid out for `jsync` (see
//! DEVELOPMENT.md, *Syncing between machines*):
//!
//! - `janner.db`: synced, as an SQL dump.
//! - `settings.conf` and `last_seen`: synced (once Janner has them).
//! - `secrets.conf`: not synced; calendar URLs and, later, OAuth tokens,
//!   so each machine is set up once.
//! - `cache/`: not synced; each machine fetches its own calendars.
//! - `janner.lock`: not synced; held while Janner runs (see lock.rs).
//!
//! Anything else in the data dir stays on its machine too.

use std::path::PathBuf;

pub const DB: &str = "janner.db";
pub const LOCK: &str = "janner.lock";

/// The data dir, or `None` when the system has no place for app data.
pub fn data_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("janner"))
}
