//! ECS performance: creating and iterating a million entities (comparable to ADR 0007).

use atlas_ecs::World;
use atlas_jobs::JobSystem;

const N: usize = 1 << 20;
const DT: f64 = 1.0 / 60.0;

struct Pos([f64; 3]);
struct Vel([f64; 3]);

fn main() {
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
