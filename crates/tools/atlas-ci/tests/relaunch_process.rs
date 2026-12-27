//! Self-relaunch with real processes on Windows, where a running executable cannot be replaced:
//! a copy of `atlas-ci` runs `locked`, and the command it runs overwrites that very copy (what a
//! step that rebuilds the tool does).

#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a failing step of a test should panic")]

use std::fs;
use std::process::Command;
use std::time::{Duration, Instant};

const ATLAS_CI: &str = env!("CARGO_BIN_EXE_atlas-ci");

/// Runs only as the child of `locked`: overwrites the file named by the environment.
///
/// The fresh copy put at that path was written a moment before, and a virus scanner may still
/// hold it open (a sharing violation, seen once in a loaded T2 run): the write is tried again
/// until a deadline, as a linker does. A path still held by the running tool (the step aside
/// did not happen) keeps failing and ends with exit 3 and the error on standard error.
#[test]
fn overwrite_helper() {
    let Ok(target) = std::env::var("ATLAS_OVERWRITE_TARGET") else {
        return;
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match fs::write(&target, b"rebuilt") {
            Ok(()) => std::process::exit(0),
            Err(error) if Instant::now() >= deadline => {
                eprintln!("overwrite_helper: cannot write {target}: {error}");
                std::process::exit(3);
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

#[test]
fn a_step_that_rebuilds_the_running_tool_does_not_fail_locked() {
    let dir = std::env::temp_dir().join(format!("atlas-relaunch-proc-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let tool = dir.join("atlas-ci.exe");
    fs::copy(ATLAS_CI, &tool).unwrap();
    let output = Command::new(&tool)
        .args(["locked", "--"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "overwrite_helper", "--nocapture"])
        .env("ATLAS_OVERWRITE_TARGET", &tool)
        .env("ATLAS_LOCK_FILE", dir.join("lock"))
        .env_remove("ATLAS_LOCK_HELD")
        .env_remove("ATLAS_LOCK_PERMITS")
        .env_remove("ATLAS_CI_RELAUNCHED")
        .current_dir(&dir)
        .output()
        .unwrap();
    let code = output.status.code();
    let overwritten = fs::read(&tool).ok();
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(code, Some(0), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(overwritten.as_deref(), Some(&b"rebuilt"[..]));
}
