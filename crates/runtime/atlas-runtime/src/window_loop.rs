//! The window loop without the window: per frame, take the picture from the simulation and show
//! it. It is an [`App`] of the platform driver, so a real window (see `run_window`, feature
//! `window`) and a scripted test drive it the same way. A run started with `--control` gives
//! the loop its control lines ([`WindowLoop::frame_controlled`]): pause, step, resume, stop and
//! the time scale act on the window run as on a headless one, and so does pause on error.

use std::io::{BufRead, BufReader, Read};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use atlas_camera::ViewFit;
use atlas_core::{AtlasError, Result};
use atlas_platform::{App, Flow, FrameContext, InputState, PlatformEvent};

use crate::pipelined::{Pipelined, SimLine};
use crate::{AppLoop, ErrorPause, SimThread, View};

/// A control line a controlled run reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// Stop ticking until `resume` or `step`.
    Pause,
    /// Tick again.
    Resume,
    /// One tick while paused.
    Step,
    /// End the run (the report is printed, exit 0).
    Stop,
    /// Tick at this percentage of the wall time (`scale 200` is twice as fast): only the pacing
    /// changes, never the number or the length of the ticks, so a run is the same world at the
    /// same tick at any scale.
    Scale(u16),
    /// Pause at the end of a tick that logs a coded error (`pause-on-error on`), or not
    /// (`pause-on-error off`, the default); see [`ErrorPause`].
    PauseOnError(bool),
}

/// The slowest time scale a run takes, percent.
pub const SCALE_MIN: u16 = 10; // fixed: 0.1x, the slowest of the design's run controls
/// The fastest time scale a run takes, percent.
pub const SCALE_MAX: u16 = 400; // fixed: 4x, past it a slow tick cannot keep up
/// Real time, percent.
pub const SCALE_NORMAL: u16 = 100; // fixed: the wall time
/// The start of the line a controlled run prints as it takes a stop, before it ends (the tick
/// follows): the Studio's stop grace ends at this answer, not at the end of the process.
pub const STOPPED_AT: &str = "atlas run: stopped at tick "; // fixed: the run protocol's line

/// Reads one control line (`pause`, `resume`, `step`, `stop`, `scale <percent>` from
/// [`SCALE_MIN`] to [`SCALE_MAX`], `pause-on-error on|off`; surrounding spaces ignored).
#[must_use]
pub fn parse_control(line: &str) -> Option<Control> {
    match line.trim() {
        "pause" => Some(Control::Pause),
        "resume" => Some(Control::Resume),
        "step" => Some(Control::Step),
        "stop" => Some(Control::Stop),
        "pause-on-error on" => Some(Control::PauseOnError(true)),
        "pause-on-error off" => Some(Control::PauseOnError(false)),
        other => other
            .strip_prefix("scale ")
            .and_then(|n| n.parse::<u16>().ok())
            .filter(|n| (SCALE_MIN..=SCALE_MAX).contains(n))
            .map(Control::Scale),
    }
}

/// Reads control lines from `input` on a thread of its own and hands each one
/// [`parse_control`] knows over; the end of the input (the Studio closing the pipe) or a read
/// error is a [`Control::Stop`]. Other lines are ignored.
pub fn read_controls<R: Read + Send + 'static>(input: R) -> mpsc::Receiver<Control> {
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(input).lines() {
            let Ok(line) = line else { break };
            if let Some(control) = parse_control(&line) {
                if send.send(control).is_err() {
                    return;
                }
            }
        }
        let _ = send.send(Control::Stop);
    });
    receive
}

/// The control lines of a window run and where the lines it prints go.
pub struct Controls<'a> {
    /// The next waiting control line, without blocking.
    pub poll: &'a mut dyn FnMut() -> Option<Control>,
    /// Receives the lines of the run (`atlas run: paused at tick N`, `resumed at tick N`).
    pub out: &'a mut dyn FnMut(String),
    /// The run's pause on error (`ProjectRun::errors`): the
    /// `pause-on-error` lines switch it, and the loop prints the run's diagnostic lines and
    /// pauses after a tick that logged an error. `None` for a source with no errors of its own.
    pub errors: Option<Arc<ErrorPause>>,
}

/// Where the pictures come from.
pub trait ViewSource {
    /// The picture for a frame that took `dt` of real time; `None` when there is nothing to draw
    /// yet. Runs the simulation ticks that are due when the source owns them.
    ///
    /// # Errors
    /// The error of a failed tick; it ends the loop.
    fn next_view(&mut self, dt: Duration, input: &InputState) -> Result<Option<View>>;

    /// The picture for a frame of `dt` while the run is paused: no tick is due from the time,
    /// and `steps` ticks run now (each a Step). The default runs no tick and ignores the steps:
    /// a source whose ticks follow a clock of its own (a [`SimThread`]) cannot pause.
    ///
    /// # Errors
    /// As [`ViewSource::next_view`].
    fn paused_view(
        &mut self,
        dt: Duration,
        steps: u32,
        input: &InputState,
    ) -> Result<Option<View>> {
        let _ = (dt, steps);
        self.next_view(Duration::ZERO, input)
    }

    /// The tick that asked the run to end (`quit_game`, GS-2b), once one has: the loop ends
    /// after the frame that ran it ([`LoopStats::quit`]). A source with no game says `None`; a
    /// source that wraps another forwards it.
    fn quit_at(&self) -> Option<u64>;

    /// The frame is drawn and the main thread goes back to the window system until the next one,
    /// which may hold it for long (a minimised window, a drag of it, a machine that sleeps): a
    /// watched run tells its watchdog, so that is no hang (RR-8). A source that wraps another
    /// forwards it.
    fn between_frames(&self) {}
}

impl ViewSource for AppLoop {
    fn next_view(&mut self, dt: Duration, _input: &InputState) -> Result<Option<View>> {
        self.frame(dt.as_secs_f64()).map(Some)
    }

    fn quit_at(&self) -> Option<u64> {
        None
    }
}

impl ViewSource for SimThread {
    fn next_view(&mut self, _dt: Duration, _input: &InputState) -> Result<Option<View>> {
        Ok(self.view(Instant::now()))
    }

    fn quit_at(&self) -> Option<u64> {
        None
    }
}

/// Where the pictures go.
pub trait Presenter {
    /// Shows `view` on a target of `size` physical pixels. Returns whether a picture was shown
    /// (`false` when the target could not give a frame this time).
    ///
    /// # Errors
    /// A failure of the graphics layer; it ends the loop.
    fn present(&mut self, view: &View, size: (u32, u32)) -> Result<bool>;
}

/// How the loop ends besides a close request. No key ends it: Escape and every other key are
/// the game's (owner, 2026-12-07).
#[derive(Clone, Copy, Debug, Default)]
pub struct LoopOptions {
    /// End the loop after this many frames.
    pub max_frames: Option<u64>,
}

/// What the loop did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoopStats {
    /// Frames that asked the source for a picture.
    pub frames: u64,
    /// Pictures shown.
    pub presented: u64,
    /// Frames with no picture shown (zero-size target, nothing to draw or no frame available).
    pub skipped: u64,
    /// Simulation ticks the source ran for those frames.
    pub ticks: u64,
    /// The size of the target at the last frame.
    pub size: (u32, u32),
    /// Whether the loop ended because the window was asked to close.
    pub closed: bool,
    /// Whether the loop ended because a `stop` control line (or the end of the control input)
    /// asked it to.
    pub stopped: bool,
    /// The tick that asked to quit, when the loop ended after the frame that ran it (GS-2b).
    pub quit: Option<u64>,
}

/// A source and a presenter driven frame by frame.
pub struct WindowLoop<S, P> {
    source: S,
    presenter: P,
    options: LoopOptions,
    stats: LoopStats,
    failure: Option<AtlasError>,
    /// A `pause` line stopped the ticks.
    paused: bool,
    /// The `step` lines not run yet.
    steps: u32,
    /// The time scale, percent: the source is given this share of each frame's time.
    scale: u16,
    /// The fit of the last picture: where the pointer is in it.
    fit: ViewFit,
    /// The simulation on a thread of its own.
    beside: Option<Beside>,
}

/// What the loop keeps of a simulation on a thread of its own ([`WindowLoop::pipelined`]).
struct Beside {
    line: SimLine,
    /// What was held through a block of this thread.
    kept: crate::kept_keys::KeptKeys,
    /// The last picture and the size it was drawn at: a frame with no newer one draws it again
    /// when the window changed its size.
    last: Option<(View, (u32, u32))>,
}

impl Beside {
    /// The input of a frame at the time `scale`, when it is not `input` as it is: after a block
    /// what was held before it stays away from the game.
    fn begin(
        &mut self,
        scale: u16,
        events: &[PlatformEvent],
        input: &InputState,
    ) -> Option<InputState> {
        self.kept.pressed_again(events);
        if self.line.begin(scale) {
            return Some(self.kept.after_block(input));
        }
        self.kept.game_input(false, input)
    }
}

impl<S: ViewSource + Send + 'static, P: Presenter> WindowLoop<Pipelined<S>, P> {
    /// A loop over a source on a thread of its own: a frame costs the longer of the tick and the
    /// picture, and a window whose thread the system holds loses no tick.
    #[must_use]
    pub fn pipelined(source: Pipelined<S>, presenter: P, options: LoopOptions) -> Self {
        let beside = Some(Beside {
            line: source.line(),
            kept: crate::kept_keys::KeptKeys::default(),
            last: None,
        });
        Self {
            beside,
            ..Self::new(source, presenter, options)
        }
    }

    /// The source, the loop over.
    #[cfg(all(test, feature = "project"))]
    pub(crate) fn into_source(self) -> Pipelined<S> {
        self.source
    }
}

impl<S: ViewSource, P: Presenter> WindowLoop<S, P> {
    /// A loop over `source` and `presenter`.
    #[must_use]
    pub fn new(source: S, presenter: P, options: LoopOptions) -> Self {
        Self {
            source,
            presenter,
            options,
            stats: LoopStats::default(),
            failure: None,
            paused: false,
            steps: 0,
            scale: SCALE_NORMAL,
            fit: ViewFit::default(),
            beside: None,
        }
    }

    /// Waits for what a simulation on a thread of its own still runs, counts its ticks and holds
    /// it until the next frame, so [`LoopStats::ticks`] is the tick of the run. A failed tick is
    /// the failure of the loop.
    pub(crate) fn settle(&mut self) {
        if let Some(beside) = &self.beside {
            match beside.line.settle() {
                Ok(ticks) => self.stats.ticks += u64::from(ticks),
                Err(error) => self.failure = Some(error),
            }
        }
    }

    /// The loop ends well, unless the last ticks failed.
    fn end(&mut self) -> Flow {
        self.settle();
        Flow::Exit
    }

    /// Shows the last picture again when the source had no newer one and the window has another
    /// size than it was drawn at.
    fn again(&mut self, size: (u32, u32)) -> Result<bool> {
        if let Some((view, drawn)) = self.beside.as_mut().and_then(|b| b.last.as_mut()) {
            if *drawn != size && size.0 > 0 && size.1 > 0 {
                *drawn = size;
                return self.presenter.present(view, size);
            }
        }
        Ok(false)
    }

    /// The picture `view` was drawn at `size`.
    fn keep(&mut self, view: View, size: (u32, u32)) {
        if let Some(beside) = self.beside.as_mut() {
            beside.last = Some((view, size));
        }
    }

    /// Whether a control line paused the run.
    #[must_use]
    pub fn paused(&self) -> bool {
        self.paused
    }

    /// What the loop did so far.
    #[must_use]
    pub fn stats(&self) -> LoopStats {
        self.stats
    }

    /// The source.
    #[must_use]
    pub fn source(&self) -> &S {
        &self.source
    }

    /// The source, to change it between frames.
    pub fn source_mut(&mut self) -> &mut S {
        &mut self.source
    }

    /// The presenter.
    #[must_use]
    pub fn presenter(&self) -> &P {
        &self.presenter
    }

    /// The presenter, mutably.
    pub fn presenter_mut(&mut self) -> &mut P {
        &mut self.presenter
    }

    /// The error that ended the loop, once.
    pub fn take_failure(&mut self) -> Option<AtlasError> {
        self.failure.take()
    }

    /// Records a failure outside a frame (the graphics could not start); the next frame ends the
    /// loop.
    pub fn fail(&mut self, error: AtlasError) {
        self.failure = Some(error);
    }

    fn run(&mut self, ctx: &FrameContext<'_>, input: &InputState) -> Result<()> {
        self.stats.size = ctx.size;
        self.stats.frames += 1;
        let game = self
            .beside
            .as_mut()
            .and_then(|b| b.begin(self.scale, ctx.events, input));
        let input = game.as_ref().unwrap_or(input);
        // The game, its interface and its overlay read the pointer in pixels of the picture they
        // draw: in a window with bars its corner is not the window's.
        let picture = self.fit.picture(ctx.size);
        let moved = ((picture.x, picture.y) != (0, 0))
            .then(|| input.seen_from(f64::from(picture.x), f64::from(picture.y)));
        let input = moved.as_ref().unwrap_or(input);
        // Steps asked before a resume in the same frame still run, in place of the frame's time.
        let steps = std::mem::take(&mut self.steps);
        let view = if self.paused || steps > 0 {
            self.source.paused_view(ctx.delta, steps, input)?
        } else {
            let scaled = ctx.delta * u32::from(self.scale) / u32::from(SCALE_NORMAL);
            self.source.next_view(scaled, input)?
        };
        let mut shown = false;
        if let Some(view) = view {
            self.stats.ticks += u64::from(view.ticks);
            self.fit = view.snapshot.fit;
            if ctx.size.0 > 0 && ctx.size.1 > 0 {
                shown = self.presenter.present(&view, ctx.size)?;
            }
            self.keep(view, ctx.size);
        } else {
            shown = self.again(ctx.size)?;
        }
        if shown {
            self.stats.presented += 1;
        } else {
            self.stats.skipped += 1;
        }
        self.source.between_frames();
        Ok(())
    }
}

impl<S: ViewSource, P: Presenter> WindowLoop<S, P> {
    /// One frame of a run that reads control lines: every waiting line is applied first, as a
    /// headless controlled run does: `pause` stops the ticks (`atlas run: paused at tick N` to
    /// `out`), `step` while paused runs one tick, `resume` ticks again (`atlas run: resumed at
    /// tick N`), `stop` ends the loop before the frame ([`LoopStats::stopped`]), `scale N` gives
    /// the source N percent of each frame's time from now on (`atlas run: scale N at tick T`);
    /// a line with no meaning in the state is ignored. While paused the picture is still drawn
    /// ([`ViewSource::paused_view`]), so the overlay stays usable. With [`Controls::errors`] the
    /// run's diagnostic lines of the frame go to `out`, `pause-on-error on|off` switches pause on
    /// error, and a frame whose ticks logged an error ends paused
    /// ([`ErrorHit::line`](crate::ErrorHit::line) to `out`).
    pub fn frame_controlled(
        &mut self,
        ctx: &FrameContext<'_>,
        input: &InputState,
        controls: &mut Controls<'_>,
    ) -> Flow {
        if self.failure.is_some() {
            return Flow::Exit;
        }
        if let Some(errors) = &controls.errors {
            errors.forward();
        }
        while let Some(control) = (controls.poll)() {
            // The lines name the tick the run is at.
            self.settle();
            match control {
                Control::Stop => {
                    self.stats.stopped = true;
                    (controls.out)(format!("{STOPPED_AT}{}", self.stats.ticks));
                    return Flow::Exit;
                }
                Control::Pause if !self.paused => {
                    self.paused = true;
                    (controls.out)(format!("atlas run: paused at tick {}", self.stats.ticks));
                }
                Control::Resume if self.paused => {
                    self.paused = false;
                    let at = self.stats.ticks + u64::from(self.steps);
                    (controls.out)(format!("atlas run: resumed at tick {at}"));
                }
                Control::Step if self.paused => self.steps = self.steps.saturating_add(1),
                Control::Scale(scale) if scale != self.scale => {
                    self.scale = scale;
                    let at = self.stats.ticks + u64::from(self.steps);
                    (controls.out)(format!("atlas run: scale {scale} at tick {at}"));
                }
                Control::PauseOnError(on) => {
                    if let Some(errors) = &controls.errors {
                        errors.set(on);
                    }
                }
                Control::Pause | Control::Resume | Control::Step | Control::Scale(_) => {}
            }
        }
        let flow = self.frame_inner(ctx, input);
        if let Some(errors) = &controls.errors {
            // Settled first: no tick runs after the one of the error, and its line is there.
            let hit = errors.waiting().then(|| {
                self.settle();
                errors.take()
            });
            for line in errors.take_lines() {
                (controls.out)(line);
            }
            // An error in a step while paused leaves the run paused.
            if let Some(hit) = hit.flatten() {
                if !self.paused {
                    self.paused = true;
                    (controls.out)(hit.line());
                }
            }
        }
        flow
    }
}

impl<S: ViewSource, P: Presenter> App for WindowLoop<S, P> {
    fn frame(&mut self, ctx: &FrameContext<'_>, input: &InputState) -> Flow {
        self.frame_inner(ctx, input)
    }
}

impl<S: ViewSource, P: Presenter> WindowLoop<S, P> {
    fn frame_inner(&mut self, ctx: &FrameContext<'_>, input: &InputState) -> Flow {
        if self.failure.is_some() {
            return Flow::Exit;
        }
        if ctx
            .events
            .iter()
            .any(|e| matches!(e, PlatformEvent::CloseRequested))
        {
            self.stats.closed = true;
            return self.end();
        }
        if let Err(error) = self.run(ctx, input) {
            self.failure = Some(error);
            return Flow::Exit;
        }
        // The frame that ran the quitting tick was shown; the loop ends after it.
        if let Some(tick) = self.source.quit_at() {
            self.stats.quit = Some(tick);
            return self.end();
        }
        match self.options.max_frames {
            Some(max) if self.stats.frames >= max => self.end(),
            _ => Flow::Continue,
        }
    }
}
