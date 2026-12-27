//! Scheduler cost (empty systems), a movement system over one million entities, and one tick of one
//! million agents (target T-71).
#![expect(clippy::unwrap_used, reason = "a benchmark may unwrap its own setup")]

mod flock;

use atlas_ecs::{Entity, World};
use atlas_math::Seed;
use atlas_scenarios::arena::world::{build as arena, ArenaParams};
use atlas_sim::{ActiveSet, Asleep, SimConfig, Simulation, System};

const N: usize = 1 << 20;
const DT: f64 = 1.0 / 64.0;

struct Pos([f64; 3]);
struct Vel([f64; 3]);

fn main() {
    divan::main();
}

fn simulation() -> Option<Simulation> {
    Simulation::new(SimConfig {
        seed: Seed::new(1),
        rate_hz: 64,
        threads: 12,
    })
    .ok()
}

#[divan::bench(args = [10, 100, 1000])]
fn empty_systems_per_tick(bencher: divan::Bencher<'_, '_>, systems: usize) {
    let Some(mut sim) = simulation() else {
        return;
    };
    for _ in 0..systems {
        sim.add(System::new("empty", |_| Ok(())));
    }
    bencher.bench_local(|| {
        let _ = sim.step();
    });
}

#[divan::bench]
fn move_one_million_entities(bencher: divan::Bencher<'_, '_>) {
    let Some(mut sim) = simulation() else {
        return;
    };
    let spawned = sim
        .world
        .spawn_batch((0..N).map(|i| (Pos([i as f64, 0.0, 0.0]), Vel([1.0, 2.0, 3.0]))));
    drop(spawned);
    sim.add(System::new("move", |ctx| {
        ctx.world
            .par_for_each_chunk::<(&mut Pos, &Vel)>(ctx.jobs, |_, (pos, vel)| {
                for (p, v) in pos.iter_mut().zip(vel.iter()) {
                    for k in 0..3 {
                        p.0[k] += v.0[k] * DT;
                    }
                }
            })
    }));
    bencher.bench_local(|| {
        let _ = sim.step();
    });
}

/// One tick of the arena of `headless-sim`: every agent walks to its goal, some are replaced every 32
/// ticks (the slowest samples). The population the figures of T-71 were extrapolated from.
#[divan::bench(args = [1, 12], sample_count = 96, sample_size = 1)]
fn arena_tick_1m(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let params = ArenaParams {
        agents: N,
        ..ArenaParams::default()
    };
    let mut sim = arena(&params, 1, threads).unwrap();
    bencher.bench_local(|| sim.step().unwrap());
    assert_eq!(sim.world.len(), N);
}

/// One tick of a flock: every agent looks at its neighbours, at the density of 10 000 agents in a
/// cube of 100 m.
#[divan::bench(args = [1, 12], sample_count = 10, sample_size = 1)]
fn flock_tick_1m(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let mut sim = flock::flock(N, 235.0, threads).unwrap();
    bencher.bench_local(|| sim.step().unwrap());
}

struct A(f64);
struct B(f64);
struct C(f64);
struct D(f64);

const PER_KIND: usize = 1 << 18;

/// Four systems, each over its own component, each doing the same single-threaded work.
/// Run one after the other as ordinary systems, or at the same time as parallel systems.
fn four_independent_systems(parallel: bool) -> Option<Simulation> {
    let mut sim = simulation()?;
    for i in 0..PER_KIND {
        let x = i as f64;
        drop(sim.world.spawn((A(x),)));
        drop(sim.world.spawn((B(x),)));
        drop(sim.world.spawn((C(x),)));
        drop(sim.world.spawn((D(x),)));
    }
    macro_rules! system {
        ($name:literal, $kind:ident) => {
            if parallel {
                sim.add(
                    System::parallel($name, |ctx| {
                        ctx.world
                            .for_each::<(&mut $kind,)>(|_, (v,)| v.0 = (v.0 + 1.0).sqrt())
                    })
                    .writes::<$kind>(),
                );
            } else {
                sim.add(System::new($name, |ctx| {
                    ctx.world
                        .for_each::<(&mut $kind,)>(|_, (v,)| v.0 = (v.0 + 1.0).sqrt())
                }));
            }
        };
    }
    system!("a", A);
    system!("b", B);
    system!("c", C);
    system!("d", D);
    Some(sim)
}

#[divan::bench(args = [false, true])]
fn four_systems_on_four_components(bencher: divan::Bencher<'_, '_>, parallel: bool) {
    let Some(mut sim) = four_independent_systems(parallel) else {
        return;
    };
    bencher.bench_local(|| {
        let _ = sim.step();
    });
}

/// A million agents, of three components, awake.
fn awake() -> (World, Vec<Entity>) {
    let mut world = World::new();
    let agents = (0..N).map(|i| (Pos([i as f64; 3]), Vel([1.0; 3]), A(0.0)));
    let ids = world.spawn_batch(agents).unwrap();
    (world, ids)
}

/// One in `part` of a million agents goes to sleep until the next tick, and wakes.
#[divan::bench(args = [10, 1000], sample_count = 40, sample_size = 1)]
fn sleep_and_wake_of_1m(bencher: divan::Bencher<'_, '_>, part: usize) {
    let (mut world, ids) = awake();
    let mut set = ActiveSet::of::<Pos>();
    let mut tick = 0;
    set.refresh(&world);
    bencher.bench_local(|| {
        for id in ids.iter().step_by(part) {
            set.sleep(&mut world, *id, Asleep::for_ticks(tick, 1));
        }
        tick += 1;
        world.advance_tick();
        assert_eq!(set.advance(&mut world, tick), N.div_ceil(part));
        set.len()
    });
}

/// A million agents asleep; each tick one in 1 000 wakes and goes back to sleep for 1 000 ticks.
#[divan::bench(sample_count = 100, sample_size = 1)]
fn a_tick_of_1m_asleep(bencher: divan::Bencher<'_, '_>) {
    let (mut world, ids) = awake();
    let mut set = ActiveSet::of::<Pos>();
    for (i, id) in ids.iter().enumerate() {
        set.sleep(&mut world, *id, Asleep::for_ticks(i as u64 % 1000, 1));
    }
    let mut tick = 0;
    bencher.bench_local(|| {
        tick += 1;
        world.advance_tick();
        let woken = set.advance(&mut world, tick);
        for id in set.iter().collect::<Vec<_>>() {
            set.sleep(&mut world, id, Asleep::for_ticks(tick, 1000));
        }
        woken
    });
}
