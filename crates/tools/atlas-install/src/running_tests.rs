//! Tests of the running check (INS-5, section 6 step 1): lock files in a state folder of each
//! test's own.

use std::fs;

use crate::running::RunningLock;
use crate::test_support::TempDir;
use crate::{refuse_if_running, running, Running, RUNNING_DIR};

#[test]
fn held_lock_is_seen_and_released_on_drop() {
    let dir = TempDir::new("held_lock_is_seen_and_released_on_drop");
    let state = dir.path().join("state");
    assert_eq!(running(&state).unwrap(), []);
    let lock = RunningLock::hold(&state, "Atlas Hub").unwrap();
    assert_eq!(
        lock.path(),
        state
            .join(RUNNING_DIR)
            .join(format!("{}.lock", std::process::id()))
    );
    assert_eq!(
        running(&state).unwrap(),
        [Running {
            what: "Atlas Hub".to_owned(),
            pid: std::process::id(),
        }]
    );
    let path = lock.path().to_path_buf();
    drop(lock);
    assert!(!path.exists(), "the lock file goes with the lock");
    assert_eq!(running(&state).unwrap(), []);
}

#[test]
fn lock_of_an_ended_process_is_cleared() {
    let dir = TempDir::new("lock_of_an_ended_process_is_cleared");
    let state = dir.path().join("state");
    let folder = state.join(RUNNING_DIR);
    fs::create_dir_all(&folder).unwrap();
    // A process that ended without its clean-up leaves its file, with no lock on it.
    fs::write(folder.join("4242.lock"), "projects/game").unwrap();
    // Files that are not lock files are none of the check's business.
    fs::write(folder.join("notes.txt"), "x").unwrap();
    fs::write(folder.join("abc.lock"), "x").unwrap();
    assert_eq!(running(&state).unwrap(), []);
    assert!(!folder.join("4242.lock").exists());
    assert!(folder.join("notes.txt").exists());
    assert!(folder.join("abc.lock").exists());
    refuse_if_running(&state).unwrap();
}

#[test]
fn refusal_names_every_running_window() {
    let dir = TempDir::new("refusal_names_every_running_window");
    let state = dir.path().join("state");
    let _hub = RunningLock::hold_as(&state, 11, "Atlas Hub").unwrap();
    let _studio = RunningLock::hold_as(&state, 12, "projects/game").unwrap();
    let _unnamed = RunningLock::hold_as(&state, 13, "").unwrap();
    let found = running(&state).unwrap();
    assert_eq!(
        found.iter().map(|r| r.pid).collect::<Vec<_>>(),
        [13, 11, 12],
        "sorted by what they show"
    );
    let error = refuse_if_running(&state).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0016");
    let text = error.to_string();
    assert!(
        text.contains("Atlas is running: Atlas, Atlas Hub, projects/game; nothing was changed"),
        "{text}"
    );
}
