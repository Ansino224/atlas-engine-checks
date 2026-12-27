//! Self-relaunch: on Windows a running executable cannot be replaced, and the steps of `run`
//! (and anything started by `locked`) rebuild `atlas-ci.exe` while it runs ("Acceso denegado").
//! So `run` and `locked` first copy the executable to `target/ci/tool/<pid>-<name>` and start
//! that copy with the same arguments, the same working folder and the marker
//! `ATLAS_CI_RELAUNCHED=1`; the exit code of the copy is the exit code of the original.
//!
//! The original is still running while the copy works, and Windows does not let a running
//! executable be overwritten or deleted, but it does let it be renamed. So the original steps
//! aside (`<pid>-orig-<name>` in the tool folder) and a fresh copy of it takes its place at once
//! (made beforehand, so the path is missing for the time of two renames only): the rebuild of
//! the tool finds an ordinary file there. The per-run copy is deleted at the end; the aside file
//! cannot be deleted by the process that runs from it, so a sweep removes tool files older than a
//! day at the next start.
//!
//! When the copy cannot be made the program runs in place and says so on one line; it never
//! fails because of the copy. Other systems and the copy itself (marker set) never relaunch, so
//! there is no loop. The decision takes the platform as an argument, so it is tested everywhere.
//!
//! The path cannot stay filled through the two renames (L-ci-19, measured 2026-12-01): Windows
//! refuses to rename a file over a running executable (`std::fs::rename`, os error 5), and
//! `ReplaceFile` (through .NET `File.Replace`) is not atomic either (a watcher saw the path
//! missing in 40 169 of 277 417 looks over 3 000 replacements, against 50 172 of 256 205 for two
//! renames). So the gap is made rare instead: only an executable a step can rebuild
//! ([`rebuildable`]: under the repository's `target/` but not the wrappers' `target/ci-tool`, or
//! under `CARGO_TARGET_DIR`) is relaunched; any other one runs in place and its path is never
//! empty; and `atlas-ci locked` tries a start that finds no program again for two seconds
//! ([`start_retrying`]).
//!
//! Process ids come back, so a tool file of an earlier run can carry this run's names, and
//! something may still hold it (a virus scanner reading an executable that was just closed);
//! Windows refuses a copy or a rename over a held file. So each name is taken only when free:
//! a stale file is removed, and a held one is passed over for a numbered name ([`unused`]).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::args::Parsed;

/// The environment variable that marks a relaunched copy.
pub const MARKER: &str = "ATLAS_CI_RELAUNCHED";
/// Tool files older than this are swept.
pub const SWEEP_AGE: Duration = Duration::from_hours(24); // fixed: longer than any real run
/// The pause between two tries of a start that found no program.
const RETRY_PAUSE: Duration = Duration::from_millis(5); // fixed: two renames take microseconds
/// How many numbered names [`unused`] tries after the plain one.
const NAME_TRIES: u32 = 16; // fixed: each held stale file needs one; more than ever seen at once

/// The first of `path`, `1-<name>`, `2-<name>`, ... (same folder) that is free: missing, or a
/// stale file that could be removed. A file someone holds is passed over. When every name is
/// held, the plain path is returned and the step that uses it fails as before.
pub fn unused(path: &Path) -> PathBuf {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return path.to_path_buf();
    };
    (0..=NAME_TRIES)
        .map(|n| match n {
            0 => path.to_path_buf(),
            n => path.with_file_name(format!("{n}-{name}")),
        })
        .find(|candidate| !candidate.exists() || fs::remove_file(candidate).is_ok())
        .unwrap_or_else(|| path.to_path_buf())
}

/// True when a step of `run` can rebuild `exe`: it lies under `root/target` but not under the
/// wrappers' own `target/ci-tool`, or under `target_env` (`CARGO_TARGET_DIR`). Outside a
/// repository nothing is known and the answer is yes (the relaunch as before).
pub fn rebuildable(exe: &Path, root: Option<&Path>, target_env: Option<&Path>) -> bool {
    let Some(root) = root else {
        return true;
    };
    runs_from_default_target(exe, root) || target_env.is_some_and(|target| exe.starts_with(target))
}

/// True when `exe` is inside the default target folder of the repository (`target/debug` and
/// the like) rather than in `target/ci-tool`, where `scripts/ci.ps1` builds the orchestrator.
///
/// Why it matters: the steps run `cargo test --workspace` and friends, which rebuild `atlas-ci`
/// into `target/debug`; Windows cannot replace an executable that is running, so the build fails
/// with `failed to remove file ... atlas-ci.exe`. A separate target folder cannot be touched by
/// the steps.
pub fn runs_from_default_target(exe: &Path, root: &Path) -> bool {
    let target = root.join("target");
    exe.starts_with(&target) && !exe.starts_with(target.join(TOOL_TARGET))
}

/// The folder (under `target/`) that holds the orchestrator itself.
pub const TOOL_TARGET: &str = "ci-tool"; // fixed: the folder name the wrappers use

/// Runs `start` and tries it again while it fails because the program is missing and `deadline`
/// has not passed since the first try; any other error, or success, ends at once.
///
/// # Errors
/// The last error of `start`.
pub fn start_retrying<T>(
    start: &mut dyn FnMut() -> std::io::Result<T>,
    deadline: Duration,
) -> std::io::Result<T> {
    let began = Instant::now();
    loop {
        match start() {
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound && began.elapsed() < deadline =>
            {
                std::thread::sleep(RETRY_PAUSE);
            }
            other => return other,
        }
    }
}

/// Where a relaunch copies the executable and where the original steps aside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The per-run copy that gets started.
    pub copy: PathBuf,
    /// Where the running original waits while the copy runs.
    pub aside: PathBuf,
    /// A fresh copy that takes the original's place at the original path.
    pub fresh: PathBuf,
}

/// Decides whether to relaunch: only on Windows and only when the marker is not set.
pub fn plan(
    windows: bool,
    marker_set: bool,
    exe: &Path,
    tool_dir: &Path,
    pid: u32,
) -> Option<Plan> {
    if !windows || marker_set {
        return None;
    }
    let name = exe.file_name()?.to_string_lossy().into_owned();
    Some(Plan {
        copy: tool_dir.join(format!("{pid}-{name}")),
        aside: tool_dir.join(format!("{pid}-orig-{name}")),
        fresh: tool_dir.join(format!("{pid}-new-{name}")),
    })
}

/// Removes the files of `tool_dir` last written more than `max_age` before `now`; returns how
/// many were removed.
pub fn sweep(tool_dir: &Path, now: SystemTime, max_age: Duration) -> usize {
    let Ok(entries) = fs::read_dir(tool_dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|written| now.duration_since(written).ok())
            .is_some_and(|age| age > max_age);
        if old && fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Everything a relaunch needs.
pub struct Launch<'a> {
    /// The arguments of the original (without the program name).
    pub args: &'a [String],
    /// The working folder of the original.
    pub cwd: &'a Path,
    /// The executable of the original.
    pub exe: &'a Path,
    /// The folder of the per-run copies.
    pub tool_dir: &'a Path,
    /// The process id of the original.
    pub pid: u32,
    /// True on Windows.
    pub windows: bool,
    /// True when `ATLAS_CI_RELAUNCHED` is set.
    pub marker_set: bool,
}

fn say(messages: &mut dyn Write, text: &str) {
    let _ = writeln!(messages, "{text}");
}

/// Moves the running original out of the way and puts a fresh copy at its path; undone when
/// the second step fails, and skipped (the run goes on) when the first one does.
fn step_aside(exe: &Path, plan: &Plan) {
    if fs::copy(exe, &plan.fresh).is_err() {
        return;
    }
    if fs::rename(exe, &plan.aside).is_err() {
        let _ = fs::remove_file(&plan.fresh);
        return;
    }
    if fs::rename(&plan.fresh, exe).is_err() {
        let _ = fs::rename(&plan.aside, exe);
    }
}

/// Runs the copy and returns its exit code, or `None` when the program should run in place
/// (no relaunch wanted, or the copy could not be made or started).
pub fn relaunch(launch: &Launch<'_>, messages: &mut dyn Write) -> Option<u8> {
    let plan = plan(
        launch.windows,
        launch.marker_set,
        launch.exe,
        launch.tool_dir,
        launch.pid,
    )?;
    let _ = fs::create_dir_all(launch.tool_dir);
    sweep(launch.tool_dir, SystemTime::now(), SWEEP_AGE);
    let plan = Plan {
        copy: unused(&plan.copy),
        aside: unused(&plan.aside),
        fresh: unused(&plan.fresh),
    };
    if let Err(error) = fs::copy(launch.exe, &plan.copy) {
        say(
            messages,
            &format!(
                "atlas-ci: cannot copy itself to {} ({error}); running in place",
                plan.copy.display()
            ),
        );
        return None;
    }
    step_aside(launch.exe, &plan);
    let status = crate::quiet::command(&plan.copy)
        .args(launch.args)
        .current_dir(launch.cwd)
        .env(MARKER, "1")
        .status();
    let _ = fs::remove_file(&plan.aside); // fails while the original runs: the sweep removes it
    let _ = fs::remove_file(&plan.copy);
    match status {
        Ok(status) => Some(crate::locked::code_of(status)),
        Err(error) => {
            say(
                messages,
                &format!("atlas-ci: cannot start its copy ({error}); running in place"),
            );
            None
        }
    }
}

/// The relaunch of the real process for the commands that run builds (`run`, `locked`).
pub fn maybe_relaunch(args: &[String], cwd: &Path, messages: &mut dyn Write) -> Option<u8> {
    let Ok(Parsed::Run { command, rest, .. }) = crate::args::parse(args) else {
        return None;
    };
    let builds = command == "locked"
        || (command == "run" && !rest.iter().any(|a| a == "--list" || a == "--explain"));
    if !builds {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let root = crate::repo::Repo::find_root(cwd);
    let target_env = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from);
    // The real spelling of each path: a working folder typed in another letter case must not
    // look like another folder.
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if !rebuildable(
        &real(&exe),
        root.as_deref().map(real).as_deref(),
        target_env.as_deref().map(real).as_deref(),
    ) {
        return None;
    }
    let tool_dir = root.map_or_else(
        || std::env::temp_dir().join("atlas-ci-tool"),
        |root| root.join("target").join("ci").join("tool"),
    );
    let launch = Launch {
        args,
        cwd,
        exe: &exe,
        tool_dir: &tool_dir,
        pid: std::process::id(),
        windows: cfg!(windows),
        marker_set: std::env::var(MARKER).is_ok_and(|v| v == "1"),
    };
    relaunch(&launch, messages)
}
