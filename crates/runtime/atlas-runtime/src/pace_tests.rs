//! The pace of a controlled run (SA-15): a tick's work is part of its time, a stall is not made
//! up with a burst of ticks, and the ticks themselves are the same at any pace.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use atlas_platform::{Clock, SystemClock};

use crate::project::run_project;
use crate::{run_controlled, tick_pacer, Control, RunReport};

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
    // Each tick works for two thirds of its time: a pace that added it would take 3.3 s.
    let folder = Folder::new("real");
    let run = run_project(&folder.0, |_| {}).unwrap();
    let mut pacer = tick_pacer(SystemClock::new());
    let start = Instant::now();
    let mut due = Duration::ZERO;
    run_controlled(
        run,
        Some(120),
        &mut || None::<Control>,
        &mut |_| {
            let begin = Instant::now();
            while begin.elapsed() < TICK * 2 / 3 {
                std::thread::yield_now();
            }
            due += begin.elapsed().max(TICK);
            pacer.wait();
        },
        &mut |_| {},
    )
    .unwrap();
    let took = start.elapsed();
    assert!(took >= Duration::from_millis(1_950), "too fast: {took:?}");
    // What a loaded machine took from the work itself is in `due`; the bound is for its waits.
    assert!(took < due + Duration::from_secs(1), "{took:?}, due {due:?}");
}
