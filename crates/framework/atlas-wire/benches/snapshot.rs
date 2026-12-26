//! Cost of the world snapshot codec: capture, encode, decode and restore a world of 10 000,
//! 100 000 and 1 000 000 entities, and a delta of 10 000 changed entities (documented targets
//! T-30: snapshot of 1 000 000 entities encoded in under 50 ms, delta of 10 000 changes in
//! under 1 ms).
//!
//! ```text
//! cargo bench -p atlas-wire --bench snapshot
//! ```
//!
//! The first column of the divan table is the fastest sample. The worlds are built once per size
//! (not timed) and kept for the rest of the run, so the 1 000 000 table needs about 1 GB.
//! `encode_value` times the byte codec alone; `encode_snapshot` also includes `Snapshot::to_value`
//! (and `decode_snapshot` `Snapshot::from_value`). The default limits of `Snapshot::encode` (64 MB)
//! refuse a world of 1 000 000 entities (99 MB), so every size uses `encode_with` and raised
//! limits. `encode_direct` is `Snapshot::encode_with` (no value tree, TG-12); `encode_world` and
//! `encode_world_threads` write the bytes straight from the world (`Snapshot::encode_world`, on
//! the calling thread and on a pool of `THREADS`). `delta_encode` is the direct writer of TG-4,
//! `delta_encode_tree` the value tree it replaced. `restore` runs at every size since its lookup per entity is a binary search (AP-27;
//! the linear find before took 19 ms at 10 000 and 1.5 s at 100 000).
//! Gated by `atlas-ci bench` (group `snapshot`); its ratio check reads the `restore` series.
#![expect(clippy::unwrap_used, reason = "a benchmark may unwrap its own setup")]

use std::sync::OnceLock;

use atlas_ecs::World;
use atlas_jobs::JobSystem;
use atlas_reflect::{reflect, TypeRegistry, Value};
use atlas_wire::{decode_with, encode_with, Delta, Limits, Snapshot};

fn main() {
    divan::main();
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pos {
    x: f64,
    y: f64,
    z: f64,
}
reflect!(Pos {
    x: f64,
    y: f64,
    z: f64
});

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Hp {
    value: u32,
}
reflect!(Hp { value: u32 });

const SIZES: [usize; 3] = [10_000, 100_000, 1_000_000];
const CHANGES: usize = 10_000;
/// Threads of the pool of `encode_world_threads`: half of the 12 logical threads of the
/// reference machine, as `res.py` gives a build.
const THREADS: usize = 6; // fixed: the bench's pool size

fn jobs() -> &'static JobSystem {
    static JOBS: OnceLock<JobSystem> = OnceLock::new();
    JOBS.get_or_init(|| JobSystem::new(THREADS).unwrap())
}

/// `Snapshot::encode` uses the default limits (1 048 576 items, 64 MB), which a world of
/// 1 000 000 entities exceeds; the benchmark raises them to measure the codec itself.
fn limits() -> Limits {
    Limits {
        max_items: 1 << 28, // fixed: bench input larger than the untrusted-data default
        max_bytes: 1 << 31, // fixed: bench input larger than the untrusted-data default
        ..Limits::default()
    }
}

struct Fixture {
    world: World,
    registry: TypeRegistry,
    snapshot: Snapshot,
    value: Value,
    bytes: Vec<u8>,
    changed: Snapshot,
    delta: Delta,
    delta_bytes: Vec<u8>,
}

fn registry() -> TypeRegistry {
    let mut r = TypeRegistry::new();
    r.register_component::<Pos>().unwrap();
    r.register_component::<Hp>().unwrap();
    r
}

fn build(n: usize) -> Fixture {
    let registry = registry();
    let mut world = World::new();
    let bundles = (0..n).map(|i| {
        let f = i as f64;
        (
            Pos {
                x: f,
                y: f * 0.5,
                z: -f,
            },
            Hp {
                value: (i % 100) as u32,
            },
        )
    });
    world.spawn_batch(bundles).unwrap();
    let snapshot = Snapshot::capture(&world, &registry);
    assert_eq!(
        snapshot.entities.len(),
        n,
        "the snapshot holds every entity"
    );
    let value = snapshot.to_value();
    let bytes = encode_with(&value, &limits()).unwrap();
    let decoded = Snapshot::from_value(&decode_with(&bytes, &limits()).unwrap()).unwrap();
    assert_eq!(decoded, snapshot, "round trip");
    let direct = Snapshot::encode_world_on(jobs(), &world, &registry, &limits()).unwrap();
    assert!(direct == bytes, "the world writer gives the tree's bytes");
    eprintln!(
        "{n} entities: {} bytes; Snapshot::encode with default limits ok: {}",
        bytes.len(),
        snapshot.encode().is_ok()
    );

    let mut ids: Vec<_> = world.iter_entities().collect();
    ids.sort_unstable();
    let stride = (n / CHANGES).max(1);
    let mut touched = 0;
    for id in ids.iter().step_by(stride).take(CHANGES) {
        world.get_mut::<Pos>(*id).unwrap().x += 1.0;
        touched += 1;
    }
    assert_eq!(touched, CHANGES, "exactly {CHANGES} entities changed");
    world.advance_tick();
    let changed = Snapshot::capture(&world, &registry);
    let delta = Delta::between(&snapshot, &changed).unwrap();
    assert_eq!(delta.changed.len(), CHANGES, "the delta holds every change");
    assert_eq!(delta.apply(&snapshot).unwrap(), changed, "delta round trip");
    let delta_bytes = delta.encode().unwrap();
    assert!(
        delta_bytes == encode_with(&delta.to_value(), &Limits::default()).unwrap(),
        "the direct delta gives the tree's bytes"
    );
    Fixture {
        world,
        registry,
        snapshot,
        value,
        bytes,
        changed,
        delta,
        delta_bytes,
    }
}

fn fixture(n: usize) -> &'static Fixture {
    static CELLS: [OnceLock<Fixture>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let slot = SIZES.iter().position(|s| *s == n).unwrap();
    CELLS[slot].get_or_init(|| build(n))
}

#[divan::bench(args = SIZES, sample_count = 10, sample_size = 1)]
fn capture(n: usize) -> usize {
    let f = fixture(n);
    Snapshot::capture(&f.world, &f.registry).entities.len()
}

#[divan::bench(args = SIZES, sample_count = 10, sample_size = 1)]
fn encode_snapshot(n: usize) -> usize {
    let f = fixture(n);
    let bytes = encode_with(&f.snapshot.to_value(), &limits()).unwrap();
    assert_eq!(bytes.len(), f.bytes.len());
    bytes.len()
}

#[divan::bench(args = SIZES, sample_count = 10, sample_size = 1)]
fn encode_direct(n: usize) -> usize {
    let f = fixture(n);
    let bytes = f.snapshot.encode_with(&limits()).unwrap();
    assert_eq!(bytes.len(), f.bytes.len());
    bytes.len()
}

#[divan::bench(args = SIZES, sample_count = 10, sample_size = 1)]
fn encode_world(n: usize) -> usize {
    let f = fixture(n);
    let bytes = Snapshot::encode_world(&f.world, &f.registry, &limits()).unwrap();
    assert_eq!(bytes.len(), f.bytes.len());
    bytes.len()
}

#[divan::bench(args = SIZES, sample_count = 10, sample_size = 1)]
fn encode_world_threads(n: usize) -> usize {
    let f = fixture(n);
    let bytes = Snapshot::encode_world_on(jobs(), &f.world, &f.registry, &limits()).unwrap();
    assert_eq!(bytes.len(), f.bytes.len());
    bytes.len()
}

#[divan::bench(args = SIZES, sample_count = 10, sample_size = 1)]
fn encode_value(n: usize) -> usize {
    let f = fixture(n);
    let bytes = encode_with(&f.value, &limits()).unwrap();
    assert_eq!(bytes.len(), f.bytes.len());
    bytes.len()
}

#[divan::bench(args = SIZES, sample_count = 10, sample_size = 1)]
fn decode_snapshot(n: usize) -> usize {
    let f = fixture(n);
    let value = decode_with(&f.bytes, &limits()).unwrap();
    Snapshot::from_value(&value).unwrap().entities.len()
}

#[divan::bench(args = SIZES, sample_count = 10, sample_size = 1)]
fn decode_value(n: usize) -> bool {
    let f = fixture(n);
    decode_with(&f.bytes, &limits()).unwrap() == f.value
}

#[divan::bench(args = SIZES, sample_count = 10, sample_size = 1)]
fn restore(n: usize) -> usize {
    let f = fixture(n);
    f.snapshot
        .restore(&f.registry)
        .unwrap()
        .iter_entities()
        .count()
}

#[divan::bench(args = SIZES, sample_count = 20, sample_size = 1)]
fn delta_between(n: usize) -> usize {
    let f = fixture(n);
    Delta::between(&f.snapshot, &f.changed)
        .unwrap()
        .changed
        .len()
}

#[divan::bench(args = SIZES, sample_count = 20, sample_size = 1)]
fn delta_encode(n: usize) -> usize {
    let f = fixture(n);
    let bytes = f.delta.encode().unwrap();
    assert_eq!(bytes.len(), f.delta_bytes.len());
    bytes.len()
}

#[divan::bench(args = SIZES, sample_count = 20, sample_size = 1)]
fn delta_encode_tree(n: usize) -> usize {
    let f = fixture(n);
    let bytes = encode_with(&f.delta.to_value(), &Limits::default()).unwrap();
    assert_eq!(bytes, f.delta_bytes);
    bytes.len()
}

#[divan::bench(args = SIZES, sample_count = 20, sample_size = 1)]
fn delta_decode(n: usize) -> usize {
    let f = fixture(n);
    Delta::decode(&f.delta_bytes).unwrap().changed.len()
}

#[divan::bench(args = SIZES, sample_count = 20, sample_size = 1)]
fn delta_apply(n: usize) -> usize {
    let f = fixture(n);
    f.delta.apply(&f.snapshot).unwrap().entities.len()
}
