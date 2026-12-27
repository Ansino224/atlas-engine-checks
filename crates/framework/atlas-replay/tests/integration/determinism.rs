//! End-to-end determinism: the same simulation with 1 and with N threads, recorded and
//! replayed, produces exactly the same state; and a tampered input is detected.
#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_ecs::World;
use atlas_math::{Pcg32, Seed};
use atlas_reflect::{reflect, TypeRegistry, Value};
use atlas_replay::{hash_world, Recorder, Recording, Replayer};
use atlas_sim::{SimConfig, Simulation, System};

const SEED: u64 = 2026;
const ENTITIES: usize = 20_000;
const TICKS: u64 = 200;
const CHECKPOINT_EVERY: u64 = 20;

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

fn build(threads: usize) -> Simulation {
    let mut sim = Simulation::new(SimConfig {
        seed: Seed::new(SEED),
        rate_hz: 64,
        threads,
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

fn record(threads: usize) -> Recording {
    let registry = registry();
    let mut sim = build(threads);
    let mut recorder = Recorder::new(SEED, 64);
    let mut script = Seed::new(SEED).derive(2).rng();
    for tick in 0..TICKS {
        if tick % 7 == 0 {
            let input = input_value(&mut script);
            recorder.input(tick, input.clone()).unwrap();
            apply_input(&mut sim.world, &input);
        }
        sim.step().unwrap();
        if sim.tick().is_multiple_of(CHECKPOINT_EVERY) {
            recorder
                .checkpoint(sim.tick(), hash_world(&sim.world, &registry))
                .unwrap();
        }
    }
    recorder.finish()
}

/// Replays and returns the hash obtained at each checkpoint tick.
fn replay(recording: &Recording, threads: usize) -> Vec<(u64, u64)> {
    let registry = registry();
    let replayer = Replayer::new(recording.clone());
    let mut sim = build(threads);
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
    hashes
}

#[test]
fn the_recording_has_checkpoints_and_inputs() {
    let recording = record(1);
    assert_eq!(
        recording.checkpoints.len(),
        (TICKS / CHECKPOINT_EVERY) as usize
    );
    assert_eq!(recording.inputs.len(), TICKS.div_ceil(7) as usize);
    let distinct: std::collections::HashSet<_> =
        recording.checkpoints.iter().map(|c| c.hash).collect();
    assert_eq!(
        distinct.len(),
        recording.checkpoints.len(),
        "the state really changes between checkpoints"
    );
}

#[test]
fn any_thread_count_reproduces_the_recording_exactly() {
    let recording = record(1);
    let replayer = Replayer::new(recording.clone());
    for threads in [1, 2, 4, 8] {
        let hashes = replay(&recording, threads);
        assert_eq!(
            replayer.first_divergence(&hashes),
            None,
            "diverged with {threads} threads"
        );
        assert_eq!(hashes.len(), recording.checkpoints.len());
    }
}

#[test]
fn recording_with_many_threads_equals_recording_with_one() {
    assert_eq!(record(1).checkpoints, record(6).checkpoints);
}

#[test]
fn a_recording_survives_its_text_form() {
    let recording = record(2);
    let text = recording.to_atl().unwrap();
    let loaded = Recording::from_atl(&text).unwrap();
    let hashes = replay(&loaded, 4);
    assert_eq!(Replayer::new(loaded).first_divergence(&hashes), None);
}

#[test]
fn a_tampered_input_is_detected_at_the_first_affected_checkpoint() {
    let mut recording = record(1);
    let tampered_tick = recording.inputs[5].tick;
    recording.inputs[5].value = Value::Struct(vec![
        ("pick".into(), Value::UInt(3)),
        ("dx".into(), Value::Float(9.0)),
        ("dy".into(), Value::Float(9.0)),
    ]);
    let honest = Replayer::new(record(1));
    let hashes = replay(&recording, 3);
    let divergence = honest
        .first_divergence(&hashes)
        .expect("the change must be noticed");
    assert!(
        divergence.tick > tampered_tick,
        "{divergence:?} vs {tampered_tick}"
    );
    assert_eq!(
        divergence.tick,
        (tampered_tick / CHECKPOINT_EVERY + 1) * CHECKPOINT_EVERY
    );
    let error = honest
        .verify(divergence.tick, divergence.actual)
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-REPLAY-0001");
}
