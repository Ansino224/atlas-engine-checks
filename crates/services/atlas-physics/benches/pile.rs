//! Physics step cost of a pile of cubes.
//!
//! `awake_*` steps the same pile on the Rapier backend and on our own (feature `own`), at 1, 6
//! and 12 threads. Rapier has threads only with `rapier-parallel`, so without it only its row of
//! one thread is there; compare with `--features own,rapier-parallel`. After each row of ours
//! comes the fastest time of each stage of its step. `asleep_own` steps the pile once it sleeps
//! on ours, and prints what falling asleep and waking cost. The other benches are of
//! the Rapier backend at 1 000 cubes, in a world whose own pool has 1, 2, 4 and 8 threads (PH-9b:
//! `RapierBackend::with_threads`).

#[path = "../tests/own/pile_scene.rs"]
mod pile_scene;

#[cfg(feature = "own")]
use std::time::{Duration, Instant};

use atlas_core::Result;
#[cfg(feature = "own")]
use atlas_math::{Real, Vec3};
#[cfg(feature = "own")]
use atlas_physics::own::{OwnBackend, Stage};
use atlas_physics::rapier::RapierBackend;
#[cfg(feature = "own")]
use atlas_physics::{BodyDesc, BodyKind, Shape};
use atlas_physics::{OneWay, PhysicsBackend, PhysicsSettings, PhysicsState};

fn main() {
    divan::main();
}

/// The steps a pile makes before it is timed: by then it slumps, in full contact.
const START: u32 = 30;
/// The thread counts Rapier is timed at: more than one would say nothing without its `parallel`.
const RAPIER_THREADS: &[usize] = if cfg!(feature = "rapier-parallel") {
    &[1, 6, 12]
} else {
    &[1]
};

/// How many columns a pile of `cubes` has each way.
fn columns(cubes: usize) -> (u8, u8) {
    match cubes {
        1_000 => (10, 10),
        5_000 => (25, 20),
        _ => (50, 40),
    }
}

/// `world` with the pile of `cubes` in it, after [`START`] steps.
fn started<B: PhysicsBackend>(world: Result<B>, cubes: usize, can_sleep: bool) -> Result<B> {
    let mut world = world?;
    let (across, along) = columns(cubes);
    for desc in pile_scene::descs(across, along, can_sleep) {
        world.add_body(&desc)?;
    }
    for _ in 0..START {
        world.step()?;
    }
    Ok(world)
}

/// Times steps 31 to 60 of the pile of `CUBES` cubes, none of which may sleep, in one world.
/// Both backends start from the same bodies and step them themselves: ours saves no state yet.
/// `after` sees the world after each step.
fn awake<const CUBES: usize, B: PhysicsBackend>(
    bencher: divan::Bencher<'_, '_>,
    world: Result<B>,
    mut after: impl FnMut(&B),
) {
    match started(world, CUBES, false) {
        Ok(mut world) => bencher.bench_local(|| {
            let pairs = world.step().map(|r| r.contact_pairs).ok();
            after(&world);
            pairs
        }),
        Err(error) => eprintln!("the pile of {CUBES} did not start: {error}"),
    }
}

#[divan::bench(consts = [1_000, 5_000, 20_000], args = RAPIER_THREADS, sample_count = 30, sample_size = 1)]
fn awake_rapier<const CUBES: usize>(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let world = RapierBackend::with_threads(PhysicsSettings::default(), threads);
    awake::<CUBES, _>(bencher, world, |_| {});
}

#[cfg(feature = "own")]
#[divan::bench(consts = [1_000, 5_000, 20_000], args = [1, 6, 12], sample_count = 30, sample_size = 1)]
fn awake_own<const CUBES: usize>(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let world = OwnBackend::with_threads(PhysicsSettings::default(), threads);
    let mut fastest = [Duration::MAX; Stage::ALL.len()];
    awake::<CUBES, _>(bencher, world, |world| {
        for (least, stage) in fastest.iter_mut().zip(Stage::ALL) {
            *least = world.stage_time(stage).min(*least);
        }
    });
    let [_, contacts, solve, end] = fastest;
    eprintln!("{CUBES} on {threads}: contacts {contacts:.1?}, solve {solve:.1?}, end {end:.1?}");
}

/// The pile once all of it sleeps on our backend, a step of it at a time. Before it, the times of
/// the steps that make it so: the last stage (which works out the islands) while the pile only
/// waits to sleep (the median) and in the step that lays it down, and the step in which a ball wakes it.
#[cfg(feature = "own")]
#[divan::bench(consts = [1_000, 5_000, 20_000], args = [1, 6, 12], sample_count = 30, sample_size = 100)]
fn asleep_own<const CUBES: usize>(bencher: divan::Bencher<'_, '_>, threads: usize) {
    match laid_down(CUBES, threads) {
        Ok(mut world) => bencher.bench_local(|| world.step().map(|r| r.contact_pairs).ok()),
        Err(error) => eprintln!("the pile of {CUBES} did not start: {error}"),
    }
}

#[cfg(feature = "own")]
fn laid_down(cubes: usize, threads: usize) -> Result<OwnBackend> {
    let own = || OwnBackend::with_threads(PhysicsSettings::default(), threads);
    let mut world = started(own(), cubes, true)?;
    let (mut waits, mut lays) = (Vec::new(), Duration::ZERO);
    let (mut steps, mut fastest) = (START, Duration::MAX);
    while world.sleep().awake > 0 && steps < 1_800 {
        let before = world.sleep().awake;
        let from = Instant::now();
        world.step()?;
        let whole = from.elapsed();
        let end = world.stage_time(Stage::End);
        if world.sleep().awake < before {
            lays = lays.max(end);
        } else {
            waits.push(end);
            fastest = fastest.min(whole);
        }
        steps += 1;
    }
    let report = world.sleep();
    eprintln!("{cubes} on {threads}: {report:?} after {steps} steps");
    waits.sort_unstable();
    let usual = waits.get(waits.len() / 2).copied().unwrap_or_default();
    eprintln!("  last stage: {usual:.1?} while awake, {lays:.1?} to lay down");
    let ball = Shape::Sphere { radius: 0.4 };
    let over = f64::from(u16::from(pile_scene::LAYERS)) * 1.01 + 0.41;
    let at = Vec3::new(3.0, over as Real, 3.0);
    let ball = world.add_body(&BodyDesc::new(BodyKind::Dynamic, ball, at))?;
    let (mut wakes, mut beside) = (Duration::ZERO, Duration::ZERO);
    for _ in 0..10 {
        let before = world.sleep().asleep;
        let from = Instant::now();
        world.step()?;
        let whole = from.elapsed();
        if world.sleep().asleep < before {
            wakes = whole;
        } else {
            beside = beside.max(whole);
        }
    }
    eprintln!("  the step that wakes it: {wakes:.1?}, an awake one {fastest:.1?}");
    eprintln!("  a ball in the air beside the sleepers: {beside:.1?} at most");
    world.remove_body(ball)?;
    for _ in 0..1_800 {
        if world.sleep().awake > 0 {
            world.step()?;
        }
    }
    Ok(world)
}

/// The pile of 1 000 cubes after 30 ticks: the bench starts from an awake pile in full contact
/// (by 120 ticks it is asleep and a step costs a tenth). Returns the world and its state.
fn pile() -> Option<(RapierBackend, PhysicsState)> {
    pile_of(false, START, None)
}

/// The pile with every cube asking for contact events (`flagged`, so each step also gives
/// its contact samples) and a ground held from above only when `one_way`, run for `ticks` ticks.
fn pile_of(
    flagged: bool,
    ticks: u32,
    one_way: Option<OneWay>,
) -> Option<(RapierBackend, PhysicsState)> {
    let mut world = RapierBackend::new(PhysicsSettings::default()).ok()?;
    let mut descs = pile_scene::descs(10, 10, true);
    let (ground, cubes) = descs.split_first_mut()?;
    ground.colliders[0].one_way = one_way;
    world.add_body(ground).ok()?;
    for cube in cubes {
        cube.contact_events = flagged;
        world.add_body(cube).ok()?;
    }
    for _ in 0..ticks {
        world.step().ok()?;
    }
    let saved = world.save_state().ok()?;
    Some((world, saved))
}

#[divan::bench(args = [1, 2, 4, 8])]
fn step_pile_1000(bencher: divan::Bencher<'_, '_>, threads: usize) {
    step_from(bencher, threads, pile());
}

/// The awake pile at tick 30 with every cube flagged (GS-3a: the cost of the samples).
#[divan::bench(args = [1, 4])]
fn step_flagged_pile_1000(bencher: divan::Bencher<'_, '_>, threads: usize) {
    step_from(bencher, threads, pile_of(true, 30, None));
}

/// The awake pile at tick 30 on a one-way ground (PH-14: the cost of the surfaces over
/// `step_pile_1000`, which asks no contact anything).
#[divan::bench(args = [1, 4])]
fn step_one_way_pile_1000(bencher: divan::Bencher<'_, '_>, threads: usize) {
    step_from(
        bencher,
        threads,
        pile_of(false, 30, Some(OneWay::default())),
    );
}

/// The flagged pile at rest (asleep) at tick 240: the samples are most of what a step does.
#[divan::bench]
fn step_flagged_resting_1000(bencher: divan::Bencher<'_, '_>) {
    step_from(bencher, 1, pile_of(true, 240, None));
}

/// Steps a copy of `pile`'s saved state in a world with a pool of `threads`.
fn step_from(
    bencher: divan::Bencher<'_, '_>,
    threads: usize,
    pile: Option<(RapierBackend, PhysicsState)>,
) {
    let Some((_, saved)) = pile else {
        return;
    };
    // Each sample steps its own copy of the pile at tick 30; making the copy is not timed.
    bencher
        .with_inputs(|| {
            let mut copy = RapierBackend::with_threads(PhysicsSettings::default(), threads).ok()?;
            copy.restore_state(&saved).ok()?;
            Some(copy)
        })
        .bench_local_refs(|copy| {
            let world = copy.as_mut()?;
            world.step().ok().map(|r| r.contact_pairs)
        });
}

#[divan::bench]
fn restore_pile_1000(bencher: divan::Bencher<'_, '_>) {
    let Some((mut world, saved)) = pile() else {
        return;
    };
    bencher.bench_local(|| world.restore_state(&saved).is_ok());
}
