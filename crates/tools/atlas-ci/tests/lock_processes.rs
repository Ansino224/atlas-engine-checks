//! The machine lock with real processes: `atlas-ci locked` is started several times against one
//! lock file. The command that gets run is this test program itself (`helper`), which logs when it
//! starts and ends, sleeps, and exits with a chosen code.

#![allow(clippy::unwrap_used, reason = "a failing step of a test should panic")]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const ATLAS_CI: &str = env!("CARGO_BIN_EXE_atlas-ci");

/// These tests are about the lock, not about the relaunch from a copy. The relaunch moves the
/// executable aside for the time of two renames, so tests running in parallel would sometimes find
/// it missing: the marker of a relaunched copy turns the relaunch off.
const NO_RELAUNCH: (&str, &str) = (atlas_ci::relaunch::MARKER, "1");

fn nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

fn env_number<T: std::str::FromStr>(name: &str) -> Option<T> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

/// Runs only when started as the child of `locked` (the environment names its log).
#[test]
fn helper() {
    let Ok(name) = std::env::var("ATLAS_HELPER_NAME") else {
        return;
    };
    let log = PathBuf::from(std::env::var("ATLAS_HELPER_LOG").unwrap());
    let append = |text: String| {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .unwrap();
        writeln!(file, "{text}").unwrap();
    };
    append(format!(
        "{name} start {} held={} jobs={}",
        nanos(),
        std::env::var("ATLAS_LOCK_HELD").unwrap_or_default(),
        std::env::var("CARGO_BUILD_JOBS").unwrap_or_default()
    ));
    std::thread::sleep(Duration::from_millis(
        env_number("ATLAS_HELPER_SLEEP_MS").unwrap_or(0),
    ));
    // A holder that stays until the test says so, however slow the machine is.
    if let Ok(release) = std::env::var("ATLAS_HELPER_RELEASE") {
        wait_until("the release file", || Path::new(&release).exists());
    }
    append(format!("{name} end {}", nanos()));
    println!("child-output-{name}");
    std::process::exit(env_number("ATLAS_HELPER_EXIT").unwrap_or(0));
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("atlas-lock-proc-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn lock(&self) -> PathBuf {
        self.0.join("lock")
    }

    fn log_lines(&self) -> Vec<String> {
        fs::read_to_string(self.0.join("log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn locked(scratch: &Scratch, name: &str, sleep_ms: u64, exit: i32) -> Command {
    let mut command = Command::new(ATLAS_CI);
    command
        .args(["locked", "--"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "helper", "--nocapture"])
        .env("ATLAS_LOCK_FILE", scratch.lock())
        .env("ATLAS_HELPER_NAME", name)
        .env("ATLAS_HELPER_LOG", scratch.0.join("log"))
        .env("ATLAS_HELPER_SLEEP_MS", sleep_ms.to_string())
        .env("ATLAS_HELPER_EXIT", exit.to_string())
        .env_remove("ATLAS_LOCK_HELD")
        .env_remove("ATLAS_LOCK_PERMITS")
        .env(NO_RELAUNCH.0, NO_RELAUNCH.1)
        .env_remove("ATLAS_LOW")
        .env_remove("CARGO_BUILD_JOBS")
        .current_dir(&scratch.0);
    command
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(
            began.elapsed() < Duration::from_mins(5), // a hang guard only, never a speed claim
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn stamp_of(line: &str) -> u128 {
    line.split_whitespace().nth(2).unwrap().parse().unwrap()
}

#[test]
fn two_processes_never_run_at_the_same_time_and_the_wait_message_stays_on_stderr() {
    let scratch = Scratch::new("exclusion");
    let release = scratch.0.join("release");
    let first = locked(&scratch, "A", 0, 0)
        .env("ATLAS_HELPER_RELEASE", &release)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_until("A to take the lock", || {
        scratch.lock().exists() && !scratch.log_lines().is_empty()
    });
    let mut second_child = locked(&scratch, "B", 0, 0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // B must be seen waiting before A is let go: no timing guess.
    let mut stderr = std::io::BufReader::new(second_child.stderr.take().unwrap());
    let mut waited = String::new();
    while !waited.contains("waiting for the Atlas build lock") {
        let mut line = String::new();
        assert!(
            std::io::BufRead::read_line(&mut stderr, &mut line).unwrap() > 0,
            "B ended without waiting: {waited}"
        );
        waited.push_str(&line);
    }
    fs::write(&release, "go").unwrap();
    let mut rest = String::new();
    std::io::Read::read_to_string(&mut stderr, &mut rest).unwrap();
    waited.push_str(&rest);
    let second_output = second_child.wait_with_output().unwrap();
    let second = Output {
        stderr: waited.clone().into_bytes(),
        ..second_output
    };
    let first = first.wait_with_output().unwrap();
    assert!(first.status.success() && second.status.success());
    let lines = scratch.log_lines();
    let find = |prefix: &str| {
        lines
            .iter()
            .find(|l| l.starts_with(prefix))
            .unwrap()
            .clone()
    };
    assert!(
        stamp_of(&find("A end")) <= stamp_of(&find("B start")),
        "B started while A held the lock: {lines:?}"
    );
    assert!(text(&second.stderr).contains("waiting for the Atlas build lock"));
    assert!(!text(&second.stdout).contains("waiting"));
    assert!(
        !text(&first.stderr).contains("waiting"),
        "A had the free lock"
    );
    assert!(text(&second.stdout).contains("child-output-B"));
    assert!(!scratch.lock().exists(), "the lock is released at the end");
}

#[test]
fn the_exit_code_passes_through_and_the_lock_is_released_after_a_failure() {
    let scratch = Scratch::new("exit");
    let status = locked(&scratch, "A", 0, 7).status().unwrap();
    assert_eq!(status.code(), Some(7));
    assert!(!scratch.lock().exists());
}

#[test]
fn the_child_runs_as_held_and_low_priority_limits_the_build_jobs() {
    let scratch = Scratch::new("env");
    assert!(locked(&scratch, "A", 0, 0).status().unwrap().success());
    let lines = scratch.log_lines();
    assert!(lines[0].contains("held=1 jobs="), "{lines:?}");
    assert!(!lines[0].contains("jobs=4"));
    let mut low = locked(&scratch, "B", 0, 0);
    low.env("ATLAS_LOW", "1");
    assert!(low.status().unwrap().success());
    let lines = scratch.log_lines();
    assert!(lines[2].contains("jobs=4"), "{lines:?}");
}

fn finished_pid() -> u32 {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "helper"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    child.wait().unwrap();
    pid
}

fn write_lock(path: &Path, pid: u32, started: u64) {
    fs::write(
        path,
        format!("pid={pid}\nstarted={started}\ntoken=1\ncommand=old holder\n"),
    )
    .unwrap();
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[test]
fn a_lock_left_by_a_dead_process_is_taken_over_at_once() {
    let scratch = Scratch::new("dead");
    write_lock(&scratch.lock(), finished_pid(), now());
    let output = locked(&scratch, "A", 0, 0).output().unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("stale") && !stderr.contains("waiting"),
        "{stderr}"
    );
}

#[test]
fn a_lock_of_a_live_process_that_never_ends_times_out_with_exit_code_two() {
    let scratch = Scratch::new("live");
    write_lock(&scratch.lock(), std::process::id(), now());
    let mut command = locked(&scratch, "A", 0, 0);
    command.env("ATLAS_LOCK_WAIT_MINUTES", "0.02");
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("timed out after 0 min waiting for the Atlas build lock: held by"),
        "{stderr}"
    );
    assert!(
        scratch.log_lines().is_empty(),
        "the command must not run without the lock"
    );
    assert!(scratch.lock().exists(), "the live holder keeps its lock");
}

#[test]
fn a_live_lock_older_than_the_stale_limit_is_taken_over() {
    let scratch = Scratch::new("old");
    write_lock(&scratch.lock(), std::process::id(), now() - 7200);
    let mut command = locked(&scratch, "A", 0, 0);
    command.env("ATLAS_LOCK_STALE_MINUTES", "60");
    let output = command.output().unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
}

#[test]
fn a_parent_that_holds_the_lock_lets_the_command_through() {
    let scratch = Scratch::new("held");
    write_lock(&scratch.lock(), std::process::id(), now());
    let mut command = locked(&scratch, "A", 0, 0);
    command.env("ATLAS_LOCK_HELD", "1");
    let output = command.output().unwrap();
    assert!(output.status.success());
    assert!(!text(&output.stderr).contains("waiting"));
    assert!(
        scratch.lock().exists(),
        "a nested run must not release the parent's lock"
    );
}

#[test]
fn a_command_that_cannot_start_exits_two_and_releases_the_lock() {
    let scratch = Scratch::new("nostart");
    let output = Command::new(ATLAS_CI)
        .args(["locked", "--", "atlas-no-such-program-xyz"])
        .env("ATLAS_LOCK_FILE", scratch.lock())
        .env(NO_RELAUNCH.0, NO_RELAUNCH.1)
        .env_remove("ATLAS_LOCK_HELD")
        .env_remove("ATLAS_LOCK_PERMITS")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{}", text(&output.stderr));
    assert!(!scratch.lock().exists());
}

#[test]
fn locked_without_a_command_is_a_usage_error() {
    let output = Command::new(ATLAS_CI)
        .args(["locked"])
        .env(NO_RELAUNCH.0, NO_RELAUNCH.1)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}
