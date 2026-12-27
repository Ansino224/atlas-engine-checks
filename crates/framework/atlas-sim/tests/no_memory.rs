//! A warm tick asks the allocator for nothing (T-239).
//!
//! The count is of the whole program, so this file has one test, which runs its cases one after
//! another.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::any::TypeId;
use std::hint::black_box;

use atlas_ecs::{Access, World};
use atlas_math::Seed;
use atlas_memtrack_alloc::{asked, Counting};
use atlas_sim::{Event, SimConfig, Simulation, System, SystemGroup};

#[global_allocator]
static COUNTING: Counting = Counting;

/// Ticks before the count, in which the lists get their room.
const WARM: u32 = 120;
const COUNTED: u32 = 630;

struct Place([f64; 3]);
struct Speed([f64; 3]);
struct Heat(f64);

/// What the systems do with the entities.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Case {
    OneThread,
    ParallelQuery,
    ListOfItsOwn,
    /// A stage of four parallel systems in place of the others.
    ParallelSystems,
    /// A parallel system that takes its chunks as [`atlas_ecs::PartChunk`].
    WalkOfChunks,
}

/// 20 000 entities in three archetypes, two of them of more than one chunk; one speed in 700 is
/// turned off.
fn fill(world: &mut World) {
    let place = |i: u32| Place([f64::from(i), 0.0, 0.0]);
    let speed = || Speed([1.0, 2.0, 3.0]);
    let moving = world.spawn_batch((0..9_000).map(|i| (place(i), speed())));
    let warm = world.spawn_batch((0..8_000).map(|i| (place(i), speed(), Heat(1.0))));
    world
        .spawn_batch((0..3_000).map(|i| (place(i), Heat(2.0))))
        .unwrap();
    for entity in moving.unwrap().iter().chain(&warm.unwrap()).step_by(700) {
        assert!(world.set_enabled::<Speed>(*entity, false));
    }
}

fn step(places: &mut [Place], speeds: &[Speed], dt: f64) {
    for (place, speed) in places.iter_mut().zip(speeds) {
        for axis in 0..3 {
            place.0[axis] += speed.0[axis] * dt;
        }
    }
}

fn simulation(case: Case, threads: usize) -> Simulation {
    let mut sim = Simulation::new(SimConfig {
        seed: Seed::new(5),
        rate_hz: 64,
        threads,
    })
    .unwrap();
    fill(&mut sim.world);
    match case {
        Case::ParallelSystems => add_a_stage(&mut sim),
        Case::WalkOfChunks => add_a_walk(&mut sim),
        _ => add_systems(&mut sim, case),
    }
    // Nobody loses its heat: an observer with nothing to do asks for nothing.
    sim.world
        .on_remove::<Heat>("cold", Access::new(), |_, _, _| Ok(()));
    let far = Event {
        kind: 1,
        entity: None,
        data: 0,
    };
    sim.schedule_event(1_000_000, far).unwrap();
    sim
}

/// Four systems that run at the same time, over the same entities.
fn add_a_stage(sim: &mut Simulation) {
    let moves = System::parallel("move", |ctx| {
        let dt = ctx.dt;
        ctx.world
            .for_each_chunk::<(&mut Place, &Speed)>(|_, (p, s)| step(p, s, dt))
    });
    sim.add(moves.reads::<Speed>().writes::<Place>());
    let cool = System::parallel("cool", |ctx| {
        ctx.world.for_each::<(&mut Heat,)>(|_, (heat,)| {
            heat.0 *= 0.99;
        })
    });
    sim.add(cool.writes::<Heat>());
    for name in ["look", "look again"] {
        let mut seen = 0.0;
        let look = System::parallel(name, move |ctx| {
            ctx.world
                .for_each::<(&Speed,)>(|_, (speed,)| seen += speed.0[0])
        });
        sim.add(look.reads::<Speed>());
    }
    assert_eq!(sim.schedule().unwrap().stages().len(), 1);
}

fn add_a_walk(sim: &mut Simulation) {
    let walk = System::parallel("walk", |ctx| {
        let rows = ctx.world.map_chunks(Some(ctx.jobs), |mut chunk| {
            assert!(chunk.take(TypeId::of::<Place>()).is_some());
            chunk.entities().len()
        });
        assert_eq!(rows.iter().sum::<usize>(), 17_000);
        Ok(())
    });
    sim.add(walk.reads::<Speed>().writes::<Place>());
}

fn add_systems(sim: &mut Simulation, case: Case) {
    sim.add_group(SystemGroup::new("late")).unwrap();
    let moves = System::new("move", move |ctx| {
        let dt = ctx.dt;
        if case == Case::ListOfItsOwn {
            black_box(Vec::<u64>::with_capacity(4));
        }
        if case == Case::ParallelQuery {
            return ctx
                .world
                .par_for_each_chunk::<(&mut Place, &Speed)>(ctx.jobs, |_, (p, s)| step(p, s, dt));
        }
        ctx.world
            .for_each_chunk::<(&mut Place, &Speed)>(|_, (p, s)| step(p, s, dt))
    });
    sim.add(moves.reads::<Speed>().writes::<Place>().after("look"));
    let mut seen = 0.0;
    let look = System::new("look", move |ctx| {
        ctx.world.for_each_due::<(&Place,)>(|_, (p,)| {
            seen += p.0[0];
        })
    });
    sim.add(look.reads::<Place>().before("cool"));
    let cool = System::new("cool", |ctx| {
        ctx.world.for_each_chunk::<(&mut Heat,)>(|_, (heat,)| {
            for heat in heat {
                heat.0 *= 0.99;
            }
        })
    });
    sim.add(cool.writes::<Heat>().every(2));
    let keep = System::new("keep", |ctx| {
        ctx.world
            .for_each_chunk_with_disabled::<(&mut Place, &Speed, &Heat)>(|_, (p, s, _)| {
                step(p, s, -0.001);
            })
    });
    let keep = keep.reads::<Speed>().reads::<Heat>().writes::<Place>();
    sim.add(keep.in_group("late").after("move").after("cool"));
}

/// The blocks the counted ticks ask for.
fn blocks(case: Case, threads: usize) -> u64 {
    let mut sim = simulation(case, threads);
    for _ in 0..WARM {
        sim.step().unwrap();
    }
    let before = asked();
    for _ in 0..COUNTED {
        sim.step().unwrap();
    }
    let blocks = asked() - before;
    println!("{case:?}, {threads} threads: {blocks} blocks in {COUNTED} ticks");
    blocks
}

#[test]
fn a_warm_tick_asks_for_no_memory() {
    let mut wrong = Vec::new();
    for threads in [1, 4] {
        // The queue of the job pool takes a block for every 63 calls that come from outside it,
        // and a worker that wakes late may take one.
        let queue = u64::from(COUNTED) / 63 + 1 + threads as u64;
        // A counter that sees nothing would find every tick without a request.
        let a_list_made_in_a_system_is_counted = u64::from(COUNTED)..=u64::from(COUNTED);
        for (case, allowed) in [
            (Case::ListOfItsOwn, a_list_made_in_a_system_is_counted),
            (Case::OneThread, 0..=0),
            (Case::ParallelQuery, 0..=queue),
            (Case::ParallelSystems, 0..=queue),
            // The lists of one walk, however many chunks it has (these are 5): the chunks, their
            // columns and what it gives back.
            (Case::WalkOfChunks, 0..=3 * u64::from(COUNTED) + queue),
        ] {
            // On a crowded machine a worker of the pool may start its life inside the counted ticks (6 blocks more in one
            // run, none in the next). That only adds, so the least of three counts is the tick's own; what a tick really
            // asks for is in all three.
            let mut blocks = self::blocks(case, threads);
            for _ in 0..2 {
                if !allowed.contains(&blocks) {
                    blocks = blocks.min(self::blocks(case, threads));
                }
            }
            if !allowed.contains(&blocks) {
                wrong.push(format!(
                    "{case:?}, {threads} threads: {blocks}, not {allowed:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
