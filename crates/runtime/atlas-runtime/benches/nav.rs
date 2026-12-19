//! The grid bake from static colliders (NAV-2) on Rapier: the whole 1024 by 1024 grid of the
//! navigation design (cells of half a metre) over a floor with 4096 boxes, low and high, the
//! bake again of one 32 by 32 tile of it (the design's target is 2 ms), and the world of static
//! bodies both read. Run with `cargo bench -p atlas-runtime --bench nav`.

use atlas_jobs::JobSystem;
use atlas_math::{Aabb, Vec3};
use atlas_nav::{bake, rebake, BakeSettings};
use atlas_physics::{BodyDesc, BodyKind, Shape};
use atlas_runtime::nav::NavColliders;

/// Half the side of the grid (m).
const HALF: f64 = 256.0;

fn main() {
    divan::main();
}

fn solid(center: Vec3, half_extents: Vec3) -> BodyDesc {
    BodyDesc::new(BodyKind::Static, Shape::Box { half_extents }, center)
}

/// A floor and a box in every 8 m square: one in two is a wall, one in two a low step.
fn level() -> Vec<BodyDesc> {
    let mut bodies = vec![solid(Vec3::Y * -0.5, Vec3::new(HALF, 0.5, HALF))];
    for i in 0..64 * 64_u32 {
        let (x, z) = (f64::from(i % 64), f64::from(i / 64));
        let shift = f64::from(i * 7 % 5) * 0.6;
        let height = if i % 2 == 0 { 1.5 } else { 0.15 };
        bodies.push(solid(
            Vec3::new(x * 8.0 - HALF + 2.0 + shift, height, z * 8.0 - HALF + 4.0),
            Vec3::new(1.0, height, 1.5),
        ));
    }
    bodies
}

fn settings() -> BakeSettings {
    let bounds = Aabb::new(Vec3::new(-HALF, -1.0, -HALF), Vec3::new(HALF, 8.0, HALF));
    BakeSettings::new(bounds, 0.5)
}

#[divan::bench(sample_count = 5, sample_size = 1, args = [1, 6])]
fn bake_1024(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let (Ok(jobs), Ok(world)) = (JobSystem::new(threads), NavColliders::new(&level())) else {
        return;
    };
    bencher.bench_local(|| bake(&jobs, &world, &settings()).ok());
}

/// One tile of a grid of its own size, so the regions of the rest do not count.
#[divan::bench(sample_count = 100, args = [1, 6])]
fn bake_tile_32(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let (Ok(jobs), Ok(world)) = (JobSystem::new(threads), NavColliders::new(&level())) else {
        return;
    };
    let mut tile = settings();
    tile.bounds = Aabb::new(Vec3::new(0.0, -1.0, 0.0), Vec3::new(16.0, 8.0, 16.0));
    bencher.bench_local(|| bake(&jobs, &world, &tile).ok());
}

/// The same tile baked again inside the whole grid: its regions are rebuilt whole.
#[divan::bench(sample_count = 20, args = [1, 6])]
fn rebake_tile_32_of_1024(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let (Ok(jobs), Ok(world)) = (JobSystem::new(threads), NavColliders::new(&level())) else {
        return;
    };
    let Ok(mut grid) = bake(&jobs, &world, &settings()) else {
        return;
    };
    // The reach of the agent and a cell are added on each side.
    let area = Aabb::new(Vec3::new(1.2, 0.0, 1.2), Vec3::new(14.8, 3.0, 14.8));
    bencher.bench_local(|| rebake(&jobs, &mut grid, &world, area).ok());
}

#[divan::bench(sample_count = 20)]
fn static_world_of_4097_bodies(bencher: divan::Bencher<'_, '_>) {
    let bodies = level();
    bencher.bench_local(|| NavColliders::new(&bodies).ok());
}
