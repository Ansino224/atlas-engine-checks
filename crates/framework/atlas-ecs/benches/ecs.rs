//! ECS performance: creating and iterating a million entities (comparable to ADR 0007), and what the
//! memory alone asks for the same update. Targets T-70, T-72 and T-203: how to read them is in
//! section 5 of `docs/modules/atlas-ecs.md`. `move_many` and `move_many_plain` only run with the
//! number of entities in the environment variable `ATLAS_BENCH_MOVE`, because 50 million of them
//! take gigabytes.
#![expect(clippy::unwrap_used, reason = "a benchmark may unwrap its own setup")]

mod cases;

use atlas_core::Result;
use atlas_ecs::{Entity, LevelWriter, SimLod, World, CHUNK_CAPACITY};
use atlas_jobs::JobSystem;
use cases::{step, CopyCase, Mover, Plain, Pos, Vel, VelF32, UPDATE_BYTES};
use divan::counter::BytesCount;

const N: usize = 1 << 20;
const DT: f64 = 1.0 / 60.0;

fn main() {
    println!(
        "Pos += Vel * dt moves {UPDATE_BYTES} bytes per entity, {:.1} MB for {N} entities",
        (N * UPDATE_BYTES) as f64 / 1e6
    );
    divan::main();
}

fn populated() -> World {
    let mut world = World::new();
    let spawned =
        world.spawn_batch((0..N).map(|i| (Pos([i as f64, 0.0, 0.0]), Vel([1.0, 2.0, 3.0]))));
    drop(spawned);
    world
}

#[divan::bench]
fn spawn_1m() -> World {
    populated()
}

/// Times one way of creating the million with three components (T-72).
fn spawn_three(bencher: divan::Bencher<'_, '_>, spawn: fn(usize) -> Result<World>) {
    let sum = (N * (N - 1) / 2) as u64;
    assert_eq!(cases::total_mass(&mut spawn(N).unwrap()).unwrap(), sum);
    bencher.bench_local(|| spawn(N).unwrap());
}

#[divan::bench]
fn spawn_1m_three(bencher: divan::Bencher<'_, '_>) {
    spawn_three(bencher, cases::spawn_batch);
}

#[divan::bench]
fn spawn_1m_three_bulk(bencher: divan::Bencher<'_, '_>) {
    spawn_three(bencher, cases::spawn_bulk);
}

/// A hundred thousand spawns of one entity each.
#[divan::bench]
fn spawn_one_by_one_100k(bencher: divan::Bencher<'_, '_>) {
    bencher.bench_local(|| {
        let mut world = World::new();
        for i in 0..100_000 {
            world.spawn(cases::body(i)).unwrap();
        }
        world
    });
}

/// One look-up by identifier for each of the million, far apart in memory.
#[divan::bench]
fn get_mut_1m_scattered(bencher: divan::Bencher<'_, '_>) {
    let mut world = cases::spawn_bulk(N).unwrap();
    let entities: Vec<_> = world.iter_entities().collect();
    bencher.bench_local(|| {
        for i in 0..N {
            // An odd stride visits every index of a power of two once.
            let entity = entities[i * 40_503 % N];
            world.get_mut::<Pos>(entity).unwrap().0[0] += 1.0;
        }
    });
}

#[divan::bench]
fn iterate_chunks_one_thread(bencher: divan::Bencher<'_, '_>) {
    let mut world = populated();
    bencher.bench_local(|| {
        let _ = world.for_each_chunk::<(&mut Pos, &Vel)>(|_, (p, v)| step(p, v, DT));
    });
}

#[divan::bench(args = [4, 12])]
fn iterate_chunks_parallel(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let Ok(jobs) = JobSystem::new(threads) else {
        return;
    };
    let mut world = populated();
    bencher.bench_local(|| {
        let _ = world.par_for_each_chunk::<(&mut Pos, &Vel)>(&jobs, |_, (p, v)| step(p, v, DT));
    });
}

#[divan::bench]
fn for_each_per_entity(bencher: divan::Bencher<'_, '_>) {
    let mut world = populated();
    bencher.bench_local(|| {
        let _ = world.for_each::<(&mut Pos, &Vel)>(|_, (p, v)| {
            for k in 0..3 {
                p.0[k] += v.0[k] * DT;
            }
        });
    });
}

/// The update of `iterate_chunks_parallel` over two plain arrays cut in the same chunks: the least
/// the ECS could take (T-70).
#[divan::bench(args = [1, 4, 12])]
fn update_plain_arrays(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let jobs = JobSystem::new(threads).unwrap();
    let mut plain = Plain::<f64>::new(N);
    let mut parts = plain.parts();
    bencher
        .counter(BytesCount::new(N * UPDATE_BYTES))
        .bench_local(|| cases::move_plain::<f64>(&mut parts, &jobs, DT));
}

/// `update_plain_arrays` with two arrays of its own for each chunk, as the ECS stores them: what is
/// over `update_plain_arrays` is the price of chunks, and only what is over this row is the ECS.
#[divan::bench(args = [1, 12])]
fn update_plain_chunks(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let jobs = JobSystem::new(threads).unwrap();
    let mut parts: Vec<(Vec<Pos>, Vec<Vel>)> = (0..N)
        .step_by(CHUNK_CAPACITY)
        .map(|first| {
            let rows = first..N.min(first + CHUNK_CAPACITY);
            rows.map(|i| (cases::body(i).0, cases::body(i).1)).unzip()
        })
        .collect();
    bencher
        .counter(BytesCount::new(N * UPDATE_BYTES))
        .bench_local(|| jobs.parallel_for_each_mut(&mut parts, |(p, v)| step(p, v, DT)));
}

/// `memcpy` of as many bytes as that update moves (T-70): time and bytes per second.
#[divan::bench(args = [1, 4, 12])]
fn copy_bandwidth(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let jobs = JobSystem::new(threads).unwrap();
    let mut case = CopyCase::new(N);
    let bytes = case.bytes();
    let mut parts = case.parts();
    bencher
        .counter(BytesCount::new(bytes))
        .bench_local(|| cases::copy(&jobs, &mut parts));
}

/// How many entities `move_many` and `move_many_plain` move; they are off without one.
fn many() -> Option<usize> {
    std::env::var("ATLAS_BENCH_MOVE").ok()?.parse().ok()
}

/// The count of a case of [`many`] over `M` that needs the bytes `needed` gives, `None` when it is
/// off or the memory is not there.
fn many_with_room<M: Mover>(case: &str, needed: fn(usize) -> usize) -> Option<usize> {
    let count = many()?;
    let (name, needed) = (std::any::type_name::<M>(), needed(count));
    if let Some(why) = cases::refusal(free_memory(), needed) {
        eprintln!("{case} of {count} entities in {name}: {why}");
        return None;
    }
    eprintln!(
        "\n{case}: {count} entities in {name}, at most {:.1} GB",
        needed as f64 / 1e9
    );
    Some(count)
}

fn many_dt<M: Mover>() -> M::Place {
    <M::Place as From<f32>>::from(1.0 / 64.0)
}

/// The update of `iterate_chunks_parallel` at the count of `ATLAS_BENCH_MOVE` (T-203), in `f64`, in
/// `f32`, and with only the velocity in `f32`.
#[divan::bench(types = [f64, f32, VelF32], args = [12], sample_count = 60, sample_size = 1, ignore = many().is_none())]
fn move_many<M: Mover>(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let Some(count) = many_with_room::<M>("move_many", cases::movers_bytes::<M>) else {
        return;
    };
    let jobs = JobSystem::new(threads).unwrap();
    let mut world = cases::movers::<M>(count).unwrap();
    bencher
        .counter(BytesCount::new(cases::step_bytes::<M>(count)))
        .bench_local(|| cases::move_world::<M>(&mut world, &jobs, many_dt::<M>()).unwrap());
}

/// `move_many` over plain arrays: the floor at that count, so what is over it is the engine (MV-14).
#[divan::bench(types = [f64, f32, VelF32], args = [12], sample_count = 60, sample_size = 1, ignore = many().is_none())]
fn move_many_plain<M: Mover>(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let Some(count) = many_with_room::<M>("move_many_plain", cases::column_bytes::<M>) else {
        return;
    };
    let jobs = JobSystem::new(threads).unwrap();
    let mut plain = Plain::<M>::new(count);
    let mut parts = plain.parts();
    bencher
        .counter(BytesCount::new(cases::step_bytes::<M>(count)))
        .bench_local(|| cases::move_plain::<M>(&mut parts, &jobs, many_dt::<M>()));
}

/// Marks an archetype by the bits of its number.
struct Bit<const N: usize>;

fn mark<const N: usize>(world: &mut World, entity: Entity, number: usize) {
    if number >> N & 1 == 1 {
        assert!(world.insert(entity, Bit::<N>));
    }
}

/// A hundred archetypes of a hundred entities each, all at `level`: each turn of a level has chunks
/// of its own, up to 16 for an archetype (MV-7a).
fn small_archetypes(level: SimLod) -> World {
    let mut world = World::new();
    let ids = world.spawn_bulk((0..10_000).map(cases::body).collect());
    for (i, &entity) in ids.unwrap().iter().enumerate() {
        let number = i % 100;
        mark::<0>(&mut world, entity, number);
        mark::<1>(&mut world, entity, number);
        mark::<2>(&mut world, entity, number);
        mark::<3>(&mut world, entity, number);
        mark::<4>(&mut world, entity, number);
        mark::<5>(&mut world, entity, number);
        mark::<6>(&mut world, entity, number);
        assert!(world.set_lod(&LevelWriter::claim(), entity, level));
    }
    world
}

const RATES: [SimLod; 3] = [SimLod::Active, SimLod::Statistical, SimLod::Dormant];

/// What a system that knows no rates pays for the chunks of the turns.
#[divan::bench(args = RATES)]
fn walk_100_small_archetypes(bencher: divan::Bencher<'_, '_>, level: SimLod) {
    let mut world = small_archetypes(level);
    bencher.bench_local(|| {
        let _ = world.for_each_chunk::<(&mut Pos, &Vel)>(|_, (p, v)| step(p, v, DT));
    });
}

/// 64 steps of a system that asks who is due: one turn for each entity at a 64th.
#[divan::bench(args = RATES)]
fn due_100_small_archetypes(bencher: divan::Bencher<'_, '_>, level: SimLod) {
    let mut world = small_archetypes(level);
    bencher.bench_local(|| {
        for _ in 0..64 {
            let _ = world.for_each_chunk_due::<(&mut Pos, &Vel)>(|_, (p, v)| step(p, v, DT));
            world.advance_tick();
        }
    });
}

/// The free physical memory in bytes, `None` when it cannot be read.
fn free_memory() -> Option<u64> {
    let kib = if cfg!(windows) {
        let output = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory",
            ])
            .output()
            .ok()?;
        String::from_utf8(output.stdout).ok()?
    } else {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        let line = text.lines().find(|l| l.starts_with("MemAvailable:"))?;
        line.split_whitespace().nth(1)?.to_string()
    };
    Some(kib.trim().parse::<u64>().ok()? * 1024)
}
