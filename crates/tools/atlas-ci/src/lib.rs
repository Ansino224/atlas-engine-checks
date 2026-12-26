//! `atlas-ci`: the repository's quality checks as one cross-platform program.
//!
//! The checks used to be PowerShell and Python scripts in `scripts/`. Each one is now a command
//! (`atlas-ci size`, `atlas-ci docs`, ...) with the same rules, the same messages and the same
//! exit codes: 0 for a pass, 1 when a check found something, 2 when the command could not run
//! (bad usage, unreadable input). See `docs/modules/atlas-ci.md`.
//!
//! This crate holds the run, mutation, regeneration and the command table; the shared core is
//! `atlas-ci-core` and the checks and gates are `atlas-ci-checks` (split 2026-12-02, L-ci-13).
//! Their modules are re-exported here under the paths they had before the split.

use std::path::{Path, PathBuf};

pub mod beta;
pub mod choose;
pub mod ci_budget;
pub mod commands;
pub mod condense;
pub mod content_loss;
pub mod deny;
pub mod exec;
pub mod flakes;
pub mod gate_steps;
pub mod hand_mutants;
pub mod last;
pub mod link_map;
pub mod mutants;
pub mod mutants_diff;
pub mod new_error_code;
pub mod nightly;
pub mod own_temp;
pub mod plan;
pub mod preflight;
pub mod regen;
pub mod registry;
pub mod release_size;
pub mod retry;
pub mod run;
mod run_lock;
pub mod run_report;
pub mod script_tests;
pub mod step_budget;
pub mod step_load;
pub mod step_loop;
pub mod steps;
pub mod train;
pub mod train_host;
pub mod watch;

#[cfg(test)]
mod beta_tests;
#[cfg(test)]
mod choose_tests;
#[cfg(test)]
mod ci_budget_tests;
#[cfg(test)]
mod commands_tests;
#[cfg(test)]
mod condense_tests;
#[cfg(test)]
mod content_loss_tests;
#[cfg(test)]
mod deny_tests;
#[cfg(test)]
mod exec_tests;
#[cfg(test)]
mod flakes_tests;
#[cfg(test)]
mod fuzz_tests;
#[cfg(test)]
mod gate_steps_tests;
#[cfg(test)]
mod hand_mutants_tests;
#[cfg(test)]
mod last_tests;
#[cfg(test)]
mod link_map_tests;
#[cfg(test)]
mod mutants_diff_tests;
#[cfg(test)]
mod mutants_tests;
#[cfg(test)]
mod new_error_code_tests;
#[cfg(test)]
mod nightly_tests;
#[cfg(test)]
mod own_temp_tests;
#[cfg(test)]
mod plan_ci_crates_tests;
#[cfg(test)]
mod plan_handoff_tests;
#[cfg(test)]
mod plan_hosted_tests;
#[cfg(test)]
mod plan_tests;
#[cfg(test)]
mod preflight_tests;
#[cfg(test)]
mod quiet_tests;
#[cfg(test)]
mod regen_tests;
#[cfg(test)]
mod registry_tests;
#[cfg(test)]
mod release_size_tests;
#[cfg(test)]
mod retry_tests;
#[cfg(test)]
mod run_report_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod script_tests_tests;
#[cfg(test)]
mod size_tests;
#[cfg(test)]
mod step_budget_tests;
#[cfg(test)]
mod step_load_tests;
#[cfg(test)]
mod train_hosted_tests;
#[cfg(test)]
mod train_tests;
#[cfg(test)]
mod watch_tests;
#[cfg(test)]
mod window_tests;

pub use atlas_ci_checks::{
    api_style, bench, bench_logic, build_time, coverage, determinism_flags, docs, doctests,
    exact_versions, formats, genericity, language, loop_times, quarantine, root_files, size, tools,
    tunables,
};
#[cfg(test)]
use atlas_ci_core::test_support;
pub use atlas_ci_core::{
    args, changes, console, drafting, glob, inputs, layers, lock, lock_permits, lock_queue, locked,
    machine_load, machine_room, metadata, narrow, pyjson, quiet, relaunch, repo, report, select,
    tier,
};

use args::Parsed;
use repo::Repo;
use report::Report;

/// A command: its name, a one-line summary for the usage text and the function that runs it.
/// The function gets the repository and the arguments after the command name; an `Err` is a
/// problem that stops the command (exit code 2), not a finding.
#[derive(Clone, Copy)]
pub struct Command {
    /// Name on the command line.
    pub name: &'static str,
    /// One line for `--help`.
    pub summary: &'static str,
    /// The check itself.
    pub run: fn(&Repo, &[String]) -> Result<Report, String>,
}

/// What a run produces: text for each stream and the process exit code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Lines for standard output.
    pub stdout: Vec<String>,
    /// Lines for standard error.
    pub stderr: Vec<String>,
    /// Process exit code.
    pub code: u8,
}

/// Commands that work outside a repository (the lock wrapper is used from any folder).
const NO_REPOSITORY_NEEDED: [&str; 2] = ["lock", "locked"]; // fixed: the two lock commands

/// Makes a path absolute against nothing but itself: `.` and `..` components are folded away
/// without touching the file system (so `scripts/..` is the repository root and the root matches the
/// paths `cargo metadata` prints; `canonicalize` would add a `\?\` prefix on Windows).
pub fn clean_path(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !clean.pop() {
                    clean.push(part);
                }
            }
            other => clean.push(other),
        }
    }
    clean
}

/// The usage text for a table of commands, sorted by name.
pub fn usage(table: &[Command]) -> Vec<String> {
    let mut lines = vec![
        "usage: atlas-ci <command> [--root DIR]".to_string(),
        String::new(),
        "commands:".to_string(),
    ];
    let mut sorted: Vec<&Command> = table.iter().collect();
    sorted.sort_by_key(|command| command.name);
    let width = sorted.iter().map(|c| c.name.len()).max().unwrap_or(0);
    for command in sorted {
        lines.push(format!(
            "  {:width$}  {}",
            command.name,
            command.summary,
            width = width
        ));
    }
    lines
}

fn usage_error(table: &[Command], message: &str) -> Outcome {
    let mut stderr = vec![format!("atlas-ci: {message}")];
    stderr.extend(usage(table));
    Outcome {
        stdout: Vec::new(),
        stderr,
        code: 2, // fixed: exit code 2 means the command could not run
    }
}

/// Runs the command line `args` (without the program name) from the folder `cwd` against a table
/// of commands.
pub fn execute_with(table: &[Command], args: &[String], cwd: &Path) -> Outcome {
    let (name, root, rest) = match args::parse(args) {
        Ok(Parsed::Help) => {
            return Outcome {
                stdout: usage(table),
                stderr: Vec::new(),
                code: 0,
            }
        }
        Ok(Parsed::Run {
            command,
            root,
            rest,
        }) => (command, root, rest),
        Err(message) => return usage_error(table, &message),
    };
    let Some(command) = table.iter().find(|command| command.name == name) else {
        return usage_error(table, &format!("unknown command '{name}'"));
    };
    let found = root
        .map(|root| clean_path(&cwd.join(root)))
        .or_else(|| Repo::find_root(cwd));
    let root = if found.is_none() && NO_REPOSITORY_NEEDED.contains(&name.as_str()) {
        Some(cwd.to_path_buf())
    } else {
        found
    };
    let Some(root) = root else {
        return Outcome {
            stdout: Vec::new(),
            stderr: vec![
                "atlas-ci: no repository found (run inside the repository or pass --root DIR)"
                    .to_string(),
            ],
            code: 2, // fixed: exit code 2 means the command could not run
        };
    };
    match (command.run)(&Repo::open(root), &rest) {
        Ok(report) => Outcome {
            stdout: report.lines().to_vec(),
            stderr: Vec::new(),
            code: report.exit_code(),
        },
        Err(message) => Outcome {
            stdout: Vec::new(),
            stderr: vec![format!("atlas-ci {name}: {message}")],
            code: 2, // fixed: exit code 2 means the command could not run
        },
    }
}

/// Runs the command line against the real commands.
pub fn execute(args: &[String], cwd: &Path) -> Outcome {
    execute_with(commands::COMMANDS, args, cwd)
}
