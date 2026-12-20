//! The release size of the minimal runner (target T-49: a minimal export under 5 MB; audit
//! 2026-11-28 O15, measurement 6). The minimal runner is the runtime's project runner
//! (`atlas-runtime`, example `project_run`: `project_main` with no project code) built with the
//! features the native template selects, in the shipped `release` profile (fat LTO, stripped).
//! The release runner an export ships (`atlas-runner`, every feature, the build settings of
//! `atlas_cli::shipped`) is built, measured and checked in the same step (EXP-A).
//! The step prints one row each; it does not fail on a number until the runner is under the target
//! (then a regression above it becomes a failure).
//!
//! A T3 step: the fat-LTO build of the runner takes minutes, so it stays out of T1 (every
//! package) and T2 (every merge), next to the other release builds of the phase close.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::console::say;
use crate::exec::{built_program, Cmd};
use crate::plan::Ctx;

/// The name of the step.
pub const RELEASE_SIZE_STEP: &str = "release size of the runners"; // fixed: the step name
/// The features of the minimal runner: those the native template selects.
pub const RUNNER_FEATURES: &str = "project,window"; // fixed: the features of templates/native_cargo.toml.in
/// The example that is the runner.
const RUNNER: &str = "project_run"; // fixed: the example of atlas-runtime
/// The runner an export ships.
const SHIPPED: &str = "atlas-runner"; // fixed: the binary of the prebuilt runner
/// T-49: a minimal export under 5 MB (decimal megabytes).
const TARGET_BYTES: u64 = 5_000_000; // fixed: target T-49 of docs/limitations/targets.md
/// Bytes per megabyte in the row.
const MB: f64 = 1_000_000.0; // fixed: decimal megabytes, as T-49 counts them

/// The build of the minimal runner in the shipped release profile.
pub fn build_command() -> Cmd {
    Cmd::cargo(
        "build the minimal runner",
        &[
            "build",
            "--locked",
            "--release",
            "-p",
            "atlas-runtime",
            "--example",
            RUNNER,
            "--no-default-features",
            "--features",
            RUNNER_FEATURES,
        ],
    )
}

/// Where the build puts the runner.
pub fn runner_path(target_dir: &Path) -> PathBuf {
    built_program(&target_dir.join("release"), "examples", RUNNER)
}

/// The build of the runner an export ships, into `target_dir`.
pub fn shipped_build_command(target_dir: &Path) -> Cmd {
    Cmd::cargo(
        "build the shipped runner",
        &[
            "run",
            "--locked",
            "-p",
            "atlas-cli",
            "--example",
            "release_runner",
            "--",
        ],
    )
    .with_args(&[target_dir.to_string_lossy().into_owned()])
}

/// The tests of `atlas-runner` that need the shipped runner: what it loads, the folders it names,
/// and a second build with the same bytes.
pub fn shipped_check_command() -> Cmd {
    Cmd::cargo(
        "check the shipped runner",
        &[
            "test",
            "--locked",
            "-p",
            "atlas-runner",
            "--test",
            "integration",
            "--",
            "--ignored",
            "release::",
        ],
    )
}

/// Where the build puts the shipped runner.
pub fn shipped_path(target_dir: &Path) -> PathBuf {
    built_program(target_dir, "release", SHIPPED)
}

/// The report row for a shipped runner of `bytes`.
pub fn shipped_row(bytes: u64) -> String {
    format!(
        "release size of the shipped runner ({SHIPPED}, every feature): {:.2} MB ({bytes} bytes)",
        bytes as f64 / MB
    )
}

/// The report row for a runner of `bytes`.
pub fn size_row(bytes: u64) -> String {
    let state = if bytes < TARGET_BYTES {
        "met"
    } else {
        "missed"
    };
    format!(
        "release size of the minimal runner (atlas-runtime {RUNNER}, features {RUNNER_FEATURES}): {:.2} MB ({bytes} bytes); T-49 (under 5 MB): {state}",
        bytes as f64 / MB
    )
}

/// The row `row` writes for the runner at `path`.
///
/// # Errors
/// A message naming the path when it cannot be read.
pub fn measure(path: &Path, row: fn(u64) -> String) -> Result<String, String> {
    let meta =
        std::fs::metadata(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(row(meta.len()))
}

/// The step: build each runner, print its row, then check the shipped one.
///
/// # Errors
/// A failed build or check, or a runner the build did not write.
pub fn release_size_step(ctx: &Ctx<'_>, out: &mut dyn Write) -> Result<(), String> {
    let target = &ctx.plan.target_dir;
    ctx.runner.run(&build_command())?;
    say(out, &measure(&runner_path(target), size_row)?);
    ctx.runner.run(&shipped_build_command(target))?;
    say(out, &measure(&shipped_path(target), shipped_row)?);
    ctx.runner.run(&shipped_check_command())?;
    Ok(())
}
