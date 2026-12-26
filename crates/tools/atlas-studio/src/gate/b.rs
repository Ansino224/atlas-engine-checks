//! The Gate B chain (`atlas-studio --gate-b`, proof step 5 of Gate B in the
//! [proof ladder](../../../../../docs/design/strategy/proof-ladder-and-reference-projects.md)): the
//! whole road of a game over a copy of `samples/third-person`, with no window.
//!
//! 1. `check`: the copy, and `atlas check`.
//! 2. `scenarios`: `atlas test`, every scenario file the sample has.
//! 3. `reload`: Play; a script and a texture changed on disk act in the running game (`b_play`).
//! 4. `error`: a script's runtime error in the console with its file and line; stop, fix, restart.
//! 5. `export`: `atlas export`, only the files of a clean product, and the result hash of the
//!    exported game played with no window, compared with the stored one.
//! 6. `figures`: tick and frame times and peak memory (`b_figures`), told and never judged.

use std::path::{Path, PathBuf};
use std::time::Duration;

use atlas_cli::export::{
    allowed_files, clean_project, export_project_checked, process_cache_base, Engine,
    ExportOptions, RUNNER_FILE,
};
use atlas_cli::DEFAULT_FRAMES;
use atlas_core::{AtlasError, Result};
use atlas_platform::Dialogs;
use atlas_project::Preset;
use atlas_runtime::RunnerEnv;
use atlas_ui_text::TextBridge;

use super::b_play::PlayStages;
use super::native::engine_root;
use super::stages::{cli, content_hash};
use super::{b_figures, drive, gate_error, not_in_release, Chain, Ctx, Done, GateReport, Stages};
use crate::cli::GateOptions;
use crate::shell::RELEASE;

/// The stages, in order.
pub(super) const STAGES: &[&str] = &["check", "scenarios", "reload", "error", "export", "figures"]; // fixed: the six steps of the design
/// The Gate B chain.
pub(super) const GATE_B: Chain = Chain {
    name: "GATE B",
    option: "--gate-b",
    folder: "atlas-gate-b",
    stages: STAGES,
    expected: include_str!("../../tests/gate-b/expected.txt"),
    expected_file: "tests/gate-b/expected.txt",
}; // fixed: the chain of Gate B
/// How the name of a scenario file ends.
const SCENARIO: &str = ".scenario.atl"; // fixed: what `atlas test` runs

/// Runs the Gate B chain; the arguments are those of [`super::run`].
#[must_use]
pub fn run_b(
    options: &GateOptions,
    text: TextBridge,
    now: &mut dyn FnMut() -> Duration,
    fail_at: Option<&str>,
) -> GateReport {
    if RELEASE {
        return not_in_release(&GATE_B);
    }
    drive(
        &GATE_B,
        options,
        text,
        now,
        fail_at,
        &mut StagesB::default(),
    )
}

/// The stages of the chain and what they share.
#[derive(Default)]
struct StagesB {
    /// The content of the copy before anything changed it.
    content: String,
    play: PlayStages,
}

impl Stages for StagesB {
    fn run(
        &mut self,
        stage: &'static str,
        ctx: &mut Ctx,
        now: &mut dyn FnMut() -> Duration,
    ) -> Result<Done> {
        match stage {
            "check" => {
                copy(&sample(), &ctx.dir)
                    .map_err(|e| stage_error("check", format!("cannot copy the sample: {e}")))?;
                self.content = content_hash(&ctx.dir)?;
                cli(ctx, "check").map(Done::Passed)
            }
            "scenarios" => scenarios(ctx).map(Done::Passed),
            "reload" => self.play.reload(ctx, now),
            "error" => {
                let detail = self.play.error(ctx)?;
                if content_hash(&ctx.dir)? != self.content {
                    return Err(stage_error(stage, "the project is not the sample again"));
                }
                Ok(Done::Passed(detail))
            }
            "export" => export(ctx).map(Done::Passed),
            "figures" => b_figures::figures(ctx, now, self.play.memory()).map(Done::Passed),
            other => Err(stage_error(other, "no such stage")),
        }
    }

    fn end(&mut self, ctx: &Ctx) {
        self.play = PlayStages::default();
        forget_caches(ctx);
    }
}

/// Removes what the runs of the chain cooked in the caches of this machine: they go by the folder
/// of the project, which goes.
pub(super) fn forget_caches(ctx: &Ctx) {
    if let Ok(base) = process_cache_base() {
        for dir in [ctx.dir.clone(), ctx.dir.join(".atlas/play")] {
            let _ = clean_project(&dir, &base);
        }
    }
}

/// `ATL-STUDIO-0005` for a stage of this chain.
pub(super) fn stage_error(stage: &str, reason: impl Into<String>) -> AtlasError {
    gate_error(GATE_B.option, stage, reason)
}

/// The sample the chain copies.
pub(super) fn sample() -> PathBuf {
    engine_root().join("samples/third-person")
}

/// Copies a folder without its state folder (`.atlas`).
pub(super) fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_name() == ".atlas" {
            continue;
        }
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// How many files under `dir` are named as `wanted`.
fn count(dir: &Path, wanted: &str) -> std::io::Result<usize> {
    let mut found = 0;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        found += if entry.file_type()?.is_dir() {
            count(&entry.path(), wanted)?
        } else {
            usize::from(entry.file_name().to_string_lossy().ends_with(wanted))
        };
    }
    Ok(found)
}

/// Runs every scenario of the project; as many cases as scenario files must have passed.
pub(super) fn scenarios(ctx: &Ctx) -> Result<String> {
    let files = count(&ctx.dir.join("tests"), SCENARIO)
        .map_err(|e| stage_error("scenarios", format!("cannot read `tests`: {e}")))?;
    if files == 0 {
        return Err(stage_error("scenarios", "the sample has no scenario"));
    }
    let said = cli(ctx, "test").map_err(|e| stage_error("scenarios", e.to_string()))?;
    if !said.ends_with(&format!(", {files} passed")) {
        return Err(stage_error(
            "scenarios",
            format!("{files} scenario files, but {said}"),
        ));
    }
    Ok(format!("{files} scenarios, {said}"))
}

/// Refuses a folder that holds anything but the files `allowed`, each of them.
pub(super) fn clean(out: &Path, allowed: &[String]) -> Result<()> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(out)
        .map_err(|e| stage_error("export", format!("{}: {}", out.display(), e.kind())))?
        .flatten()
    {
        found.push(entry.file_name().to_string_lossy().into_owned());
    }
    found.sort();
    if found == allowed {
        return Ok(());
    }
    Err(stage_error(
        "export",
        format!("the export holds {found:?}, a clean one {allowed:?}"),
    ))
}

/// Exports the project and plays the exported game with no window from an empty folder.
fn export(ctx: &mut Ctx) -> Result<String> {
    let base = ctx.dir.with_file_name("export");
    let out = base.join("game");
    let stand_in = base.join("engine").join(RUNNER_FILE);
    let runner = if let Some(atlas) = &ctx.runner {
        atlas.with_file_name(format!("atlas-runner{}", std::env::consts::EXE_SUFFIX))
    } else {
        // Without programs the pack is what is played; the executable beside it is a stand-in.
        std::fs::create_dir_all(base.join("engine"))
            .and_then(|()| std::fs::write(&stand_in, super::in_process::stand_in()))
            .map_err(|e| stage_error("export", e.to_string()))?;
        stand_in
    };
    let preset = Preset {
        out: Some(out.to_string_lossy().into_owned()),
        ..Preset::default()
    };
    let options = ExportOptions {
        strict: true,
        verify: ctx.runner.is_some(),
    };
    let engine = Engine::new(runner, base.join("cache"));
    let report = export_project_checked(&ctx.dir, &preset, &engine, &options)
        .map_err(|e| stage_error("export", e.to_string()))?;
    let name = report
        .files
        .iter()
        .find_map(|(f, _)| f.strip_suffix(".atlaspack"))
        .ok_or_else(|| stage_error("export", "the export has no pack"))?;
    clean(&out, &allowed_files(name, false))?;
    let (hash, how) = match &report.verified {
        Some(played) => (
            played.result.clone(),
            "the exported program, the same as the project",
        ),
        None => (
            play_pack(&out.join(format!("{name}.atlaspack")), &base)?,
            "the pack in process",
        ),
    };
    ctx.compare("export", &hash)?;
    let bytes: u64 = report.files.iter().map(|(_, size)| size).sum();
    Ok(format!(
        "{} files, {bytes} bytes; {DEFAULT_FRAMES} ticks headless ({how}), result {hash}",
        report.files.len()
    ))
}

/// The result hash of the pack `file` played here by the runner library.
fn play_pack(file: &Path, base: &Path) -> Result<String> {
    let user = base.join("user");
    std::fs::create_dir_all(&user).map_err(|e| stage_error("export", e.to_string()))?;
    let args = [
        "--pack".to_owned(),
        file.to_string_lossy().into_owned(),
        "--headless".to_owned(),
        "--frames".to_owned(),
        DEFAULT_FRAMES.to_string(),
        "--result".to_owned(),
    ];
    let env = RunnerEnv {
        exe: file.with_extension("exe"),
        user_base: Ok(user),
    };
    let mut lines = Vec::new();
    let mut out = |line| lines.push(line);
    let code = atlas_runtime::run_runner(&args, &env, &mut Dialogs::default(), |_| {}, &mut out);
    lines
        .iter()
        .rev()
        .filter(|_| code == 0)
        .find_map(|l| l.split_once(" result "))
        .map(|(_, hash)| hash.trim().to_owned())
        .ok_or_else(|| stage_error("export", format!("exit {code}: {}", lines.join(" | "))))
}
