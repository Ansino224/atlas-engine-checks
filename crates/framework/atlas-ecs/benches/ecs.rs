//! ECS performance: creating and iterating a million entities (comparable to ADR 0007), and what the
//! memory alone asks for the same update. Targets T-70 and T-72: how to read them is in section 5 of
//! `docs/modules/atlas-ecs.md`.
#![expect(clippy::unwrap_used, reason = "a benchmark may unwrap its own setup")]

mod cases;

use atlas_core::Result;
use atlas_ecs::{World, CHUNK_CAPACITY};
use atlas_jobs::JobSystem;
use cases::{CopyCase, Pos, Vel, UPDATE_BYTES};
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

fn step(pos: &mut [Pos], vel: &[Vel]) {
    for (p, v) in pos.iter_mut().zip(vel) {
        for k in 0..3 {
            p.0[k] += v.0[k] * DT;
        }
    }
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

#[divan::bench]
fn iterate_chunks_one_thread(bencher: divan::Bencher<'_, '_>) {
    let mut world = populated();
    bencher.bench_local(|| {
        let _ = world.for_each_chunk::<(&mut Pos, &Vel)>(|_, (p, v)| step(p, v));
    });
}

#[divan::bench(args = [4, 12])]
fn iterate_chunks_parallel(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let Ok(jobs) = JobSystem::new(threads) else {
        return;
    };
    let mut world = populated();
    bencher.bench_local(|| {
        let _ = world.par_for_each_chunk::<(&mut Pos, &Vel)>(&jobs, |_, (p, v)| step(p, v));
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
    let (mut pos, vel): (Vec<Pos>, Vec<Vel>) = (0..N)
        .map(|i| {
            let (pos, vel, _) = cases::body(i);
            (pos, vel)
        })
        .unzip();
    let mut parts: Vec<_> = pos
        .chunks_mut(CHUNK_CAPACITY)
        .zip(vel.chunks(CHUNK_CAPACITY))
        .collect();
    bencher
        .counter(BytesCount::new(N * UPDATE_BYTES))
        .bench_local(|| jobs.parallel_for_each_mut(&mut parts, |(p, v)| step(p, v)));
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
