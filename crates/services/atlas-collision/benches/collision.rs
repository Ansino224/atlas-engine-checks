//! Collision performance: steps with tens of thousands of balls, batched rays and the narrow
//! phase cost per pair.

use atlas_collision::{
    contact_posed, fit_box, fit_capsule, separation, Broadphase, Collider, CollisionWorld,
    ConvexHull, Cylinder, Fit, QueryFilter, Rotation, Shape, Solid,
};
use atlas_jobs::JobSystem;
use atlas_math::Real;

fn main() {
    divan::main();
}

/// Returns a reproducible pseudo-random position inside a cube of side `side`.
fn point(i: usize, side: Real) -> [Real; 3] {
    let h = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let f = |shift: u32| ((h >> shift) & 0xFFFF) as Real / 65_535.0 * side;
    [f(0), f(16), f(32)]
}

/// Returns the cube side giving 0.5 balls of radius 0.5 per cubic unit (a few contacts per
/// ball).
fn side_for(n: usize) -> Real {
    (n as Real / 0.5).cbrt()
}

fn world(n: usize, kind: Broadphase) -> CollisionWorld<3> {
    let side = side_for(n);
    let mut world = CollisionWorld::new(kind);
    for i in 0..n {
        let id = u32::try_from(i).unwrap_or(u32::MAX);
        if world
            .add(Collider::new(id, Shape::ball(0.5), point(i, side)))
            .is_err()
        {
            break;
        }
    }
    world
}

#[divan::bench(args = [10_000, 100_000])]
fn step_bvh(bencher: divan::Bencher<'_, '_>, n: usize) {
    let Ok(jobs) = JobSystem::new(12) else {
        return;
    };
    let mut world = world(n, Broadphase::Bvh);
    bencher.bench_local(|| {
        let _ = world.step(&jobs);
        world.contacts().len()
    });
}

#[divan::bench(args = [10_000, 100_000])]
fn step_grid(bencher: divan::Bencher<'_, '_>, n: usize) {
    let Ok(jobs) = JobSystem::new(12) else {
        return;
    };
    let mut world = world(n, Broadphase::Grid { cell_size: None });
    bencher.bench_local(|| {
        let _ = world.step(&jobs);
        world.contacts().len()
    });
}

#[divan::bench(args = [1_000, 10_000, 100_000])]
fn raycast_batch_one_million_rays(bencher: divan::Bencher<'_, '_>, n: usize) {
    let Ok(jobs) = JobSystem::new(12) else {
        return;
    };
    let mut world = world(n, Broadphase::Bvh);
    let _ = world.step(&jobs);
    let side = side_for(n);
    let rays: Vec<([Real; 3], [Real; 3])> = (0..1_000_000)
        .map(|i| (point(i + 3, side), [0.577, 0.577, 0.577]))
        .collect();
    bencher.bench_local(|| world.raycast_batch(&jobs, &rays, 30.0, QueryFilter::default()));
}

/// Same rays as above on one thread, 20 000 per sample and 1000 samples: the fastest sample is
/// robust against a loaded machine, used to compare variants of the traversal.
#[divan::bench(args = [1_000, 10_000, 100_000], sample_count = 1000)]
fn raycast_single_thread_20k_rays(bencher: divan::Bencher<'_, '_>, n: usize) {
    let Ok(jobs) = JobSystem::new(1) else {
        return;
    };
    let mut world = world(n, Broadphase::Bvh);
    let _ = world.step(&jobs);
    let side = side_for(n);
    let rays: Vec<([Real; 3], [Real; 3])> = (0..20_000)
        .map(|i| (point(i * 7 + 3, side), [0.577, 0.577, 0.577]))
        .collect();
    bencher.bench_local(|| {
        rays.iter()
            .filter(|(o, d)| {
                world
                    .raycast(*o, *d, 30.0, QueryFilter::default())
                    .is_some()
            })
            .count()
    });
}

/// Rays through a level: a floor, walls of several sizes and balls, from 100 to 100 000 of them.
#[divan::bench(args = [100, 10_000, 100_000])]
fn raycast_batch_100k_rays_in_a_level(bencher: divan::Bencher<'_, '_>, n: usize) {
    let Ok(jobs) = JobSystem::new(12) else {
        return;
    };
    let side = side_for(n) * 2.0;
    let mut world = CollisionWorld::new(Broadphase::Bvh);
    for i in 0..n {
        let mut p = point(i, side);
        p[1] *= 0.2;
        let shape = match i % 10 {
            0 => Shape::cuboid([side * 0.05, 2.0, 0.2]),
            1..=5 => Shape::cuboid([0.5, 0.5, 0.5]),
            _ => Shape::ball(0.5),
        };
        let id = u32::try_from(i).unwrap_or(u32::MAX);
        if world.add(Collider::new(id, shape, p)).is_err() {
            return;
        }
    }
    world.refresh(&jobs);
    let rays: Vec<([Real; 3], [Real; 3])> = (0..100_000)
        .map(|i| {
            let mut o = point(i + 3, side);
            o[1] *= 0.2;
            (o, point(i + 11, 2.0).map(|x| x - 1.0))
        })
        .collect();
    bencher.bench_local(|| world.raycast_batch(&jobs, &rays, 60.0, QueryFilter::default()));
}

/// The structure refit after one collider moved, with no rays: what every step of a world of
/// movers pays.
#[divan::bench(args = [1_000, 10_000, 100_000])]
fn refit(bencher: divan::Bencher<'_, '_>, n: usize) {
    let Ok(jobs) = JobSystem::new(12) else {
        return;
    };
    // One build and then refits only, but for one in 64.
    let mut world = world(n, Broadphase::Bvh);
    world.refresh(&jobs);
    let from = point(0, side_for(n));
    let mut tick = 0_u32;
    bencher.bench_local(|| {
        tick = tick.wrapping_add(1);
        let _ = world.set_position(0, [from[0] + f64::from(tick % 2) as Real, from[1], from[2]]);
        world.refresh(&jobs);
    });
}

/// The same refit and then a batch of 100 000 rays, which pays for all that rays keep of a world.
#[divan::bench(args = [1_000, 10_000, 100_000])]
fn refit_then_100k_rays(bencher: divan::Bencher<'_, '_>, n: usize) {
    let Ok(jobs) = JobSystem::new(12) else {
        return;
    };
    let mut world = world(n, Broadphase::Bvh);
    world.refresh(&jobs);
    let side = side_for(n);
    let from = point(0, side);
    let rays: Vec<([Real; 3], [Real; 3])> = (0..100_000)
        .map(|i| (point(i + 3, side), [0.577, 0.577, 0.577]))
        .collect();
    let mut tick = 0_u32;
    bencher.bench_local(|| {
        tick = tick.wrapping_add(1);
        let _ = world.set_position(0, [from[0] + f64::from(tick % 2) as Real, from[1], from[2]]);
        world.refresh(&jobs);
        world.raycast_batch(&jobs, &rays, 30.0, QueryFilter::default())
    });
}

/// A small world that moves every tick and casts a few rays, as a game with a hundred things does.
#[divan::bench(args = [100, 1_000], sample_count = 500)]
fn step_small_moving_world_with_rays(bencher: divan::Bencher<'_, '_>, n: usize) {
    let Ok(jobs) = JobSystem::new(4) else {
        return;
    };
    let mut world = world(n, Broadphase::Bvh);
    let side = side_for(n);
    let rays: Vec<([Real; 3], [Real; 3])> = (0..32)
        .map(|i| (point(i + 3, side), [0.577, 0.577, 0.577]))
        .collect();
    let mut tick = 0_usize;
    bencher.bench_local(|| {
        tick += 1;
        for i in 0..n {
            let p = point(i, side);
            let shift = (tick % 50) as Real * 0.1;
            let id = u32::try_from(i).unwrap_or(u32::MAX);
            let _ = world.set_position(id, [p[0] + shift, p[1], p[2]]);
        }
        let _ = world.step(&jobs);
        rays.iter()
            .filter(|(o, d)| {
                world
                    .raycast(*o, *d, 30.0, QueryFilter::default())
                    .is_some()
            })
            .count()
    });
}

/// Balls packed into a few dense clusters, all drifting: the case where the pair margin
/// matters most (a wide margin makes the candidate list much longer in a crowded region).
fn clustered_world(n: usize, clusters: usize) -> CollisionWorld<3> {
    let mut world = CollisionWorld::new(Broadphase::Bvh);
    let side = side_for(n) * 2.0;
    for i in 0..n {
        let id = u32::try_from(i).unwrap_or(u32::MAX);
        let centre = point(i % clusters + 7, side);
        let offset = point(i, 6.0);
        let position = [
            centre[0] + offset[0],
            centre[1] + offset[1],
            centre[2] + offset[2],
        ];
        if world
            .add(Collider::new(id, Shape::ball(0.5), position))
            .is_err()
        {
            break;
        }
    }
    world
}

#[divan::bench(args = [20_000, 50_000])]
fn step_moving_clustered(bencher: divan::Bencher<'_, '_>, n: usize) {
    let Ok(jobs) = JobSystem::new(12) else {
        return;
    };
    let mut world = clustered_world(n, 40);
    let mut tick = 0_u32;
    bencher.bench_local(|| {
        tick = tick.wrapping_add(1);
        let phase = (f64::from(tick % 200) * 0.01) as Real;
        for i in 0..n {
            let id = u32::try_from(i).unwrap_or(u32::MAX);
            if let Some(c) = world.get(id) {
                let p = c.position;
                let drift = if i % 2 == 0 { phase } else { -phase };
                let _ = world.set_position(id, [p[0] + drift * 0.02, p[1], p[2] - drift * 0.02]);
            }
        }
        let _ = world.step(&jobs);
        (world.contacts().len(), world.broadphase_rebuilds())
    });
}

/// A large static world (boxes) with a few thousand moving balls: the case the fixed flag is for.
/// `fixed` says whether the world is marked as such; the contacts found are the same.
fn static_world(statics: usize, movers: usize, fixed: bool) -> CollisionWorld<3> {
    // Sparse walls (about one per 8 cubic units) so they hardly touch each other, as in a level.
    let side = (((statics + movers) as Real) * 8.0).cbrt();
    let mut world = CollisionWorld::new(Broadphase::Bvh);
    for i in 0..statics + movers {
        let id = u32::try_from(i).unwrap_or(u32::MAX);
        let collider = if i < statics {
            let wall = Collider::new(id, Shape::cuboid([0.5, 0.5, 0.5]), point(i, side));
            if fixed {
                wall.fixed()
            } else {
                wall
            }
        } else {
            Collider::new(id, Shape::ball(0.5), point(i, side))
        };
        if world.add(collider).is_err() {
            break;
        }
    }
    world
}

#[divan::bench(args = [false, true])]
fn step_static_world_100k_with_10k_movers(bencher: divan::Bencher<'_, '_>, fixed: bool) {
    let Ok(jobs) = JobSystem::new(12) else {
        return;
    };
    let (statics, movers) = (100_000_usize, 10_000_usize);
    let mut world = static_world(statics, movers, fixed);
    let mut tick = 0_u32;
    bencher.bench_local(|| {
        tick = tick.wrapping_add(1);
        let phase = (f64::from(tick % 200) * 0.01) as Real;
        for i in statics..statics + movers {
            let id = u32::try_from(i).unwrap_or(u32::MAX);
            if let Some(c) = world.get(id) {
                let p = c.position;
                let drift = if i % 2 == 0 { phase } else { -phase };
                let _ = world.set_position(id, [p[0] + drift * 0.02, p[1], p[2] - drift * 0.02]);
            }
        }
        let _ = world.step(&jobs);
        (world.contacts().len(), world.broadphase_rebuilds())
    });
}

/// Two shapes, each with a position and a rotation.
type PosedPair = (
    Shape<3>,
    [Real; 3],
    Rotation<3>,
    Shape<3>,
    [Real; 3],
    Rotation<3>,
);

/// 1 000 overlapping pairs of the given shapes with pseudo-random rotations, for the narrow
/// phase cost per pair (divide the time by 1 000).
fn pairs(a: Shape<3>, b: Shape<3>, rotated: bool) -> Vec<PosedPair> {
    (0..1000)
        .map(|i| {
            let turn = |k: usize| {
                if rotated {
                    let q = point(k, 2.0);
                    Rotation::from_quaternion([q[0] - 1.0, q[1] - 1.0, q[2] - 1.0, 0.5])
                } else {
                    Rotation::identity()
                }
            };
            let offset = point(i, 1.6);
            let pb = [offset[0] - 0.8, offset[1] - 0.8, offset[2] - 0.8];
            (a, [0.0; 3], turn(2 * i + 1), b, pb, turn(2 * i + 2))
        })
        .collect()
}

fn narrow(bencher: divan::Bencher<'_, '_>, a: Shape<3>, b: Shape<3>, rotated: bool) {
    let list = pairs(a, b, rotated);
    bencher.bench_local(|| {
        list.iter()
            .filter(|(a, pa, ra, b, pb, rb)| contact_posed(a, *pa, ra, b, *pb, rb).is_some())
            .count()
    });
}

/// Narrow phase, 1 000 capsule-capsule pairs (the time per pair is the result / 1 000).
#[divan::bench(sample_count = 1000)]
fn narrow_capsule_capsule_1000_pairs(bencher: divan::Bencher<'_, '_>) {
    narrow(
        bencher,
        Shape::capsule(0.6, 0.3),
        Shape::capsule(0.6, 0.3),
        true,
    );
}

/// Narrow phase, 1 000 oriented box-box pairs (separating axis test).
#[divan::bench(sample_count = 1000)]
fn narrow_oriented_box_box_1000_pairs(bencher: divan::Bencher<'_, '_>) {
    narrow(
        bencher,
        Shape::cuboid([0.5, 0.4, 0.3]),
        Shape::cuboid([0.5, 0.4, 0.3]),
        true,
    );
}

/// Narrow phase, 1 000 axis-aligned box-box pairs (the old path, for comparison).
#[divan::bench(sample_count = 1000)]
fn narrow_aligned_box_box_1000_pairs(bencher: divan::Bencher<'_, '_>) {
    narrow(
        bencher,
        Shape::cuboid([0.5, 0.4, 0.3]),
        Shape::cuboid([0.5, 0.4, 0.3]),
        false,
    );
}

/// Narrow phase, 1 000 capsule-box pairs (both rotated).
#[divan::bench(sample_count = 1000)]
fn narrow_capsule_box_1000_pairs(bencher: divan::Bencher<'_, '_>) {
    narrow(
        bencher,
        Shape::capsule(0.6, 0.3),
        Shape::cuboid([0.5, 0.4, 0.3]),
        true,
    );
}

/// `n` points in a box, or on a ball, where every one is a corner.
fn cloud(n: usize, round: bool) -> Vec<[Real; 3]> {
    (1..=n)
        .map(|i| {
            let p = point(i, 2.0).map(|x| x - 1.0);
            let far = p.iter().map(|x| x * x).sum::<Real>().sqrt();
            if round {
                p.map(|x| x / far.max(1e-3))
            } else {
                p
            }
        })
        .collect()
}

/// The hull of points in a box: few are corners.
#[divan::bench(args = [100, 1_000, 10_000, 100_000])]
fn hull_of_points_in_a_box(bencher: divan::Bencher<'_, '_>, n: usize) {
    let points = cloud(n, false);
    bencher.bench_local(|| ConvexHull::new(&points).map(|h| h.points().len()));
}

/// The hull of points on a ball: every one is a corner.
#[divan::bench(args = [100, 1_000, 10_000, 100_000], sample_count = 20)]
fn hull_of_points_on_a_ball(bencher: divan::Bencher<'_, '_>, n: usize) {
    let points = cloud(n, true);
    bencher.bench_local(|| ConvexHull::new(&points).map(|h| h.points().len()));
}

/// The same with 64 corners, as an importer asks.
#[divan::bench(args = [1_000, 10_000, 100_000])]
fn hull_of_64_corners_on_a_ball(bencher: divan::Bencher<'_, '_>, n: usize) {
    let points = cloud(n, true);
    bencher.bench_local(|| ConvexHull::at_most(&points, 64).map(|h| h.points().len()));
}

/// The turned box and capsule of 10 000 points.
#[divan::bench(args = [false, true])]
fn fit_10k_points(bencher: divan::Bencher<'_, '_>, capsule: bool) {
    let points = cloud(10_000, true);
    bencher.bench_local(|| {
        if capsule {
            fit_capsule(&points, Fit::Oriented)
        } else {
            fit_box(&points, Fit::Oriented)
        }
    });
}

/// 1 000 pairs at random places and turns, for the cost per pair (divide the time by 1 000).
fn separate(bencher: divan::Bencher<'_, '_>, a: &dyn Solid, b: &dyn Solid) {
    let list = pairs(Shape::ball(1.0), Shape::ball(1.0), true);
    bencher.bench_local(|| {
        list.iter()
            .filter(|(_, _, ra, _, offset, rb)| {
                separation((a, ra), (b, rb), *offset).distance < 0.0
            })
            .count()
    });
}

/// Two hulls of `corners` corners, by the general test.
#[divan::bench(args = [8, 24, 64], sample_count = 300)]
fn narrow_hull_hull_1000_pairs(bencher: divan::Bencher<'_, '_>, corners: usize) {
    let points: Vec<_> = cloud(1_000, true)
        .iter()
        .map(|p| p.map(|x| x * 0.5))
        .collect();
    if let Ok(hull) = ConvexHull::at_most(&points, corners) {
        separate(bencher, &hull, &hull);
    }
}

/// Two cylinders, by the general test.
#[divan::bench(sample_count = 300)]
fn narrow_cylinder_cylinder_1000_pairs(bencher: divan::Bencher<'_, '_>) {
    if let Ok(cylinder) = Cylinder::new(0.5, 0.4) {
        separate(bencher, &cylinder, &cylinder);
    }
}
