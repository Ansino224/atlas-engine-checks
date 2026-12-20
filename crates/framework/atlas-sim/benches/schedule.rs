//! Scheduler cost (empty systems) and a movement system over one million entities.

use atlas_math::Seed;
use atlas_sim::{SimConfig, Simulation, System};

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
