//! Tests of the application loop: fixed-rate simulation next to variable-rate frames, the
//! extract step, interpolation, and the pipelined mode on its own thread.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atlas_core::{AppBuilder, AtlasError, Module, Profile, Result};
use atlas_math::{Transform, Vec3};
use atlas_render::{Camera, DrawItem, Light};

use crate::{AppLoop, SimModule, SimThread, Simulation, Snapshot, SnapshotPipe};

/// How long a test waits for the simulation thread before it calls it hung: a guard against a hang only,
/// never a speed claim (three agents' builds stretched short guards past, 2026-12-06).
const HANG: Duration = Duration::from_mins(5);

/// A world of one ball that moves one unit along x per tick; its state is the tick count.
#[derive(Clone)]
struct Ball {
    x: f64,
    ticks: u64,
    fail_at: Option<u64>,
    log: Arc<Mutex<Vec<f64>>>,
}

impl Ball {
    fn new() -> Self {
        Self {
            x: 0.0,
            ticks: 0,
            fail_at: None,
            log: Arc::default(),
        }
    }
}

impl Simulation for Ball {
    fn step(&mut self, _dt: f64) -> Result<()> {
        self.ticks += 1;
        if self.fail_at == Some(self.ticks) {
            return Err(AtlasError::InvalidArgument("the ball broke".into()));
        }
        self.x += 1.0;
        self.log.lock().unwrap().push(self.x);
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
                matrix: Transform {
                    translation: Vec3::new(self.x, 0.0, 0.0),
                    ..Transform::default()
                }
                .matrix(),
                color: [1.0; 4],
                texture: None,
                material: None,
            },
        );
        s
    }
}

fn x_of(s: &Snapshot) -> f64 {
    s.items()[0].item.matrix.w_axis.x
}

fn app_loop(ball: Ball, rate: u32) -> AppLoop {
    let pipe = Arc::new(SnapshotPipe::new());
    let app = AppBuilder::new()
        .profile(Profile::Full)
        .fixed_rate(rate)
        .add_module(SimModule::new("ball", ball, Arc::clone(&pipe)))
        .build()
        .unwrap();
    AppLoop::new(app, pipe)
}

#[test]
fn a_frame_runs_the_ticks_that_are_due_and_shows_the_world_between_two_ticks() {
    let mut l = app_loop(Ball::new(), 8); // one tick every 0.125 s (exact in binary)
    let first = l.frame(0.0).unwrap();
    assert_eq!(
        (first.ticks, first.snapshot.tick),
        (0, 0),
        "nothing is due yet"
    );
    let f = l.frame(0.3125).unwrap();
    assert_eq!(f.ticks, 2);
    assert_eq!(f.snapshot.tick, 2);
    // Two ticks ran, 0.0625 s are left over: halfway between tick 1 and tick 2.
    assert!((f.alpha - 0.5).abs() < 1e-9);
    assert!(
        (x_of(&f.snapshot) - 1.5).abs() < 1e-9,
        "x was 1 at tick 1 and 2 at tick 2"
    );
    let g = l.frame(0.0625).unwrap();
    assert_eq!(g.ticks, 1);
    assert!(g.alpha.abs() < 1e-9);
    assert!(
        (x_of(&g.snapshot) - 2.0).abs() < 1e-9,
        "the picture is one tick behind: at alpha 0 it is the earlier of the two latest ticks"
    );
}

#[test]
fn the_simulation_does_not_depend_on_the_frame_rate() {
    let run = |frame_dt: f64| {
        let ball = Ball::new();
        let log = Arc::clone(&ball.log);
        let mut l = app_loop(ball, 20);
        let frames = (1.0 / frame_dt).round() as u32; // one second of frames
        for _ in 0..frames {
            l.frame(frame_dt).unwrap();
        }
        let ticks = log.lock().unwrap().len();
        ticks
    };
    let (slow, medium, fast) = (run(1.0 / 20.0), run(1.0 / 60.0), run(1.0 / 144.0));
    assert!(
        slow.abs_diff(20) <= 1 && medium.abs_diff(20) <= 1 && fast.abs_diff(20) <= 1,
        "{slow} {medium} {fast}"
    );
}

#[test]
fn a_long_stall_runs_a_bounded_number_of_ticks_and_the_view_stays_valid() {
    let mut l = app_loop(Ball::new(), 10);
    let f = l.frame(30.0).unwrap();
    assert_eq!(f.ticks, 8, "the catch-up is limited");
    assert!((0.0..=1.0).contains(&f.alpha));
}

#[test]
fn a_failing_tick_stops_the_frame_with_its_error() {
    let mut ball = Ball::new();
    ball.fail_at = Some(2);
    let mut l = app_loop(ball, 10);
    let message = l.frame(0.35).unwrap_err().to_string();
    assert!(message.contains("the ball broke"), "{message}");
}

#[test]
fn the_pipe_keeps_the_last_two_snapshots_and_nothing_older() {
    let pipe = SnapshotPipe::new();
    assert!(pipe.latest().is_none());
    let mut ball = Ball::new();
    pipe.publish(ball.extract());
    let (prev, curr) = pipe.latest().unwrap();
    assert_eq!((prev.tick, curr.tick), (0, 0));
    for _ in 0..3 {
        ball.step(0.1).unwrap();
        pipe.publish(ball.extract());
    }
    let (prev, curr) = pipe.latest().unwrap();
    assert_eq!((prev.tick, curr.tick), (2, 3));
    assert_eq!(pipe.published(), 4);
}

#[test]
fn the_pipelined_simulation_ends_in_the_same_state_as_the_direct_one() {
    let direct = {
        let mut ball = Ball::new();
        for _ in 0..200 {
            ball.step(0.01).unwrap();
        }
        (ball.ticks, ball.x)
    };
    let ball = Ball::new();
    let log = Arc::clone(&ball.log);
    let thread = SimThread::spawn(ball, 2_000, Some(200)).unwrap();
    let done = thread.join().unwrap();
    assert_eq!(done, 200);
    let moves = log.lock().unwrap().clone();
    assert_eq!(moves.len(), 200);
    assert!((moves[199] - direct.1).abs() < 1e-12, "same final position");
    assert!(
        moves.windows(2).all(|w| w[1] > w[0]),
        "every tick ran once, in order"
    );
}

#[test]
fn the_render_side_reads_the_latest_snapshot_while_the_simulation_keeps_going() {
    let ball = Ball::new();
    let thread = SimThread::spawn(ball, 500, Some(100)).unwrap();
    let started = Instant::now();
    let mut seen = Vec::new();
    while started.elapsed() < HANG {
        if let Some(view) = thread.view(Instant::now()) {
            seen.push(view.snapshot.tick);
            if view.snapshot.tick >= 3 {
                break;
            }
        }
        std::thread::yield_now();
    }
    assert!(
        seen.last().is_some_and(|t| *t >= 3),
        "the render side saw the simulation advance: {seen:?}"
    );
    assert!(seen.windows(2).all(|w| w[1] >= w[0]), "ticks never go back");
    thread.stop().unwrap();
}

#[test]
fn the_view_blends_by_the_time_since_the_newest_snapshot_was_published() {
    let pipe = SnapshotPipe::new();
    let mut ball = Ball::new();
    ball.step(0.1).unwrap();
    pipe.publish(ball.extract()); // tick 1, x 1
    ball.step(0.1).unwrap();
    pipe.publish(ball.extract()); // tick 2, x 2
    let published = pipe.published_at().unwrap();
    let step = Duration::from_millis(100);
    let early = pipe.view(published, step).unwrap();
    assert!(
        (x_of(&early.snapshot) - 1.0).abs() < 1e-9,
        "just published: still at the earlier place"
    );
    let half = pipe.view(published + step / 2, step).unwrap();
    assert!((x_of(&half.snapshot) - 1.5).abs() < 1e-9);
    assert!(early.alpha.abs() < 1e-9 && (half.alpha - 0.5).abs() < 1e-9);
    let late = pipe.view(published + step * 5, step).unwrap();
    assert!(
        (late.alpha - 1.0).abs() < 1e-12,
        "the reported blend is limited to 1"
    );
    let no_step = pipe.view(published, Duration::ZERO).unwrap();
    assert!(
        (no_step.alpha - 1.0).abs() < 1e-12,
        "no known step: show the newest"
    );
    assert!((x_of(&no_step.snapshot) - 2.0).abs() < 1e-9);
    assert!(
        (x_of(&late.snapshot) - 2.0).abs() < 1e-9,
        "never extrapolates past the newest tick"
    );
}

#[test]
fn stopping_the_thread_ends_it_and_a_failing_tick_is_reported_by_join() {
    let ball = Ball::new();
    let thread = SimThread::spawn(ball, 1_000, None).unwrap();
    // Wait for the first published tick instead of a fixed 30 ms: a loaded machine (two agents'
    // builds at below-normal priority) can start the thread later than that (2026-11-28).
    let deadline = std::time::Instant::now() + HANG;
    while thread.view(std::time::Instant::now()).is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let ticks = thread.stop().unwrap();
    assert!(ticks > 0, "it ran until it was stopped");

    let mut broken = Ball::new();
    broken.fail_at = Some(5);
    let thread = SimThread::spawn(broken, 2_000, Some(100)).unwrap();
    let message = thread.join().unwrap_err().to_string();
    assert!(message.contains("the ball broke"), "{message}");
}

#[test]
fn a_panic_in_the_simulation_is_an_error_not_a_crash_of_the_caller() {
    struct Bomb;
    impl Simulation for Bomb {
        fn step(&mut self, _: f64) -> Result<()> {
            panic!("boom");
        }
        fn extract(&self) -> Snapshot {
            Ball::new().extract()
        }
    }
    let thread = SimThread::spawn(Bomb, 1_000, Some(10)).unwrap();
    let message = thread.join().unwrap_err().to_string();
    assert!(message.contains("panicked"), "{message}");
}

#[test]
fn a_thread_needs_a_rate_and_a_module_name_is_kept() {
    assert!(SimThread::spawn(Ball::new(), 0, None).is_err());
    let pipe = Arc::new(SnapshotPipe::new());
    let module = SimModule::new("ball", Ball::new(), pipe);
    assert_eq!(module.name(), "ball");
}
