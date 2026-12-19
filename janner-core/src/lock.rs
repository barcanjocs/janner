//! One janner at a time: two processes writing the same planner would
//! interleave their changes (say, both editing the same task). The first
//! takes an exclusive lock on a file in the data dir and holds it for its
//! lifetime; a second finds it taken and exits. The OS releases the lock
//! however the first one ends (quit, crash, kill), so a stale lock can't
//! linger. It is a `flock`, separate from SQLite's own locks on the db.
//! Commands (`janner add`, see cli.rs) don't take it: each is one
//! transaction, and the running janner reloads when it sees one.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, Write};
use std::path::Path;

/// Held for as long as this janner runs; dropping it releases the lock.
pub struct InstanceLock {
    _file: File,
}

#[derive(Debug)]
pub enum LockError {
    /// Another janner holds the lock; its pid, when it could be read.
    Running(Option<u32>),
    Io(io::Error),
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LockError::Running(pid) => {
                write!(f, "janner is already running")?;
                if let Some(pid) = pid {
                    write!(f, " (pid {pid})")?;
                }
                write!(
                    f,
                    "; only one can run at a time, so the planner stays consistent."
                )
            }
            LockError::Io(e) => write!(f, "janner: could not take the instance lock: {e}"),
        }
    }
}

/// Takes the lock at `path` (created if missing) and writes this process's
/// pid into it, for a second janner to report.
pub fn acquire(path: &Path) -> Result<InstanceLock, LockError> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(LockError::Io)?;
    match file.try_lock() {
        Ok(()) => {
            // Best effort: the lock is what counts, the pid is a courtesy.
            let _ = file
                .set_len(0)
                .and_then(|()| write!(file, "{}", std::process::id()))
                .and_then(|()| file.flush());
            Ok(InstanceLock { _file: file })
        }
        Err(TryLockError::WouldBlock) => {
            let mut contents = String::new();
            let pid = file
                .rewind()
                .and_then(|()| file.read_to_string(&mut contents))
                .ok()
                .and_then(|_| contents.trim().parse().ok());
            Err(LockError::Running(pid))
        }
        Err(TryLockError::Error(e)) => Err(LockError::Io(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_instance_is_turned_away_until_the_first_ends() {
        let dir = std::env::temp_dir().join(format!("janner-lock-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("janner.lock");

        let first = acquire(&path).unwrap();
        // A separate open of the file is a separate lock holder, even in
        // the same process: it stands in for a second janner.
        match acquire(&path) {
            Err(LockError::Running(pid)) => assert_eq!(pid, Some(std::process::id())),
            other => panic!("expected Running, got {:?}", other.map(|_| ())),
        }
        let message = acquire(&path).err().unwrap().to_string();
        assert!(
            message.starts_with("janner is already running (pid "),
            "{message}"
        );

        // Once the first is gone, the lock is free again.
        drop(first);
        assert!(acquire(&path).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
