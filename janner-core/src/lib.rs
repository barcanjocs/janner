//! Janner's planner, apart from any UI: the db and its undo, tasks and
//! projects, time tracking, repeat rules, quick add's syntax, the
//! settings and the data dir; the `Planner` a front end holds, and what
//! its views list and its details show. The TUI (the `janner` crate) and
//! any other front end build on it; nothing here draws or reads keys.

pub mod actions;
pub mod backup;
pub mod booker;
pub mod booking;
pub mod calendar;
pub mod choices;
pub mod color;
pub mod commands;
pub mod control;
pub mod cursor;
pub mod dailies;
pub mod days;
pub mod db;
pub mod describe;
pub mod morning;
pub mod search;
// Made-up data to try a front end on; not in a release build.
#[cfg(debug_assertions)]
pub mod demo;
pub mod details;
pub mod export;
pub mod files;
pub mod handle;
pub mod input;
pub mod lock;
pub mod page;
pub mod planner;
pub mod pomodoro;
pub mod quick_add;
pub mod repeat;
pub mod session;
pub mod settings;
pub mod shown;
pub mod task;
pub mod views;
