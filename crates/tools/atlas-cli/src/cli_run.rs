//! `atlas run` from the command line: a project with its own crate is built and run by cargo, a
//! data project runs here headless, in a window or into the Studio's view (split from `cli.rs`
//! when the command line passed 800 lines, package export-clean).

use std::io::Write;
use std::path::Path;

use atlas_core::{err, AtlasError};
use atlas_runtime::capture::{CaptureArgs, Shot};
use atlas_runtime::{Project, ProjectRun};
use atlas_test::{Scenario, SCENARIO_SUFFIX};

use crate::cli::{execute, parse_args, refused, Command, Outcome};
use crate::errors::USAGE;
use crate::export::process_cache_base;
use crate::native::{is_native, run_native_with, NativeRun, RunOptions};
use crate::run::{
    load, load_cached, native_view, open_view, run_loaded_noticed, run_loaded_view,
    window_available, Control, RunArgs, ViewTarget, WINDOW,
};

/// Ticks of `atlas run` without `--frames`.
pub const DEFAULT_FRAMES: u64 = 60; // fixed: one simulated second at the runner's 60 Hz

/// `options` with its files relative to `cwd` (a native run starts cargo in the project folder).
pub(crate) fn resolved(options: RunOptions, cwd: &Path) -> RunOptions {
    RunOptions {
        record: options.record.map(|f| cwd.join(f)),
        replay: options.replay.map(|f| cwd.join(f)),
        captures: CaptureArgs {
            shots: options
                .captures
                .shots
                .into_iter()
                .map(|s| Shot {
                    file: cwd.join(s.file),
                    ..s
                })
                .collect(),
            ..options.captures
        },
        ..options
    }
}

/// Refuses what a project's own binary does not take: the Studio's view, and a scenario as the
/// input of the run.
fn native_takes(options: &RunOptions, view: Option<&ViewTarget>) -> atlas_core::Result<()> {
    if view.is_some() {
        return Err(native_view());
    }
    if options.replay.as_deref().is_some_and(is_scenario) {
        return Err(err!(
            USAGE,
            reason = "`--replay` of a scenario runs data projects; a project with its own crate runs its scenarios with `atlas test`"
        ));
    }
    Ok(())
}

/// Whether `file` is named as a scenario.
fn is_scenario(file: &Path) -> bool {
    file.file_name()
        .is_some_and(|n| n.to_string_lossy().ends_with(SCENARIO_SUFFIX))
}

/// Gives `run` the input in the file `path`: a recording, with the save slots it kept beside it,
/// or the scripted input of a scenario.
///
/// # Errors
/// `ATL-PROJECT-0005` for a file that does not read; the errors of the recording or the scenario.
pub(crate) fn replay(run: &mut ProjectRun, path: &Path) -> atlas_core::Result<()> {
    if is_scenario(path) {
        let at = run.values();
        run.replay(&scenario(path)?.recording_at(at.seed, at.rate_hz)?)
    } else {
        run.replay_file(path)
    }
}

/// The seed and the rate the input in the file `path` asks its run for (`Project::run_at`, before
/// the load): both of a recording, those a scenario names.
///
/// # Errors
/// As [`replay`], for a file that does not read.
pub(crate) fn asked_at(path: &Path) -> atlas_core::Result<(Option<u64>, Option<u32>)> {
    if is_scenario(path) {
        let scenario = scenario(path)?;
        return Ok((scenario.seed, scenario.rate_hz));
    }
    let (seed, rate_hz) = atlas_runtime::recorded_values(path)?;
    Ok((Some(seed), Some(rate_hz)))
}

/// The scenario in the file `path`.
fn scenario(path: &Path) -> atlas_core::Result<Scenario> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        err!(
            atlas_project::errors::PROJECT_IO,
            action = "read",
            path = path.display(),
            reason = e
        )
    })?;
    Scenario::from_atl(&path.to_string_lossy().replace('\\', "/"), &text)
}

/// `atlas run` through [`execute`]: a project with a crate is built and run by cargo (with
/// `--control` its binary reads standard input itself); a data project runs here for `frames`
/// ticks, and `--control` is refused (the binary's control loop reads standard input).
pub(crate) fn run_headless(
    dir: &Path,
    (frames, control, places): (Option<u64>, bool, bool),
    options: &RunOptions,
    view: Option<&ViewTarget>,
) -> Outcome {
    if is_native(dir) {
        if let Err(error) = native_takes(options, view) {
            return refused(&error);
        }
        return run_native_with(
            dir,
            &NativeRun {
                frames,
                places,
                control,
                ..NativeRun::default()
            },
            options,
        );
    }
    if control {
        return refused(&err!(
            USAGE,
            reason = "`atlas run --control` reads control lines on standard input; run it from the atlas binary"
        ));
    }
    data_run_with(dir, frames, places, options, view, WINDOW)
}

/// The arguments of a data run of `dir` (`atlas run` has no `--stats`).
fn data_args(
    dir: &Path,
    frames: Option<u64>,
    control: bool,
    places: bool,
    options: &RunOptions,
) -> RunArgs {
    RunArgs {
        folder: dir.to_path_buf(),
        frames,
        control,
        places,
        stats: false,
        window: options.window,
        record: options.record.clone(),
        replay: options.replay.clone(),
        record_pipelines: options.record_pipelines,
        camera_at: options.camera_at,
        log: None,
        captures: options.captures.clone(),
    }
}

/// Loads the data project of `args` and runs it through `atlas_runtime::run_loaded` (`poll` and
/// `wait` pace a controlled run), or with `view` sends its frames to the Studio's view (connected
/// before the load: a refused view runs nothing). A failure is its exit code (2 refused before
/// the load: a window or view this build cannot draw; 1 the view refused the run or the project
/// cannot run) and its error. A crash or fatal
/// error of the run ends `out` with `atlas run: report <folder>`; a hang report is printed on
/// standard error as soon as the watchdog writes it, since the main thread may be stuck.
fn data_run_args(
    args: &RunArgs,
    view: Option<&ViewTarget>,
    built_with_window: bool,
    poll: &mut dyn FnMut() -> Option<Control>,
    wait: &mut dyn FnMut(bool),
    out: &mut dyn FnMut(String),
) -> std::result::Result<(), (u8, AtlasError)> {
    if args.window {
        window_available(built_with_window).map_err(|e| (2, e))?;
    }
    let channel = open_view(view, built_with_window)?;
    // Without a folder for the cache the sounds are cooked at each load.
    let (seed, rate_hz) = match &args.replay {
        Some(input) => asked_at(input).map_err(|e| (1, e))?,
        None => (None, None),
    };
    // A window or view opens while the models of the scene load (BL-2); a headless run loads in
    // place, so its pictures never depend on timing.
    let shown = args.window || channel.is_some();
    let setup = |project: &mut Project| {
        project.run_at(seed, rate_hz);
        if shown {
            project.load_in_background();
        }
    };
    let loaded = match process_cache_base() {
        Ok(base) => load_cached(&args.folder, &base, setup),
        Err(_) => load(&args.folder, setup),
    };
    let mut runner = loaded.map_err(|e| (1, e))?;
    // A scenario becomes the recording the run replays.
    let mut args = args.clone();
    if let Some(scenario) = args.replay.take_if(|f| is_scenario(f)) {
        replay(&mut runner, &scenario).map_err(|e| (1, e))?;
    }
    let args = &args;
    let notice = Box::new(|folder: &Path| {
        eprintln!("atlas run: hang report {}", folder.display()); // api-style: allow(print) the main thread may be stuck, so the watchdog prints the hang report itself
    });
    match channel {
        Some(channel) => run_loaded_view(runner, args, channel, poll, out, notice),
        None => run_loaded_noticed(runner, args, poll, wait, out, notice),
    }
    .map_err(|e| (1, e))
}

/// A data project run here: `frames` ticks headless (or frames in a window, which needs
/// `built_with_window`), with the recording options.
#[cfg(test)]
pub(crate) fn data_run(
    dir: &Path,
    frames: Option<u64>,
    places: bool,
    options: &RunOptions,
    built_with_window: bool,
) -> Outcome {
    data_run_with(dir, frames, places, options, None, built_with_window)
}

/// [`data_run`], its frames sent to the Studio's `view` when given.
fn data_run_with(
    dir: &Path,
    frames: Option<u64>,
    places: bool,
    options: &RunOptions,
    view: Option<&ViewTarget>,
    built_with_window: bool,
) -> Outcome {
    let mut stdout = Vec::new();
    let args = data_args(dir, frames, false, places, options);
    let result = data_run_args(
        &args,
        view,
        built_with_window,
        &mut || None,
        &mut |_| {},
        &mut |line| stdout.push(line),
    );
    let stderr = match result {
        Ok(()) => Vec::new(),
        Err((2, error)) => return refused(&error),
        Err((_, error)) => vec![format!("error: {error}")],
    };
    Outcome {
        code: u8::from(!stderr.is_empty()),
        stdout,
        stderr,
    }
}

/// `atlas run --control`: the controlled run over the binary's control source. `poll` gives the
/// next control line without blocking, `wait` paces one tick, and every line is written to
/// `output` as it happens.
pub fn run_controlled_command<W: Write>(
    args: &[String],
    cwd: &Path,
    poll: &mut dyn FnMut() -> Option<Control>,
    wait: &mut dyn FnMut(bool),
    mut output: W,
) -> Outcome {
    let (folder, frames, places, options, view) = match parse_args(args) {
        Ok(Command::RunProject {
            folder,
            frames,
            control: true,
            places,
            options,
            view,
        }) => (folder, frames, places, resolved(options, cwd), view),
        Ok(_) => return execute(args, cwd),
        Err(error) => return refused(&error),
    };
    let dir = cwd.join(folder);
    if is_native(&dir) {
        if let Err(error) = native_takes(&options, view.as_ref()) {
            return refused(&error);
        }
        // The project's binary reads the control lines itself: standard input passes through.
        return run_native_with(
            &dir,
            &NativeRun {
                frames,
                places,
                control: true,
                ..NativeRun::default()
            },
            &options,
        );
    }
    let mut out = |line: String| {
        let _ = writeln!(output, "{line}");
        let _ = output.flush();
    };
    let args = data_args(&dir, frames, true, places, &options);
    match data_run_args(&args, view.as_ref(), WINDOW, poll, wait, &mut out) {
        Ok(()) => Outcome {
            code: 0,
            stdout: Vec::new(),
            stderr: Vec::new(),
        },
        Err((code, error)) => Outcome {
            code,
            stdout: Vec::new(),
            stderr: vec![format!("error: {error}")],
        },
    }
}
