//! Tests of the window run whose simulation has a thread of its own (RR-21): a blocked window
//! thread loses no tick and holds no key, the input of a tick is the one of the direct run, a
//! slow tick does not hold the window, and the run ends, pauses and fails as the direct one.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atlas_core::{AtlasError, FixedTime, Result};
use atlas_platform::{ButtonState, Flow, FrameDriver, InputState, Key, PlatformEvent};

use crate::pipelined::{Pipelined, Place, Turn, BLOCKED};
use crate::project::{run_project, Project};
use crate::sim::RESUME;
use crate::window_loop_tests::{errors_frame, Counter, Recorder};
use crate::{
    Control, ErrorPause, LoopOptions, ProjectSource, Simulation as _, View, ViewSource, WindowLoop,
};

mod template {
    //! The setup of the native template, compiled from the same text the template writes.
    use crate::project::reflect;
    use crate::project::{LocalTransform, Project, System, TickInput};

    include!("native_template_setup.rs");

    pub(super) fn run(project: &mut Project) {
        setup(project);
    }
}

/// A guard against a hang only, never a speed claim.
const HANG: Duration = Duration::from_mins(5);
/// The block of a test whose window is never blocked, however slow the machine.
const NEVER: Duration = Duration::from_hours(24);
/// Ticks a second of the sources here.
const RATE: u32 = 50;
/// The time of a frame of the scripts.
const FRAME: Duration = Duration::from_millis(16);

const W: Key = Key::Char('W');
const D: Key = Key::Char('D');

fn step() -> Duration {
    Duration::from_secs(1) / RATE
}

/// Waits for `done`, never longer than [`HANG`].
fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < HANG, "{what}");
        std::thread::yield_now();
    }
}

fn key(key: Key, state: ButtonState, repeat: bool) -> PlatformEvent {
    PlatformEvent::Key { key, state, repeat }
}

fn press(k: Key) -> PlatformEvent {
    key(k, ButtonState::Pressed, false)
}

fn release(k: Key) -> PlatformEvent {
    key(k, ButtonState::Released, false)
}

/// What the ticks of a [`Ticks`] saw, shared with the test.
#[derive(Clone, Default)]
struct Seen(Arc<Mutex<Log>>);

#[derive(Default)]
struct Log {
    /// Whether W and D were held, tick by tick.
    keys: Vec<(bool, bool)>,
    /// The time of every frame the source was given.
    times: Vec<Duration>,
}

impl Seen {
    fn ticks(&self) -> usize {
        self.0.lock().unwrap().keys.len()
    }

    fn keys(&self) -> Vec<(bool, bool)> {
        self.0.lock().unwrap().keys.clone()
    }
}

/// What a tick of [`Ticks`] does.
type OnTick = Box<dyn FnMut(u64) -> Result<()> + Send>;

/// A source with a fixed clock whose ticks log the keys held.
struct Ticks {
    time: FixedTime,
    seen: Seen,
    ran: u64,
    quit_after: Option<u64>,
    /// As a project source: no tick runs while an error waits for the loop.
    errors: Option<Arc<ErrorPause>>,
    on_tick: OnTick,
}

impl Ticks {
    fn new(seen: &Seen) -> Self {
        Self {
            time: FixedTime::new(RATE).unwrap(),
            seen: seen.clone(),
            ran: 0,
            quit_after: None,
            errors: None,
            on_tick: Box::new(|_| Ok(())),
        }
    }

    fn run(&mut self, due: u32, input: &InputState) -> Result<Option<View>> {
        let mut ticks = 0;
        let errors = self.errors.clone();
        let waiting = || errors.as_ref().is_some_and(|e| e.waiting());
        while ticks < due && self.quit_at().is_none() && !waiting() {
            (self.on_tick)(self.ran)?;
            self.ran += 1;
            ticks += 1;
            let held = (input.key_down(W), input.key_down(D));
            self.seen.0.lock().unwrap().keys.push(held);
        }
        Ok(Some(View {
            ticks,
            alpha: 1.0,
            snapshot: Counter { ticks: self.ran }.extract(),
        }))
    }
}

impl ViewSource for Ticks {
    fn next_view(&mut self, dt: Duration, input: &InputState) -> Result<Option<View>> {
        self.seen.0.lock().unwrap().times.push(dt);
        let due = self.time.advance(dt.as_secs_f64());
        self.run(due, input)
    }

    fn paused_view(&mut self, _: Duration, steps: u32, input: &InputState) -> Result<Option<View>> {
        self.run(steps, input)
    }

    fn quit_at(&self) -> Option<u64> {
        self.quit_after.filter(|after| self.ran > *after)
    }
}

/// The loop of `source` on a simulation thread whose window counts as blocked after `blocked`.
fn looped<S: ViewSource + Send + 'static>(
    source: S,
    blocked: Duration,
) -> WindowLoop<Pipelined<S>, Recorder> {
    let source = Pipelined::spawn_until(source, step(), blocked, |_| {}).unwrap();
    WindowLoop::pipelined(source, Recorder::default(), LoopOptions::default())
}

/// A window blocked for a second and more: `None` when the machine starved the test meanwhile
/// (the simulation then takes it for a sleep, RR-8, and rightly makes up no time).
fn blocked_once() -> Option<()> {
    let seen = Seen::default();
    let mut lp = looped(Ticks::new(&seen), BLOCKED);
    let mut driver = FrameDriver::new((640, 480), 1.0);
    let start = Instant::now();
    driver.push(press(W));
    assert_eq!(driver.step(&mut lp, step()), Flow::Continue);
    // The window thread is held: no frame, while the ticks go on.
    until("the ticks stopped with the window", || {
        seen.ticks() > RATE as usize
    });
    // It is back with the time it was away, and W still held as far as it knows.
    let away = start.elapsed();
    driver.step(&mut lp, away);
    lp.settle();
    let latest = start.elapsed();
    let ticks = lp.stats().ticks;
    let keys = seen.keys();
    if seen
        .0
        .lock()
        .unwrap()
        .times
        .iter()
        .any(|dt| *dt == RESUME * 2)
    {
        return None;
    }
    let whole = |time: Duration| (step() + time).as_secs_f64() * f64::from(RATE);
    let (least, most) = (whole(away) - 1.5, whole(latest) + 0.5);
    assert!(ticks as f64 >= least, "{ticks} ticks ran, {least} were due");
    assert!(
        ticks as f64 <= most,
        "{ticks} ticks ran, {most} were due: the block was counted twice"
    );
    assert_eq!(ticks as usize, keys.len(), "the loop counts them all");
    // Held before the block, let go in it, and not held again by the return.
    assert_eq!(keys[0], (true, false));
    assert!(
        keys[1..].iter().all(|k| *k == (false, false)),
        "a key was held through the block: {keys:?}"
    );
    driver.step(&mut lp, step());
    assert_eq!(seen.keys().last(), Some(&(false, false)), "still away");
    // The system swallowed the release: the next press of the key counts at once.
    for _ in 0..100 {
        driver.push(press(W));
        driver.step(&mut lp, step());
        lp.settle();
    }
    let pressed = seen.keys().last().copied();
    assert_eq!(
        pressed,
        Some((true, false)),
        "a key pressed again does nothing"
    );
    Some(())
}

#[test]
fn a_blocked_window_thread_loses_no_tick() {
    let start = Instant::now();
    while blocked_once().is_none() {
        assert!(start.elapsed() < HANG, "the machine starves every try");
    }
}

/// The events before each frame of the scripts: W and D pressed, tapped and let go, some
/// between two ticks.
fn script(frame: u64) -> Vec<PlatformEvent> {
    match frame {
        3 => vec![press(W)],
        9 | 21 => vec![press(D)],
        10 | 20 => vec![release(W)],
        14 => vec![press(W), release(D)],
        15 => vec![key(W, ButtonState::Pressed, true)],
        _ => Vec::new(),
    }
}

/// `frames` frames of `lp` with the events of [`script`]; `after` hears each one end.
fn drive<S: ViewSource>(
    lp: &mut WindowLoop<S, Recorder>,
    frames: u64,
    mut after: impl FnMut(u64),
) -> Flow {
    let mut driver = FrameDriver::new((640, 480), 1.0);
    for frame in 0..frames {
        for event in script(frame) {
            driver.push(event);
        }
        if driver.step(lp, FRAME) == Flow::Exit {
            return Flow::Exit;
        }
        after(frame);
    }
    Flow::Continue
}

#[test]
fn input_of_tick_n_reaches_tick_n_through_the_queue() {
    let direct = Seen::default();
    let mut lp = WindowLoop::new(
        Ticks::new(&direct),
        Recorder::default(),
        LoopOptions::default(),
    );
    drive(&mut lp, 40, |_| {});
    // Every tick but the first frame's ends only after the frame that asked for it did: the
    // window goes on while a slow tick runs, and still each tick has the input of its frame.
    let (queued, ended) = (Seen::default(), Arc::new(AtomicU64::new(0)));
    let mut source = Ticks::new(&queued);
    let frames = Arc::clone(&ended);
    let mut asked = 0;
    source.on_tick = Box::new(move |tick| {
        // The ticks are 20 ms apart and the frames 16: the frame of the tick, counted from 1.
        let frame = ((tick + 1) * 20).div_ceil(16);
        asked = frame.max(asked);
        until("the window waits for a slow tick", || {
            frames.load(Ordering::Acquire) >= asked
        });
        Ok(())
    });
    let mut lp = looped(source, NEVER);
    drive(&mut lp, 40, |frame| {
        ended.store(frame + 1, Ordering::Release);
    });
    lp.settle();
    assert_eq!(queued.keys(), direct.keys());
    assert!(direct.keys().contains(&(true, true)));
    assert_eq!(lp.stats().ticks, direct.ticks() as u64);
}

/// A native project made by the template (the keys move its walker), removed on drop.
struct Game(PathBuf);

impl Game {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "atlas-runtime-pipelined-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        atlas_project::create_native_project(&root.join("game"), &root).unwrap();
        Self(root)
    }

    fn source(&self, threads: usize) -> ProjectSource {
        let setup = |project: &mut Project| {
            template::run(project);
            project.threads(threads);
        };
        ProjectSource::new(run_project(&self.0.join("game"), setup).unwrap()).unwrap()
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_pipelined_window_run_equals_the_direct_run_hash() {
    let game = Game::new();
    let options = LoopOptions::default;
    let mut direct = WindowLoop::new(game.source(1), Recorder::default(), options());
    drive(&mut direct, 60, |_| {});
    let expected = direct.source_mut().run_mut().report().unwrap();
    assert!(expected.ticks > 50);
    let mut still = WindowLoop::new(game.source(1), Recorder::default(), options());
    let mut driver = FrameDriver::new((640, 480), 1.0);
    for _ in 0..60 {
        driver.step(&mut still, FRAME);
    }
    let unmoved = still.source_mut().run_mut().report().unwrap();
    assert_ne!(expected.hash, unmoved.hash, "the keys move the walker");
    for threads in [1, 2, 4, 8] {
        let mut lp = looped(game.source(threads), NEVER);
        assert_eq!(drive(&mut lp, 60, |_| {}), Flow::Continue);
        lp.settle();
        assert_eq!(lp.stats().ticks, expected.ticks, "{threads} threads");
        let mut source = lp.into_source().finish().unwrap();
        assert_eq!(source.run_mut().report().unwrap(), expected, "{threads}");
    }
}

#[test]
fn control_lines_say_the_true_tick_of_a_pipelined_run() {
    use Control::{Pause, Resume, Step, Stop};
    let seen = Seen::default();
    let mut lp = looped(Ticks::new(&seen), NEVER);
    let mut driver = FrameDriver::new((640, 480), 1.0);
    let mut lines = Vec::new();
    let mut frame = |lp: &mut WindowLoop<_, _>, waiting: &[Control]| {
        let mut queue: VecDeque<Control> = waiting.iter().copied().collect();
        let mut poll = || queue.pop_front();
        errors_frame(&mut driver, lp, &mut poll, &mut lines, None)
    };
    for _ in 0..5 {
        frame(&mut lp, &[]);
    }
    frame(&mut lp, &[Pause]);
    let at = seen.ticks();
    frame(&mut lp, &[]);
    assert_eq!(seen.ticks(), at, "a tick ran while paused");
    frame(&mut lp, &[Step, Step]);
    frame(&mut lp, &[Resume]);
    assert_eq!(frame(&mut lp, &[Stop]), Flow::Exit);
    let end = seen.ticks();
    assert_eq!(
        lines,
        [
            format!("atlas run: paused at tick {at}"),
            format!("atlas run: resumed at tick {}", at + 2),
            format!("atlas run: stopped at tick {end}"),
        ]
    );
    assert_eq!(lp.stats().ticks, end as u64);
}

#[test]
fn a_pipelined_run_pauses_at_the_tick_of_the_error() {
    let errors = Arc::new(ErrorPause::default());
    let seen = Seen::default();
    let mut source = Ticks::new(&seen);
    let noted = Arc::clone(&errors);
    source.errors = Some(Arc::clone(&errors));
    source.on_tick = Box::new(move |tick| {
        if tick == 5 {
            let error = AtlasError::InvalidArgument("boom".into()).to_diagnostic();
            noted.note(tick, &[], &[error]);
        }
        Ok(())
    });
    let mut lp = looped(source, NEVER);
    let mut driver = FrameDriver::new((640, 480), 1.0);
    let mut lines = Vec::new();
    let mut on = vec![Control::PauseOnError(true)];
    let start = Instant::now();
    while !lp.paused() {
        assert!(start.elapsed() < HANG);
        // One tick a frame at most, so the frame of the error ends at its tick.
        let mut poll = || on.pop();
        errors_frame(&mut driver, &mut lp, &mut poll, &mut lines, Some(&errors));
    }
    lp.settle();
    assert_eq!(seen.ticks(), 6, "{lines:?}");
    assert_eq!(lp.stats().ticks, 6);
}

#[test]
fn a_pipelined_run_quits_after_the_frame_of_the_tick_is_shown() {
    let mut source = Ticks::new(&Seen::default());
    source.quit_after = Some(20);
    let mut lp = looped(source, NEVER);
    let mut driver = FrameDriver::new((64, 48), 1.0);
    let start = Instant::now();
    while driver.step(&mut lp, FRAME) == Flow::Continue {
        assert!(start.elapsed() < HANG, "the run never quit");
    }
    let stats = lp.stats();
    assert_eq!((stats.quit, stats.ticks), (Some(20), 21));
    assert_eq!(lp.presenter().last_tick(), Some(21), "its frame is shown");
}

#[test]
fn a_failed_or_panicked_tick_ends_the_pipelined_run_as_the_direct_one() {
    let mut source = Ticks::new(&Seen::default());
    source.on_tick = Box::new(|tick| match tick {
        3 => Err(AtlasError::InvalidArgument("broken".into())),
        _ => Ok(()),
    });
    let mut lp = looped(source, NEVER);
    assert_eq!(drive(&mut lp, 40, |_| {}), Flow::Exit);
    let error = lp.take_failure().unwrap();
    assert!(error.to_string().contains("broken"), "{error}");

    let mut source = Ticks::new(&Seen::default());
    source.on_tick = Box::new(|_| std::panic::resume_unwind(Box::new("torn page")));
    let mut lp = looped(source, NEVER);
    let ended = catch_unwind(AssertUnwindSafe(|| drive(&mut lp, 40, |_| {})));
    let reason = ended.unwrap_err();
    assert_eq!(reason.downcast_ref::<&str>(), Some(&"torn page"));
}

/// Only a window thread that went back to the system is blocked: a picture that takes long (a
/// stuck one is a hang), a paused run, a settled one and one that ended never tick alone.
#[test]
fn only_a_window_between_two_frames_is_blocked() {
    let start = Instant::now();
    let (blocked, step) = (Duration::from_millis(250), Duration::from_millis(20));
    let turn = |place, paused, ended| Turn {
        place,
        paused,
        ended,
        alone: false,
        scale: 100,
    };
    let due = |turn: &Turn, ms| turn.due(start + Duration::from_millis(ms), (blocked, step));
    let mut between = turn(Place::Between(start), false, false);
    assert_eq!(due(&between, 100), Some(Duration::from_millis(150)));
    assert_eq!(due(&between, 250), Some(Duration::ZERO));
    // Once alone it ticks at the pace of the run, at its time scale.
    between.alone = true;
    assert_eq!(due(&between, 5), Some(Duration::from_millis(15)));
    between.scale = 200;
    assert_eq!(due(&between, 5), Some(Duration::from_millis(5)));
    let hour = 3_600_000;
    assert_eq!(due(&turn(Place::Frame, false, false), hour), None);
    assert_eq!(due(&turn(Place::Held, false, false), hour), None);
    let at = Place::Between(start);
    assert_eq!(due(&turn(at, true, false), hour), None);
    assert_eq!(due(&turn(at, false, true), hour), None);
}

/// The simulation asks its source to serve what waits for it (a lost device) before every frame.
#[test]
fn every_frame_serves_first() {
    let served = Arc::new(AtomicBool::new(false));
    let mut source = Ticks::new(&Seen::default());
    let seen = Arc::clone(&served);
    source.on_tick = Box::new(move |_| {
        assert!(seen.swap(false, Ordering::Relaxed), "not served");
        Ok(())
    });
    let serve = move |_: &mut Ticks| served.store(true, Ordering::Relaxed);
    let source = Pipelined::spawn_until(source, step(), NEVER, serve).unwrap();
    let mut lp = WindowLoop::pipelined(source, Recorder::default(), LoopOptions::default());
    assert_eq!(drive(&mut lp, 10, |_| {}), Flow::Continue);
    lp.settle();
    assert!(lp.take_failure().is_none());
}

/// A frame with no newer picture draws the last one again when the window has another size.
#[test]
fn a_resize_is_drawn_while_a_tick_runs() {
    let (free, held) = (Arc::new(AtomicBool::new(false)), Seen::default());
    let mut source = Ticks::new(&held);
    let gate = Arc::clone(&free);
    source.on_tick = Box::new(move |tick| {
        until("the gate stays shut", || {
            tick == 0 || gate.load(Ordering::Relaxed)
        });
        Ok(())
    });
    let mut lp = looped(source, NEVER);
    let mut driver = FrameDriver::new((640, 480), 1.0);
    driver.step(&mut lp, step());
    assert_eq!(lp.stats().presented, 1);
    let (width, height) = (800, 600);
    driver.push(PlatformEvent::Resized { width, height });
    driver.step(&mut lp, step());
    let (stats, shown) = (lp.stats(), lp.presenter().last_tick());
    // Before a check can fail: the end of the loop waits for the tick.
    free.store(true, Ordering::Relaxed);
    assert_eq!((stats.presented, stats.size), (2, (800, 600)));
    assert_eq!(shown, Some(1), "the picture it had");
}

/// The frame after a block: what was held before it is away until it is let go or pressed again,
/// a press that came with the frame is the game's, and the way of the pointer is not.
#[test]
fn what_was_held_through_a_block_stays_away() {
    use atlas_platform::MouseButton::{Left, Right};
    let button = |button, state| PlatformEvent::MouseButton { button, state };
    let mut raw = InputState::default();
    raw.apply(&press(W));
    raw.apply(&button(Left, ButtonState::Pressed));
    raw.begin_frame();
    raw.apply(&press(D));
    raw.apply(&button(Right, ButtonState::Pressed));
    raw.apply(&PlatformEvent::MouseMove { x: 5.0, y: 6.0 });
    raw.apply(&PlatformEvent::MouseDelta { dx: 90.0, dy: 9.0 });
    let mut kept = crate::kept_keys::KeptKeys::default();
    let game = kept.after_block(&raw);
    assert_eq!((game.key_down(W), game.key_down(D)), (false, true));
    assert_eq!(
        (game.mouse_down(Left), game.mouse_down(Right)),
        (false, true)
    );
    assert_eq!(
        (game.mouse_position(), game.mouse_delta()),
        ((5.0, 6.0), (0.0, 0.0))
    );
    raw.begin_frame();
    let held = |kept: &mut crate::kept_keys::KeptKeys, raw: &InputState| {
        let game = kept.game_input(false, raw);
        let game = game.as_ref().unwrap_or(raw);
        (game.key_down(W), game.mouse_down(Left))
    };
    assert_eq!(held(&mut kept, &raw), (false, false));
    kept.pressed_again(&[key(W, ButtonState::Pressed, true)]);
    assert_eq!(held(&mut kept, &raw), (true, false));
    kept.pressed_again(&[button(Left, ButtonState::Pressed)]);
    assert_eq!(held(&mut kept, &raw), (true, true));
}
