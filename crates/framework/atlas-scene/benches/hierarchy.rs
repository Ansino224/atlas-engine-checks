//! Cost of the transform pass on a tree: every entity has a parent four times out of five, in
//! levels of growing width, like a level full of props with nested children. The `roots_*` and
//! `*_all_moving` cases compare the walk down the changed subtrees with the pass by chunks on the
//! threads of the engine; the limits of `BulkLimits` come from them.

use atlas_ecs::{Entity, World};
use atlas_jobs::{auto_workers, JobSystem};
use atlas_math::{Transform, Vec3};
use atlas_scene::{
    propagate, propagate_if_changed, propagate_if_changed_on, BulkLimits, HierarchyCache,
    LocalTransform, Parent,
};

fn main() {
    divan::main();
}

/// `count` entities; entity `i` is the child of entity `i / 4` when `i % 5 != 0`, so the tree is
/// about log base 4 of `count` levels deep.
fn tree(count: usize) -> World {
    tree_with_entities(count).0
}

/// Like [`tree`], and the entities in creation order.
fn tree_with_entities(count: usize) -> (World, Vec<Entity>) {
    let mut world = World::new();
    let mut entities: Vec<Entity> = Vec::with_capacity(count);
    for i in 0..count {
        let local = LocalTransform(Transform {
            translation: Vec3::new((i % 17) as f64, (i % 13) as f64, (i % 7) as f64),
            ..Transform::default()
        });
        let entity = if i % 5 == 0 || i == 0 {
            world.spawn((local,))
        } else {
            world.spawn((local, Parent(entities[i / 4])))
        };
        match entity {
            Ok(e) => entities.push(e),
            Err(_) => break,
        }
    }
    (world, entities)
}

#[divan::bench(args = [10_000, 100_000, 1_000_000])]
fn propagate_tree(bencher: divan::Bencher<'_, '_>, count: usize) {
    let mut world = tree(count);
    let _ = propagate(&mut world);
    bencher.bench_local(|| propagate(&mut world).map(|r| r.updated));
}

/// The same scene when nothing changed between calls: the cost of finding that out.
#[divan::bench(args = [10_000, 100_000, 1_000_000])]
fn skip_when_nothing_changed(bencher: divan::Bencher<'_, '_>, count: usize) {
    let mut world = tree(count);
    let mut cache = HierarchyCache::default();
    for _ in 0..3 {
        let _ = propagate_if_changed(&mut world, &mut cache);
        world.advance_tick();
    }
    bencher.bench_local(|| {
        world.advance_tick();
        propagate_if_changed(&mut world, &mut cache).map(|r| r.is_none())
    });
}

/// Size of the scene of the benchmarks of moving entities.
// fixed: the case of the task, a few moving entities in one million static ones
const SCENE: usize = 1_000_000;

/// Moves `moving` entities with no children (spread over the second half of the scene, so most
/// of them sit in different chunks) by one unit, back and forth, and recomputes only what changed.
#[divan::bench(args = [1, 10, 100, 1_000])]
fn incremental_leaves_moving(bencher: divan::Bencher<'_, '_>, moving: usize) {
    let (mut world, entities) = tree_with_entities(SCENE);
    let mut cache = HierarchyCache::default();
    for _ in 0..3 {
        let _ = propagate_if_changed(&mut world, &mut cache);
        world.advance_tick();
    }
    let step = SCENE / 2 / moving;
    let picked: Vec<Entity> = (0..moving)
        .map(|k| entities[SCENE / 2 + k * step])
        .collect();
    let mut sign = 1.0;
    bencher.bench_local(|| {
        sign = -sign;
        for &e in &picked {
            if let Some(l) = world.get_mut::<LocalTransform>(e) {
                l.0.translation.x += sign;
            }
        }
        world.advance_tick();
        propagate_if_changed(&mut world, &mut cache).map(|r| r.map(|r| r.updated))
    });
}

/// The same moves followed by the full pass, the cost without the incremental update.
#[divan::bench(args = [1, 10, 100, 1_000])]
fn full_pass_leaves_moving(bencher: divan::Bencher<'_, '_>, moving: usize) {
    let (mut world, entities) = tree_with_entities(SCENE);
    let _ = propagate(&mut world);
    let step = SCENE / 2 / moving;
    let picked: Vec<Entity> = (0..moving)
        .map(|k| entities[SCENE / 2 + k * step])
        .collect();
    let mut sign = 1.0;
    bencher.bench_local(|| {
        sign = -sign;
        for &e in &picked {
            if let Some(l) = world.get_mut::<LocalTransform>(e) {
                l.0.translation.x += sign;
            }
        }
        propagate(&mut world).map(|r| r.updated)
    });
}

/// One entity near the top of the tree moves (`entities[1]`, whose subtree is 61 439 of the
/// 1 000 000): the cost follows the size of the subtree.
#[divan::bench]
fn incremental_top_moving(bencher: divan::Bencher<'_, '_>) {
    let (mut world, entities) = tree_with_entities(SCENE);
    let mut cache = HierarchyCache::default();
    for _ in 0..3 {
        let _ = propagate_if_changed(&mut world, &mut cache);
        world.advance_tick();
    }
    let top = entities[1];
    let mut sign = 1.0;
    bencher.bench_local(|| {
        sign = -sign;
        if let Some(l) = world.get_mut::<LocalTransform>(top) {
            l.0.translation.x += sign;
        }
        world.advance_tick();
        propagate_if_changed(&mut world, &mut cache).map(|r| r.map(|r| r.updated))
    });
}

/// Every entity moves, then the incremental pass: the worst case, where it only adds bookkeeping.
#[divan::bench]
fn incremental_all_moving(bencher: divan::Bencher<'_, '_>) {
    let mut world = tree(SCENE);
    let mut cache = HierarchyCache::default();
    for _ in 0..3 {
        let _ = propagate_if_changed(&mut world, &mut cache);
        world.advance_tick();
    }
    let mut sign = 1.0;
    bencher.bench_local(|| {
        sign = -sign;
        let _ = world.for_each::<(&mut LocalTransform,)>(|_, (l,)| l.0.translation.x += sign);
        world.advance_tick();
        propagate_if_changed(&mut world, &mut cache).map(|r| r.map(|r| r.updated))
    });
}

/// Every entity moves, then the full pass: the baseline of the case above.
#[divan::bench]
fn full_pass_all_moving(bencher: divan::Bencher<'_, '_>) {
    let mut world = tree(SCENE);
    let _ = propagate(&mut world);
    let mut sign = 1.0;
    bencher.bench_local(|| {
        sign = -sign;
        let _ = world.for_each::<(&mut LocalTransform,)>(|_, (l,)| l.0.translation.x += sign);
        propagate(&mut world).map(|r| r.updated)
    });
}

/// Limits under which every pass walks, and under which every pass goes by chunks.
const WALK: BulkLimits = BulkLimits {
    min_entities: 0,
    one_in: 0,
};
const CHUNKS: BulkLimits = BulkLimits {
    min_entities: 0,
    one_in: usize::MAX,
};

/// Moves the entities of `moving` in `world` (every entity when it is `None`) between two passes
/// under `limits`.
fn bench_pass(
    bencher: divan::Bencher<'_, '_>,
    mut world: World,
    moving: Option<&[Entity]>,
    limits: BulkLimits,
) {
    let Ok(jobs) = JobSystem::new(auto_workers()) else {
        return;
    };
    let mut cache = HierarchyCache::with_limits(limits);
    for _ in 0..3 {
        let _ = propagate_if_changed_on(&mut world, &mut cache, &jobs);
        world.advance_tick();
    }
    let sign = std::cell::Cell::new(1.0);
    let world = std::cell::RefCell::new(world);
    // The move is not timed.
    let input = || {
        let mut world = world.borrow_mut();
        sign.set(-sign.get());
        match moving {
            None => {
                let _ = world
                    .for_each::<(&mut LocalTransform,)>(|_, (l,)| l.0.translation.x += sign.get());
            }
            Some(moving) => {
                for &entity in moving {
                    if let Some(l) = world.get_mut::<LocalTransform>(entity) {
                        l.0.translation.x += sign.get();
                    }
                }
            }
        }
        world.advance_tick();
    };
    bencher.with_inputs(input).bench_local_values(|()| {
        propagate_if_changed_on(&mut world.borrow_mut(), &mut cache, &jobs)
            .map(|r| r.map(|r| r.updated))
    });
}

/// `count` entities without parents, of which the first `percent` in a hundred move: the share of
/// the marked chunks.
fn bench_roots(bencher: divan::Bencher<'_, '_>, count: usize, percent: usize, limits: BulkLimits) {
    let mut world = World::new();
    let rows = (0..count).map(|i| {
        (LocalTransform(Transform {
            translation: Vec3::new((i % 17) as f64, (i % 13) as f64, (i % 7) as f64),
            ..Transform::default()
        }),)
    });
    let Ok(entities) = world.spawn_batch(rows) else {
        return;
    };
    let moving = &entities[..count * percent / 100];
    bench_pass(bencher, world, Some(moving), limits);
}

#[divan::bench(args = [1, 2, 5, 10, 33, 100], consts = [1_024, 2_048, 4_096, 8_192, 16_384, 262_144], sample_count = 20, sample_size = 1)]
fn roots_by_walk<const N: usize>(bencher: divan::Bencher<'_, '_>, percent: usize) {
    bench_roots(bencher, N, percent, WALK);
}

#[divan::bench(args = [1, 2, 5, 10, 33, 100], consts = [1_024, 2_048, 4_096, 8_192, 16_384, 262_144], sample_count = 20, sample_size = 1)]
fn roots_by_chunks<const N: usize>(bencher: divan::Bencher<'_, '_>, percent: usize) {
    bench_roots(bencher, N, percent, CHUNKS);
}

/// The tree of `count`, of which the last `percent` in a hundred move: leaves, in few chunks.
fn bench_leaves(bencher: divan::Bencher<'_, '_>, count: usize, percent: usize, limits: BulkLimits) {
    let (world, entities) = tree_with_entities(count);
    let moving = &entities[entities.len() - entities.len() * percent / 100..];
    bench_pass(bencher, world, Some(moving), limits);
}

#[divan::bench(args = [1, 2, 5, 10, 33, 100], consts = [2_048, 16_384, 262_144], sample_count = 20, sample_size = 1)]
fn leaves_by_walk<const N: usize>(bencher: divan::Bencher<'_, '_>, percent: usize) {
    bench_leaves(bencher, N, percent, WALK);
}

#[divan::bench(args = [1, 2, 5, 10, 33, 100], consts = [2_048, 16_384, 262_144], sample_count = 20, sample_size = 1)]
fn leaves_by_chunks<const N: usize>(bencher: divan::Bencher<'_, '_>, percent: usize) {
    bench_leaves(bencher, N, percent, CHUNKS);
}

/// One million entities without parents, all moving.
#[divan::bench(args = [false, true], sample_count = 10, sample_size = 1)]
fn roots_all_moving(bencher: divan::Bencher<'_, '_>, by_chunks: bool) {
    bench_roots(bencher, SCENE, 100, if by_chunks { CHUNKS } else { WALK });
}

/// The tree of one million, all moving.
#[divan::bench(args = [false, true], sample_count = 10, sample_size = 1)]
fn tree_all_moving(bencher: divan::Bencher<'_, '_>, by_chunks: bool) {
    let limits = if by_chunks { CHUNKS } else { WALK };
    bench_pass(bencher, tree(SCENE), None, limits);
}
