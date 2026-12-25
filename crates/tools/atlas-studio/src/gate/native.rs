//! The native stage of the Gate A chain: a project from `atlas new --template native` next to the
//! data project, run by `atlas run` (which builds the project crate with the machine's cargo) for
//! [`NATIVE_FRAMES`] ticks, and the template's system must have moved its entity. With no cargo
//! the stage is skipped with its reason, and the chain is not passed.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use atlas_cli::native::{run_native, NativeRun};
use atlas_core::Result;

use super::{stage_error, Ctx, Done, NATIVE_FRAMES};

/// The entity of the native template and where its system puts it after [`NATIVE_FRAMES`] ticks
/// (millimetre text of `--places`).
const MOVED: &str = "atlas run: place ent_mover1 0.5 0 0"; // fixed: the template scene and its one metre per second
/// The cargo target folder of the native template builds, under the engine's `target/`: shared
/// with the `atlas-cli` test of the template, so the engine crates are built once.
const TARGET: &str = "native-template-test"; // fixed: the folder the atlas-cli template test builds into
/// Lines of a failed run kept in the stage error.
const TAIL: usize = 20; // fixed: enough for cargo's error and its summary

/// Whether `cargo` starts and answers `--version`.
#[must_use]
pub(crate) fn cargo_runs(cargo: &OsStr) -> bool {
    crate::child::command(cargo)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// The engine source this Studio was built from (the template's crate uses it by path).
pub(super) fn engine_root() -> PathBuf {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    // crates/tools/atlas-studio: the engine root is three folders up.
    crate_dir
        .ancestors()
        .nth(3)
        .map_or_else(|| crate_dir.join("../../.."), Path::to_path_buf)
}

fn lines_of(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(str::to_owned)
        .collect()
}

pub(super) fn native(ctx: &Ctx) -> Result<Done> {
    if !cargo_runs(&ctx.cargo) {
        return Ok(Done::Skipped(format!(
            "`{} --version` does not run on this machine, so the native project is not built and the run criterion is not checked",
            ctx.cargo.to_string_lossy()
        )));
    }
    let parent = ctx.dir.parent().unwrap_or(&ctx.dir);
    let engine = engine_root();
    let made = atlas_cli::execute(
        &[
            "new".to_owned(),
            "native".to_owned(),
            "--template".to_owned(),
            "native".to_owned(),
            "--engine".to_owned(),
            engine.to_string_lossy().into_owned(),
        ],
        parent,
    );
    if made.code != 0 {
        return Err(stage_error("native", made.stderr.join(" ")));
    }
    let dir = parent.join("native");
    let target = engine.join("target").join(TARGET);
    let env = [
        ("CARGO_TARGET_DIR", target.into_os_string()),
        ("CARGO_NET_OFFLINE", "true".into()),
    ];
    let frames = NATIVE_FRAMES.to_string();
    let (code, mut out, how) = if let Some(exe) = &ctx.runner {
        let mut command = crate::child::command(exe);
        command
            .arg("run")
            .arg(&dir)
            .args(["--frames", &frames, "--places"])
            .stdin(std::process::Stdio::null());
        for (key, value) in &env {
            command.env(key, value);
        }
        let output = command
            .output()
            .map_err(|e| stage_error("native", format!("{}: {}", exe.display(), e.kind())))?;
        let mut lines = lines_of(&output.stdout);
        lines.extend(lines_of(&output.stderr));
        (output.status.code(), lines, "child process")
    } else {
        let run = run_native(
            &dir,
            &NativeRun {
                cargo: ctx.cargo.clone(),
                capture: true,
                frames: Some(NATIVE_FRAMES),
                places: true,
                control: false,
                env: env.iter().map(|(k, v)| ((*k).into(), v.clone())).collect(),
            },
        );
        let mut lines = run.stdout;
        lines.extend(run.stderr);
        (Some(i32::from(run.code)), lines, "in process")
    };
    let started = out
        .iter()
        .find(|l| l.starts_with("atlas run: started "))
        .cloned();
    let moved = out.iter().any(|l| l == MOVED);
    match (code, started) {
        (Some(0), Some(started)) if moved => Ok(Done::Passed(format!(
            "atlas new --template native, cargo build and {NATIVE_FRAMES} ticks ({how}); {}; {}",
            started.rsplit(": ").next().unwrap_or(&started),
            MOVED.trim_start_matches("atlas run: ")
        ))),
        _ => {
            let keep = out.len().saturating_sub(TAIL);
            out.drain(..keep);
            Err(stage_error(
                "native",
                format!(
                    "exit {code:?}, expected `{MOVED}`; last lines: {}",
                    out.join(" | ")
                ),
            ))
        }
    }
}
