//! The Gate A chain (`atlas-studio --gate-a`): one command that, in a fresh project and with no
//! window, goes through what Gate A asks of the engine ([proof ladder](../../../../../docs/design/strategy/proof-ladder-and-reference-projects.md)
//! section 5; essential-now item 12): create a project, import a texture and a model, edit the
//! scene through MCP, check, build, run headless and compare the result hash with the one stored
//! in the repository, edit and save in the Studio while an agent edits next to it, close, reopen
//! and compare the content hash, compare a picture of the Studio with its golden, and create a
//! native project (`atlas new --template native`) that `atlas run` builds with cargo and runs,
//! checking that the template's system moved its entity. One line per stage with its time; the
//! last line is `GATE A: PASSED`, names the first failing stage with its code and fix line, or
//! (no cargo on the machine) says `GATE A: NOT PASSED: native skipped`.
//!
//! The chain works on the engine's source, so a release has none of it ([`run`] says so).
//!
//! The Gate B chain (`--gate-b`, [`run_b`]) goes through the sample `samples/third-person` the
//! same way; both are a [`Chain`] whose stages [`drive`] runs, times and reports.
//!
//! The library never reads the clock: the binary passes one ([`run`]), the tests a fake.

mod b;
mod b_figures;
mod b_play;
#[cfg(test)]
mod b_tests;
mod gpu;
mod in_process;
mod native;
mod stages;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use atlas_core::{err, AtlasError, Result};
use atlas_ui_text::TextBridge;

use crate::cli::GateOptions;
use crate::errors::GATE_STAGE;
use crate::shell::RELEASE;

pub use b::run_b;

/// Ticks of the run stage.
pub const FRAMES: u64 = 120; // fixed: two simulated seconds at the runner's 60 Hz, part of the expected hash
/// Ticks of the native stage: half a simulated second, so the template's entity ends at x 0.5.
pub const NATIVE_FRAMES: u64 = 30; // fixed: the template moves one metre per second; 0.5 m is exact in millimetres
/// The stages, in order.
pub const STAGES: &[&str] = &[
    "new",
    "import",
    "edit",
    "check",
    "build",
    "run",
    "live",
    "save",
    "reopen",
    "screenshot",
    "native",
]; // fixed: the chain of Gate A
/// A chain: its name, its stages in order and its expected values.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Chain {
    /// What its lines start with (`GATE A`).
    pub name: &'static str,
    /// The option that runs it.
    pub option: &'static str,
    /// The start of its temporary folder's name.
    pub folder: &'static str,
    /// The stages, in order.
    pub stages: &'static [&'static str],
    /// The expected values, stored in the repository.
    pub expected: &'static str,
    /// The file of the expected values under the crate, where `--update` writes them.
    pub expected_file: &'static str,
}

/// The Gate A chain.
pub(crate) const GATE_A: Chain = Chain {
    name: "GATE A",
    option: "--gate-a",
    folder: "atlas-gate-a",
    stages: STAGES,
    expected: include_str!("../../tests/gate-a/expected.txt"),
    expected_file: "tests/gate-a/expected.txt",
}; // fixed: the chain of Gate A

/// What carries out the stages of a chain.
pub(crate) trait Stages {
    /// Carries out `stage`; `now` is the clock of the chain.
    fn run(
        &mut self,
        stage: &'static str,
        ctx: &mut Ctx,
        now: &mut dyn FnMut() -> Duration,
    ) -> Result<Done>;

    /// The chain ended, passed or not: what is open is closed, before its folder goes.
    fn end(&mut self, ctx: &Ctx);
}

/// The golden picture of the Studio on the result.
const GOLDEN: &[u8] = include_bytes!("../../tests/golden/gate_a_studio.png");
/// Where `--update` writes it.
const GOLDEN_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/golden/gate_a_studio.png"
);

/// What a run of the chain printed and how it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateReport {
    /// One line per stage, then the verdict (and the fix line of a failure).
    pub lines: Vec<String>,
    /// 0 passed, 1 a stage failed, 3 a stage was skipped.
    pub code: u8,
    /// The stage that failed, if any.
    pub failed: Option<&'static str>,
    /// The stages that could not run on this machine (the native stage without cargo): the
    /// chain is then not passed, with code 3 (2 is a usage error of the binary).
    pub skipped: Vec<&'static str>,
}

/// How a stage ended when it did not fail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Done {
    /// It passed; the detail of its line.
    Passed(String),
    /// It could not run here (a tool is missing); why. The chain is not passed.
    Skipped(String),
    /// The machine lacks what it needs and the chain passes without it; why.
    Without(String),
}

/// The state the stages share.
pub(crate) struct Ctx {
    /// The project folder.
    pub dir: PathBuf,
    /// The text system of the Studio picture (the test font, so the picture is the same on every
    /// machine).
    pub text: TextBridge,
    /// The `atlas` executable of the run stage, if given.
    pub runner: Option<PathBuf>,
    /// Rewrite the expected values.
    pub update: bool,
    /// The expected hashes read from the repository.
    pub expected: Vec<(String, String)>,
    /// The file they are in, under the crate.
    pub expected_file: &'static str,
    /// The option of the chain, for its errors.
    pub option: &'static str,
    /// The values this run computed, to write with `--update`.
    pub computed: Vec<(String, String)>,
    /// The cargo program of the native stage.
    pub cargo: OsString,
}

impl Ctx {
    /// `ATL-STUDIO-0005` for a stage of the chain that runs.
    pub(crate) fn error(&self, stage: &str, reason: impl Into<String>) -> AtlasError {
        gate_error(self.option, stage, reason)
    }

    pub(crate) fn expected(&self, key: &str) -> Option<&str> {
        self.expected
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Compares a computed value with the stored one (or keeps it with `--update`).
    pub(crate) fn compare(&mut self, key: &str, value: &str) -> Result<()> {
        self.computed.push((key.to_owned(), value.to_owned()));
        if self.update {
            return Ok(());
        }
        match self.expected(key) {
            Some(want) if want == value => Ok(()),
            Some(want) => Err(self.error(
                key,
                format!(
                    "{key} hash {value} differs from the stored {want} ({})",
                    self.expected_file
                ),
            )),
            None => Err(self.error(
                key,
                format!("no stored {key} hash; run with --update once and review the diff"),
            )),
        }
    }
}

/// The text system of the Gate A picture: the built-in test font, so the picture does not depend
/// on the fonts a machine has.
///
/// # Errors
/// The test font does not load (a bug of `atlas-text`).
pub fn test_text() -> Result<TextBridge> {
    let mut fonts = atlas_text::FontSystem::new();
    fonts.add_font_bytes(
        atlas_text::test_font::TestFontSpec::default().build(),
        "CC0-1.0",
    )?;
    Ok(TextBridge::new(
        fonts,
        atlas_text::TextStyle::new(&["Atlas Test"], 10.0),
    ))
}

/// SHA-256 of every file of the project folder outside `.atlas`, by relative path in order: the
/// identity of a project's content across a save and a reopen.
///
/// # Errors
/// `ATL-STUDIO-0005` when the folder cannot be read.
pub fn content_hash(dir: &Path) -> Result<String> {
    stages::content_hash(dir)
}

/// `ATL-STUDIO-0005` for a stage of the Gate A chain.
#[must_use]
pub fn stage_error(stage: &str, reason: impl Into<String>) -> AtlasError {
    gate_error(GATE_A.option, stage, reason)
}

/// `ATL-STUDIO-0005` for a stage of the chain the option `gate` runs; its fix names that option.
fn gate_error(gate: &str, stage: &str, reason: impl Into<String>) -> AtlasError {
    let mut error = err!(GATE_STAGE, stage = stage, reason = reason.into()).to_diagnostic();
    error.hints = vec![format!(
        "Run `atlas-studio {gate} --keep <folder>` to keep the project of the failed run and repeat the stage by hand."
    )];
    AtlasError::Coded(Box::new(error))
}

fn parse_expected(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect()
}

/// The folder the chain works in, and whether it is removed at the end.
fn workspace(options: &GateOptions, chain: &Chain) -> Result<(PathBuf, bool)> {
    let first = chain.stages.first().copied().unwrap_or_default();
    let refused = |reason| gate_error(chain.option, first, reason);
    if let Some(dir) = &options.keep {
        if dir.exists() {
            return Err(refused(format!(
                "{} already exists; --keep needs a new folder",
                dir.display()
            )));
        }
        // The stages run `atlas` from the project's folder, where a relative path is another place.
        let dir = std::path::absolute(dir)
            .map_err(|e| refused(format!("{}: {}", dir.display(), e.kind())))?;
        return Ok((dir, false));
    }
    let dir = std::env::temp_dir().join(format!("{}-{}", chain.folder, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Ok((dir, true))
}

fn verdict_lines(error: &AtlasError) -> Vec<String> {
    let d = error.to_diagnostic();
    let mut lines = vec![format!("  error: {error}")];
    if let Some(fix) = d.hints.first() {
        lines.push(format!("  fix: {fix}"));
    }
    lines
}

/// What a release says instead of running the chain, as a usage error.
fn not_in_release(chain: &Chain) -> GateReport {
    GateReport {
        lines: vec![format!(
            "{}: a release has none; run it from the engine source",
            chain.name
        )],
        code: 2,
        failed: None,
        skipped: Vec::new(),
    }
}

/// Runs the chain. `now` is the clock of the stage times (the binary's monotonic clock);
/// `fail_at` injects a failure into one stage (the tests).
#[must_use]
pub fn run(
    options: &GateOptions,
    text: TextBridge,
    now: &mut dyn FnMut() -> Duration,
    fail_at: Option<&str>,
) -> GateReport {
    // A constant: the chain, its pictures and the paths of the source are left out of a release.
    if RELEASE {
        return not_in_release(&GATE_A);
    }
    let mut stages = stages::StagesA::default();
    drive(&GATE_A, options, text, now, fail_at, &mut stages)
}

/// Runs the `stages` of `chain` in a folder of their own until one fails.
pub(crate) fn drive(
    chain: &Chain,
    options: &GateOptions,
    text: TextBridge,
    now: &mut dyn FnMut() -> Duration,
    fail_at: Option<&str>,
    stages: &mut dyn Stages,
) -> GateReport {
    let name = chain.name;
    let first = chain.stages.first().copied().unwrap_or_default();
    let last = chain.stages.last().copied().unwrap_or_default();
    let mut lines = Vec::new();
    let (base, temporary) = match workspace(options, chain) {
        Ok(w) => w,
        Err(e) => {
            lines.push(format!("FAIL {first}: {e}"));
            lines.push(format!("{name}: FAILED at {first}"));
            return GateReport {
                lines,
                code: 1,
                failed: Some(first),
                skipped: Vec::new(),
            };
        }
    };
    let mut ctx = Ctx {
        dir: base.join("gate"),
        text,
        runner: options.runner.clone(),
        update: options.update,
        expected: parse_expected(chain.expected),
        expected_file: chain.expected_file,
        option: chain.option,
        computed: Vec::new(),
        cargo: options
            .cargo
            .clone()
            .unwrap_or_else(|| OsString::from("cargo")),
    };
    let mut failed = None;
    let mut skipped = Vec::new();
    let mut without = Vec::new();
    let started = now();
    for &stage in chain.stages {
        let before = now();
        let result = if fail_at == Some(stage) {
            Err(ctx.error(stage, "failure injected by the test"))
        } else {
            stages.run(stage, &mut ctx, now)
        };
        let ms = now().saturating_sub(before).as_millis();
        match result {
            Ok(Done::Passed(detail)) => {
                lines.push(format!("ok   {stage:<10} {ms:>6} ms  {detail}"));
            }
            Ok(Done::Without(why)) => {
                lines.push(format!("SKIP {stage:<10} {ms:>6} ms  {why}"));
                without.push(format!("; {stage} skipped: {why}"));
            }
            Ok(Done::Skipped(why)) => {
                lines.push(format!("SKIP {stage:<10} {ms:>6} ms  {why}"));
                skipped.push(stage);
            }
            Err(e) => {
                lines.push(format!("FAIL {stage:<10} {ms:>6} ms"));
                lines.extend(verdict_lines(&e));
                failed = Some(stage);
                break;
            }
        }
    }
    stages.end(&ctx);
    if failed.is_none() && ctx.update {
        if let Err(e) = write_expected(&ctx) {
            lines.extend(verdict_lines(&e));
            failed = Some(last);
        }
    }
    let total = now().saturating_sub(started).as_millis();
    if temporary {
        let _ = std::fs::remove_dir_all(&base);
    }
    let code = match (failed, skipped.is_empty()) {
        (Some(stage), _) => {
            lines.push(format!("{name}: FAILED at {stage}"));
            1
        }
        (None, true) => {
            lines.push(format!("{name}: PASSED ({total} ms){}", without.concat()));
            0
        }
        (None, false) => {
            lines.push(format!(
                "{name}: NOT PASSED: {} skipped ({total} ms)",
                skipped.join(", ")
            ));
            3
        }
    };
    GateReport {
        lines,
        code,
        failed,
        skipped,
    }
}

fn write_expected(ctx: &Ctx) -> Result<()> {
    let mut text = String::new();
    for (k, v) in &ctx.computed {
        let _ = writeln!(text, "{k} {v}");
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(ctx.expected_file);
    atlas_core::fs::write_atomically(&path, text.as_bytes())
        .map_err(|e| ctx.error("update", format!("cannot write {}: {e}", path.display())))
}
