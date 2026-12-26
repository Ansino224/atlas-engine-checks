//! The window run whose simulation has a thread of its own (RR-21): [`Pipelined`] moves a
//! [`ViewSource`] to the thread `atlas-simulation` and is the source of the window's loop.
//!
//! **A frame.** The window asks for a frame with its time and its input and goes on with the
//! newest picture there is: this frame's when it is ready within [`PICTURE_WAIT`], else the one of
//! the frame before, drawn while the ticks of this one run. A frame then costs the longer of the
//! tick and the picture, not both. One frame at most is in flight: the next one waits for it, so a
//! simulation slower than the window gets longer frames, never a longer queue. The simulation runs
//! the frames whole and in order, each tick with the input of the frame that made it due: the
//! ticks are those of the direct run, and so is the world.
//!
//! **A block.** The window system may keep the window's thread between two frames (Windows does
//! while a person drags or resizes the window). After [`BLOCKED`] the simulation goes on alone: it
//! makes up the time that passed and ticks at the pace of the run, with every held key and button
//! let go, because the system swallows their releases. The next frame gives the time that was not
//! made up, and what was held before the block stays away from the game until it is pressed again
//! ([`KeptKeys`](crate::kept_keys::KeptKeys)). A window that is in its frame (a long picture),
//! a paused run and one that ended are never blocked.

use std::any::Any;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use atlas_core::{AtlasError, Result};
use atlas_platform::{InputState, PlatformEvent};

use crate::sim::{MAX_CATCH_UP, RESUME};
use crate::window_loop::SCALE_NORMAL;
use crate::{View, ViewSource};

/// Without a frame for this long after the last one ended, the window's thread is blocked.
pub(crate) const BLOCKED: Duration = Duration::from_millis(250); // fixed: past the pause between frames of a window at 5 a second, short of what a person waits for
/// How long a frame waits for its own picture before it draws the one of the frame before.
const PICTURE_WAIT: Duration = Duration::from_millis(2); // fixed: an eighth of a frame at 60 Hz: a light game shows its input in the same frame

/// Where the window's thread is.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Place {
    /// In a frame.
    Frame,
    /// Between two frames, all the time before this instant given to the simulation.
    Between(Instant),
    /// The loop settled the run: no tick before the next frame.
    Held,
}

/// Whose turn it is to make the simulation tick.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Turn {
    pub(crate) place: Place,
    /// The last frame was a paused one.
    pub(crate) paused: bool,
    /// The run failed or quit.
    pub(crate) ended: bool,
    /// The simulation ticks alone since the last frame.
    pub(crate) alone: bool,
    /// The time scale, percent.
    pub(crate) scale: u16,
}

impl Turn {
    /// How long from `now` until the simulation ticks alone; `None`: not before the next frame.
    pub(crate) fn due(
        &self,
        now: Instant,
        (blocked, step): (Duration, Duration),
    ) -> Option<Duration> {
        let Place::Between(at) = self.place else {
            return None;
        };
        if self.paused || self.ended {
            return None;
        }
        let wait = if self.alone {
            step * u32::from(SCALE_NORMAL) / u32::from(self.scale)
        } else {
            blocked
        };
        Some(wait.saturating_sub(now.saturating_duration_since(at)))
    }

    /// The time of the run in `real` time.
    fn scaled(&self, real: Duration) -> Duration {
        real * u32::from(self.scale) / u32::from(SCALE_NORMAL)
    }
}

/// A frame the window asks for.
struct Ask {
    dt: Duration,
    /// The steps of a paused frame.
    steps: Option<u32>,
    input: InputState,
}

/// The answer to a frame.
struct Answer {
    view: Option<View>,
    quit: Option<u64>,
}

struct State {
    turn: Turn,
    ask: Option<Box<Ask>>,
    /// A frame is asked and not answered.
    busy: bool,
    /// The window ended its frame and the source was not told.
    ended_frame: bool,
    /// The newest answer the window did not take.
    answer: Option<Answer>,
    /// The time the simulation made up alone, not yet taken from the frames.
    made: Duration,
    /// The ticks run that no picture said yet.
    ticks: u32,
    failure: Option<AtlasError>,
    panic: Option<Box<dyn Any + Send>>,
    /// The thread is to end, or has.
    over: bool,
}

/// What the simulation's thread does next.
enum Work {
    Frame(Box<Ask>),
    EndedFrame,
    /// Ticks alone for this much time of the run; `true`: the machine slept, so one tick (RR-8).
    Alone(Duration, bool),
    Over,
}

struct Shared {
    state: Mutex<State>,
    turned: Condvar,
    step: Duration,
    blocked: Duration,
}

/// The line between the window's loop and the simulation's thread.
#[derive(Clone)]
pub(crate) struct SimLine(Arc<Shared>);

impl SimLine {
    fn lock(&self) -> MutexGuard<'_, State> {
        // No code of a source runs under the lock: the state is whole whatever panics.
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let done = f(&mut self.lock());
        self.0.turned.notify_all();
        done
    }

    /// A frame of the window begins, at the time `scale`; whether the simulation went on alone
    /// since the last one.
    pub(crate) fn begin(&self, scale: u16) -> bool {
        self.change(|s| {
            s.turn.place = Place::Frame;
            s.turn.scale = scale;
            std::mem::take(&mut s.turn.alone)
        })
    }

    /// Waits until nothing asked is unanswered and holds the simulation until the next frame;
    /// the ticks run that no picture said.
    ///
    /// # Errors
    /// The error of a failed tick.
    pub(crate) fn settle(&self) -> Result<u32> {
        self.change(|s| s.turn.place = Place::Held);
        let mut s = self.answered(self.lock());
        match s.failure.take() {
            Some(error) => Err(error),
            None => Ok(std::mem::take(&mut s.ticks)),
        }
    }

    /// Waits until nothing asked is unanswered and the simulation is not alone in a tick. A tick
    /// that panicked goes on here, as in a run on this thread.
    fn answered<'a>(&'a self, mut s: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        while s.busy && !s.over {
            s = self
                .0
                .turned
                .wait(s)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if let Some(payload) = s.panic.take() {
            drop(s);
            resume_unwind(payload);
        }
        s
    }

    /// The simulation's side: waits for what to do next.
    fn next(&self) -> Work {
        let mut s = self.lock();
        loop {
            if s.over {
                return Work::Over;
            }
            if let Some(mut ask) = s.ask.take() {
                let made = s.made.min(ask.dt);
                s.made -= made;
                ask.dt -= made;
                return Work::Frame(ask);
            }
            if std::mem::take(&mut s.ended_frame) {
                return Work::EndedFrame;
            }
            let now = Instant::now();
            s = match (s.turn.due(now, (self.0.blocked, self.0.step)), s.turn.place) {
                (Some(Duration::ZERO), Place::Between(at)) => {
                    let gone = now.saturating_duration_since(at);
                    let time = s.turn.scaled(gone);
                    s.turn.place = Place::Between(now);
                    s.turn.alone = true;
                    s.made += time;
                    s.busy = true;
                    return Work::Alone(time, gone > RESUME);
                }
                (Some(wait), _) => {
                    let waited = self.0.turned.wait_timeout(s, wait);
                    waited.unwrap_or_else(PoisonError::into_inner).0
                }
                (None, _) => self
                    .0
                    .turned
                    .wait(s)
                    .unwrap_or_else(PoisonError::into_inner),
            };
        }
    }

    /// The simulation's side: what it did, ready for the window.
    fn answer(&self, done: Result<Option<View>>, quit: Option<u64>, alone: bool) {
        self.change(|s| {
            s.busy = false;
            match done {
                Ok(view) => {
                    s.ticks += view.as_ref().map_or(0, |v| v.ticks);
                    s.turn.ended |= quit.is_some();
                    if !alone {
                        s.answer = Some(Answer { view, quit });
                    }
                }
                Err(error) => {
                    s.turn.ended = true;
                    s.failure = Some(error);
                }
            }
        });
    }

    /// The window is back in the middle of the time made up alone: `rest` is the frame's.
    fn back(&self, rest: Duration) -> bool {
        self.change(|s| {
            let back = !matches!(s.turn.place, Place::Between(_));
            if back {
                s.made = s.made.saturating_sub(rest);
            }
            back
        })
    }
}

/// A [`ViewSource`] on a thread of its own, as the source of the window's loop
/// ([`WindowLoop::pipelined`](crate::WindowLoop::pipelined)); see the module page of
/// `atlas-runtime`, *The window run on two threads*.
pub struct Pipelined<S> {
    line: SimLine,
    thread: Option<JoinHandle<Option<S>>>,
    /// A picture was made: a frame may be drawn without its own.
    begun: bool,
    quit: Option<u64>,
}

impl<S: ViewSource + Send + 'static> Pipelined<S> {
    /// Moves `source`, whose ticks are `step` of time apart, to a thread of its own; `serve` runs
    /// there before every frame of it.
    ///
    /// # Errors
    /// `InvalidArgument` if the thread cannot start.
    pub fn spawn(
        source: S,
        step: Duration,
        serve: impl FnMut(&mut S) + Send + 'static,
    ) -> Result<Self> {
        Self::spawn_until(source, step, BLOCKED, serve)
    }

    /// [`Pipelined::spawn`] of a window that is blocked after `blocked` without a frame.
    pub(crate) fn spawn_until(
        source: S,
        step: Duration,
        blocked: Duration,
        serve: impl FnMut(&mut S) + Send + 'static,
    ) -> Result<Self> {
        let line = SimLine(Arc::new(Shared {
            state: Mutex::new(State {
                turn: Turn {
                    place: Place::Held,
                    paused: false,
                    ended: false,
                    alone: false,
                    scale: SCALE_NORMAL,
                },
                ask: None,
                busy: false,
                ended_frame: false,
                answer: None,
                made: Duration::ZERO,
                ticks: 0,
                failure: None,
                panic: None,
                over: false,
            }),
            turned: Condvar::new(),
            step,
            blocked,
        }));
        let own = line.clone();
        let thread = std::thread::Builder::new()
            .name("atlas-simulation".into())
            .spawn(move || {
                let run = AssertUnwindSafe(|| simulate(source, &own, serve));
                match catch_unwind(run) {
                    Ok(source) => Some(source),
                    Err(payload) => {
                        own.change(|s| (s.panic, s.over) = (Some(payload), true));
                        None
                    }
                }
            })
            .map_err(|e| AtlasError::InvalidArgument(format!("the thread cannot start: {e}")))?;
        Ok(Self {
            line,
            thread: Some(thread),
            begun: false,
            quit: None,
        })
    }

    /// The loop's side of the line.
    pub(crate) fn line(&self) -> SimLine {
        self.line.clone()
    }

    /// Ends the thread after the frame it is in and gives the source back.
    ///
    /// # Errors
    /// `Internal` if a tick panicked.
    pub fn finish(mut self) -> Result<S> {
        self.end()
            .ok_or_else(|| AtlasError::Internal("the simulation thread panicked".into()))
    }
}

impl<S> Pipelined<S> {
    fn end(&mut self) -> Option<S> {
        self.line.change(|s| s.over = true);
        self.thread.take()?.join().ok().flatten()
    }

    fn frame(&mut self, ask: Ask) -> Result<Option<View>> {
        let mut s = self.line.answered(self.line.lock());
        if s.failure.is_none() {
            s.turn.paused = ask.steps.is_some();
            (s.ask, s.busy, s.ended_frame) = (Some(Box::new(ask)), true, false);
            self.line.0.turned.notify_all();
            if self.begun {
                // Looked at between yields: a timed wait of Windows ends 15 ms late, which would
                // make every frame wait for its tick.
                let asked = Instant::now();
                while s.busy && !s.over && asked.elapsed() < PICTURE_WAIT {
                    drop(s);
                    std::thread::yield_now();
                    s = self.line.lock();
                }
            }
            if !self.begun || !s.busy {
                s = self.line.answered(s);
            }
        }
        if let Some(error) = s.failure.take() {
            return Err(error);
        }
        let Some(answer) = s.answer.take() else {
            return Ok(None);
        };
        self.begun = true;
        self.quit = answer.quit;
        Ok(answer.view.map(|view| View {
            ticks: std::mem::take(&mut s.ticks),
            ..view
        }))
    }
}

impl<S> ViewSource for Pipelined<S> {
    fn next_view(&mut self, dt: Duration, input: &InputState) -> Result<Option<View>> {
        self.frame(Ask {
            dt,
            steps: None,
            input: input.clone(),
        })
    }

    fn paused_view(
        &mut self,
        dt: Duration,
        steps: u32,
        input: &InputState,
    ) -> Result<Option<View>> {
        self.frame(Ask {
            dt,
            steps: Some(steps),
            input: input.clone(),
        })
    }

    fn quit_at(&self) -> Option<u64> {
        self.quit
    }

    fn between_frames(&self) {
        self.line.change(|s| {
            s.turn.place = Place::Between(Instant::now());
            s.ended_frame = true;
        });
    }
}

impl<S> Drop for Pipelined<S> {
    fn drop(&mut self) {
        let _ = self.end();
    }
}

/// The simulation's thread: frames as the window asks for them, and alone while it is blocked.
fn simulate<S: ViewSource>(mut source: S, line: &SimLine, mut serve: impl FnMut(&mut S)) -> S {
    let mut input = InputState::default();
    let mut released = true;
    loop {
        match line.next() {
            Work::Over => return source,
            Work::EndedFrame => source.between_frames(),
            Work::Frame(ask) => {
                serve(&mut source);
                (input, released) = (ask.input, false);
                let done = match ask.steps {
                    Some(steps) => source.paused_view(ask.dt, steps, &input),
                    None => source.next_view(ask.dt, &input),
                };
                line.answer(done, source.quit_at(), false);
            }
            Work::Alone(time, slept) => {
                serve(&mut source);
                input.begin_frame();
                if !std::mem::replace(&mut released, true) {
                    input.apply(&PlatformEvent::FocusLost);
                }
                let done = alone(&mut source, line, (time, slept), &mut input);
                line.answer(done, source.quit_at(), true);
                source.between_frames();
            }
        }
    }
}

/// Ticks for `time` of the run without the window, in parts the fixed clock takes whole; the
/// picture of the last part, with the ticks of all of them.
fn alone<S: ViewSource>(
    source: &mut S,
    line: &SimLine,
    (time, slept): (Duration, bool),
    input: &mut InputState,
) -> Result<Option<View>> {
    let whole = (line.0.step * MAX_CATCH_UP).min(RESUME);
    // A frame of more than a second is a resume to the source.
    let (mut rest, whole) = if slept {
        (RESUME * 2, RESUME * 2)
    } else {
        (time, whole)
    };
    let mut ticks = 0;
    loop {
        let part = rest.min(whole);
        rest -= part;
        let view = source.next_view(part, input)?;
        ticks += view.as_ref().map_or(0, |v| v.ticks);
        if rest.is_zero() || source.quit_at().is_some() || line.back(rest) {
            return Ok(view.map(|view| View { ticks, ..view }));
        }
        input.begin_frame();
    }
}
