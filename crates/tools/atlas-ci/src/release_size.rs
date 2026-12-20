//! The release size of the minimal runner (target T-49a: a minimal export under 5 MB compressed; audit
//! 2026-11-28 O15, measurement 6). The minimal runner is the runner of an export, `atlas-runner`,
//! that plays a pack in a window and has no optional system (TG-10; until then it was the example
//! `project_run` of `atlas-runtime`, which also imports source files), in the shipped `release`
//! profile (fat LTO, stripped) with the C runtime linked in.
//! The release runner an export ships (`atlas-runner`, every feature, the build settings of
//! `atlas_cli::shipped`) is built, measured and checked in the same step (EXP-A).
//! The step prints one row each, and fails when the minimal runner is not under the target in the
//! zip of an export (L-runner-07).
//!
//! A T3 step: the fat-LTO build of the runner takes minutes, so it stays out of T1 (every
//! package) and T2 (every merge), next to the other release builds of the phase close.
//!
//! `atlas-ci release-size [--crates N]` builds both with the linker's map and prints what each
//! crate takes ([`crate::link_map`]): what to read when a row grew.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::console::say;
use crate::exec::{built_program, Cmd, Runner};
use crate::link_map;
use crate::plan::Ctx;
use crate::repo::Repo;
use crate::report::Report;

/// The name of the step.
pub const RELEASE_SIZE_STEP: &str = "release size of the runners"; // fixed: the step name
/// The features of the minimal runner: a window, no optional system.
pub const RUNNER_FEATURES: &str = "window"; // fixed: the features of atlas-runner a game cannot leave out
/// The target the runners are built for.
const TARGET: &str = "x86_64-pc-windows-msvc"; // fixed: the host of atlas_cli::shipped
/// The compiler flag of a shipped program that changes its size: the C runtime is linked in.
const STATIC_RUNTIME: &str =
    "target.x86_64-pc-windows-msvc.rustflags=[\"-Ctarget-feature=+crt-static\"]"; // fixed: the flag of atlas_cli::shipped
/// The crates a table shows.
const SHOWN: usize = 25; // fixed: the rows of a report a person reads
/// The runner an export ships.
const SHIPPED: &str = "atlas-runner"; // fixed: the binary of the prebuilt runner
/// T-49a: a minimal export under 5 MB (decimal megabytes) as the compressed archive.
const TARGET_BYTES: u64 = 5_000_000; // fixed: target T-49a of docs/limitations/targets.md
/// Bytes per megabyte in the row.
const MB: f64 = 1_000_000.0; // fixed: decimal megabytes, as T-49a counts them

/// The release build of `atlas-runner` into `target_dir`: the minimal one, or with every feature;
/// its linker map goes to `map`.
pub fn runner_command(target_dir: &Path, minimal: bool, map: Option<&Path>) -> Cmd {
    let mut args = vec![
        "rustc".to_owned(),
        "--locked".to_owned(),
        "--release".to_owned(),
        "-p".to_owned(),
        SHIPPED.to_owned(),
        "--target".to_owned(),
        TARGET.to_owned(),
        "--config".to_owned(),
        STATIC_RUNTIME.to_owned(),
        "--target-dir".to_owned(),
        target_dir.to_string_lossy().into_owned(),
    ];
    if minimal {
        let features = ["--no-default-features", "--features", RUNNER_FEATURES];
        args.extend(features.map(str::to_owned));
    }
    if let Some(map) = map {
        args.push("--".to_owned());
        args.push(format!("-Clink-arg=/MAP:{}", map.display()));
    }
    let label = if minimal {
        "build the minimal runner"
    } else {
        "build the runner with every feature"
    };
    Cmd::cargo(label, &[]).with_args(&args)
}

/// Where [`runner_command`] puts the runner.
pub fn runner_path(target_dir: &Path) -> PathBuf {
    built_program(&target_dir.join(TARGET), "release", SHIPPED)
}

/// The folder of the minimal runner's build in the target folder `target`: its own, because the
/// two runners have one name.
pub fn minimal_folder(target: &Path) -> PathBuf {
    target.join("minimal-runner")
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

/// The size of a runner in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    /// The executable.
    pub bytes: u64,
    /// The executable in the zip of an export.
    pub compressed: u64,
}

impl std::fmt::Display for Size {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (bytes, compressed) = (self.bytes, self.compressed);
        write!(
            f,
            "{:.2} MB ({bytes} bytes), {:.2} MB ({compressed} bytes) in a zip",
            bytes as f64 / MB,
            compressed as f64 / MB
        )
    }
}

/// The report row for a shipped runner.
pub fn shipped_row(size: Size) -> String {
    format!("release size of the shipped runner ({SHIPPED}, every feature): {size}")
}

/// The report row for a minimal runner.
pub fn size_row(size: Size) -> String {
    let state = if check_target(size).is_ok() {
        "met"
    } else {
        "missed"
    };
    format!(
        "release size of the minimal runner ({SHIPPED}, features {RUNNER_FEATURES}): {size}; T-49a (under 5 MB in a zip): {state}"
    )
}

/// Whether a minimal runner meets T-49a.
///
/// # Errors
/// The target and the size, when it does not.
pub fn check_target(size: Size) -> Result<(), String> {
    if size.compressed < TARGET_BYTES {
        return Ok(());
    }
    Err(format!(
        "T-49a is missed: the minimal runner is {size}, not under 5 MB ({TARGET_BYTES} bytes)"
    ))
}

/// The size of the runner at `path`.
///
/// # Errors
/// A message naming the path when it cannot be read.
pub fn measure(path: &Path) -> Result<Size, String> {
    let program =
        std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let bytes = program.len() as u64;
    Ok(Size {
        bytes,
        compressed: atlas_image::deflate::deflate(&program).len() as u64,
    })
}

/// The step: build each runner, print its row, then check the shipped one.
///
/// # Errors
/// A failed build or check, a runner the build did not write, or a missed T-49a.
pub fn release_size_step(ctx: &Ctx<'_>, out: &mut dyn Write) -> Result<(), String> {
    let target = &ctx.plan.target_dir;
    let minimal = minimal_folder(target);
    ctx.runner.run(&runner_command(&minimal, true, None))?;
    let size = measure(&runner_path(&minimal))?;
    say(out, &size_row(size));
    check_target(size)?;
    ctx.runner.run(&shipped_build_command(target))?;
    say(out, &shipped_row(measure(&shipped_path(target))?));
    ctx.runner.run(&shipped_check_command())?;
    Ok(())
}

/// The number of crates a table shows, from the arguments after `release-size`.
///
/// # Errors
/// A message for an unknown argument, or a `--crates` without its number.
pub fn parse_args(rest: &[String]) -> Result<usize, String> {
    match rest {
        [] => Ok(SHOWN),
        [option, number] if option == "--crates" => number
            .parse()
            .map_err(|_| format!("--crates needs a number, not '{number}'")),
        _ => Err("usage: atlas-ci release-size [--crates N]".to_owned()),
    }
}

/// `atlas-ci release-size`: the size of each runner and what each crate takes in it.
///
/// # Errors
/// Bad arguments, a failed build, or a runner or map the build did not write.
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let shown = parse_args(rest)?;
    let runner = Runner::new(repo);
    let folder = repo.root().join("target").join("release-size");
    let mut report = Report::new();
    for (name, minimal, row) in [
        ("minimal", true, size_row as fn(Size) -> String),
        ("shipped", false, shipped_row),
    ] {
        let target = folder.join(name);
        let map = folder.join(format!("{name}.map"));
        std::fs::create_dir_all(&folder)
            .map_err(|e| format!("cannot make {}: {e}", folder.display()))?;
        runner.run(&runner_command(&target, minimal, Some(&map)))?;
        report.note(row(measure(&runner_path(&target))?));
        let text =
            std::fs::read(&map).map_err(|e| format!("cannot read {}: {e}", map.display()))?;
        // The names of C symbols are bytes of any kind.
        let rows = link_map::by_crate(&String::from_utf8_lossy(&text));
        for line in link_map::table(&rows, shown) {
            report.note(line);
        }
    }
    Ok(report)
}
