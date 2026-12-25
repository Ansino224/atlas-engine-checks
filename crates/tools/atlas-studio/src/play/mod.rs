//! Play and stop: the project runs in a separate process (the `atlas run` runner, design
//! [studio-run-and-debug](../../../../../docs/design/studio/studio-run-and-debug.md) section 1.1)
//! on a **copy** of the edit state (section 1.4: stopping never changes what was edited).
//!
//! - [`state`]: the state machine (stopped, starting, running, paused, stopping, crashed,
//!   unavailable).
//! - [`launch`]: the copy, the view and the start of the process, one task in the window, so a
//!   launch of any length holds no frame.
//! - [`process`]: the launcher trait, the real child process and the runner check
//!   (`atlas --version` names the run protocol; a missing, failing or older runner disables Play,
//!   one that takes its time to answer does not).
//! - `words`: what an error of a run says, in the language of the Studio.
//! - [`view`]: the Game panel's frames (studio-ux-v2 PT-3): the loopback view a run sends its
//!   frames to, and what the panel shows of them.
//! - [`Play`]: the controller the shell drives once per frame with the input time; it carries
//!   out the effects, turns the run's lines into console lines and its end into a coded error.

pub mod copy;
pub mod copy_task;
mod face;
pub mod launch;
pub mod meter;
pub mod mode;
pub mod process;
pub mod state;
pub mod view;
pub(crate) mod words;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use atlas_cli::errors::{RUN_EXIT, RUN_START, RUN_TIMEOUT};
use atlas_core::{err, AtlasError, Result};
use atlas_runtime::camera::CameraAt;
use atlas_runtime::{PAUSED_ON_ERROR, SCALE_MAX, SCALE_MIN, SCALE_NORMAL, STOPPED_AT};

pub use copy::{copy_project, mirror_file};
pub use copy_task::{CopyProgress, CopySource, Prepared};
pub use mode::{
    load_maximise, load_mode, load_pause_on_error, save_maximise, save_mode, save_pause_on_error,
    PlayMode, MODE_FILE,
};
pub use process::{camera_args, run_args, view_args, Launcher, ProcessLauncher, RunChild};
pub use state::{transition, Effect, Exit, PlayEvent, PlayState};
pub use view::{Frame, FrameSource, GameView, ViewAddress};

use crate::task::{Cancel, Task};
use crate::wake::Wake;
use launch::{LaunchTask, Launched, Order, Outcome, SharedLauncher};

/// Whether the runner Play starts has the in-game debug overlay: `cargo studio` builds it with
/// the Studio in one cargo call, so it has the runtime features the Studio turns on.
pub const RUNNER_DEBUG_OVERLAY: bool = atlas_runtime::DEBUG_OVERLAY; // fixed: decided by the build

/// The folder of the run copy inside a project.
pub const COPY_DIR: &str = ".atlas/play"; // fixed: the Studio's state folder of the project
/// How long a run may take to answer a stop (its `atlas run: stopped` line) before it is killed
/// (input time).
pub const GRACE: Duration = Duration::from_secs(2); // fixed: the stop grace of the design's "cleanly killed"
/// How long a run that answered a stop may take for its process to end before it is killed
/// (input time, from the answer).
pub const ENDING: Duration = Duration::from_secs(10); // fixed: a process teardown measured 0.26 to 0.78 s on a quiet machine (2026-12-07); a loaded T2 stretched it past the 2 s grace
/// How often a runner that was refused is asked again (input time), so a rebuilt one brings
/// Play back without restarting the Studio.
pub const RECHECK: Duration = Duration::from_secs(2); // fixed: soon after a rebuild, rare enough to cost nothing
/// The start of the first line of a run.
const STARTED: &str = "atlas run: started"; // fixed: the runner's documented first line
/// The status words cargo starts its progress lines with (right-aligned, so after spaces).
const CARGO_STATUS: &[&str] = &[
    "Blocking",
    "Compiling",
    "Downloaded",
    "Downloading",
    "Finished",
    "Fresh",
    "Locking",
    "Running",
    "Updating",
]; // fixed: the statuses `cargo run` prints before a native project's binary starts

/// What a frame of the controller produced for the console.
#[derive(Debug)]
pub enum PlayOutput {
    /// A line the run printed.
    Line(String),
    /// A progress line of the build before a native run starts (cargo's `Compiling ...`),
    /// trimmed: the console shows the latest one in place, with no code.
    Progress(String),
    /// A coded problem: the run did not start, crashed or had to be killed.
    Problem(AtlasError),
    /// The run paused on the error of this code (*Pause on error*): the console selects the
    /// newest line of the run that names it.
    PausedOnError(String),
}

/// The play controller.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one independent switch or mark of the controller"
)]
pub struct Play {
    state: PlayState,
    launcher: Option<SharedLauncher>,
    child: Option<Box<dyn RunChild>>,
    grace: Duration,
    /// Input time since the stop was asked, or since the run answered it.
    waited: Duration,
    /// The wait starts with the next frame: the time of the frame that asked, or read the
    /// answer, passed before it, and after a stall it is longer than the grace.
    wait_starts: bool,
    /// The stopping run answered the stop ([`STOPPED_AT`]): its process is ending, and it has
    /// [`ENDING`] for that instead of the grace.
    answered: bool,
    last_line: String,
    exit: Option<Exit>,
    launch_error: Option<AtlasError>,
    /// The code of the runner's refusal while Play is disabled.
    refused: Option<String>,
    /// Input time since the runner was last asked, while Play is disabled.
    since_check: Duration,
    /// Problems found outside a frame (when the launcher is set), given out by the next tick.
    pending: Vec<PlayOutput>,
    /// How the next run is shown.
    mode: PlayMode,
    /// How the live or last run is shown (a Game run that fell back is [`PlayMode::Window`]).
    shown: Option<PlayMode>,
    /// The frames of a Game run.
    game: GameView,
    /// Input time the run has been running (not paused).
    run_time: Duration,
    /// The Game panel fills the dock while a run is live.
    maximise: bool,
    /// How the launch being requested is shown and where its camera starts, when not the
    /// person's mode from the scene (Play from here, a restart).
    next: Option<Launch>,
    /// How the live or last run was launched.
    last: Option<Launch>,
    /// A restart waits for the live run to end, then launches as it was launched.
    restart: bool,
    /// The time scale of the runs, percent ([`atlas_runtime::SCALE_NORMAL`] is real time).
    scale: u16,
    /// *Pause on error*: the runs pause at the end of a tick that logs a coded error.
    pause_on_error: bool,
    /// The question to the runner on its way. Before the launch, which may wait for its answer: the
    /// end of the controller cancels it first.
    asking: Option<Task<Result<()>>>,
    /// The launch on its way: the state is starting, or stopping once it is cancelled.
    launching: Option<LaunchTask>,
    /// Launches and questions to the runner are tasks (the window); else they are carried out at
    /// the press (a script).
    background: bool,
    /// Wakes the window at the end of a task.
    wake: Wake,
    /// A run was launched since [`Play::take_launched`].
    launched: bool,
    /// A test keeps copies from their first file on while it is set.
    #[cfg(test)]
    pub(crate) hold: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// Gives what a launch works on.
pub type Prepare<'a> = &'a mut dyn FnMut() -> Result<Prepared>;

/// How a run is launched: its mode, and the camera of *Play from here*.
type Launch = (PlayMode, Option<CameraAt>);

/// The time scales the Run menu offers, percent.
pub const TIME_SCALES: [u16; 5] = [25, 50, 100, 200, 400]; // fixed: studio-ux-v2 3.2, 0.25x to 4x

impl std::fmt::Debug for Play {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Play")
            .field("state", &self.state)
            .field("waited", &self.waited)
            .finish_non_exhaustive()
    }
}

impl Default for Play {
    fn default() -> Self {
        Self::new(GRACE)
    }
}

impl Play {
    /// A stopped controller with no launcher (Play then reports `ATL-RUN-0001`).
    #[must_use]
    pub fn new(grace: Duration) -> Self {
        Self {
            state: PlayState::Stopped,
            launcher: None,
            child: None,
            grace,
            waited: Duration::ZERO,
            wait_starts: false,
            answered: false,
            last_line: String::new(),
            exit: None,
            launch_error: None,
            refused: None,
            since_check: Duration::ZERO,
            pending: Vec::new(),
            mode: PlayMode::default(),
            shown: None,
            game: GameView::default(),
            run_time: Duration::ZERO,
            maximise: false,
            next: None,
            last: None,
            restart: false,
            scale: SCALE_NORMAL,
            pause_on_error: false,
            launching: None,
            asking: None,
            background: false,
            wake: Wake::default(),
            launched: false,
            #[cfg(test)]
            hold: std::sync::Arc::default(),
        }
    }

    /// Launches the next runs on a thread of their own, the interface usable meanwhile.
    pub fn set_background(&mut self, on: bool) {
        self.background = on;
    }

    /// The share of the project in the copy the starting run waits for, percent.
    #[must_use]
    pub fn copying(&self) -> Option<u8> {
        self.launching.as_ref().and_then(LaunchTask::copying)
    }

    /// The file at `path` of the project at `root` changed on disk: it reaches the copy of a live
    /// run, at the end of one being made.
    ///
    /// # Errors
    /// `ATL-RUN-0001` when the copy cannot be written.
    pub fn file_changed(&mut self, root: &Path, path: &str) -> Result<()> {
        let done = match &self.launching {
            Some(launch) => launch.changed(root, path),
            None => !self.state.is_live(),
        };
        if done {
            return Ok(());
        }
        mirror_file(root, path)
    }

    /// The project closes: a restart of its run goes with it. The run itself, or its launch, ends
    /// by its Stop.
    pub fn leave_project(&mut self) {
        self.restart = false;
    }

    /// Whether a run was launched since the last call.
    pub fn take_launched(&mut self) -> bool {
        std::mem::take(&mut self.launched)
    }

    /// *Play from here* (studio-ux-v2 PT-5): Play with the scene's first camera at `at` (the
    /// editor camera), in the person's mode.
    pub fn request_from_here(&mut self, at: CameraAt, prepare: Prepare<'_>) -> Vec<PlayOutput> {
        self.request_as((self.mode, Some(at)), prepare)
    }

    /// Play launched as `launch` says.
    fn request_as(&mut self, launch: Launch, prepare: Prepare<'_>) -> Vec<PlayOutput> {
        self.next = Some(launch);
        let out = self.request(PlayEvent::Play, prepare);
        self.next = None;
        out
    }

    /// Restart (`Ctrl+Shift+F5`): a live run is stopped, and once it has ended
    /// [`Play::resume_restart`] launches it again as it was launched (mode and camera); with no
    /// live run it is Play.
    pub fn request_restart(&mut self, prepare: Prepare<'_>) -> Vec<PlayOutput> {
        if self.state.is_live() {
            self.restart = true;
            return self.request(PlayEvent::Stop, prepare);
        }
        self.request(PlayEvent::Play, prepare)
    }

    /// Whether a restart waits only for [`Play::resume_restart`]: its run has ended.
    #[must_use]
    pub fn restart_due(&self) -> bool {
        self.restart && !self.state.is_live()
    }

    /// The second half of a restart, once the stopped run has ended; nothing otherwise.
    pub fn resume_restart(&mut self, prepare: Prepare<'_>) -> Vec<PlayOutput> {
        if !self.restart_due() {
            return Vec::new();
        }
        self.restart = false;
        let launch = self.last.unwrap_or((self.mode, None));
        self.request_as(launch, prepare)
    }

    /// The time scale of the runs, percent.
    #[must_use]
    pub fn scale(&self) -> u16 {
        self.scale
    }

    /// Sets the time scale (percent, [`atlas_runtime::SCALE_MIN`] to
    /// [`atlas_runtime::SCALE_MAX`]; another value is ignored) and tells a live run with the
    /// `scale` line; a new run is told at its start.
    pub fn set_scale(&mut self, percent: u16) {
        if percent == self.scale || !(SCALE_MIN..=SCALE_MAX).contains(&percent) {
            return;
        }
        self.scale = percent;
        self.send(&format!("scale {percent}"));
    }

    /// Whether the runs pause on errors.
    #[must_use]
    pub fn pause_on_error(&self) -> bool {
        self.pause_on_error
    }

    /// Sets *Pause on error* and tells a live run with the `pause-on-error` line; a new run is
    /// told at its start.
    pub fn set_pause_on_error(&mut self, on: bool) {
        if on == self.pause_on_error {
            return;
        }
        self.pause_on_error = on;
        self.send(pause_on_error_line(on));
    }

    /// How the live or last run is shown; `None` before the first run.
    #[must_use]
    pub fn shown(&self) -> Option<PlayMode> {
        self.shown
    }

    /// The frames of a Game run.
    #[must_use]
    pub fn game(&self) -> &GameView {
        &self.game
    }

    /// The frames of a Game run, to ask a size.
    pub fn game_mut(&mut self) -> &mut GameView {
        &mut self.game
    }

    /// Input time the live or last run has been running, pauses left out.
    #[must_use]
    pub fn run_time(&self) -> Duration {
        self.run_time
    }

    /// Whether the Game panel fills the dock while a run is live.
    #[must_use]
    pub fn maximise(&self) -> bool {
        self.maximise
    }

    /// Sets *Maximise on play* for the next runs.
    pub fn set_maximise(&mut self, on: bool) {
        self.maximise = on;
    }

    /// Calls `wake` when a frame of the next runs arrives, and at the end of a launch.
    pub fn set_wake(&mut self, wake: Wake) {
        self.wake = wake.clone();
        self.game.set_wake(wake);
    }

    /// Whether something is about to happen that nothing wakes the interface for: a start, a
    /// stop or a restart.
    #[must_use]
    pub fn in_change(&self) -> bool {
        self.restart || matches!(self.state, PlayState::Starting | PlayState::Stopping)
    }

    /// One frame of the view: the newest frame and the run time. `true` when what the panel
    /// shows besides the picture changed (the first frame, a reading of the frames a second).
    pub fn pump_view(&mut self, dt: Duration) -> bool {
        if self.state == PlayState::Running {
            self.run_time += dt;
        }
        self.game.pump()
    }

    /// How the next run is shown.
    #[must_use]
    pub fn mode(&self) -> PlayMode {
        self.mode
    }

    /// Shows the next run as `mode` (a live run keeps its own).
    pub fn set_mode(&mut self, mode: PlayMode) {
        self.mode = mode;
    }

    /// Sets the launcher of the next runs and asks its runner at once: a missing, failing or older
    /// one disables Play, and the next tick reports why. Until it answers Play works: a press
    /// waits for the answer.
    pub fn set_launcher(&mut self, launcher: Box<dyn Launcher>) {
        self.asking = None;
        self.launcher = Some(Arc::new(Mutex::new(launcher)));
        let mut out = Vec::new();
        self.verify(&mut out);
        self.pending.extend(out);
    }

    /// Asks the runner whether it can run projects for this Studio, when no run is alive. A
    /// refusal is reported once, when Play becomes disabled.
    fn verify(&mut self, out: &mut Vec<PlayOutput>) {
        if self.state.is_live() {
            return;
        }
        let Some(launcher) = self.launcher.clone().filter(|_| self.asking.is_none()) else {
            return;
        };
        self.since_check = Duration::ZERO;
        if !self.background {
            return self.runner_said(launch::ask(&launcher, &Cancel::default()), out);
        }
        let cancel = Cancel::default();
        let asked = cancel.clone();
        let ask = move || launch::ask(&launcher, &asked);
        match Task::start("runner check", cancel, self.wake.clone(), ask) {
            Ok(task) => self.asking = Some(task),
            Err(e) => self.runner_said(Err(e), out),
        }
    }

    /// What the runner said: only a refusal is held against it, no answer yet is not one (a busy
    /// machine). A launch under way asks for itself.
    fn runner_said(&mut self, answer: Result<()>, out: &mut Vec<PlayOutput>) {
        if self.state.is_live() {
            return;
        }
        match answer.err().filter(launch::refuses) {
            None => {
                self.refused = None;
                self.apply_alone(PlayEvent::RunnerOk, out);
            }
            Some(e) if self.state != PlayState::Unavailable => self.refuse(e, out),
            Some(_) => {}
        }
    }

    /// The runner cannot run projects for this Studio: Play is disabled.
    fn refuse(&mut self, e: AtlasError, out: &mut Vec<PlayOutput>) {
        self.refused = Some(e.code().to_string());
        self.launch_error = Some(e);
        self.apply_alone(PlayEvent::RunnerRefused, out);
    }

    /// The code of the runner's refusal while Play is disabled.
    #[must_use]
    pub fn refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// The state.
    #[must_use]
    pub fn state(&self) -> PlayState {
        self.state
    }

    /// The person pressed a control. `prepare` gives the edit state to copy; it is called
    /// only when the event launches a run.
    pub fn request(&mut self, event: PlayEvent, prepare: Prepare<'_>) -> Vec<PlayOutput> {
        let mut out = Vec::new();
        self.apply(event, prepare, &mut out);
        out
    }

    /// One frame: reads the run's lines and its end, and counts the grace time of a stop.
    pub fn tick(&mut self, dt: Duration) -> Vec<PlayOutput> {
        let mut out = std::mem::take(&mut self.pending);
        if self.state == PlayState::Unavailable {
            self.since_check += dt;
            if self.since_check >= RECHECK {
                self.verify(&mut out);
            }
        }
        if let Some(answer) = self.asking.as_mut().and_then(Task::take) {
            self.asking = None;
            self.runner_said(answer.and_then(|a| a), &mut out);
        }
        if let Some(launched) = self.launching.as_mut().and_then(LaunchTask::take) {
            self.launching = None;
            self.arrived(launched, &mut out);
        }
        let mut none = || Err(err!(RUN_START, reason = "nothing to launch in a tick"));
        let Some(child) = self.child.as_mut() else {
            return out;
        };
        let exit = child.exit();
        let lines = child.lines();
        for line in lines {
            let started = line.starts_with(STARTED);
            self.last_line.clone_from(&line);
            if self.state == PlayState::Starting && is_build_progress(&line) {
                out.push(PlayOutput::Progress(line.trim().to_owned()));
                continue;
            }
            // The error's line came before this one: the console selects it, then shows this.
            let error = line
                .strip_prefix(PAUSED_ON_ERROR)
                .and_then(|rest| rest.split_whitespace().next());
            if let Some(code) = error {
                out.push(PlayOutput::PausedOnError(code.to_owned()));
                self.apply(PlayEvent::PausedOnError, &mut none, &mut out);
            }
            // The run took the stop within the grace: what is left is its process ending, which a
            // busy machine can stretch past the grace (2026-12-07).
            let stopping = self.state == PlayState::Stopping && self.waited < self.grace;
            if stopping && !self.answered && line.starts_with(STOPPED_AT) {
                self.answered = true;
                self.wait_from_now();
            }
            out.push(PlayOutput::Line(line));
            if started {
                self.apply(PlayEvent::Started, &mut none, &mut out);
            }
        }
        if let Some(exit) = exit {
            self.child = None;
            self.game.detach();
            self.exit = Some(exit);
            self.apply(PlayEvent::Exited(exit), &mut none, &mut out);
            return out;
        }
        if self.state == PlayState::Stopping {
            let bound = self.stop_bound();
            let before = self.waited;
            if !std::mem::take(&mut self.wait_starts) {
                self.waited += dt;
            }
            if before < bound && self.waited >= bound {
                self.apply(PlayEvent::GraceOver, &mut none, &mut out);
            }
            // A killed process the system does not end is let go.
            if self.waited >= bound * 2 {
                self.child = None;
                self.game.detach();
                self.apply(PlayEvent::Exited(Exit::Killed), &mut none, &mut out);
            }
        }
        out
    }

    fn apply(&mut self, event: PlayEvent, prepare: Prepare<'_>, out: &mut Vec<PlayOutput>) {
        let (next, effect) = transition(self.state, event);
        self.state = next;
        let Some(effect) = effect else { return };
        match effect {
            Effect::Launch => {
                self.waited = Duration::ZERO;
                self.last_line.clear();
                self.exit = None;
                self.run_time = Duration::ZERO;
                let launch = self.next.unwrap_or((self.mode, None));
                self.last = Some(launch);
                match prepare() {
                    Ok(prepared) => self.launch(prepared, launch, out),
                    Err(e) => self.failed(e, out),
                }
            }
            Effect::SendPause => self.send("pause"),
            Effect::SendResume => self.send("resume"),
            Effect::SendStep => self.send("step"),
            Effect::RequestStop => {
                self.wait_from_now();
                self.answered = false;
                if let Some(launch) = &self.launching {
                    launch.cancel();
                }
                // The launch may be waiting for this answer.
                if let Some(asking) = &self.asking {
                    asking.cancel();
                }
                if let Some(child) = self.child.as_mut() {
                    child.close_input();
                }
            }
            Effect::Kill => {
                if let Some(child) = self.child.as_mut() {
                    child.kill();
                }
                let ms = u64::try_from(self.stop_bound().as_millis()).unwrap_or(u64::MAX);
                out.push(PlayOutput::Problem(err!(RUN_TIMEOUT, ms = ms)));
            }
            Effect::ReportCrash => out.push(PlayOutput::Problem(self.crash())),
        }
    }

    /// The stopping run has its whole [`Play::stop_bound`] from the next frame on.
    fn wait_from_now(&mut self) {
        self.waited = Duration::ZERO;
        self.wait_starts = true;
    }

    /// How long the stopping run may still take: the grace to answer, then [`ENDING`] to end.
    fn stop_bound(&self) -> Duration {
        if self.answered {
            ENDING
        } else {
            self.grace
        }
    }

    /// Launches `prepared` as `launch` says: at once, or on a thread whose end [`Play::tick`]
    /// sees.
    fn launch(&mut self, prepared: Prepared, launch: Launch, out: &mut Vec<PlayOutput>) {
        let Some(launcher) = self.launcher.clone() else {
            let none = err!(
                RUN_START,
                reason = "this Studio has no runner (the `atlas` binary was not found next to it)"
            );
            let none = words::say(&none, "reason", "run.reason.no_runner", &[]);
            return self.failed(none, out);
        };
        self.game.detach();
        let (mode, camera) = launch;
        let order = Order {
            prepared,
            mode,
            camera,
        };
        #[cfg(test)]
        let progress = CopyProgress::held(&self.hold);
        #[cfg(not(test))]
        let progress = CopyProgress::default();
        if !self.background {
            let late = copy_task::Late::default();
            return self.arrived(launch::launch(&launcher, order, &progress, &late), out);
        }
        match LaunchTask::start(launcher, order, progress, self.wake.clone()) {
            Ok(task) => self.launching = Some(task),
            Err(e) => self.failed(e, out),
        }
    }

    /// A launch ended: the run is there, or why it is not. After Stop what it says is no news, and
    /// a run that came all the same is stopped as any other.
    fn arrived(&mut self, launched: Launched, out: &mut Vec<PlayOutput>) {
        let starting = self.state == PlayState::Starting;
        if starting {
            out.extend(launched.fallback.map(PlayOutput::Problem));
        }
        match launched.outcome {
            Outcome::Started(mut run) if !starting => {
                run.child.close_input();
                self.child = Some(run.child);
                self.wait_from_now();
            }
            Outcome::Started(run) => {
                self.child = Some(run.child);
                self.shown = Some(run.shown);
                if let Some(view) = run.view {
                    self.game.attach(view);
                }
                self.launched = true;
                if self.pause_on_error {
                    self.send(pause_on_error_line(true));
                }
                if self.scale != SCALE_NORMAL {
                    self.send(&format!("scale {}", self.scale));
                }
            }
            Outcome::Refused(e) if starting => self.refuse(e, out),
            Outcome::Failed(e) if starting => self.failed(e, out),
            Outcome::Refused(_) | Outcome::Failed(_) | Outcome::Cancelled => {
                self.apply_alone(PlayEvent::Exited(Exit::Code(0)), out);
            }
        }
    }

    /// The run could not be launched.
    fn failed(&mut self, e: AtlasError, out: &mut Vec<PlayOutput>) {
        self.launch_error = Some(e);
        self.apply_alone(PlayEvent::LaunchFailed, out);
    }

    /// An event that launches nothing.
    fn apply_alone(&mut self, event: PlayEvent, out: &mut Vec<PlayOutput>) {
        let mut none = || Err(err!(RUN_START, reason = "nothing to launch here"));
        self.apply(event, &mut none, out);
    }

    fn send(&mut self, line: &str) {
        if let Some(child) = self.child.as_mut() {
            child.send(line);
        }
    }

    fn crash(&mut self) -> AtlasError {
        if let Some(e) = self.launch_error.take() {
            return e;
        }
        let code = match self.exit {
            Some(Exit::Code(c)) => c.to_string(),
            Some(Exit::Killed) | None => "none (ended from outside)".to_owned(),
        };
        let last = if self.last_line.is_empty() {
            "no output".to_owned()
        } else {
            self.last_line.clone()
        };
        let mut e = err!(RUN_EXIT, code = code, last = last);
        if !matches!(self.exit, Some(Exit::Code(_))) {
            e = words::say(&e, "code", "run.reason.killed", &[]);
        }
        if self.last_line.is_empty() {
            e = words::say(&e, "last", "run.reason.no_output", &[]);
        }
        e
    }
}

/// The control line that switches pause on error.
fn pause_on_error_line(on: bool) -> &'static str {
    if on {
        "pause-on-error on"
    } else {
        "pause-on-error off"
    }
}

/// Whether `line` is one of cargo's progress lines (`   Compiling atlas-core v0.1.0 (...)`):
/// indented, then one of its status words. A compiler error or warning is not progress.
#[must_use]
pub fn is_build_progress(line: &str) -> bool {
    let rest = line.trim_start();
    rest.len() < line.len()
        && rest
            .split_once(' ')
            .is_some_and(|(word, _)| CARGO_STATUS.contains(&word))
}

#[cfg(test)]
mod copy_task_tests;
#[cfg(test)]
mod copy_tests;
#[cfg(test)]
pub(crate) mod fakes;
#[cfg(test)]
mod launch_tests;
#[cfg(test)]
mod native_tests;
#[cfg(test)]
mod person_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
pub(crate) mod stop_tests;
#[cfg(test)]
pub(crate) mod tests;
