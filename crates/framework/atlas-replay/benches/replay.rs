//! Cost of recording and replaying a run of the simulation of `tests/determinism.rs` (20 000
//! particles, a movement, a wander and a churn system on 4 threads, 200 ticks at 64 Hz), and the
//! parts of recording on their own (documented target T-09: recording costs under 5 % of a
//! tick).
//!
//! ```text
//! cargo bench -p atlas-replay --bench replay
//! ```
//!
//! `run_plain` steps the prepared simulation (200 ticks, building it is not timed) with no recorder; `run_recorded` also records one input
//! every 7 ticks and a `hash_world_on` checkpoint, on the threads of the simulation, every 20
//! ticks (the settings of the determinism test); `run_replayed` replays that recording and compares every checkpoint. The overhead is
//! `(run_recorded - run_plain) / run_plain`, computed from the fastest samples; the per-tick
//! cost of each part is also timed. Not gated by `atlas-ci bench`.
#![expect(clippy::unwrap_used, reason = "a benchmark may unwrap its own setup")]

use atlas_ecs::{Entity, World, CHUNK_CAPACITY};
use atlas_math::{Pcg32, Seed};
use atlas_reflect::{reflect, TypeRegistry, Value};
use atlas_replay::{hash_world, hash_world_on, HashCache, Recorder, Recording, Replayer};
use atlas_sim::{SimConfig, Simulation, System};

fn main() {
    divan::main();
}

const SEED: u64 = 2026;
const ENTITIES: usize = 20_000;
const TICKS: u64 = 200;
const CHECKPOINT_EVERY: u64 = 20;
const INPUT_EVERY: u64 = 7;
const THREADS: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Particle {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
}
reflect!(Particle {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64
});

fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Particle>().unwrap();
    registry
}

fn build() -> Simulation {
    let mut sim = Simulation::new(SimConfig {
        seed: Seed::new(SEED),
        rate_hz: 64,
        threads: THREADS,
    })
    .unwrap();
    let mut rng = Seed::new(SEED).derive(1).rng();
    let particles: Vec<_> = (0..ENTITIES)
        .map(|_| {
            (Particle {
                x: rng.next_f64() * 1000.0,
                y: rng.next_f64() * 1000.0,
                vx: rng.next_f64() - 0.5,
                vy: rng.next_f64() - 0.5,
            },)
        })
        .collect();
    sim.world.spawn_batch(particles).unwrap();

    sim.add(System::new("move", |ctx| {
        let dt = ctx.dt;
        ctx.world
            .par_for_each_chunk::<(&mut Particle,)>(ctx.jobs, |_, (particles,)| {
                for p in particles.iter_mut() {
                    p.x = (p.x + p.vx * dt * 60.0).rem_euclid(1000.0);
                    p.y = (p.y + p.vy * dt * 60.0).rem_euclid(1000.0);
                }
            })
    }));

    sim.add(
        System::new("wander", |ctx| {
            let base = ctx.rng.next_u64();
            let (index, count) = (ctx.slice_index as usize, ctx.slice_count as usize);
            ctx.world.par_for_each_chunk::<(&mut Particle,)>(
                ctx.jobs,
                move |entities, (particles,)| {
                    let len = particles.len();
                    let range = len * index / count..len * (index + 1) / count;
                    let mut rng = Seed::new(base).derive(u64::from(entities[0].index())).rng();
                    for p in &mut particles[range] {
                        p.vx = (p.vx + (rng.next_f64() - 0.5) * 0.01).clamp(-1.0, 1.0);
                        p.vy = (p.vy + (rng.next_f64() - 0.5) * 0.01).clamp(-1.0, 1.0);
                    }
                },
            )
        })
        .sliced(4),
    );

    sim.add(
        System::new("churn", |ctx| {
            let mut ids: Vec<_> = ctx.world.iter_entities().collect();
            ids.sort_unstable();
            for _ in 0..25 {
                let victim = ids[ctx.rng.next_u32() as usize % ids.len()];
                ctx.commands.despawn(victim);
                ctx.commands.spawn((Particle {
                    x: ctx.rng.next_f64() * 1000.0,
                    y: ctx.rng.next_f64() * 1000.0,
                    vx: 0.0,
                    vy: 0.0,
                },));
            }
            Ok(())
        })
        .every(16),
    );
    sim
}

fn input_value(rng: &mut Pcg32) -> Value {
    Value::Struct(vec![
        ("pick".into(), Value::UInt(u64::from(rng.next_u32()))),
        ("dx".into(), Value::Float(rng.next_f64() - 0.5)),
        ("dy".into(), Value::Float(rng.next_f64() - 0.5)),
    ])
}

fn apply_input(world: &mut World, input: &Value) {
    let mut ids: Vec<_> = world.iter_entities().collect();
    ids.sort_unstable();
    let (Some(Value::UInt(pick)), Some(Value::Float(dx)), Some(Value::Float(dy))) =
        (input.field("pick"), input.field("dx"), input.field("dy"))
    else {
        return;
    };
    let target = ids[usize::try_from(*pick).unwrap() % ids.len()];
    if let Some(p) = world.get_mut::<Particle>(target) {
        p.vx += dx;
        p.vy += dy;
    }
}

/// Runs the ticks of a prepared simulation; with `record` it also records inputs and
/// checkpoints. Returns the recording (empty without `record`) and the hash of the final world.
fn run(mut sim: Simulation, record: bool) -> (Recording, u64) {
    let registry = registry();
    let mut recorder = Recorder::new(SEED, 64);
    let mut script = Seed::new(SEED).derive(2).rng();
    for tick in 0..TICKS {
        if tick % INPUT_EVERY == 0 {
            let input = input_value(&mut script);
            if record {
                recorder.input(tick, input.clone()).unwrap();
            }
            apply_input(&mut sim.world, &input);
        }
        sim.step().unwrap();
        if record && sim.tick().is_multiple_of(CHECKPOINT_EVERY) {
            recorder
                .checkpoint(sim.tick(), hash_world_on(sim.jobs(), &sim.world, &registry))
                .unwrap();
        }
    }
    (recorder.finish(), hash_world(&sim.world, &registry))
}

#[divan::bench(sample_count = 20, sample_size = 1)]
fn run_plain(bencher: divan::Bencher<'_, '_>) {
    bencher.with_inputs(build).bench_local_values(|sim| {
        let (recording, hash) = run(sim, false);
        assert!(recording.checkpoints.is_empty());
        hash
    });
}

#[divan::bench(sample_count = 20, sample_size = 1)]
fn run_recorded(bencher: divan::Bencher<'_, '_>) {
    bencher.with_inputs(build).bench_local_values(|sim| {
        let (recording, hash) = run(sim, true);
        assert_eq!(
            recording.checkpoints.len(),
            (TICKS / CHECKPOINT_EVERY) as usize
        );
        assert_eq!(recording.inputs.len(), TICKS.div_ceil(INPUT_EVERY) as usize);
        hash
    });
}

#[divan::bench(sample_count = 20, sample_size = 1)]
fn run_replayed(bencher: divan::Bencher<'_, '_>) {
    let (recording, _) = run(build(), true);
    let registry = registry();
    bencher.with_inputs(build).bench_local_values(|mut sim| {
        let replayer = Replayer::new(recording.clone());
        let mut hashes = Vec::new();
        for tick in 0..TICKS {
            for event in replayer.inputs_at(tick) {
                apply_input(&mut sim.world, &event.value);
            }
            sim.step().unwrap();
            if sim.tick().is_multiple_of(CHECKPOINT_EVERY) {
                hashes.push((sim.tick(), hash_world(&sim.world, &registry)));
            }
        }
        assert_eq!(
            replayer.first_divergence(&hashes),
            None,
            "the replay diverged"
        );
        hashes.len()
    });
}

/// One tick of the simulation, no recording (the denominator of the 5 % target).
#[divan::bench(sample_count = 50, sample_size = 1)]
fn tick_plain(bencher: divan::Bencher<'_, '_>) {
    let mut sim = build();
    bencher.bench_local(|| {
        sim.step().unwrap();
        sim.tick()
    });
}

/// `hash_world` of the 20 000 particles: the cost of one checkpoint.
#[divan::bench(sample_count = 50, sample_size = 1)]
fn checkpoint_hash(bencher: divan::Bencher<'_, '_>) {
    let sim = build();
    let registry = registry();
    let expected = hash_world(&sim.world, &registry);
    bencher.bench_local(|| {
        let hash = hash_world(&sim.world, &registry);
        assert_eq!(hash, expected);
        hash
    });
}

/// The same checkpoint on the threads of the simulation.
#[divan::bench(sample_count = 50, sample_size = 1)]
fn checkpoint_hash_on_jobs(bencher: divan::Bencher<'_, '_>) {
    let sim = build();
    let registry = registry();
    let expected = hash_world(&sim.world, &registry);
    bencher.bench_local(|| {
        let hash = hash_world_on(sim.jobs(), &sim.world, &registry);
        assert_eq!(hash, expected);
        hash
    });
}

/// Recording one input event (an owned `Value` pushed on the log).
#[divan::bench(sample_count = 50, sample_size = 1000)]
fn record_input(bencher: divan::Bencher<'_, '_>) {
    let mut script = Seed::new(SEED).derive(2).rng();
    let input = input_value(&mut script);
    bencher
        .with_inputs(|| (Recorder::new(SEED, 64), input.clone()))
        .bench_local_values(|(mut recorder, input)| {
            recorder.input(0, input).unwrap();
            recorder.finish().inputs.len()
        });
}

/// Entities of the large static world (256 full chunks).
const MILLION: usize = 1 << 20;

/// The component of the large static world: five fields, as in the v4 against v5 measurement.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Body {
    x: f64,
    y: f64,
    goal_x: f64,
    goal_y: f64,
    arrivals: u64,
}
reflect!(Body {
    x: f64,
    y: f64,
    goal_x: f64,
    goal_y: f64,
    arrivals: u64
});

fn million() -> (World, Vec<Entity>, TypeRegistry) {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Body>().unwrap();
    let mut world = World::new();
    let bodies: Vec<_> = (0..MILLION)
        .map(|i| {
            (Body {
                x: i as f64,
                y: 1.0,
                goal_x: 2.0,
                goal_y: 3.0,
                arrivals: 4,
            },)
        })
        .collect();
    let entities = world.spawn_bulk(bodies).unwrap();
    world.advance_tick();
    (world, entities, registry)
}

/// `hash_world` of 1 048 576 entities: the full hash the cache is compared with.
#[divan::bench(sample_count = 30, sample_size = 1)]
fn hash_world_1m(bencher: divan::Bencher<'_, '_>) {
    let (world, _, registry) = million();
    bencher.bench_local(|| hash_world(&world, &registry));
}

/// `hash_world_on` of the same world (target T-73 is for 12 threads, as the targets beside it).
#[divan::bench(sample_count = 30, sample_size = 1, args = [4, 12])]
fn hash_world_1m_on_jobs(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let (world, _, registry) = million();
    let jobs = atlas_jobs::JobSystem::new(threads).unwrap();
    assert_eq!(
        hash_world_on(&jobs, &world, &registry),
        hash_world(&world, &registry)
    );
    bencher.bench_local(|| hash_world_on(&jobs, &world, &registry));
}

/// The cache over the large world: before each timed hash, `edit` writes some entities (the
/// argument is the number of the sample) and the tick ends, as after a step of the simulation.
/// The writes are not timed; every value is compared with the full hash at the end.
fn cached_1m(bencher: divan::Bencher<'_, '_>, edit: impl Fn(&mut World, &[Entity], usize)) {
    let (mut world, entities, registry) = million();
    let mut cache = HashCache::new();
    cache.hash(&world, &registry);
    let mut sample = 0;
    let state = std::cell::RefCell::new((&mut world, &mut cache));
    bencher
        .with_inputs(|| {
            let world = &mut *state.borrow_mut().0;
            edit(world, &entities, sample);
            world.advance_tick();
            sample += 1;
        })
        .bench_local_values(|()| {
            let (world, cache) = &mut *state.borrow_mut();
            cache.hash(world, &registry)
        });
    assert_eq!(cache.hash(&world, &registry), hash_world(&world, &registry));
}

fn touch(world: &mut World, entity: Entity) {
    world.get_mut::<Body>(entity).unwrap().x += 1.0;
}

/// Nothing changed since the last hash.
#[divan::bench(sample_count = 100, sample_size = 1)]
fn hash_cache_1m_unchanged(bencher: divan::Bencher<'_, '_>) {
    cached_1m(bencher, |_, _, _| {});
}

/// A mostly static world: about 1 percent of the entities written, in 3 whole chunks of 256.
#[divan::bench(sample_count = 100, sample_size = 1)]
fn hash_cache_1m_one_percent_chunks(bencher: divan::Bencher<'_, '_>) {
    cached_1m(bencher, |world, entities, sample| {
        let first = sample * 3 % 255 * CHUNK_CAPACITY;
        for entity in &entities[first..first + 3 * CHUNK_CAPACITY] {
            touch(world, *entity);
        }
    });
}

/// The worst case: 1 percent of the entities written, spread over every chunk.
#[divan::bench(sample_count = 30, sample_size = 1)]
fn hash_cache_1m_one_percent_scattered(bencher: divan::Bencher<'_, '_>) {
    cached_1m(bencher, |world, entities, _| {
        for entity in entities.iter().step_by(100) {
            touch(world, *entity);
        }
    });
}
