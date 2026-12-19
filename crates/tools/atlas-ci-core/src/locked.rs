//! `atlas-ci locked -- <command...>` runs a command under the machine-wide build lock and always
//! releases it; `atlas-ci lock` shows who holds the lock. They replace `scripts/locked.ps1`.
//!
//! ```text
//! atlas-ci locked -- cargo test -p atlas-sim
//! atlas-ci locked -- atlas-ci run
//! ATLAS_LOW=1 atlas-ci locked -- cargo build
//! ```
//!
//! The exit code is the one of the command (2 when it could not be started or the lock timed
//! out). The command runs with `ATLAS_LOCK_HELD=1`, its token in `ATLAS_LOCK_TOKEN` and its
//! permit file in `ATLAS_LOCK_FILE` (see [`holder_env`]), so a nested `atlas-ci run` or `locked` does not
//! wait for the lock its parent holds. With `ATLAS_LOW=1` the command runs at idle priority with
//! at most 4 build jobs (`CARGO_BUILD_JOBS`, unless set), so it can run while someone plays or
//! works on the same machine: Windows gets the idle priority class at process creation, other
//! systems run the command under `nice -n 19`.

use std::process::Command as Process;

use crate::lock::{self, Config, State};
use crate::lock_permits::{
    base_of, parse_count, permit_count, permits, write_count, Presence, MAX_PERMITS,
};
use crate::lock_queue::{live_waiters, status_line, yielding_note};
use crate::machine_room::{gb, granted};
use crate::repo::Repo;
use crate::report::Report;

/// How long a start that finds no program is tried again.
const START_RETRY: std::time::Duration = std::time::Duration::from_secs(2); // fixed: two renames take microseconds

/// True when `ATLAS_LOW=1`.
pub fn low_priority_requested() -> bool {
    std::env::var("ATLAS_LOW").is_ok_and(|v| v == "1")
}

/// The variable that makes `atlas-platform` open every window of the process hidden, off screen
/// and out of the taskbar (owner rule 2026-12-05); the same name as
/// `atlas_platform::HEADLESS_WINDOWS_VAR`, which the CI does not link.
pub const HEADLESS_WINDOWS_VAR: &str = "ATLAS_HEADLESS_WINDOWS";

/// A command ready to start: it carries `ATLAS_LOCK_HELD=1` and `ATLAS_HEADLESS_WINDOWS=1`
/// (cargo hands it on to the tests and they to the programs they start). On Windows it runs below
/// normal priority, whatever this process runs at, and hands that on as well: one test program at
/// normal priority starved every build of the machine (WF-19, 2026-12-19). With `low` it gets the
/// idle priority and the build-job limit instead.
pub fn prepare(program: &str, args: &[String], low: bool) -> Process {
    let mut command = if low && cfg!(not(windows)) {
        let mut nice = crate::quiet::command("nice");
        nice.args(["-n", "19"]).arg(program); // fixed: the lowest scheduling priority
        nice
    } else {
        crate::quiet::command(program)
    };
    command
        .args(args)
        .env("ATLAS_LOCK_HELD", "1")
        .env(HEADLESS_WINDOWS_VAR, "1");
    if low && std::env::var_os("CARGO_BUILD_JOBS").is_none() {
        command.env("CARGO_BUILD_JOBS", "4"); // fixed: the job limit of the old script
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let class = if low {
            crate::quiet::IDLE_PRIORITY_CLASS
        } else {
            crate::quiet::BELOW_NORMAL_PRIORITY_CLASS
        };
        command.creation_flags(crate::quiet::flags_with_priority(
            class,
            crate::quiet::this_process_on_terminal(),
        ));
    }
    command
}

/// The environment a lock holder hands its children: `ATLAS_LOCK_HELD=1`, the owner token in
/// `ATLAS_LOCK_TOKEN` and the permit file it holds in `ATLAS_LOCK_FILE`, so a nested `atlas-ci`
/// (the nightly's yield, a mutation run's note) acts on the right permit.
pub fn holder_env(guard: &lock::Guard) -> Vec<(&'static str, String)> {
    vec![
        ("ATLAS_LOCK_HELD", "1".to_string()),
        ("ATLAS_LOCK_TOKEN", guard.owner().token.to_string()),
        (
            "ATLAS_LOCK_FILE",
            guard.path().to_string_lossy().into_owned(),
        ),
    ]
}

/// The exit code for a finished child: its own code, or 1 when it has none or does not fit.
pub fn code_of(status: std::process::ExitStatus) -> u8 {
    status
        .code()
        .and_then(|c| u8::try_from(c).ok())
        .unwrap_or(1) // fixed: a signal or a code above 255 is a failure
}

/// `atlas-ci locked -- <command...>`.
///
/// # Errors
/// A message when no command is given, the lock times out or the command cannot start.
pub fn run_locked(_repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let words = rest.strip_prefix(&["--".to_string()]).unwrap_or(rest);
    let Some((program, args)) = words.split_first() else {
        return Err("give the command to run: atlas-ci locked -- <command...>".to_string());
    };
    let guard = if lock::held_by_parent() {
        None
    } else {
        let config = Config::from_process_env()?;
        Some(lock::acquire(
            &config,
            &lock::process_alive,
            &words.join(" "),
            &mut std::io::stderr(),
        )?)
    };
    let mut command = prepare(program, args, low_priority_requested());
    if let Some(guard) = &guard {
        command.envs(holder_env(guard));
    }
    // A program another run's relaunch is moving aside is missing for two renames (L-ci-19).
    let status = crate::relaunch::start_retrying(&mut || command.status(), START_RETRY)
        .map_err(|e| format!("cannot start {program}: {e}"))?;
    let mut report = Report::new();
    report.exit_with(code_of(status));
    Ok(report)
}

/// `atlas-ci lock`: who holds each permit of the lock. `--break-stale` removes stale permits;
/// `--owner away|here` writes the permit count from where the owner is (two away, one at the PC);
/// `--permits N` writes it by hand (1 to 4; 1 restores one build at a time).
///
/// # Errors
/// A message for an unknown argument or an unreadable configuration.
pub fn run_status(_repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let config = Config::from_process_env()?;
    let break_stale = match rest {
        [] => false,
        [one] if one == "--break-stale" => true,
        [flag, count] if flag == "--permits" => {
            let count = parse_count(count)
                .ok_or_else(|| format!("--permits takes 1 to {MAX_PERMITS}, not '{count}'"))?;
            write_count(&base_of(&config.path), count)?;
            false
        }
        [flag, word] if flag == "--owner" => {
            Presence::parse(word)?.write(&base_of(&config.path))?;
            false
        }
        _ => {
            return Err(
                "usage: atlas-ci lock [--break-stale | --owner away|here | --permits N]"
                    .to_string(),
            )
        }
    };
    status_report(&config, &lock::process_alive, lock::now_secs(), break_stale)
}

/// The report of `atlas-ci lock` for a configuration, a liveness test and a time: the lock
/// file, the permit count, one line per permit (every permit below the count, and any held one
/// above it), then the queue.
///
/// # Errors
/// A message when a stale lock cannot be removed.
pub fn status_report(
    config: &Config,
    alive: &dyn Fn(u32) -> bool,
    now: u64,
    break_stale: bool,
) -> Result<Report, String> {
    let base = base_of(&config.path);
    let owner_count = permit_count(&base, config.permits);
    let count = granted(owner_count, &config.machine);
    let mut report = Report::new();
    report.note(format!("lock file: {}", base.display()));
    if count < owner_count {
        report.note(format!(
            "permits: {count} (owner {owner_count}, threads {} / {} jobs)",
            config.machine.threads, config.machine.jobs
        ));
    } else {
        report.note(format!("permits: {count}"));
    }
    if let Some(free) = (config.machine.free_memory)() {
        report.note(format!(
            "memory: free memory {}, a build beside another needs {}",
            gb(free),
            gb(config.machine.needed_bytes())
        ));
    }
    for (index, (path, seen)) in permits(&base).into_iter().enumerate() {
        let text = match &seen {
            State::Free if index < count => "free".to_string(),
            State::Free => continue,
            State::Held(owner) => {
                let stale = lock::staleness(owner, now, config.stale_after, alive, &|pid| {
                    (config.started_at)(pid)
                })
                .is_some();
                if break_stale && stale {
                    std::fs::remove_file(&path)
                        .map_err(|e| format!("cannot remove the lock: {e}"))?;
                    report.note(format!("permit {index}: stale lock removed"));
                    continue;
                }
                status_line(owner, now, 0, stale)
            }
            State::Unreadable(age) => {
                format!("unreadable lock file, written {} s ago", age.as_secs())
            }
        };
        report.note(format!("permit {index}: {text}"));
    }
    let queue = live_waiters(&base, alive);
    let yielding = yielding_note(&base, alive);
    if queue >= 1 || yielding.is_some() {
        let line = format!("queue: {queue}");
        report.note(match yielding {
            Some(note) => format!("{line}; {note}"),
            None => line,
        });
    }
    Ok(report)
}
