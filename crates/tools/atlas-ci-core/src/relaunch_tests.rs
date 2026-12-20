//! The relaunch logic. The child of the real-process tests is this test program itself
//! (`relaunch_child`): it reads `relaunch-child.cfg` from its working folder, so it only acts
//! when the relaunch kept the folder.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::relaunch::{
    plan, rebuildable, relaunch, start_retrying, sweep, unused, Launch, MARKER, SWEEP_AGE,
};
use crate::test_support::Fixture;

const EXE: &str = "/work/target/debug/atlas-ci.exe";

#[test]
fn relaunch_plan_copies_to_the_per_run_path_on_windows() {
    let tool = Path::new("/work/target/ci/tool");
    let planned = plan(true, false, Path::new(EXE), tool, 4242).unwrap();
    assert_eq!(planned.copy, tool.join("4242-atlas-ci.exe"));
    assert_ne!(planned.aside, planned.copy);
    assert_ne!(planned.aside, Path::new(EXE));
    assert!(planned.aside.starts_with(tool));
    let other = plan(true, false, Path::new(EXE), tool, 7).unwrap();
    assert_ne!(other.copy, planned.copy, "two runs never share a copy");
}

#[test]
fn relaunch_plan_does_nothing_off_windows() {
    assert_eq!(plan(false, false, Path::new(EXE), Path::new("/t"), 1), None);
}

#[test]
fn relaunch_plan_does_nothing_when_the_marker_is_set() {
    assert_eq!(plan(true, true, Path::new(EXE), Path::new("/t"), 1), None);
    assert_eq!(MARKER, "ATLAS_CI_RELAUNCHED");
}

/// L-ci-19: only an executable a step can rebuild needs its path freed; any other one runs in
/// place, so its path is never empty.
#[test]
fn only_an_executable_a_step_can_rebuild_is_relaunched() {
    let root = Path::new("/work");
    assert!(rebuildable(Path::new(EXE), Some(root), None));
    assert!(rebuildable(
        Path::new("/work/target/release/atlas-ci.exe"),
        Some(root),
        None
    ));
    assert!(
        !rebuildable(
            Path::new("/work/target/ci-tool/debug/atlas-ci.exe"),
            Some(root),
            None
        ),
        "the wrappers' own folder"
    );
    assert!(!rebuildable(
        Path::new("/elsewhere/atlas-ci.exe"),
        Some(root),
        None
    ));
    assert!(
        rebuildable(
            Path::new("/cache/debug/atlas-ci.exe"),
            Some(root),
            Some(Path::new("/cache"))
        ),
        "a CARGO_TARGET_DIR the steps build into"
    );
    assert!(
        rebuildable(Path::new("/elsewhere/atlas-ci.exe"), None, None),
        "outside a repository nothing is known: relaunch as before"
    );
}

#[test]
fn a_start_that_finds_no_program_is_retried_until_it_appears() {
    let mut tries = 0;
    let started = start_retrying(
        &mut || {
            tries += 1;
            if tries < 3 {
                Err(std::io::Error::from(std::io::ErrorKind::NotFound))
            } else {
                Ok(tries)
            }
        },
        Duration::from_secs(20),
    );
    assert_eq!(started.unwrap(), 3, "the path came back on the third try");
    let mut other = 0;
    let denied = start_retrying(
        &mut || {
            other += 1;
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
        },
        Duration::from_secs(20),
    );
    assert!(denied.is_err());
    assert_eq!(other, 1, "only a missing program is retried");
    let mut gone = 0;
    let never = start_retrying(
        &mut || {
            gone += 1;
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::NotFound))
        },
        Duration::ZERO,
    );
    assert_eq!(never.unwrap_err().kind(), std::io::ErrorKind::NotFound);
    assert_eq!(gone, 1, "no time left: one try");
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_string()).collect()
}

#[test]
fn relaunch_failure_to_copy_runs_in_place_and_says_so() {
    let fixture = Fixture::new();
    let missing = fixture.root().join("no-such-tool.exe");
    let tool_dir = fixture.root().join("tool");
    let args = strings(&["run"]);
    let mut said = Vec::new();
    let launch = Launch {
        args: &args,
        cwd: fixture.root(),
        exe: &missing,
        tool_dir: &tool_dir,
        pid: 5,
        windows: true,
        marker_set: false,
    };
    assert_eq!(relaunch(&launch, &mut said), None);
    let said = String::from_utf8(said).unwrap();
    assert!(said.contains("running in place"), "{said}");
    assert_eq!(said.lines().count(), 1, "one line: {said}");
}

/// Runs only as the child of a relaunch: acts on `relaunch-child.cfg` in its working folder
/// (log path, path to overwrite, exit code; one per line).
#[test]
fn relaunch_child() {
    let Ok(cfg) = fs::read_to_string("relaunch-child.cfg") else {
        return;
    };
    let mut lines = cfg.lines();
    let log = lines.next().unwrap_or_default().to_string();
    let overwrite = lines.next().unwrap_or_default().to_string();
    let code: i32 = lines.next().and_then(|c| c.parse().ok()).unwrap_or(0);
    let mut file = fs::File::create(&log).unwrap();
    let cwd = std::env::current_dir().unwrap();
    writeln!(file, "cwd={}", cwd.display()).unwrap();
    let args: Vec<String> = std::env::args().skip(1).collect();
    writeln!(file, "args={}", args.join(" ")).unwrap();
    writeln!(file, "marker={}", std::env::var(MARKER).unwrap_or_default()).unwrap();
    if !overwrite.is_empty() {
        let ok = fs::write(&overwrite, b"rebuilt").is_ok();
        writeln!(file, "overwrite={}", if ok { "ok" } else { "failed" }).unwrap();
    }
    drop(file);
    std::process::exit(code);
}

struct Child {
    _fixture: Fixture,
    exe: PathBuf,
    tool_dir: PathBuf,
    work: PathBuf,
}

impl Child {
    fn new(overwrite_exe: bool, code: i32) -> Self {
        let fixture = Fixture::new();
        let exe = fixture.root().join("bin").join("fake-ci.exe");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let work = fixture.root().join("work");
        fs::create_dir_all(&work).unwrap();
        let overwrite = if overwrite_exe {
            exe.to_string_lossy().to_string()
        } else {
            String::new()
        };
        let cfg = format!(
            "{}\n{overwrite}\n{code}\n",
            work.join("child.log").display()
        );
        fs::write(work.join("relaunch-child.cfg"), cfg).unwrap();
        let tool_dir = fixture.root().join("tool");
        Self {
            _fixture: fixture,
            exe,
            tool_dir,
            work,
        }
    }

    fn run(&self, marker_set: bool, windows: bool) -> Option<u8> {
        let args = strings(&["--exact", "relaunch_tests::relaunch_child", "--nocapture"]);
        let launch = Launch {
            args: &args,
            cwd: &self.work,
            exe: &self.exe,
            tool_dir: &self.tool_dir,
            pid: 4242,
            windows,
            marker_set,
        };
        relaunch(&launch, &mut Vec::new())
    }

    fn log(&self) -> String {
        fs::read_to_string(self.work.join("child.log")).unwrap_or_default()
    }
}

#[test]
fn relaunched_copy_keeps_arguments_cwd_and_exit_code() {
    let child = Child::new(false, 9);
    assert_eq!(
        child.run(false, true),
        Some(9),
        "the exit code of the copy is ours"
    );
    let log = child.log();
    assert!(
        log.contains(&format!("cwd={}", child.work.display())),
        "{log}"
    );
    assert!(
        log.contains("args=--exact relaunch_tests::relaunch_child --nocapture"),
        "{log}"
    );
    assert!(log.contains("marker=1"), "{log}");
    assert!(
        !child.tool_dir.join("4242-fake-ci.exe").exists(),
        "the copy is deleted at the end"
    );
    assert!(
        child.exe.exists(),
        "the original is back in place after the run"
    );
}

#[test]
fn the_second_level_never_relaunches() {
    let child = Child::new(false, 0);
    assert_eq!(child.run(true, true), None);
    assert!(child.log().is_empty(), "nothing was started");
    assert!(!child.tool_dir.exists(), "nothing was copied");
    assert_eq!(child.run(false, false), None);
    assert!(child.log().is_empty());
}

#[test]
fn a_step_that_rebuilds_the_tool_does_not_fail_the_run() {
    let child = Child::new(true, 0);
    assert_eq!(child.run(false, true), Some(0));
    let log = child.log();
    assert!(log.contains("overwrite=ok"), "{log}");
    assert_eq!(
        fs::read(&child.exe).unwrap(),
        b"rebuilt",
        "the rebuilt tool stays"
    );
}

#[cfg(windows)]
const FILE_SHARE_READ: u32 = 1; // fixed: Win32 share flag
#[cfg(windows)]
const FILE_SHARE_DELETE: u32 = 4; // fixed: Win32 share flag

/// Opens `path` the way another process holds a file: only the `share` access is let through.
#[cfg(windows)]
fn hold(path: &Path, share: u32) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .share_mode(share)
        .open(path)
        .unwrap()
}

/// A free name is used as it is, a stale one is removed and reused, a held one is passed over
/// for the next numbered name, and when all are held the plain name comes back.
#[cfg(windows)]
#[test]
fn a_tool_name_is_taken_only_when_free() {
    let fixture = Fixture::new();
    let plain = fixture.root().join("7-orig-atlas-ci.exe");
    assert_eq!(unused(&plain), plain, "free");
    fs::write(&plain, b"stale").unwrap();
    assert_eq!(unused(&plain), plain, "stale, removed");
    assert!(!plain.exists());
    fs::write(&plain, b"held").unwrap();
    let mut held = vec![hold(&plain, FILE_SHARE_READ)];
    let first = fixture.root().join("1-7-orig-atlas-ci.exe");
    assert_eq!(unused(&plain), first, "held, passed over");
    let numbered = |n: u32| fixture.root().join(format!("{n}-7-orig-atlas-ci.exe"));
    for n in 1..16 {
        fs::write(numbered(n), b"held").unwrap();
        held.push(hold(&numbered(n), FILE_SHARE_READ));
    }
    assert_eq!(unused(&plain), numbered(16), "the last numbered name");
    fs::write(numbered(16), b"held").unwrap();
    held.push(hold(&numbered(16), FILE_SHARE_READ));
    assert_eq!(unused(&plain), plain, "all held");
    drop(held);
}

/// Process ids come back, so a tool file of an earlier run can carry this run's names, and
/// something may still hold it (a virus scanner reading an executable that was just closed):
/// Windows refuses a rename over a held file with "access denied" (os error 5, a T2 run on
/// 2026-12-06), the step aside was skipped and the rebuild of the running tool failed. The
/// original is held the way a running executable is: it can be renamed but not written.
#[cfg(windows)]
#[test]
fn held_tool_files_of_an_earlier_run_with_our_process_id_do_not_stop_the_step_aside() {
    let child = Child::new(true, 0);
    fs::create_dir_all(&child.tool_dir).unwrap();
    let mut held = Vec::new();
    for stale in [
        "4242-fake-ci.exe",
        "4242-orig-fake-ci.exe",
        "4242-new-fake-ci.exe",
    ] {
        let path = child.tool_dir.join(stale);
        fs::write(&path, b"an earlier run").unwrap();
        held.push(hold(&path, FILE_SHARE_READ));
    }
    let running = hold(&child.exe, FILE_SHARE_READ | FILE_SHARE_DELETE);
    assert_eq!(child.run(false, true), Some(0), "the copy ran");
    drop(running);
    drop(held);
    let log = child.log();
    assert!(log.contains("overwrite=ok"), "{log}");
    assert_eq!(fs::read(&child.exe).unwrap(), b"rebuilt");
}

#[test]
fn stale_tool_copies_older_than_a_day_are_swept_and_fresh_ones_kept() {
    let fixture = Fixture::new();
    let now = SystemTime::now();
    let aged = |name: &str, age: Duration| {
        let path = fixture.root().join(name);
        fs::write(&path, "x").unwrap();
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(now - age).unwrap();
        path
    };
    let old = aged("1-atlas-ci.exe", SWEEP_AGE + Duration::from_mins(1));
    let fresh = aged(
        "2-atlas-ci.exe",
        SWEEP_AGE.saturating_sub(Duration::from_mins(1)),
    );
    let young = aged("3-atlas-ci.exe", Duration::from_secs(5));
    assert_eq!(sweep(fixture.root(), now, SWEEP_AGE), 1);
    assert!(!old.exists());
    assert!(fresh.exists() && young.exists());
    assert_eq!(sweep(&fixture.root().join("missing"), now, SWEEP_AGE), 0);
}
