//! `atlas run` on a project with its own crate: when the project folder holds a `Cargo.toml`,
//! the run is `cargo run --release -- <folder> [options]` in that folder, with the developer's own
//! Rust toolchain ([ADR 0041](../../../../docs/adr/0041-project-systems-scripts-and-native-crates.md),
//! amendment of 2026-11-28). The engine ships no compiler and installs nothing; when no cargo is
//! found the run stops with `ATL-RUN-0006`, which names the command to type.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use atlas_core::err;

use crate::cli::{refused, Outcome};
use crate::errors::NO_CARGO;

/// The file that makes a project folder a crate.
pub const CARGO_TOML: &str = "Cargo.toml"; // fixed: cargo's manifest name

/// Whether the project in `dir` has its own crate.
#[must_use]
pub fn is_native(dir: &Path) -> bool {
    dir.join(CARGO_TOML).is_file()
}

/// How a native run is started.
#[derive(Clone, Debug)]
pub struct NativeRun {
    /// The cargo program (`cargo`, found on the `PATH`).
    pub cargo: OsString,
    /// Collect the output into the outcome (tests) instead of passing the terminal through.
    pub capture: bool,
    /// `--frames N`.
    pub frames: Option<u64>,
    /// `--places`.
    pub places: bool,
    /// `--control`.
    pub control: bool,
    /// Extra environment for cargo (a test's target folder).
    pub env: Vec<(OsString, OsString)>,
}

impl Default for NativeRun {
    fn default() -> Self {
        Self {
            cargo: OsString::from("cargo"),
            capture: false,
            frames: None,
            places: false,
            control: false,
            env: Vec::new(),
        }
    }
}

/// The options of `atlas run` beyond the ticks: the window and the recording files, passed on
/// as they are to a project's binary (`run_main` reads them) or run here for a data project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunOptions {
    /// `--window`: show the scene in a window.
    pub window: bool,
    /// `--record <file>`: write the recording of the run's input to the file.
    pub record: Option<PathBuf>,
    /// `--replay <file>`: give the ticks the input of the recording in the file.
    pub replay: Option<PathBuf>,
    /// `--record-pipelines`: add the shader variants of the run to `shaders/warm-up.txt`.
    pub record_pipelines: bool,
    /// `--camera-at <eye> <target>`: Play from here, the scene's first camera placed there.
    pub camera_at: Option<atlas_runtime::camera::CameraAt>,
    /// `--capture <tick>:<file.png>` with its size and adapter: the pictures of the run.
    pub captures: atlas_runtime::capture::CaptureArgs,
}

/// The program and arguments of a native run of `dir`: `cargo run --release -- <dir>
/// [--frames N] [--places] [--control] [--window] [--record-pipelines] [--record <file>] [--replay <file>]
/// [--camera-at <eye> <target>] [--capture <tick>:<file.png>]... [--capture-size <w>x<h>]
/// [--capture-adapter software|card]` (the binary takes the pictures when its `atlas-runtime` has
/// the feature `capture`).
#[must_use]
pub fn cargo_invocation(
    dir: &Path,
    run: &NativeRun,
    options: &RunOptions,
) -> (OsString, Vec<OsString>) {
    let mut args: Vec<OsString> = ["run", "--release", "--"]
        .iter()
        .map(OsString::from)
        .collect();
    args.push(dir.as_os_str().to_owned());
    if let Some(n) = run.frames {
        args.push("--frames".into());
        args.push(n.to_string().into());
    }
    let switches = [
        (run.places, "--places"),
        (run.control, "--control"),
        (options.window, "--window"),
        (options.record_pipelines, "--record-pipelines"),
    ];
    args.extend(switches.iter().filter(|s| s.0).map(|s| OsString::from(s.1)));
    for (flag, file) in [("--record", &options.record), ("--replay", &options.replay)] {
        if let Some(file) = file {
            args.push(flag.into());
            args.push(file.as_os_str().to_owned());
        }
    }
    if let Some(at) = &options.camera_at {
        args.push("--camera-at".into());
        args.extend(at.args().map(OsString::from));
    }
    args.extend(options.captures.args());
    (OsString::from("cargo"), args)
}

/// Builds and starts the project's own binary. The exit code is the binary's (1 when it has
/// none); with `capture` its lines are in the outcome, otherwise they went to the terminal.
#[must_use]
pub fn run_native(dir: &Path, run: &NativeRun) -> Outcome {
    run_native_with(dir, run, &RunOptions::default())
}

/// [`run_native`] with the window and recording options of `atlas run`.
#[must_use]
pub fn run_native_with(dir: &Path, run: &NativeRun, options: &RunOptions) -> Outcome {
    let (_, args) = cargo_invocation(dir, run, options);
    let mut command = Command::new(&run.cargo);
    command.args(&args).current_dir(dir);
    for (key, value) in &run.env {
        command.env(key, value);
    }
    let typed = format!(
        "cargo {}",
        args.iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    );
    let missing = |error: &std::io::Error| {
        refused(&err!(
            NO_CARGO,
            cargo = run.cargo.to_string_lossy(),
            reason = error.kind(),
            command = typed,
            folder = dir.display()
        ))
    };
    let code = |status: std::process::ExitStatus| {
        status
            .code()
            .and_then(|c| u8::try_from(c).ok())
            .unwrap_or(1)
    };
    if run.capture {
        match command.stdin(Stdio::null()).output() {
            Ok(output) => Outcome {
                code: code(output.status),
                stdout: String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .map(str::to_owned)
                    .collect(),
                stderr: String::from_utf8_lossy(&output.stderr)
                    .lines()
                    .map(str::to_owned)
                    .collect(),
            },
            Err(error) => missing(&error),
        }
    } else {
        match command.status() {
            Ok(status) => Outcome {
                code: code(status),
                stdout: Vec::new(),
                stderr: Vec::new(),
            },
            Err(error) => missing(&error),
        }
    }
}
