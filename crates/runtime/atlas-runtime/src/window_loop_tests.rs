//! Tests of the window loop without a window: a fake clock paces a frame driver that feeds
//! scripted platform events into a `WindowLoop`.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use atlas_core::{AppBuilder, AtlasError, Profile, Result};
use atlas_math::Vec3;
use atlas_platform::{
    App, ButtonState, Clock, Flow, FrameContext, FrameDriver, FramePacer, InputState, Key,
    PlatformEvent,
};
use atlas_render::{Camera, DrawItem, Light};
use proptest::prelude::*;

use crate::{
    AppLoop, Control, Controls, ErrorPause, LoopOptions, Presenter, SimModule, Simulation,
    Snapshot, SnapshotPipe, View, ViewSource, WindowLoop,
};

/// How long a test waits for the control lines before it calls it hung: a guard against a hang only,
/// never a speed claim (three agents' builds stretched short guards past, 2026-12-06).
const HANG: Duration = Duration::from_mins(5);

/// A clock that only moves when the pacer sleeps or spins.
#[derive(Clone, Default)]
struct FakeClock(Rc<Cell<Duration>>);

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        self.0.get()
    }
    fn sleep(&mut self, duration: Duration) {
        self.0.set(self.0.get() + duration);
    }
    fn spin(&mut self) {
        self.0.set(self.0.get() + Duration::from_micros(1));
    }
}

/// One unit of x per tick.
pub(crate) struct Counter {
    pub(crate) ticks: u64,
}

impl Simulation for Counter {
    fn step(&mut self, _dt: f64) -> Result<()> {
        self.ticks += 1;
        Ok(())
    }

    fn extract(&self) -> Snapshot {
        let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
        let light = Light {
            direction: Vec3::new(0.0, 0.0, -1.0),
            ambient: 0.2,
        };
        let mut s = Snapshot::new(self.ticks, camera, light, [0.0; 4]);
        s.push(
            1,
            DrawItem {
                mesh: 0,
                matrix: atlas_math::Transform::default().matrix(),
                color: [1.0; 4],
                texture: None,
                material: None,
            },
        );
        s
    }
}

fn app_loop(rate: u32) -> AppLoop {
    let pipe = Arc::new(SnapshotPipe::new());
    let app = AppBuilder::new()
        .profile(Profile::Full)
        .fixed_rate(rate)
        .add_module(SimModule::new(
            "counter",
            Counter { ticks: 0 },
            Arc::clone(&pipe),
        ))
        .build()
        .unwrap();
    AppLoop::new(app, pipe)
}

/// Remembers what it was asked to present.
#[derive(Default)]
pub(crate) struct Recorder {
    presented: Vec<(u64, (u32, u32))>,
}

#[cfg(feature = "project")]
impl Recorder {
    /// The tick of the last picture.
    pub(crate) fn last_tick(&self) -> Option<u64> {
        self.presented.last().map(|p| p.0)
    }
}

impl Presenter for Recorder {
    fn present(&mut self, view: &View, size: (u32, u32)) -> Result<bool> {
        self.presented.push((view.snapshot.tick, size));
        Ok(true)
    }
}

/// A source that records what the input state said in each frame and shows nothing.
#[derive(Default)]
struct Probe {
    log: Vec<Vec<bool>>,
    just_pressed: Vec<bool>,
}

const A: Key = Key::Char('A');
const B: Key = Key::Char('B');

impl ViewSource for Probe {
    fn next_view(&mut self, _dt: Duration, input: &InputState) -> Result<Option<View>> {
        self.log.push(
            [A, B, Key::Space]
                .iter()
                .map(|k| input.key_down(*k))
                .collect(),
        );
        self.just_pressed.push(input.key_just_pressed(A));
        Ok(None)
    }

    fn quit_at(&self) -> Option<u64> {
        None
    }
}

fn key(key: Key, state: ButtonState) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state,
        repeat: false,
    }
}

/// Runs one frame per entry of `frames` at `fps`; returns how many frames ran.
fn drive<S: ViewSource, P: Presenter>(
    lp: &mut WindowLoop<S, P>,
    fps: f64,
    frames: Vec<Vec<PlatformEvent>>,
) -> u64 {
    let mut driver = FrameDriver::new((640, 480), 1.0);
    let mut pacer = FramePacer::new(FakeClock::default(), Some(fps));
    let mut ran = 0;
    for events in frames {
        for event in events {
            driver.push(event);
        }
        let delta = pacer.wait();
        ran += 1;
        if driver.step(lp, delta) == Flow::Exit {
            break;
        }
    }
    ran
}

fn empty_frames(n: usize) -> Vec<Vec<PlatformEvent>> {
    vec![Vec::new(); n]
}

#[test]
fn loop_runs_n_ticks_with_a_fake_driver_and_clock() {
    // 64 ticks a second, 32 frames a second (both exact in binary): two ticks per frame.
    let mut lp = WindowLoop::new(app_loop(64), Recorder::default(), LoopOptions::default());
    assert_eq!(drive(&mut lp, 32.0, empty_frames(100)), 100);
    let stats = lp.stats();
    assert_eq!(stats.frames, 100);
    assert_eq!(stats.presented, 100);
    assert_eq!(stats.ticks, 200);
    let last = lp.presenter().presented.last().unwrap();
    assert_eq!(last.0, 200, "the picture is of the last tick");
}

#[test]
fn simulation_tick_is_fixed_whatever_the_frame_rate() {
    // Two seconds of fake time at 16, 32 and 64 frames a second.
    for (fps, frames) in [(16.0, 32), (32.0, 64), (64.0, 128)] {
        let mut lp = WindowLoop::new(app_loop(64), Recorder::default(), LoopOptions::default());
        drive(&mut lp, fps, empty_frames(frames));
        assert_eq!(lp.stats().ticks, 128, "{fps} frames a second");
        assert_eq!(lp.presenter().presented.last().unwrap().0, 128);
    }
}

#[test]
fn a_slow_frame_does_not_run_catch_up_ticks_beyond_the_cap() {
    let mut lp = WindowLoop::new(app_loop(64), Recorder::default(), LoopOptions::default());
    let mut driver = FrameDriver::new((640, 480), 1.0);
    assert_eq!(
        driver.step(&mut lp, Duration::from_secs(10)),
        Flow::Continue
    );
    assert_eq!(lp.stats().ticks, 8, "ten seconds stall: at most 8 ticks");
    // The next normal frame does not pay the debt back.
    driver.step(&mut lp, Duration::from_secs_f64(1.0 / 64.0));
    assert!(lp.stats().ticks <= 10, "ticks: {}", lp.stats().ticks);
}

#[test]
fn resize_event_updates_the_target_size() {
    let mut lp = WindowLoop::new(app_loop(64), Recorder::default(), LoopOptions::default());
    let frames = vec![
        vec![],
        vec![PlatformEvent::Resized {
            width: 800,
            height: 600,
        }],
        vec![],
    ];
    drive(&mut lp, 32.0, frames);
    let sizes: Vec<_> = lp.presenter().presented.iter().map(|p| p.1).collect();
    assert_eq!(sizes, [(640, 480), (800, 600), (800, 600)]);
    assert_eq!(lp.stats().size, (800, 600));
}

#[test]
fn a_zero_size_window_is_not_drawn_but_the_simulation_goes_on() {
    let mut lp = WindowLoop::new(app_loop(64), Recorder::default(), LoopOptions::default());
    let zero = PlatformEvent::Resized {
        width: 0,
        height: 0,
    };
    drive(&mut lp, 32.0, vec![vec![zero], vec![], vec![]]);
    let stats = lp.stats();
    assert_eq!((stats.presented, stats.skipped, stats.ticks), (0, 3, 6));
}

#[test]
fn focus_loss_releases_held_keys_in_the_input_state() {
    let mut lp = WindowLoop::new(
        Probe::default(),
        Recorder::default(),
        LoopOptions::default(),
    );
    let frames = vec![
        vec![key(A, ButtonState::Pressed), key(B, ButtonState::Pressed)],
        vec![],
        vec![PlatformEvent::FocusLost],
        vec![],
    ];
    drive(&mut lp, 60.0, frames);
    let log = &lp.source().log;
    assert_eq!(log[0], [true, true, false]);
    assert_eq!(log[1], [true, true, false], "held across frames");
    assert_eq!(log[2], [false, false, false], "released by focus loss");
    assert_eq!(log[3], [false, false, false]);
}

#[test]
fn close_request_ends_the_loop_cleanly() {
    let mut lp = WindowLoop::new(app_loop(64), Recorder::default(), LoopOptions::default());
    let frames = vec![vec![], vec![], vec![PlatformEvent::CloseRequested], vec![]];
    assert_eq!(
        drive(&mut lp, 32.0, frames),
        3,
        "the fourth frame never runs"
    );
    assert!(lp.stats().closed);
    assert!(lp.take_failure().is_none());
}

/// Escape is the game's key (owner, 2026-12-07): the loop passes it to the source like any other
/// key and never ends on it; only the close request (the window's X, Alt+F4) ends the window.
#[test]
fn escape_reaches_the_game_and_never_closes_the_window() {
    /// Whether each frame's input had Escape just pressed or held.
    #[derive(Default)]
    struct EscapeProbe(Vec<(bool, bool)>);
    impl ViewSource for EscapeProbe {
        fn next_view(&mut self, _dt: Duration, input: &InputState) -> Result<Option<View>> {
            self.0.push((
                input.key_just_pressed(Key::Escape),
                input.key_down(Key::Escape),
            ));
            Ok(None)
        }

        fn quit_at(&self) -> Option<u64> {
            None
        }
    }
    let frames = vec![
        vec![key(Key::Escape, ButtonState::Pressed)],
        vec![],
        vec![key(Key::Escape, ButtonState::Released)],
        vec![
            key(Key::Escape, ButtonState::Pressed),
            key(Key::Escape, ButtonState::Released),
        ],
        vec![],
    ];
    let mut lp = WindowLoop::new(
        EscapeProbe::default(),
        Recorder::default(),
        LoopOptions::default(),
    );
    assert_eq!(drive(&mut lp, 32.0, frames), 5, "Escape ended the loop");
    assert!(!lp.stats().closed);
    assert_eq!(
        lp.source().0,
        [
            (true, true),
            (false, true),
            (false, false),
            (true, false),
            (false, false)
        ],
        "the game saw every press of Escape"
    );
    // The close request still ends it.
    let mut lp = WindowLoop::new(
        EscapeProbe::default(),
        Recorder::default(),
        LoopOptions::default(),
    );
    let frames = vec![
        vec![key(Key::Escape, ButtonState::Pressed)],
        vec![PlatformEvent::CloseRequested],
        vec![],
    ];
    assert_eq!(drive(&mut lp, 32.0, frames), 2);
    assert!(lp.stats().closed);
}

#[test]
fn the_frame_limit_ends_the_loop() {
    let mut lp = WindowLoop::new(
        app_loop(64),
        Recorder::default(),
        LoopOptions {
            max_frames: Some(5),
        },
    );
    assert_eq!(drive(&mut lp, 32.0, empty_frames(50)), 5);
    assert_eq!(lp.stats().frames, 5);
}

#[test]
fn input_events_reach_the_input_state_in_order() {
    let mut lp = WindowLoop::new(
        Probe::default(),
        Recorder::default(),
        LoopOptions::default(),
    );
    let frames = vec![
        // pressed then released in one frame: up at the end
        vec![key(A, ButtonState::Pressed), key(A, ButtonState::Released)],
        // released then pressed: down at the end, and a fresh press
        vec![key(A, ButtonState::Released), key(A, ButtonState::Pressed)],
    ];
    drive(&mut lp, 60.0, frames);
    let probe = lp.source();
    assert!(!probe.log[0][0]);
    assert!(probe.log[1][0]);
    assert!(probe.just_pressed[1]);
}

#[test]
fn a_failing_source_stops_the_loop_and_keeps_its_error() {
    struct Broken;
    impl ViewSource for Broken {
        fn next_view(&mut self, _: Duration, _: &InputState) -> Result<Option<View>> {
            Err(AtlasError::InvalidArgument("broken".into()))
        }

        fn quit_at(&self) -> Option<u64> {
            None
        }
    }
    let mut lp = WindowLoop::new(Broken, Recorder::default(), LoopOptions::default());
    assert_eq!(drive(&mut lp, 60.0, empty_frames(5)), 1);
    assert!(matches!(
        lp.take_failure(),
        Some(AtlasError::InvalidArgument(_))
    ));
}

#[test]
fn a_failing_presenter_stops_the_loop_and_keeps_its_error() {
    struct Broken;
    impl Presenter for Broken {
        fn present(&mut self, _: &View, _: (u32, u32)) -> Result<bool> {
            Err(AtlasError::InvalidArgument("no surface".into()))
        }
    }
    let mut lp = WindowLoop::new(app_loop(64), Broken, LoopOptions::default());
    assert_eq!(drive(&mut lp, 60.0, empty_frames(5)), 1);
    assert!(lp.take_failure().is_some());
}

#[test]
fn a_skipped_present_is_counted_not_fatal() {
    struct Never;
    impl Presenter for Never {
        fn present(&mut self, _: &View, _: (u32, u32)) -> Result<bool> {
            Ok(false)
        }
    }
    let mut lp = WindowLoop::new(app_loop(64), Never, LoopOptions::default());
    drive(&mut lp, 60.0, empty_frames(4));
    assert_eq!((lp.stats().presented, lp.stats().skipped), (0, 4));
}

fn arb_key() -> impl Strategy<Value = Key> {
    prop_oneof![Just(A), Just(B), Just(Key::Space), Just(Key::Escape)]
}

fn arb_state() -> impl Strategy<Value = ButtonState> {
    prop_oneof![Just(ButtonState::Pressed), Just(ButtonState::Released)]
}

fn arb_event() -> impl Strategy<Value = PlatformEvent> {
    prop_oneof![
        (arb_key(), arb_state(), any::<bool>())
            .prop_map(|(key, state, repeat)| { PlatformEvent::Key { key, state, repeat } }),
        ".{0,6}".prop_map(PlatformEvent::Text),
        (any::<f64>(), any::<f64>()).prop_map(|(x, y)| PlatformEvent::MouseMove { x, y }),
        (any::<f64>(), any::<f64>()).prop_map(|(dx, dy)| PlatformEvent::MouseDelta { dx, dy }),
        (any::<f64>(), any::<f64>()).prop_map(|(dx, dy)| PlatformEvent::Scroll { dx, dy }),
        Just(PlatformEvent::FocusLost),
        Just(PlatformEvent::FocusGained),
        (any::<u32>(), any::<u32>())
            .prop_map(|(width, height)| PlatformEvent::Resized { width, height }),
        any::<f64>().prop_map(PlatformEvent::ScaleChanged),
    ]
}

proptest! {
    #[test]
    fn after_focus_loss_no_key_is_reported_held(
        events in proptest::collection::vec(arb_event(), 0..40),
    ) {
        let mut lp = WindowLoop::new(Probe::default(), Recorder::default(), LoopOptions::default());
        let script = vec![events, vec![PlatformEvent::FocusLost], Vec::new()];
        drive(&mut lp, 60.0, script);
        let log = &lp.source().log;
        prop_assert_eq!(&log[1], &vec![false, false, false]);
        prop_assert_eq!(&log[2], &vec![false, false, false]);
    }

    #[test]
    fn arbitrary_event_streams_never_panic_the_loop(
        frames in proptest::collection::vec(
            (proptest::collection::vec(arb_event(), 0..8), 0.0f64..20.0), 0..12),
    ) {
        let mut lp = WindowLoop::new(
            app_loop(64),
            Recorder::default(),
            LoopOptions::default(),
        );
        let mut driver = FrameDriver::new((640, 480), 1.0);
        for (events, seconds) in frames {
            for event in events {
                driver.push(event);
            }
            if driver.step(&mut lp, Duration::from_secs_f64(seconds)) == Flow::Exit {
                break;
            }
        }
        prop_assert!(lp.stats().ticks <= 8 * lp.stats().frames);
    }
}

/// One tick per running frame, and the steps asked while paused.
#[derive(Default)]
struct Stepper {
    ticks: u64,
}

impl Stepper {
    fn view(&self, ticks: u32) -> View {
        View {
            ticks,
            alpha: 1.0,
            snapshot: Counter { ticks: self.ticks }.extract(),
        }
    }
}

impl ViewSource for Stepper {
    fn next_view(&mut self, _dt: Duration, _input: &InputState) -> Result<Option<View>> {
        self.ticks += 1;
        Ok(Some(self.view(1)))
    }

    fn paused_view(
        &mut self,
        _dt: Duration,
        steps: u32,
        _input: &InputState,
    ) -> Result<Option<View>> {
        self.ticks += u64::from(steps);
        Ok(Some(self.view(steps)))
    }

    fn quit_at(&self) -> Option<u64> {
        None
    }
}

/// A frame of a sixtieth of a second.
const FRAME_DT: Duration = Duration::from_nanos(16_666_667);

/// One frame of `lp` given the control lines of `poll`; the lines it prints go to `lines`.
fn poll_frame<S: ViewSource, P: Presenter>(
    driver: &mut FrameDriver,
    lp: &mut WindowLoop<S, P>,
    poll: &mut dyn FnMut() -> Option<Control>,
    lines: &mut Vec<String>,
) -> Flow {
    errors_frame(driver, lp, poll, lines, None)
}

/// [`poll_frame`] with the run's pause on error.
pub(crate) fn errors_frame<S: ViewSource, P: Presenter>(
    driver: &mut FrameDriver,
    lp: &mut WindowLoop<S, P>,
    poll: &mut dyn FnMut() -> Option<Control>,
    lines: &mut Vec<String>,
    errors: Option<&Arc<ErrorPause>>,
) -> Flow {
    struct Adapter<'a, S, P> {
        lp: &'a mut WindowLoop<S, P>,
        poll: &'a mut dyn FnMut() -> Option<Control>,
        lines: &'a mut Vec<String>,
        errors: Option<&'a Arc<ErrorPause>>,
    }
    impl<S: ViewSource, P: Presenter> App for Adapter<'_, S, P> {
        fn frame(&mut self, ctx: &FrameContext<'_>, input: &InputState) -> Flow {
            let lines = &mut *self.lines;
            let mut out = |line: String| lines.push(line);
            let mut controls = Controls {
                poll: &mut *self.poll,
                out: &mut out,
                errors: self.errors.map(Arc::clone),
            };
            self.lp.frame_controlled(ctx, input, &mut controls)
        }
    }
    driver.step(
        &mut Adapter {
            lp,
            poll,
            lines,
            errors,
        },
        FRAME_DT,
    )
}

/// One frame of `lp` with `waiting` as the control lines that arrived before it.
fn control_frame<S: ViewSource, P: Presenter>(
    driver: &mut FrameDriver,
    lp: &mut WindowLoop<S, P>,
    waiting: &[Control],
    lines: &mut Vec<String>,
) -> Flow {
    let mut queue: std::collections::VecDeque<Control> = waiting.iter().copied().collect();
    poll_frame(driver, lp, &mut || queue.pop_front(), lines)
}

#[test]
fn window_run_obeys_control_lines() {
    use Control::{Pause, Resume, Step, Stop};
    let mut lp = WindowLoop::new(
        Stepper::default(),
        Recorder::default(),
        LoopOptions::default(),
    );
    let mut driver = FrameDriver::new((640, 480), 1.0);
    let mut lines = Vec::new();
    // (lines before the frame, ticks after it)
    let script: [(&[Control], u64); 9] = [
        (&[], 1),
        (&[Resume, Step], 2), // no meaning while running
        (&[Pause], 2),
        (&[Pause], 2), // already paused: no second line
        (&[], 2),
        (&[Step], 3),
        (&[Step, Step], 5),
        (&[Resume], 6),
        (&[], 7),
    ];
    for (i, (waiting, ticks)) in script.iter().enumerate() {
        let flow = control_frame(&mut driver, &mut lp, waiting, &mut lines);
        assert_eq!(flow, Flow::Continue, "frame {i}");
        assert_eq!(lp.source().ticks, *ticks, "frame {i}");
        assert_eq!(lp.paused(), (2..=6).contains(&i), "frame {i}");
    }
    assert_eq!(
        lines,
        [
            "atlas run: paused at tick 2",
            "atlas run: resumed at tick 5"
        ]
    );
    // Every picture was shown, the paused ones too (the overlay stays live while paused).
    assert_eq!(lp.presenter().presented.len(), 9);
    assert_eq!(
        control_frame(&mut driver, &mut lp, &[Stop], &mut lines),
        Flow::Exit
    );
    let stats = lp.stats();
    assert!(stats.stopped && !stats.closed);
    assert_eq!((stats.frames, stats.ticks), (9, 7), "stop runs no frame");
    // The run answers the stop at once: the Studio's grace ends here, not at the process's end.
    assert_eq!(lines.last().unwrap(), "atlas run: stopped at tick 7");
}

#[test]
fn steps_asked_before_a_resume_in_one_frame_still_run() {
    use Control::{Pause, Resume, Step};
    let mut lp = WindowLoop::new(
        Stepper::default(),
        Recorder::default(),
        LoopOptions::default(),
    );
    let mut driver = FrameDriver::new((640, 480), 1.0);
    let mut lines = Vec::new();
    control_frame(&mut driver, &mut lp, &[Pause], &mut lines);
    assert_eq!(lp.source().ticks, 0);
    control_frame(&mut driver, &mut lp, &[Step, Step, Resume], &mut lines);
    assert_eq!(
        lp.source().ticks,
        2,
        "the two steps, in place of the frame's time"
    );
    assert_eq!(lines[1], "atlas run: resumed at tick 2");
    control_frame(&mut driver, &mut lp, &[], &mut lines);
    assert_eq!(lp.source().ticks, 3, "ticking again");
}

#[test]
fn window_run_stops_at_end_of_input() {
    let input = std::io::Cursor::new(b"pause\nnoise\nstep\nresume\n".to_vec());
    let controls = crate::read_controls(input);
    let mut lp = WindowLoop::new(
        Stepper::default(),
        Recorder::default(),
        LoopOptions::default(),
    );
    let mut driver = FrameDriver::new((640, 480), 1.0);
    let mut lines = Vec::new();
    let deadline = std::time::Instant::now() + HANG;
    let mut poll = || controls.try_recv().ok();
    while poll_frame(&mut driver, &mut lp, &mut poll, &mut lines) == Flow::Continue {
        assert!(std::time::Instant::now() < deadline, "never stopped");
        std::thread::yield_now();
    }
    let stats = lp.stats();
    assert!(stats.stopped && !stats.closed, "{stats:?}");
    let tick =
        |line: &str, start: &str| -> u64 { line.strip_prefix(start).unwrap().parse().unwrap() };
    assert_eq!(lines.len(), 3, "{lines:?}");
    let paused = tick(&lines[0], "atlas run: paused at tick ");
    let resumed = tick(&lines[1], "atlas run: resumed at tick ");
    assert_eq!(resumed, paused + 1, "the step ran one tick: {lines:?}");
    let stopped = tick(&lines[2], "atlas run: stopped at tick ");
    assert_eq!(stopped, stats.ticks, "{lines:?}");
}

#[cfg(feature = "project")]
#[test]
fn a_paused_project_window_runs_exactly_the_steps() {
    use Control::{Pause, Resume, Step};
    let dir = std::env::temp_dir().join(format!(
        "atlas-runtime-window-control-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::write(
        dir.join("project.atl"),
        "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
         entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
    )
    .unwrap();
    std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
    std::fs::write(
        dir.join("scenes/main.atl"),
        "//! atlas scene 1\n{ entities: [ { id: \"ent_alpha1\" } ] }\n",
    )
    .unwrap();
    let run = crate::project::run_project(&dir, |_| {}).unwrap();
    let source = crate::ProjectSource::new(run).unwrap();
    let mut lp = WindowLoop::new(source, Recorder::default(), LoopOptions::default());
    let mut driver = FrameDriver::new((640, 480), 1.0);
    let mut lines = Vec::new();
    let ticks = |lp: &WindowLoop<crate::ProjectSource, Recorder>| lp.source().run().ticks();
    for _ in 0..10 {
        control_frame(&mut driver, &mut lp, &[], &mut lines);
    }
    control_frame(&mut driver, &mut lp, &[Pause], &mut lines);
    let at = ticks(&lp);
    assert!(at >= 5, "the run ticked before the pause: {at}");
    assert_eq!(lines, [format!("atlas run: paused at tick {at}")]);
    for _ in 0..10 {
        control_frame(&mut driver, &mut lp, &[], &mut lines);
    }
    assert_eq!(ticks(&lp), at, "no tick while paused");
    control_frame(&mut driver, &mut lp, &[Step, Step, Step], &mut lines);
    assert_eq!(ticks(&lp), at + 3, "one tick per step");
    control_frame(&mut driver, &mut lp, &[Resume], &mut lines);
    for _ in 0..10 {
        control_frame(&mut driver, &mut lp, &[], &mut lines);
    }
    assert!(ticks(&lp) > at + 3, "ticking again");
    assert_eq!(
        lp.stats().ticks,
        ticks(&lp),
        "the loop counts the run's ticks"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The ticks a second of sixtieths gives `lp` with `waiting` before its first frame.
fn second_of_ticks(
    driver: &mut FrameDriver,
    lp: &mut WindowLoop<AppLoop, Recorder>,
    waiting: &[Control],
    lines: &mut Vec<String>,
) -> u64 {
    let before = lp.stats().ticks;
    control_frame(driver, lp, waiting, lines);
    for _ in 1..60 {
        control_frame(driver, lp, &[], lines);
    }
    lp.stats().ticks - before
}

#[test]
fn time_scale_line_changes_window_ticks_per_second() {
    let mut lp = WindowLoop::new(app_loop(60), Recorder::default(), LoopOptions::default());
    let mut driver = FrameDriver::new((640, 480), 1.0);
    let mut lines = Vec::new();
    let normal = second_of_ticks(&mut driver, &mut lp, &[], &mut lines);
    assert!((59..=61).contains(&normal), "{normal}");
    let fast = second_of_ticks(&mut driver, &mut lp, &[Control::Scale(200)], &mut lines);
    assert!((119..=121).contains(&fast), "twice the ticks at 2x: {fast}");
    let slow = second_of_ticks(&mut driver, &mut lp, &[Control::Scale(25)], &mut lines);
    assert!((14..=16).contains(&slow), "a quarter at 0.25x: {slow}");
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[0].starts_with("atlas run: scale 200 at tick "),
        "{lines:?}"
    );
    // The same scale again says nothing.
    control_frame(&mut driver, &mut lp, &[Control::Scale(25)], &mut lines);
    assert_eq!(lines.len(), 2, "{lines:?}");
    // A step while paused is one tick at any scale.
    let mut lp = WindowLoop::new(
        Stepper::default(),
        Recorder::default(),
        LoopOptions::default(),
    );
    control_frame(&mut driver, &mut lp, &[Control::Pause], &mut lines);
    control_frame(
        &mut driver,
        &mut lp,
        &[Control::Scale(400), Control::Step],
        &mut lines,
    );
    assert_eq!(lp.source().ticks, 1);
}
