//! Janner's planner, apart from any UI: the db and its undo, tasks and
//! projects, time tracking, repeat rules, quick add's syntax, the
//! settings and the data dir. The TUI (the `janner` crate) and any other
//! front end build on it; nothing here draws or reads keys.

pub mod db;
// Made-up data to try a front end on; not in a release build.
#[cfg(debug_assertions)]
pub mod demo;
pub mod files;
pub mod lock;
pub mod quick_add;
pub mod repeat;
pub mod session;
pub mod settings;
pub mod task;
