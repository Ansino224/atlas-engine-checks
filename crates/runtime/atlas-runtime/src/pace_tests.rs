//! The pace of a controlled run (SA-15): a tick's work is part of its time, a stall is not made
//! up with a burst of ticks, and the ticks themselves are the same at any pace. A resume (RR-8):
//! a frame gap over a second runs one tick, and neither a machine that slept nor a window the
//! system holds (minimised, dragged) is a hang.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_platform::{App as _, Clock, FrameContext, InputState, SystemClock};

use crate::project::run_project;
use crate::watchdog::{Heartbeat, Limits, Stillness};
use crate::{
    run_controlled, tick_pacer, Control, LoopOptions, Presenter, ProjectSource, RunReport, View,
    ViewSource as _, WindowLoop,
};

/// A time shared by the test, the run and the pacer; a sleep wakes `late` after its end.
#[derive(Clone, Default)]
struct FakeClock {
    now: Rc<Cell<Duration>>,
    late: Duration,
    sleeps: Rc<RefCell<Vec<Duration>>>,
    spins: Rc<Cell<u32>>,
}

impl FakeClock {
    fn work(&self, d: Duration) {
        self.now.set(self.now.get() + d);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        self.now.get()
    }
    fn sleep(&mut self, d: Duration) {
        self.work(d + self.late);
        self.sleeps.borrow_mut().push(d);
    }
    fn spin(&mut self) {
        self.work(Duration::from_micros(1));
        self.spins.set(self.spins.get() + 1);
    }
}

const TICK: Duration = Duration::from_nanos(16_666_667);

/// A temporary data project, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-pace-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        let files = [
            (
                "project.atl",
                "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
                 entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
            ),
            ("settings.atl", "//! atlas settings 1\n{}\n"),
            (
                "scenes/main.atl",
                "//! atlas scene 1\n{ entities: [ { id: \"ent_falling\", \
                 transform: { position: [0.0, 9.0, 0.0] } } ] }\n",
            ),
        ];
        for (file, text) in files {
            std::fs::write(dir.join(file), text).unwrap();
        }
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A run of `ticks` ticks on `clock`, the work of tick N being `work(N)`; gives the time each
/// wait ended and the report.
fn paced(
    name: &str,
    clock: &FakeClock,
    ticks: u64,
    work: impl Fn(u64) -> Duration,
) -> (Vec<Duration>, RunReport) {
    let folder = Folder::new(name);
    let run = run_project(&folder.0, |_| {}).unwrap();
    let mut pacer = tick_pacer(clock.clone());
    let mut woke = Vec::new();
    let mut n = 0;
    let report = run_controlled(
        run,
        Some(ticks),
        &mut || None,
        &mut |_| {
            clock.work(work(n));
            n += 1;
            pacer.wait();
            woke.push(clock.now());
        },
        &mut |_| {},
    )
    .unwrap();
    (woke, report)
}

#[test]
fn a_paced_run_subtracts_its_work() {
    let clock = FakeClock {
        late: Duration::from_micros(600),
        ..FakeClock::default()
    };
    let work = Duration::from_millis(4);
    let (woke, report) = paced("work", &clock, 600, |_| work);
    assert_eq!(report.ticks, 600);
    // Ten seconds of ticks take ten seconds: neither the work nor the late wakes add up.
    let drift = woke[599].abs_diff(TICK * 600);
    assert!(drift < Duration::from_millis(1), "drift {drift:?}");
    // And evenly: every wake is its own deadline plus the late wake.
    for (i, at) in woke.iter().enumerate() {
        let due = TICK * u32::try_from(i + 1).unwrap() + clock.late;
        assert!(at.abs_diff(due) < Duration::from_micros(10), "{i}: {at:?}");
    }
    // The first wait sleeps a tick less its work, and none of it is a spin (a core at rest).
    assert!(
        clock.sleeps.borrow()[0].abs_diff(TICK.saturating_sub(work)) < Duration::from_micros(1)
    );
    assert_eq!(clock.spins.get(), 0);
}

#[test]
fn a_stalled_run_does_not_chase_lost_ticks() {
    let clock = FakeClock::default();
    let work = Duration::from_millis(1);
    let (woke, stalled) = paced("stall", &clock, 60, |n| {
        if n == 20 {
            Duration::from_millis(500)
        } else {
            work
        }
    });
    let gaps: Vec<Duration> = woke.windows(2).map(|w| w[1].saturating_sub(w[0])).collect();
    assert!(gaps[19] >= Duration::from_millis(499), "the stall itself");
    for (i, gap) in gaps.iter().enumerate().filter(|(i, _)| *i != 19) {
        let off = gap.abs_diff(TICK);
        assert!(off < Duration::from_micros(10), "{i}: {gap:?}");
    }
    // An overrun under a tick is made up by the next wait, so the rate holds.
    let clock = FakeClock::default();
    let (woke, _) = paced("over", &clock, 60, |n| {
        TICK * if n == 20 { 3 } else { 1 } / 2
    });
    assert!(woke[59].abs_diff(TICK * 60) < Duration::from_micros(10));
    // The ticks are the same at any pace.
    let clock = FakeClock::default();
    let (_, steady) = paced("steady", &clock, 60, |_| work);
    assert_eq!(stalled.hash, steady.hash);
    assert_eq!(stalled.ticks, steady.ticks);
}

#[test]
fn a_run_paced_by_the_real_clock_keeps_its_rate() {
    // Only the lower bound is checked on the real clock: a loaded machine stretches any wall time,
    // so an upper bound here fails at random (2026-12-12, T2 beside two builds). That the work is
    // part of the tick, not added to it, is checked on the fake clock above.
    let folder = Folder::new("real");
    let run = run_project(&folder.0, |_| {}).unwrap();
    let mut pacer = tick_pacer(SystemClock::new());
    let start = Instant::now();
    run_controlled(
        run,
        Some(120),
        &mut || None::<Control>,
        &mut |_| {
            let begin = Instant::now();
            while begin.elapsed() < TICK * 2 / 3 {
                std::thread::yield_now();
            }
            pacer.wait();
        },
        &mut |_| {},
    )
    .unwrap();
    let took = start.elapsed();
    assert!(took >= Duration::from_millis(1_950), "too fast: {took:?}");
}

/// The default limit of a still main loop, and how often the watchdog looks at that limit.
const STILL: Duration = Duration::from_secs(5);
const LOOK: Duration = Duration::from_millis(250);

/// A source of the project in `folder` whose main loop beats `heart`.
fn watched(folder: &Folder, heart: &Arc<Heartbeat>) -> ProjectSource {
    let mut run = run_project(&folder.0, |_| {}).unwrap();
    run.heart = Some(Arc::clone(heart));
    ProjectSource::new(run).unwrap()
}

/// Looks at `heart` every [`LOOK`] from `from` for `long`; the first hang found, if any.
fn look_for(
    still: &mut Stillness,
    heart: &Heartbeat,
    from: Instant,
    long: Duration,
) -> Option<Duration> {
    let limits = Limits::of(STILL);
    let mut at = from;
    while at < from + long {
        at += LOOK;
        if let Some(hang) = still.look(at, heart, limits, LOOK) {
            return Some(hang);
        }
    }
    None
}

#[test]
fn a_ten_minute_gap_runs_one_tick_and_reports_no_hang() {
    let folder = Folder::new("resume");
    let heart = Arc::new(Heartbeat::new(Vec::new()));
    let mut source = watched(&folder, &heart);
    let input = InputState::default();
    let mut frame = |dt| source.next_view(dt, &input).unwrap().unwrap();
    assert_eq!(frame(Duration::from_millis(20)).ticks, 1);
    // The machine sleeps in the middle of the next frame: the watchdog's first look after the
    // wake is ten minutes after the one before, and the main loop has not beaten since.
    heart.enter("runtime.frame", 1);
    let start = Instant::now();
    let mut still = Stillness::new(start, &heart);
    let woke = start + Duration::from_mins(10);
    assert_eq!(still.look(woke, &heart, Limits::of(STILL), LOOK), None);
    // The frame that took ten minutes is a resume: one tick, not a burst to catch up.
    let resumed = frame(Duration::from_mins(10));
    assert_eq!(resumed.ticks, 1);
    // And the run goes on at its pace; the blend between ticks stays a blend.
    let next = frame(Duration::from_millis(20));
    assert_eq!(next.ticks, 1);
    assert!((0.0..=1.0).contains(&next.alpha), "{}", next.alpha);
    // A gap of exactly a second is still a stall made up in ticks, at most the clock's cap.
    assert_eq!(frame(Duration::from_secs(1)).ticks, 8);
    // A main loop that really stops after the wake is found as before.
    assert_eq!(look_for(&mut still, &heart, woke, STILL * 2), Some(STILL));
}

/// Draws nothing and says so.
struct Blind;

impl Presenter for Blind {
    fn present(&mut self, _view: &View, _size: (u32, u32)) -> Result<bool> {
        Ok(false)
    }
}

fn context(size: (u32, u32)) -> FrameContext<'static> {
    FrameContext {
        frame: 0,
        delta: Duration::from_millis(20),
        size,
        scale_factor: 1.0,
        events: &[],
    }
}

#[test]
fn a_minimised_window_is_not_a_hang() {
    let folder = Folder::new("minimised");
    let heart = Arc::new(Heartbeat::new(Vec::new()));
    let mut window = WindowLoop::new(watched(&folder, &heart), Blind, LoopOptions::default());
    let input = InputState::default();
    // A minimised window has no area: the loop runs the ticks and draws nothing.
    for _ in 0..3 {
        window.frame(&context((0, 0)), &input);
    }
    assert_eq!(window.stats().presented, 0);
    assert_eq!(window.stats().ticks, 3);
    // After its frame the main thread is the window system's, which may not give it back for
    // minutes: that is no hang.
    let start = Instant::now();
    let mut still = Stillness::new(start, &heart);
    assert_eq!(
        look_for(&mut still, &heart, start, Duration::from_mins(10)),
        None
    );
    window.frame(&context((0, 0)), &input);
    assert_eq!(window.stats().ticks, 4);
}

#[test]
fn a_window_held_by_a_drag_is_not_a_hang_and_a_stuck_frame_is() {
    let folder = Folder::new("drag");
    let heart = Arc::new(Heartbeat::new(Vec::new()));
    let mut window = WindowLoop::new(watched(&folder, &heart), Blind, LoopOptions::default());
    let input = InputState::default();
    window.frame(&context((640, 360)), &input);
    window.frame(&context((640, 360)), &input);
    // Windows holds the thread in its own loop while a person drags the window, a minute here.
    let start = Instant::now();
    let mut still = Stillness::new(start, &heart);
    assert_eq!(
        look_for(&mut still, &heart, start, Duration::from_mins(1)),
        None
    );
    // A frame of the run that never ends is a hang as before.
    heart.enter("runtime.frame", 2);
    let later = start + Duration::from_mins(1);
    assert_eq!(look_for(&mut still, &heart, later, STILL * 2), Some(STILL));
}
