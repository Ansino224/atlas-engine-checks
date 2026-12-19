//! Cost of recording and replaying a run of the simulation of `tests/determinism.rs` (20 000
//! particles, a movement, a wander and a churn system on 4 threads, 200 ticks at 64 Hz), and the
//! parts of recording on their own (documented target T-74: recording costs under 5 % of a
//! tick).
//!
//! ```text
//! cargo bench -p atlas-replay --bench replay
//! ```
//!
//! `run_plain` steps the prepared simulation (200 ticks, building it is not timed) with no recorder; `run_recorded` also records one input
//! every 7 ticks and a `hash_world` checkpoint every 20 ticks (the settings of the determinism
//! test); `run_replayed` replays that recording and compares every checkpoint. The overhead is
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
fn run(mut sim: Simulation, record: bool, how: How) -> (Recording, u64) {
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
                .checkpoint(sim.tick(), how(&sim, &registry))
                .unwrap();
        }
    }
    (recorder.finish(), hash_world(&sim.world, &registry))
}

#[divan::bench(sample_count = 20, sample_size = 1)]
fn run_plain(bencher: divan::Bencher<'_, '_>) {
    bencher.with_inputs(build).bench_local_values(|sim| {
        let (recording, hash) = run(sim, false, typed);
        assert!(recording.checkpoints.is_empty());
        hash
    });
}

#[divan::bench(sample_count = 20, sample_size = 1)]
fn run_recorded_old(bencher: divan::Bencher<'_, '_>) {
    bencher.with_inputs(build).bench_local_values(|sim| {
        let (recording, hash) = run(sim, true, old);
        assert_eq!(
            recording.checkpoints.len(),
            (TICKS / CHECKPOINT_EVERY) as usize
        );
        assert_eq!(recording.inputs.len(), TICKS.div_ceil(INPUT_EVERY) as usize);
        hash
    });
}

#[divan::bench(sample_count = 20, sample_size = 1)]
fn run_recorded_typed(bencher: divan::Bencher<'_, '_>) {
    bencher.with_inputs(build).bench_local_values(|sim| {
        let (recording, hash) = run(sim, true, typed);
        assert_eq!(
            recording.checkpoints.len(),
            (TICKS / CHECKPOINT_EVERY) as usize
        );
        assert_eq!(recording.inputs.len(), TICKS.div_ceil(INPUT_EVERY) as usize);
        hash
    });
}

#[divan::bench(sample_count = 20, sample_size = 1)]
fn run_recorded_on_jobs(bencher: divan::Bencher<'_, '_>) {
    bencher.with_inputs(build).bench_local_values(|sim| {
        let (recording, hash) = run(sim, true, on_jobs);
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
    let (recording, _) = run(build(), true, typed);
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

type How = fn(&Simulation, &TypeRegistry) -> u64;
fn old(sim: &Simulation, r: &TypeRegistry) -> u64 { reflected(&sim.world, r) }
fn typed(sim: &Simulation, r: &TypeRegistry) -> u64 { hash_world(&sim.world, r) }
fn on_jobs(sim: &Simulation, r: &TypeRegistry) -> u64 { hash_world_on(sim.jobs(), &sim.world, r) }

const MIX: u64 = 0x9E37_79B9_7F4A_7C15;
fn finalize(value: u64) -> u64 {
    let mut z = value;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
#[derive(Clone, Copy, Default)]
struct Column { count: u64, sum: u64, spread: u64 }
impl Column {
    fn add(&mut self, c: u64) {
        self.count += 1;
        self.sum = self.sum.wrapping_add(c);
        self.spread = self.spread.wrapping_add(finalize(c ^ MIX));
    }
}
/// The loop of `ChunkSums::of` before TG-6; worlds of one component type.
fn reflected(world: &World, registry: &TypeRegistry) -> u64 {
    let names: Vec<&'static str> = registry.names().collect();
    let mut keys: Vec<u64> = Vec::new();
    let mut entities_sum = Column::default();
    let mut total = Column::default();
    let mut id = 0;
    registry.for_each_chunk(world, |entities, columns| {
        keys.clear();
        keys.extend(entities.iter().map(|e| finalize((u64::from(e.index()) << 32) + u64::from(e.generation()))));
        for &k in keys.iter() { entities_sum.add(k); }
        for column in columns {
            let Ok(_slot) = names.binary_search(&column.name) else { continue };
            id = atlas_math::fnv1a64(column.name.as_bytes());
            let mut target = Column::default();
            for (row, &k) in keys.iter().enumerate() {
                if let Some(component) = column.get(row) {
                    let mut digest = atlas_reflect::WordDigest::new(id);
                    component.visit(&mut digest);
                    let mut z = digest.finish().wrapping_add(k);
                    if !column.is_enabled(row) { z ^= 0x6469_7361_626C_6564; }
                    target.add(finalize(z));
                }
            }
            total.count += target.count;
            total.sum = total.sum.wrapping_add(target.sum);
            total.spread = total.spread.wrapping_add(target.spread);
        }
    });
    let mut h = atlas_replay::StateHasher::new();
    for w in [5, entities_sum.count, entities_sum.sum, entities_sum.spread, 1, id, total.count, total.sum, total.spread] { h.write_u64(w); }
    h.finish()
}

#[divan::bench(sample_count = 200, sample_size = 1, args = [0, 1, 2])]
fn ab_20k(bencher: divan::Bencher<'_, '_>, how: usize) {
    let sim = build();
    let registry = registry();
    let expected = hash_world(&sim.world, &registry);
    let how: How = [old, typed, on_jobs][how];
    assert_eq!(how(&sim, &registry), expected);
    bencher.bench_local(|| how(&sim, &registry));
}

#[divan::bench(sample_count = 20, sample_size = 1, args = [0, 1, 2])]
fn ab_1m(bencher: divan::Bencher<'_, '_>, how: usize) {
    let (world, _, registry) = million();
    let mut sim = Simulation::new(SimConfig { seed: Seed::new(SEED), rate_hz: 64, threads: THREADS }).unwrap();
    sim.world = world;
    let how: How = [old, typed, on_jobs][how];
    assert_eq!(how(&sim, &registry), hash_world(&sim.world, &registry));
    bencher.bench_local(|| how(&sim, &registry));
}

/// Nested and wide, with a list and a text: the shape of a real component.
#[derive(Clone, Debug, Default)]
struct Wide {
    place: atlas_math::Vec3, turn: atlas_math::Quat, size: atlas_math::Vec3,
    speed: atlas_math::Vec3, spin: atlas_math::Vec3, mass: f64, drag: f64,
    layer: u32, mask: u32, on: bool, kind: u8, target: Option<u64>, group: i32,
}
reflect!(Wide {
    place: Vec3, turn: Quat, size: Vec3, speed: Vec3, spin: Vec3, mass: f64, drag: f64,
    layer: u32, mask: u32, on: bool, kind: u8, target: Option<u64>, group: i32
});
use atlas_math::{Quat, Vec3};

#[divan::bench(sample_count = 100, sample_size = 1, args = [0, 1, 2])]
fn ab_wide_20k(bencher: divan::Bencher<'_, '_>, how: usize) {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Wide>().unwrap();
    let mut sim = Simulation::new(SimConfig { seed: Seed::new(SEED), rate_hz: 64, threads: THREADS }).unwrap();
    sim.world.spawn_batch((0..ENTITIES).map(|i| (Wide { mass: i as f64, target: (i % 2 == 0).then_some(3), ..Wide::default() },))).unwrap();
    let how: How = [old, typed, on_jobs][how];
    assert_eq!(how(&sim, &registry), hash_world(&sim.world, &registry));
    bencher.bench_local(|| how(&sim, &registry));
}

trait Hand { fn hand(&self, d: &mut atlas_reflect::WordDigest); }
use atlas_reflect::ValueSink as _;
impl Hand for Particle {
    fn hand(&self, d: &mut atlas_reflect::WordDigest) { d.float(self.x); d.float(self.y); d.float(self.vx); d.float(self.vy); }
}
fn v3(v: &Vec3, d: &mut atlas_reflect::WordDigest) { d.float(v.x); d.float(v.y); d.float(v.z); }
impl Hand for Wide {
    fn hand(&self, d: &mut atlas_reflect::WordDigest) {
        v3(&self.place, d);
        d.float(self.turn.x); d.float(self.turn.y); d.float(self.turn.z); d.float(self.turn.w);
        v3(&self.size, d); v3(&self.speed, d); v3(&self.spin, d);
        d.float(self.mass); d.float(self.drag); d.uint(self.layer.into()); d.uint(self.mask.into());
        d.bool(self.on); d.uint(self.kind.into());
        match self.target { Some(t) => d.uint(t), None => d.null() }
        d.int(self.group.into());
    }
}
fn column<T: Hand>(rows: &[T], out: &mut Vec<u64>) {
    out.clear();
    out.extend(rows.iter().map(|r| { let mut d = atlas_reflect::WordDigest::new(7); r.hand(&mut d); d.finish() }));
}
fn digests_ab<T: Hand + atlas_reflect::Describe + Default + Clone>(bencher: divan::Bencher<'_, '_>, how: usize, rows: Vec<T>) {
    let mut registry = TypeRegistry::new();
    registry.register_component::<T>().unwrap();
    let mut world = World::new();
    world.spawn_batch(rows.iter().cloned().map(|r| (r,))).unwrap();
    let mut out = Vec::new();
    let mut check = Vec::new();
    column(&rows[..CHUNK_CAPACITY], &mut check);
    registry.for_each_chunk(&world, |_, c| { c[0].digests(7, &mut out); });
    assert_eq!(out, check);
    if how == 0 {
        bencher.bench_local(|| column(divan::black_box(&rows[..]), &mut out));
    } else {
        bencher.bench_local(|| registry.for_each_chunk(&world, |_, c| c[0].digests(7, &mut out)));
    }
}
#[divan::bench(sample_count = 300, sample_size = 1, args = [0, 1])]
fn ab_digest_particle(bencher: divan::Bencher<'_, '_>, how: usize) {
    digests_ab(bencher, how, vec![Particle { x: 1.5, y: 2.0, vx: 0.1, vy: -0.2 }; CHUNK_CAPACITY]);
}
#[divan::bench(sample_count = 300, sample_size = 1, args = [0, 1])]
fn ab_digest_wide(bencher: divan::Bencher<'_, '_>, how: usize) {
    digests_ab(bencher, how, (0..CHUNK_CAPACITY).map(|i| Wide { mass: i as f64, target: (i % 2 == 0).then_some(3), ..Wide::default() }).collect());
}
