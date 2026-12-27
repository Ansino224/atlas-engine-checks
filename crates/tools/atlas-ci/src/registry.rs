//! The two generated references that CI keeps in step with the code: the error registry and the
//! settings reference. Each step regenerates the text with `atlas-explain` and compares it with
//! the committed document. `atlas-explain` is built once per run with one cargo call (the test
//! build of the run's scope, see [`explain_build`], which the step `test build (f64)` has already
//! done) and the built program is started directly, so
//! the four checks cost four process starts instead of four cargo invocations.

use std::io::Write;

use crate::exec::{built_program, Cmd};
use crate::plan::{Ctx, Scope};
use crate::regen::{self, Group};

const EXPLAIN: &str = "atlas-explain"; // fixed: the crate that generates the references
const TODO_MARK: &str = "TODO_SAMPLE),"; // fixed: how `new-error-code` marks a code whose sample is still to be written

/// The cargo call that builds `atlas-explain` for the registry steps: the test build of the run's
/// own scope (`cargo test --no-run`). Cargo builds the program too, because the crate's
/// integration tests run it (`CARGO_BIN_EXE_atlas-explain`), and the libraries are compiled once
/// with the features `tests (f64)` uses, so that step then finds its programs built.
/// `cargo build -p atlas-explain` unified the features of its own graph only (`atlas-studio`
/// without `window`, `atlas-platform` without `default`) and compiled the upper half of the
/// workspace a second time (2026-12-01). The step `test build (f64)` runs this same command just
/// before the registry steps, so here cargo finds every unit fresh (1.0 s measured).
pub fn explain_build(scope: &Scope) -> Cmd {
    Cmd::cargo(
        "build the test programs and atlas-explain",
        &["test", "--locked"],
    )
    .with_args(&scope.package_args())
    .with_args(&["--no-run".to_string()])
}

/// Builds `atlas-explain` unless this run already did; falls back to `cargo build` when the test
/// build left no program (the crate lost its integration test).
fn ensure_built(ctx: &Ctx<'_>) -> Result<(), String> {
    if ctx.explain_built.get() {
        return Ok(());
    }
    ctx.runner.run(&explain_build(&ctx.plan.scope))?;
    if !built_program(&ctx.plan.target_dir, "debug", EXPLAIN).is_file() {
        regen::build_explain(ctx.runner)?;
    }
    ctx.explain_built.set(true);
    Ok(())
}

fn explain(ctx: &Ctx<'_>, label: &str, args: &[&str]) -> Cmd {
    let exe = built_program(&ctx.plan.target_dir, "debug", EXPLAIN);
    Cmd::new(label, &exe.to_string_lossy(), args)
}

/// Line endings and trailing whitespace at the end do not count as a difference.
pub fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n").trim_end().to_string()
}

/// True when the generated text equals the committed text.
pub fn same(generated: &str, committed: &str) -> bool {
    normalize(generated) == normalize(committed)
}

/// The codes whose compiled sample is still to be written (`new-error-code` without
/// `--no-sample` lists them in `NO_SAMPLE` with `TODO_SAMPLE`), read from the text of `samples.rs`.
pub fn unfinished_samples(samples: &str) -> Vec<String> {
    samples
        .lines()
        .filter(|line| line.trim_end().ends_with(TODO_MARK))
        .filter_map(|line| line.split('"').nth(1))
        .map(str::to_string)
        .collect()
}

/// The error registry step.
///
/// # Errors
/// The reason the step failed.
pub fn check_error_registry(ctx: &Ctx<'_>, out: &mut dyn Write) -> Result<(), String> {
    ensure_built(ctx)?;
    ctx.runner
        .run(&explain(ctx, "error registry check", &["--check"]))?;
    regen::check(ctx.runner, ctx.repo, &ctx.plan.target_dir, &[Group::Errors])?;
    let samples = ctx
        .repo
        .read_text("crates/tools/atlas-explain/src/samples.rs")
        .unwrap_or_default();
    for code in unfinished_samples(&samples) {
        crate::console::say(
            out,
            &format!("warning: {code} has no compiled sample yet (TODO_SAMPLE in atlas-explain samples.rs): write the sample or give a reason"),
        );
    }
    Ok(())
}

/// The settings reference step, with the reference of the engine calls and the C header.
///
/// # Errors
/// The reason the step failed.
pub fn check_settings_reference(ctx: &Ctx<'_>, _out: &mut dyn Write) -> Result<(), String> {
    ensure_built(ctx)?;
    regen::check(
        ctx.runner,
        ctx.repo,
        &ctx.plan.target_dir,
        &[Group::Settings, Group::Calls],
    )
}
