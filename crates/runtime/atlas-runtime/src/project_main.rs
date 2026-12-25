//! The command line of a run, shared by `atlas run` and a project's own binary:
//! `<folder> [--frames N] [--control] [--places] [--stats] [--window] [--record <file>]
//! [--replay <file>] [--camera-at <eye> <target>]`, and with the feature `capture` `[--capture
//! <tick>:<file.png>]... [--capture-size <w>x<h>] [--capture-adapter software|card]`. [`run_main`] is the run as a function (the lines go to a callback, so it
//! is tested without a process), [`run_loaded`] the same over a project already loaded (the data
//! path of `atlas run`); [`project_main`] is the whole `main` of a project's binary: it reads the
//! arguments and standard input and prints.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use atlas_core::{err, AtlasError, LogTail, Result};
use atlas_profile::Capture;
use atlas_project::errors::PROJECT_IO;

use crate::camera::CameraAt;
use crate::log_route::{run_filter, LogRoute};
use crate::project::{quit_line, report_line, run_project, Project, ProjectRun, RunReport};
use crate::report::{guarded, Reports, LOG_LINES};
use crate::stats::TickStats;
use crate::watchdog::{Heartbeat, Watchdog};

/// Ticks of a run without `--frames` (and without `--control`).
pub const DEFAULT_FRAMES: u64 = 60; // fixed: one simulated second at the default rate
/// A line of progress every this many ticks of a controlled run.
const PROGRESS_EVERY: u64 = 60; // fixed: one line per simulated second at the default rate
/// The start of a line that reports a failure (a project binary prints it on standard error).
pub const ERROR_PREFIX: &str = "error: "; // fixed: the shape of a failure line
/// Events each thread may record in one tick of a run with `--stats`.
const EVENTS_PER_TICK: usize = 65_536; // fixed: far above the zones of one tick, 2.5 MiB a thread

/// Frames a second a view run draws and sends at most.
#[cfg(feature = "window")]
const VIEW_FPS: f64 = 60.0; // fixed: the Studio's view; the ticks of a run at another rate are blended like a window's

use crate::view_channel::FrameChannel;
use crate::window_loop::{read_controls, Control, SCALE_NORMAL};

/// The arguments of a run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one independent switch of the command line"
)]
pub struct RunArgs {
    /// The project folder (the current one when not given).
    pub folder: PathBuf,
    /// Ticks to run; without it a plain run does [`DEFAULT_FRAMES`] and a controlled run runs
    /// until `stop`.
    pub frames: Option<u64>,
    /// Read control lines and pace the ticks.
    pub control: bool,
    /// Print the place of every entity before the report line.
    pub places: bool,
    /// Print the tick times, the zones over the budgets of the settings and the last ticks over
    /// budget before the report line.
    pub stats: bool,
    /// Show the scene in a window (a build with the feature `window`); `--frames` ends it after
    /// that many frames, closing the window ends it too; Escape never does (it is the
    /// game's key).
    pub window: bool,
    /// Record the input of every tick and write the recording to this file at the end
    /// (`atlas_replay::Recording` as `.atl` text); a headless run only.
    pub record: Option<PathBuf>,
    /// Give every tick the input of the recording in this file instead of the live input.
    pub replay: Option<PathBuf>,
    /// `--record-pipelines`: add the shader variants the run used to the project's list
    /// ([`atlas_render::WARM_UP_FILE`]), which later runs make ready at their start.
    pub record_pipelines: bool,
    /// *Play from here*: the scene's first camera is placed here before the first tick
    /// (`--camera-at <eye> <target>`).
    pub camera_at: Option<CameraAt>,
    /// `--log <level>`: the lowest log level this run keeps, over the project's `log.level`
    /// (the categories and the mute list stay).
    pub log: Option<atlas_core::Severity>,
    /// The pictures to take (feature `capture`); a plain headless run only, which ends at the
    /// last one when `frames` is not given.
    #[cfg(feature = "capture")]
    pub captures: crate::capture::CaptureArgs,
}

/// Reads `<folder> [--frames N] [--control] [--places] [--stats] [--window] [--record <file>]
/// [--replay <file>] [--record-pipelines] [--camera-at <eye> <target>]`.
///
/// # Errors
/// `InvalidArgument` naming the bad argument.
pub fn parse_run_args(args: &[String]) -> Result<RunArgs> {
    let mut run = RunArgs {
        folder: PathBuf::from("."),
        ..RunArgs::default()
    };
    let mut folder = None;
    let mut args = args.iter().map(String::as_str);
    let bad = |reason: String| AtlasError::InvalidArgument(reason);
    while let Some(arg) = args.next() {
        match arg {
            "--control" => run.control = true,
            "--places" => run.places = true,
            "--stats" => run.stats = true,
            "--window" => run.window = true,
            "--record-pipelines" => run.record_pipelines = true,
            "--record" | "--replay" => {
                let file = match args.next() {
                    Some(file) if !file.starts_with('-') => PathBuf::from(file),
                    _ => return Err(bad(format!("`{arg}` needs a file"))),
                };
                if arg == "--record" {
                    run.record = Some(file);
                } else {
                    run.replay = Some(file);
                }
            }
            "--frames" => match args.next().and_then(|n| n.parse::<u64>().ok()) {
                Some(n) => run.frames = Some(n),
                None => return Err(bad("`--frames` needs a whole number".into())),
            },
            "--camera-at" => match (args.next(), args.next()) {
                (Some(eye), Some(target)) => run.camera_at = Some(CameraAt::parse(eye, target)?),
                _ => return Err(bad("`--camera-at` needs an eye and a target".into())),
            },
            option if option == "--log" || option.starts_with("--log=") => {
                let level = match option.strip_prefix("--log=") {
                    Some(level) => Some(level),
                    None => args.next(),
                };
                let level = level.ok_or_else(|| bad("`--log` needs a level".into()))?;
                run.log = Some(atlas_core::LogFilter::parse_level(level)?);
            }
            #[cfg(feature = "capture")]
            option if option.starts_with("--capture") => {
                if !run.captures.read(option, &mut || args.next())? {
                    return Err(bad(format!("`{option}` is not an option of a run")));
                }
            }
            option if option.starts_with('-') => {
                return Err(bad(format!("`{option}` is not an option of a run")));
            }
            path if folder.is_none() => folder = Some(PathBuf::from(path)),
            extra => return Err(bad(format!("unexpected argument `{extra}`"))),
        }
    }
    if let Some(folder) = folder {
        run.folder = folder;
    }
    #[cfg(feature = "capture")]
    run.captures
        .check(run.frames, !run.window && !run.control)?;
    Ok(run)
}

/// A place as text: millimetre precision, no trailing zeros, no negative zero.
fn number(v: f64) -> String {
    let text = format!("{v:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// The controlled run: before every tick `poll` offers the next control line (or none), `wait`
/// is called once per loop (`true` while paused), and `out` receives the lines (`started`, the
/// diagnostic lines of each tick, `paused at tick N`, `resumed at tick N`, `scale S at tick N`,
/// `tick N result H` every 60 ticks, then the report line). It ends at `limit` ticks, at `stop`,
/// or after a tick that asked to quit (`quit_game`; `quit at tick N` before the report line). A wait stands for a [`WAITS_HZ`](crate::WAITS_HZ)th of a second of the wall: it runs the
/// ticks of the run's rate due in that time, one at 60 ticks a second, times the scale `scale S`
/// sets (percent), so only the pacing changes. After
/// `pause-on-error on` a tick that logs a coded error pauses the run at its end
/// (`paused on error <code> after tick N`, [`crate::ErrorHit::line`]).
///
/// # Errors
/// A failed tick or report.
pub fn run_controlled(
    run: ProjectRun,
    limit: Option<u64>,
    poll: &mut dyn FnMut() -> Option<Control>,
    wait: &mut dyn FnMut(bool),
    out: &mut dyn FnMut(String),
) -> Result<RunReport> {
    run_with(run, limit, false, poll, wait, out)
}

/// What `--stats` keeps while a run ticks.
struct Ticker {
    stats: TickStats,
    capture: Option<Capture>,
}

/// What a run does after each tick besides its lines.
#[derive(Default)]
struct Watch {
    ticker: Option<Ticker>,
    /// The pictures to take (feature `capture`).
    #[cfg(feature = "capture")]
    shots: Option<crate::capture::Shots>,
}

impl Watch {
    fn of(run: &ProjectRun, args: &RunArgs) -> Self {
        Self {
            ticker: args.stats.then(|| Ticker::new(run)),
            #[cfg(feature = "capture")]
            shots: (!args.captures.shots.is_empty())
                .then(|| crate::capture::Shots::new(args.captures.clone())),
        }
    }

    /// The pictures of the run's tick.
    #[cfg_attr(
        not(feature = "capture"),
        expect(
            clippy::unused_self,
            clippy::unnecessary_wraps,
            reason = "only the pictures use it"
        )
    )]
    fn shoot(&mut self, run: &ProjectRun, out: &mut dyn FnMut(String)) -> Result<()> {
        #[cfg(feature = "capture")]
        if let Some(shots) = self.shots.as_mut() {
            shots.take(run, out)?;
        }
        #[cfg(not(feature = "capture"))]
        let _ = (run, out);
        Ok(())
    }
}

impl Ticker {
    fn new(run: &ProjectRun) -> Self {
        Self {
            stats: TickStats::new(run.budgets(), atlas_profile::ENABLED),
            capture: Capture::start(EVENTS_PER_TICK).ok(),
        }
    }
}

fn tick(run: &mut ProjectRun, watch: &mut Watch, out: &mut dyn FnMut(String)) -> Result<()> {
    let started = Instant::now();
    run.step()?;
    if let Some(ticker) = watch.ticker.as_mut() {
        let took = started.elapsed();
        let trace = ticker
            .capture
            .as_ref()
            .map(Capture::drain)
            .unwrap_or_default();
        ticker.stats.record(run.ticks(), took, &trace);
    }
    for line in run.diagnostic_lines()? {
        out(line);
    }
    if run.ticks().is_multiple_of(PROGRESS_EVERY) {
        let report = run.report()?;
        out(format!(
            "atlas run: tick {} result {}",
            report.ticks, report.hash
        ));
    }
    watch.shoot(run, out)
}

/// [`run_controlled`], and with `places` the place of every entity (`atlas run: place <id> x y
/// z`, millimetres) before the report line.
///
/// # Errors
/// A failed tick or report.
pub fn run_with(
    mut run: ProjectRun,
    limit: Option<u64>,
    places: bool,
    poll: &mut dyn FnMut() -> Option<Control>,
    wait: &mut dyn FnMut(bool),
    out: &mut dyn FnMut(String),
) -> Result<RunReport> {
    let watch = Watch::default();
    run_inner(&mut run, limit, places, watch, poll, wait, out)
}

/// [`run_with`], and with a ticker the lines of [`TickStats`] before the report line.
fn run_inner(
    run: &mut ProjectRun,
    limit: Option<u64>,
    places: bool,
    mut watch: Watch,
    poll: &mut dyn FnMut() -> Option<Control>,
    wait: &mut dyn FnMut(bool),
    out: &mut dyn FnMut(String),
) -> Result<RunReport> {
    out(run.started_line());
    for line in run.diagnostic_lines()? {
        out(line);
    }
    watch.shoot(run, out)?;
    let mut paused = false;
    // The time scale, and the part of a tick each wait owes, in hundredths of a WAITS_HZth: at
    // 120 ticks a second, or at 200 percent of 60, a wait runs two ticks, at 30 one every other
    // wait. The ticks themselves never change.
    let (mut scale, mut owed) = (SCALE_NORMAL, 0_u32);
    let full = u32::from(SCALE_NORMAL) * crate::WAITS_HZ;
    let rate_hz = run.values().rate_hz;
    // The run ends at its limit, or after the tick that asked to quit (GS-2b).
    let reached =
        |run: &ProjectRun| run.quit_at().is_some() || limit.is_some_and(|l| run.ticks() >= l);
    loop {
        run.beat("runtime.loop");
        if reached(run) {
            break;
        }
        match poll() {
            Some(Control::Stop) => {
                out(format!("{}{}", crate::STOPPED_AT, run.ticks()));
                break;
            }
            Some(Control::Pause) if !paused => {
                paused = true;
                out(format!("atlas run: paused at tick {}", run.ticks()));
            }
            Some(Control::Resume) if paused => {
                paused = false;
                out(format!("atlas run: resumed at tick {}", run.ticks()));
            }
            Some(Control::Step) if paused => {
                tick(run, &mut watch, out)?;
                // An error in a step leaves the run paused, with nothing more to say.
                let _ = run.errors.take();
            }
            Some(Control::Scale(next)) if next != scale => {
                scale = next;
                out(format!("atlas run: scale {scale} at tick {}", run.ticks()));
            }
            Some(Control::PauseOnError(on)) => run.errors.set(on),
            _ => {}
        }
        if !paused {
            owed += u32::from(scale) * rate_hz;
            while owed >= full && !reached(run) {
                owed -= full;
                tick(run, &mut watch, out)?;
                if let Some(hit) = run.errors.take() {
                    (paused, owed) = (true, 0);
                    out(hit.line());
                    break;
                }
            }
        }
        wait(paused);
    }
    // The end of the run is known work until the watchdog stops: its last lines, then the drop
    // of a capture's device and of the run, which a loaded machine stretched past 5 s (T2 of
    // 2026-12-11). No beat follows, so a real hang there is still reported, at the work's limit.
    run.begin_work("runtime.end");
    if let Some(tick) = run.quit_at() {
        out(quit_line(tick));
    }
    if places {
        for (id, [x, y, z]) in run.places()? {
            out(format!(
                "atlas run: place {id} {} {} {}",
                number(x),
                number(y),
                number(z)
            ));
        }
    }
    // The capture ends when the ticker goes at the end of this block.
    if let Some(ticker) = watch.ticker {
        for line in ticker.stats.lines() {
            out(line);
        }
    }
    let report = run.report()?;
    out(report_line(&report));
    Ok(report)
}

/// A run from its command line: loads the folder with `setup`, runs it (controlled with `poll`
/// and `wait` when `--control` is given, else [`DEFAULT_FRAMES`] or `--frames` ticks at full
/// speed) and gives every line to `out`; a failure is one line starting with [`ERROR_PREFIX`].
/// Returns the exit code: 0 ran, 1 the project cannot run or a tick failed, 2 bad arguments.
pub fn run_main(
    args: &[String],
    setup: impl FnOnce(&mut Project),
    poll: &mut dyn FnMut() -> Option<Control>,
    wait: &mut dyn FnMut(bool),
    out: &mut dyn FnMut(String),
) -> u8 {
    run_main_noticed(args, setup, poll, wait, out, Box::new(|_| {}))
}

/// [`run_main`] with the watchdog's `notice` (see [`run_loaded_noticed`]).
fn run_main_noticed(
    args: &[String],
    setup: impl FnOnce(&mut Project),
    poll: &mut dyn FnMut() -> Option<Control>,
    wait: &mut dyn FnMut(bool),
    out: &mut dyn FnMut(String),
    notice: Box<dyn Fn(&Path) + Send>,
) -> u8 {
    let args = match parse_run_args(args) {
        Ok(args) => args,
        Err(error) => {
            out(format!("{ERROR_PREFIX}{error}"));
            return 2;
        }
    };
    let result = recorded_at(&args)
        .and_then(|(seed, rate_hz)| {
            run_project(&args.folder, |project| {
                setup(project);
                project.run_at(seed, rate_hz);
            })
        })
        .and_then(|run| run_loaded_noticed(run, &args, poll, wait, out, notice));
    match result {
        Ok(()) => 0,
        Err(error) => {
            out(format!("{ERROR_PREFIX}{error}"));
            1
        }
    }
}

/// The seed and the rate the run of `args` is loaded at: those of the recording it replays.
fn recorded_at(args: &RunArgs) -> Result<(Option<u64>, Option<u32>)> {
    let recorded = args.replay.as_deref().map(crate::recorded_values);
    Ok(recorded.transpose()?.unzip())
}

pub(crate) fn file_error(action: &str, path: &Path, error: &std::io::Error) -> AtlasError {
    err!(
        PROJECT_IO,
        action = action,
        path = path.display(),
        reason = error
    )
}

/// The loaded project `run` run as `args` say (the folder is not read again): with `--replay` the
/// recording's input, with `--window` in a window, else headless (controlled with `poll` and
/// `wait` under `--control`, else [`DEFAULT_FRAMES`] or `--frames` ticks at full speed), and with
/// `--record` the recording written at the end. Every line goes to `out`.
///
/// The run is watched (see [`run_loaded_noticed`]): a panic or an error that ends it writes a
/// report folder under `<project>/.atlas/reports/` (a run of a pack: `<user>/<project>/reports/`) and the line `atlas run: report <folder>`; a
/// stall of the main loop writes one and the line `atlas run: hang report <folder>` at the end.
///
/// # Errors
/// An unreadable or unwritable recording file (`ATL-PROJECT-0005`), a recording that does not
/// read or was made at another seed or rate than `run` was loaded with
/// ([`recorded_values`](crate::recorded_values)) (`atlas-replay` codes), `--record` with `--window`,
/// a failed tick or report, a panic of the run (`Internal`).
pub fn run_loaded(
    run: ProjectRun,
    args: &RunArgs,
    poll: &mut dyn FnMut() -> Option<Control>,
    wait: &mut dyn FnMut(bool),
    out: &mut dyn FnMut(String),
) -> Result<()> {
    run_loaded_noticed(run, args, poll, wait, out, Box::new(|_| {}))
}

/// [`run_loaded`], and `notice` is called from the watchdog's thread with each hang report
/// folder as soon as it is written, while the main thread may still be stuck (a binary prints
/// it; `out` belongs to the main thread).
///
/// # Errors
/// As [`run_loaded`].
pub fn run_loaded_noticed(
    run: ProjectRun,
    args: &RunArgs,
    poll: &mut dyn FnMut() -> Option<Control>,
    wait: &mut dyn FnMut(bool),
    out: &mut dyn FnMut(String),
    notice: Box<dyn Fn(&Path) + Send>,
) -> Result<()> {
    run_loaded_inner(run, args, None, (poll, wait, out), notice).map(|_| ())
}

/// [`run_loaded`], returning the report of a headless run (`None` for a window run).
///
/// # Errors
/// As [`run_loaded`].
pub(crate) fn run_loaded_reported(
    run: ProjectRun,
    args: &RunArgs,
    poll: &mut dyn FnMut() -> Option<Control>,
    wait: &mut dyn FnMut(bool),
    out: &mut dyn FnMut(String),
) -> Result<Option<RunReport>> {
    run_loaded_inner(run, args, None, (poll, wait, out), Box::new(|_| {}))
}

/// [`run_loaded_noticed`] for a run shown in the Studio's view: the frames are rendered off
/// screen and sent through `channel` (already connected and accepted) once per drawn frame, until
/// `--frames` frames, a `stop` line (with `--control`, the lines act as in a window run) or the
/// Studio closing the view; the last line counts the frames drawn and sent. `args.window` is
/// ignored.
///
/// # Errors
/// As [`run_loaded`]; a build without the feature `window` refuses the view (the off-screen
/// drawing uses its graphics), and so does `--record`.
pub fn run_loaded_view(
    run: ProjectRun,
    args: &RunArgs,
    channel: Box<dyn FrameChannel>,
    poll: &mut dyn FnMut() -> Option<Control>,
    out: &mut dyn FnMut(String),
    notice: Box<dyn Fn(&Path) + Send>,
) -> Result<()> {
    let mut no_wait = |_| {};
    run_loaded_inner(run, args, Some(channel), (poll, &mut no_wait, out), notice).map(|_| ())
}

/// The control lines, the pacing and the output of a run.
type Lines<'a> = (
    &'a mut dyn FnMut() -> Option<Control>,
    &'a mut dyn FnMut(bool),
    &'a mut dyn FnMut(String),
);

fn run_loaded_inner(
    mut run: ProjectRun,
    args: &RunArgs,
    channel: Option<Box<dyn FrameChannel>>,
    (poll, wait, out): Lines<'_>,
    notice: Box<dyn Fn(&Path) + Send>,
) -> Result<Option<RunReport>> {
    #[cfg(feature = "capture")]
    args.captures.check(
        args.frames,
        !args.window && !args.control && channel.is_none(),
    )?;
    if let Some(path) = &args.replay {
        run.replay_file(path)?;
    }
    if (args.window || channel.is_some()) && args.record.is_some() {
        return Err(AtlasError::InvalidArgument(
            "`--record` records a headless run; a window or view run cannot be recorded yet".into(),
        ));
    }
    if let Some(at) = &args.camera_at {
        if run.place_camera(at)?.is_none() {
            // Given out after the start line, with the load's warnings.
            run.pending
                .push("atlas run: warning: `--camera-at` found no camera in the scene".to_owned());
        }
    }
    let tail = Arc::clone(
        run.tail
            .get_or_insert_with(|| Arc::new(LogTail::new(LOG_LINES))),
    );
    let reports = Arc::new(Reports::at(
        &run.data.reports,
        run.report_settings.keep,
        Arc::clone(&tail),
    ));
    let watchdog = match run.report_settings.watchdog() {
        Some(after) => {
            let heart = Arc::new(Heartbeat::new(run.system_order().unwrap_or_default()));
            run.heart = Some(Arc::clone(&heart));
            Some(Watchdog::start(heart, after, Arc::clone(&reports), notice)?)
        }
        None => None,
    };
    let route = LogRoute::new(run_filter(&run.log_settings, args.log), Arc::clone(&tail));
    #[cfg(any(feature = "scripts", feature = "lua"))]
    run.share_log_filter(route.shared());
    let mut out = |line: String| {
        route.line(line, &mut *out);
    };
    let panics = run.panics.clone();
    if let Some(panics) = &panics {
        panics.write_to(Arc::clone(&reports));
    }
    let used = args.record_pipelines;
    let used = used.then(|| run.meshes.record_variants());
    let (result, folder) = guarded(&reports, panics.as_deref(), || {
        if let Some(channel) = channel {
            return viewed(run, args, channel, poll, &mut out).map(|()| None);
        }
        if args.window {
            return windowed(run, args, poll, &mut out).map(|()| None);
        }
        if args.record.is_some() {
            run.record();
        }
        let (mut no_poll, mut no_wait) = (|| None, |_| {});
        let (limit, poll, wait): (_, &mut dyn FnMut() -> Option<Control>, &mut dyn FnMut(bool)) =
            if args.control {
                (args.frames, poll, wait)
            } else {
                let frames = args.frames.unwrap_or(DEFAULT_FRAMES);
                #[cfg(feature = "capture")]
                let frames = args
                    .frames
                    .or_else(|| args.captures.last_tick())
                    .unwrap_or(frames);
                let limit = Some(frames);
                (limit, &mut no_poll, &mut no_wait)
            };
        let watch = Watch::of(&run, args);
        let report = run_inner(&mut run, limit, args.places, watch, poll, wait, &mut out)?;
        if let Some(path) = &args.record {
            run.write_recording(path)?;
        }
        Ok(Some(report))
    });
    for hang in watchdog.map(Watchdog::stop).unwrap_or_default() {
        out(format!("atlas run: hang report {}", hang.display()));
    }
    if let Some(folder) = folder {
        out(format!("atlas run: report {}", folder.display()));
    }
    if let Some(used) = used.filter(|_| result.is_ok()) {
        out(crate::warm_up::record(&args.folder, &used.list())?);
    }
    result
}

/// A run shown in a window: the start and load lines, then the window until it closes (never on
/// Escape, which is the game's key), `--frames` frames or, with `--control`, a `stop` line or
/// the end of the control input (the window obeys `pause`, `step` and `resume` as a headless
/// controlled run does); the last line counts the frames and the pictures shown.
#[cfg(feature = "window")]
fn windowed(
    mut run: ProjectRun,
    args: &RunArgs,
    poll: &mut dyn FnMut() -> Option<Control>,
    out: &mut dyn FnMut(String),
) -> Result<()> {
    out(run.started_line());
    for line in run.diagnostic_lines()? {
        out(line);
    }
    let window = atlas_platform::WindowConfig {
        title: run.name().to_owned(),
        ..atlas_platform::WindowConfig::default()
    };
    let options = crate::LoopOptions {
        max_frames: args.frames,
    };
    let errors = Arc::clone(run.errors());
    let controls = args.control.then_some(crate::Controls {
        poll,
        out: &mut *out,
        errors: Some(Arc::clone(&errors)),
    });
    let stats = crate::run_project_window(run, window, options, controls);
    // What the run said as it ended.
    errors.take_lines().into_iter().for_each(&mut *out);
    let stats = stats?;
    if let Some(tick) = stats.quit {
        out(quit_line(tick));
    }
    out(format!(
        "atlas run: window closed after {} frames, {} pictures shown",
        stats.frames, stats.presented
    ));
    Ok(())
}

/// A run shown in the Studio's view: the start and load lines, then the frames rendered off
/// screen and sent through `channel` until `--frames` frames, a `stop` line (or the end of the
/// control input) or the Studio closing the view; the last line counts the frames drawn and sent.
#[cfg(feature = "window")]
fn viewed(
    mut run: ProjectRun,
    args: &RunArgs,
    channel: Box<dyn FrameChannel>,
    poll: &mut dyn FnMut() -> Option<Control>,
    out: &mut dyn FnMut(String),
) -> Result<()> {
    out(run.started_line());
    for line in run.diagnostic_lines()? {
        out(line);
    }
    let options = crate::ViewOptions {
        max_frames: args.frames,
        fps: Some(VIEW_FPS),
    };
    let errors = Arc::clone(run.errors());
    let controls = args.control.then_some(crate::Controls {
        poll,
        out: &mut *out,
        errors: Some(Arc::clone(&errors)),
    });
    let stats = crate::run_project_view(run, channel, options, controls);
    // What the run said as it ended.
    errors.take_lines().into_iter().for_each(&mut *out);
    let stats = stats?;
    if let Some(tick) = stats.frames.quit {
        out(quit_line(tick));
    }
    out(format!(
        "atlas run: view closed after {} frames, {} frames sent",
        stats.frames.frames, stats.sent
    ));
    Ok(())
}

/// Without the feature `window` a view run is refused.
#[cfg(not(feature = "window"))]
fn viewed(
    _: ProjectRun,
    _: &RunArgs,
    _: Box<dyn FrameChannel>,
    _: &mut dyn FnMut() -> Option<Control>,
    _: &mut dyn FnMut(String),
) -> Result<()> {
    Err(AtlasError::InvalidArgument(
        "`--view` needs a build with the feature `window`".into(),
    ))
}

/// Without the feature `window` a windowed run is refused.
#[cfg(not(feature = "window"))]
fn windowed(
    _: ProjectRun,
    _: &RunArgs,
    _: &mut dyn FnMut() -> Option<Control>,
    _: &mut dyn FnMut(String),
) -> Result<()> {
    Err(AtlasError::InvalidArgument(
        "`--window` needs a build with the feature `window`".into(),
    ))
}

/// The `main` of a project's own binary: [`run_main`] over the process arguments, with control
/// lines read from standard input (its end is a stop) and the ticks of a controlled run paced at
/// the run rate; lines go to standard output, failures to standard error. An exported native
/// game (built as one, given `--pack`, or with `<exe stem>.atlaspack` beside it; no project folder
/// named) follows the runner contract instead ([`runner_main`](crate::runner_main)).
pub fn project_main(setup: impl FnOnce(&mut Project)) -> ExitCode {
    use crate::runner_main::{process_args, runner_process, wants_pack, NATIVE_EXPORT};
    let args = process_args();
    let exe = std::env::current_exe().unwrap_or_default();
    if wants_pack(&args, &exe, NATIVE_EXPORT) {
        return runner_process(&args, setup);
    }
    let control = args.iter().any(|a| a == "--control");
    let receive = control.then(|| read_controls(std::io::stdin()));
    let code = run_main_noticed(
        &args,
        setup,
        &mut || receive.as_ref().and_then(|r| r.try_recv().ok()),
        &mut crate::tick_wait(),
        &mut |line| {
            if line.starts_with(ERROR_PREFIX) {
                eprintln!("{line}"); // api-style: allow(print) a project binary reports failures on stderr
            } else {
                println!("{line}"); // api-style: allow(print) a project binary reports its run on stdout
            }
        },
        Box::new(|folder| {
            eprintln!("atlas run: hang report {}", folder.display()); // api-style: allow(print) a stuck main thread cannot print the hang report
        }),
    );
    ExitCode::from(code)
}
