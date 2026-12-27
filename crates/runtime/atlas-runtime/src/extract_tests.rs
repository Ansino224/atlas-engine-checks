//! Tests of the extraction of renderables from an `atlas-ecs` world.

#![expect(clippy::float_cmp, reason = "the values are copied, not computed")]
#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_ecs::{Entity, JobSystem, World, CHUNK_CAPACITY};
use atlas_math::{Mat4, Quat, Seed, Transform, Vec3};
use atlas_render::{Camera, Light};
use atlas_scene::{
    propagate, propagate_if_changed_on, HierarchyCache, LocalTransform, Parent, WorldMatrix,
};
use atlas_sim::{SimConfig, Simulation, System};

use atlas_scene_render::Part;
use proptest::prelude::*;

use crate::{entity_key, Drawable, Extract, InterpolationCut, Renderable, Snapshot, WorldExtract};

fn extractor() -> WorldExtract {
    WorldExtract::new(
        Camera::looking_at(Vec3::new(0.0, 0.0, 9.0), Vec3::ZERO, Vec3::Y),
        Light {
            direction: Vec3::new(0.0, -1.0, 0.0),
            ambient: 0.1,
        },
        [0.1, 0.2, 0.3, 1.0],
    )
}

/// Workers of one thread.
fn alone() -> JobSystem {
    JobSystem::new(1).unwrap()
}

fn at(x: f64, y: f64, z: f64) -> WorldMatrix {
    WorldMatrix(Mat4::from_translation(Vec3::new(x, y, z)))
}

fn red(mesh: usize) -> Renderable {
    Renderable {
        mesh,
        color: [1.0, 0.0, 0.0, 1.0],
    }
}

#[test]
fn extract_reads_world_matrices_and_ids_of_renderables() {
    let mut world = World::new();
    let rotated = Transform {
        translation: Vec3::new(4.0, 5.0, 6.0),
        rotation: Quat::from_rotation_y(0.5),
        scale: Vec3::new(2.0, 3.0, 4.0),
    };
    let a = world.spawn((at(1.0, 2.0, 3.0), red(2))).unwrap();
    let b = world
        .spawn((
            WorldMatrix(rotated.matrix()),
            Renderable {
                mesh: 7,
                color: [0.0, 1.0, 0.0, 1.0],
            },
        ))
        .unwrap();
    let snap = extractor().extract(42, &world, &alone());
    assert_eq!(snap.tick, 42);
    assert_eq!(snap.clear, [0.1, 0.2, 0.3, 1.0]);
    assert_eq!(snap.items().len(), 2);
    let item = |e| {
        snap.items()
            .iter()
            .find(|i| i.key == entity_key(e))
            .unwrap()
            .item
    };
    let (ia, ib) = (item(a), item(b));
    assert_eq!(ia.mesh, 2);
    assert_eq!(ia.matrix.w_axis.truncate(), Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(ib.mesh, 7);
    assert_eq!(ib.color, [0.0, 1.0, 0.0, 1.0]);
    assert_eq!(ib.matrix, rotated.matrix(), "the world matrix as it is");
    assert_ne!(entity_key(a), entity_key(b));
}

#[test]
fn extract_skips_entities_without_a_renderable() {
    let mut world = World::new();
    world.spawn((at(1.0, 0.0, 0.0),)).unwrap();
    world.spawn((red(0),)).unwrap();
    let both = world.spawn((at(2.0, 0.0, 0.0), red(0))).unwrap();
    let snap = extractor().extract(0, &world, &alone());
    assert_eq!(snap.items().len(), 1);
    assert_eq!(snap.items()[0].key, entity_key(both));
}

#[test]
fn the_same_slot_with_a_new_generation_is_a_new_key() {
    let mut world = World::new();
    let first = world.spawn((at(0.0, 0.0, 0.0), red(0))).unwrap();
    world.despawn(first);
    let second = world.spawn((at(0.0, 0.0, 0.0), red(0))).unwrap();
    assert_eq!(first.index(), second.index());
    assert_ne!(entity_key(first), entity_key(second));
}

fn drifted(threads: usize) -> Snapshot {
    let mut sim = Simulation::new(SimConfig {
        seed: Seed::new(3),
        rate_hz: 60,
        threads,
    })
    .unwrap();
    for i in 0..300_u32 {
        let e = f64::from(i);
        sim.world
            .spawn((at(e, 0.0, 0.0), red((i % 3) as usize)))
            .unwrap();
        sim.world.spawn((at(0.0, e, 0.0),)).unwrap();
    }
    sim.add(System::new("drift", |ctx| {
        ctx.world
            .par_for_each_chunk::<(&mut WorldMatrix,)>(ctx.jobs, |_, (m,)| {
                for w in m.iter_mut() {
                    w.0 = Mat4::from_translation(Vec3::new(1.0, 0.0, 0.0)) * w.0;
                }
            })
    }));
    for _ in 0..5 {
        sim.step().unwrap();
    }
    extractor().extract(5, &sim.world, &alone())
}

#[test]
fn extract_is_deterministic_across_thread_counts() {
    let expected = drifted(1);
    assert_eq!(expected.items().len(), 300);
    assert!(
        expected.items().windows(2).all(|w| w[0].key < w[1].key),
        "items come sorted by key"
    );
    for threads in [2, 4, 8] {
        assert_eq!(drifted(threads), expected, "{threads} threads");
    }
}

#[test]
fn extraction_is_available_with_the_feature() {
    let world = World::new();
    let snap = extractor().extract(7, &world, &alone());
    assert_eq!(snap.tick, 7);
    assert!(snap.items().is_empty());
}

#[test]
fn items_are_sorted_by_key_even_when_storage_order_is_not() {
    let mut world = World::new();
    let a = world.spawn((at(0.0, 0.0, 0.0), red(0))).unwrap();
    world.spawn((at(1.0, 0.0, 0.0), red(0))).unwrap();
    world.spawn((at(2.0, 0.0, 0.0), red(0))).unwrap();
    world.despawn(a);
    world.spawn((at(3.0, 0.0, 0.0), red(0))).unwrap();
    let keys: Vec<u64> = extractor()
        .extract(0, &world, &alone())
        .items()
        .iter()
        .map(|i| i.key)
        .collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(keys, sorted);
    assert_eq!(keys.len(), 3);
}

/// A non-uniform scale under a rotated parent: the product is a shear no translation, rotation
/// and scale triple can hold.
fn sheared() -> Mat4 {
    let parent = Transform {
        translation: Vec3::new(1.0, 2.0, 3.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(3.0, 1.0, 1.0),
    };
    let child = Transform {
        rotation: Quat::from_rotation_z(0.7),
        ..Transform::default()
    };
    parent.matrix() * child.matrix()
}

#[test]
fn draw_item_carries_full_matrix_with_shear() {
    let mut world = World::new();
    let m = sheared();
    let (scale, rotation, translation) = m.to_scale_rotation_translation();
    let trs = Mat4::from_scale_rotation_translation(scale, rotation, translation);
    assert!(
        !m.abs_diff_eq(trs, 1e-6),
        "the fixture has a shear a decomposition loses"
    );
    let one = world.spawn((WorldMatrix(m), red(1))).unwrap();
    let part = Part {
        mesh: 4,
        texture: Some(2),
        matrix: Mat4::from_scale(Vec3::new(1.0, 2.0, 1.0)),
        color: [0.0, 0.0, 1.0, 1.0],
        material: None,
    };
    let two = world
        .spawn((WorldMatrix(m), Drawable(vec![part, part])))
        .unwrap();
    let snap = extractor().extract(1, &world, &alone());
    let of = |e| -> Vec<_> {
        snap.items()
            .iter()
            .filter(|i| i.key == entity_key(e))
            .collect()
    };
    assert_eq!(of(one)[0].item.matrix, m, "exactly the world matrix");
    let parts = of(two);
    assert_eq!(parts.len(), 2, "one item per part, told apart by the part");
    assert_eq!((parts[0].part, parts[1].part), (0, 1));
    assert_eq!(parts[0].item.matrix, m * part.matrix);
    assert_eq!(parts[0].item.texture, Some(2));
    assert_eq!(parts[0].item.mesh, 4);
}

#[test]
fn a_cut_mark_reaches_the_picture_of_its_tick_only() {
    let mut world = World::new();
    let cut = world
        .spawn((at(1.0, 0.0, 0.0), red(1), InterpolationCut(5)))
        .unwrap();
    let plain = world.spawn((at(2.0, 0.0, 0.0), red(1))).unwrap();
    let picture = extractor().extract(5, &world, &alone());
    assert!(picture.is_cut(entity_key(cut)));
    assert!(!picture.is_cut(entity_key(plain)));
    for tick in [4, 6] {
        let picture = extractor().extract(tick, &world, &alone());
        assert!(!picture.is_cut(entity_key(cut)), "tick {tick}");
    }
}

#[test]
fn a_cut_reaches_what_an_entity_carries_and_not_a_child_whose_parent_is_off() {
    let mut world = World::new();
    let carrier = world
        .spawn((at(1.0, 0.0, 0.0), red(1), InterpolationCut(5)))
        .unwrap();
    let mut child = || {
        let row = (at(2.0, 0.0, 0.0), red(1), Parent(carrier));
        world.spawn(row).unwrap()
    };
    let (below, apart) = (child(), child());
    let cuts = |world: &World| {
        let picture = extractor().extract(5, world, &alone());
        [carrier, below, apart].map(|entity| picture.is_cut(entity_key(entity)))
    };
    assert_eq!(cuts(&world), [true, true, true]);
    assert!(world.set_enabled::<Parent>(apart, false));
    assert_eq!(cuts(&world), [true, true, false]);
}

/// Two chunks: one of entities with a `Renderable`, one of entities with a `Drawable`.
fn two_chunks() -> (World, Entity, Entity) {
    let mut world = World::new();
    let plain = world.spawn((at(1.0, 0.0, 0.0), red(1))).unwrap();
    let parts = Drawable(vec![part(2, 0.0), part(3, 1.0)]);
    let modelled = world.spawn((at(2.0, 0.0, 0.0), parts)).unwrap();
    (world, plain, modelled)
}

fn part(mesh: usize, x: f64) -> Part {
    Part {
        mesh,
        texture: None,
        matrix: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)),
        color: [0.5; 4],
        material: None,
    }
}

#[test]
fn an_unchanged_chunk_is_not_read() {
    let (mut world, plain, modelled) = two_chunks();
    let extract = extractor();
    let jobs = alone();
    let read = |world: &World| {
        let picture = extract.extract(world.tick(), world, &jobs);
        assert_eq!(picture, extractor().extract(world.tick(), world, &jobs));
        extract.chunks_read()
    };
    assert_eq!(read(&world), 2, "the first time all");
    assert_eq!(
        read(&world),
        2,
        "a write in the tick of the last picture has the same mark: read again"
    );
    world.advance_tick();
    assert_eq!(
        read(&world),
        2,
        "it may have been written after the last picture"
    );
    assert_eq!(read(&world), 0, "nothing was written");
    world.advance_tick();
    world.get_mut::<WorldMatrix>(plain).unwrap().0.w_axis.x = 9.0;
    assert_eq!(read(&world), 1, "only the chunk written");
    world.advance_tick();
    read(&world);
    world.advance_tick();
    assert_eq!(read(&world), 0);
    // Several ticks between two pictures.
    world.get_mut::<Drawable>(modelled).unwrap().0.pop();
    world.advance_tick();
    world.advance_tick();
    assert_eq!(read(&world), 1);
    assert_eq!(read(&world), 0);
    // A write that says it changed nothing marks nothing.
    world.modify::<WorldMatrix>(plain, |_| false);
    assert_eq!(read(&world), 0);
    assert!(world.despawn(plain));
    assert_eq!(
        read(&world),
        0,
        "its chunk is empty: gone, and nothing to read"
    );
    // Another world, with older ticks.
    let _ = world.replace(two_chunks().0);
    assert_eq!(read(&world), 2);
    // The tick set back on the same world.
    world.set_tick(5);
    read(&world);
    assert_eq!(read(&world), 0);
    world.set_tick(3);
    assert_eq!(read(&world), 2);
}

/// One change of a world, by a number and two more to choose with.
type Change = (u8, u16, i16);

fn arb_changes() -> impl Strategy<Value = Vec<Change>> {
    prop::collection::vec((0_u8..22, any::<u16>(), -40_i16..40), 1..60)
}

/// The entity `n` picks among those alive, in index order.
fn pick(world: &World, n: u16) -> Option<Entity> {
    let mut all: Vec<Entity> = world.iter_entities().collect();
    all.sort_unstable();
    all.get(n as usize % all.len().max(1)).copied()
}

/// A world in which every level has a turn in each step: a slower one is drawn on its way, which a
/// picture that never saw the world before does not know (`slow_pose_tests.rs`).
fn world_at_full_rate() -> World {
    let mut world = World::new();
    for level in atlas_ecs::SimLod::ALL {
        if level != atlas_ecs::SimLod::Frozen {
            world.set_lod_period(level, 1).unwrap();
        }
    }
    world
}

/// Makes `change`, one of each way an entity changes what is drawn of it.
fn change_world(world: &mut World, (what, who, value): Change) {
    let x = f64::from(value);
    let place = LocalTransform(Transform {
        translation: Vec3::new(x, 1.0, -x),
        rotation: Quat::from_rotation_y(x * 0.1),
        scale: Vec3::new(
            1.0 + x.abs() * 0.1,
            1.0,
            if value % 7 == 0 { -1.0 } else { 2.0 },
        ),
    });
    let entity = pick(world, who);
    match (what, entity) {
        (0 | 1, _) => {
            world.spawn((place, red(who as usize % 3))).unwrap();
        }
        (2, _) => {
            let parts = (0..who % 3).map(|i| part(i.into(), x)).collect();
            world.spawn((place, Drawable(parts))).unwrap();
        }
        (3, Some(e)) => {
            world.despawn(e);
        }
        (4..=6, Some(e)) => {
            if let Some(local) = world.get_mut::<LocalTransform>(e) {
                *local = place;
            }
        }
        (7, Some(e)) => {
            world.insert(e, red(who as usize % 4));
        }
        (8, Some(e)) => {
            world.remove::<Renderable>(e);
        }
        (9, Some(e)) => {
            world.insert(e, Drawable(vec![part(1, x), part(2, 0.0)]));
        }
        (10, Some(e)) => {
            world.remove::<Drawable>(e);
        }
        (11 | 12, Some(e)) => {
            // Under an older entity, so there is no cycle.
            if let Some(parent) = pick(world, who / 7).filter(|p| p.index() < e.index()) {
                world.insert(e, Parent(parent));
            }
        }
        (13, Some(e)) => {
            world.remove::<Parent>(e);
        }
        (14, Some(e)) => {
            world.set_enabled::<Parent>(e, value % 2 == 0);
        }
        (15, Some(e)) => {
            let on = value % 2 == 0;
            world.set_enabled::<Renderable>(e, on);
            world.set_enabled::<Drawable>(e, on);
            world.set_enabled::<LocalTransform>(e, on);
        }
        (16, Some(e)) => {
            if let Some(look) = world.get_mut::<Renderable>(e) {
                look.color[1] = x as f32;
                look.mesh += 1;
            }
        }
        (17, Some(e)) => {
            // A teleport: a cut and a far place.
            world.insert(e, InterpolationCut(world.tick() + u64::from(who % 2)));
            if let Some(local) = world.get_mut::<LocalTransform>(e) {
                local.0.translation.x += 1000.0;
            }
        }
        (18, Some(e)) => {
            // A matrix no transform gives.
            if let Some(matrix) = world.get_mut::<WorldMatrix>(e) {
                matrix.0 = sheared();
            }
        }
        (19, Some(e)) => {
            world.set_lod(
                &atlas_ecs::LevelWriter::claim(),
                e,
                atlas_ecs::SimLod::ALL[who as usize % atlas_ecs::SimLod::COUNT],
            );
        }
        (20, _) => world.set_tick(world.tick().saturating_sub(who.into())),
        (21, _) => {
            // A save restored: another world, its marks older than the ticks of this one.
            let mut saved = world_at_full_rate();
            for i in 0..who % 5 {
                saved.spawn((place, red(i.into()))).unwrap();
            }
            saved.set_tick(world.tick());
            drop(world.replace(saved));
        }
        _ => {}
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn a_kept_list_equals_a_fresh_one(
        changes in arb_changes(),
        ticks in prop::collection::vec((0_u8..3, 1_u8..3, 0_usize..8), 60),
    ) {
        let pools = [1, 4, 10, 12].map(|n| JobSystem::new(n).unwrap());
        let kept = pools.each_ref().map(|_| extractor());
        let mut world = world_at_full_rate();
        let mut cache = HierarchyCache::default();
        let mut before: Option<([Snapshot; 4], Snapshot)> = None;
        let mut rest = changes.as_slice();
        for (steps, pictures, count) in ticks {
            let (now, later) = rest.split_at(count.min(rest.len()));
            rest = later;
            for change in now {
                change_world(&mut world, *change);
            }
            propagate_if_changed_on(&mut world, &mut cache, &pools[1]).unwrap();
            // The tick may end before or after the pictures are taken.
            (0..steps).for_each(|_| world.advance_tick());
            for _ in 0..pictures {
                let fresh = extractor().extract(world.tick(), &world, &pools[0]);
                let mut at = 0;
                let read = kept.each_ref().map(|extract| {
                    at += 1;
                    extract.extract(world.tick(), &world, &pools[at - 1])
                });
                for picture in &read {
                    prop_assert_eq!(picture, &fresh);
                }
                if let Some((old, old_fresh)) = &before {
                    let expected = Snapshot::interpolate(old_fresh, &fresh, 0.3);
                    for (a, b) in old.iter().zip(&read) {
                        let between = Snapshot::interpolate(a, b, 0.3);
                        prop_assert_eq!(between.draw_items(), expected.draw_items());
                        prop_assert_eq!(&between, &expected);
                    }
                }
                before = Some((read, fresh));
            }
            if rest.is_empty() {
                break;
            }
        }
    }
}

#[test]
fn a_kept_list_of_many_chunks_is_the_same_at_any_count_of_threads() {
    let mut world = World::new();
    for i in 0..CHUNK_CAPACITY * 3 {
        let x = i as f64;
        let place = LocalTransform(Transform {
            translation: Vec3::new(x, 0.0, 0.0),
            ..Transform::default()
        });
        // Two kinds in turn: the chunks of one hold keys between those of the other.
        if i % 2 == 0 {
            world.spawn((place, red(i % 5))).unwrap();
        } else {
            world.spawn((place, Drawable(vec![part(1, 0.5)]))).unwrap();
        }
    }
    propagate(&mut world).unwrap();
    let pools = [1, 4, 10, 12].map(|n| JobSystem::new(n).unwrap());
    let kept = pools.each_ref().map(|_| extractor());
    for round in 0..6_usize {
        world.advance_tick();
        let mut all: Vec<Entity> = world.iter_entities().collect();
        all.sort_unstable();
        for entity in all.into_iter().skip(round * 999).step_by(1 + round * 2000) {
            if let Some(matrix) = world.get_mut::<WorldMatrix>(entity) {
                matrix.0.w_axis.y += 1.0;
            }
        }
        let fresh = extractor().extract(world.tick(), &world, &pools[0]);
        assert!(fresh.items().windows(2).all(|w| w[0].key < w[1].key));
        for (extract, jobs) in kept.iter().zip(&pools) {
            assert_eq!(extract.extract(world.tick(), &world, jobs), fresh);
        }
    }
}

#[test]
fn a_still_thing_is_drawn_at_its_own_matrix_and_a_root_blends_its_own_transform() {
    let turned = |angle: f64| {
        LocalTransform(Transform {
            translation: Vec3::new(1.0e6 + angle, 0.1, 0.2),
            rotation: Quat::from_axis_angle(Vec3::new(1.0, 2.0, 3.0).normalize(), angle),
            scale: Vec3::new(0.3, 1.7, 2.1),
        })
    };
    let mut world = World::new();
    let still = world.spawn((turned(0.4), red(0))).unwrap();
    let moving = world.spawn((turned(0.4), red(0))).unwrap();
    propagate(&mut world).unwrap();
    let earlier = extractor().extract(0, &world, &alone());
    *world.get_mut::<LocalTransform>(moving).unwrap() = turned(0.6);
    propagate(&mut world).unwrap();
    let later = extractor().extract(1, &world, &alone());
    let between = Snapshot::interpolate(&earlier, &later, 0.25);
    let matrix = |e| {
        let mut items = between.items().iter();
        items.find(|i| i.key == entity_key(e)).unwrap().item.matrix
    };
    assert_eq!(matrix(still), world.get::<WorldMatrix>(still).unwrap().0);
    let (a, b) = (turned(0.4).0, turned(0.6).0);
    let expected = Transform {
        translation: a.translation.lerp(b.translation, 0.25),
        rotation: a.rotation.slerp(b.rotation, 0.25),
        scale: a.scale.lerp(b.scale, 0.25),
    };
    assert_eq!(
        matrix(moving),
        expected.matrix(),
        "with no rounding of a split"
    );
}

#[test]
fn a_root_whose_matrix_is_not_that_of_its_transform_blends_its_matrix() {
    let mut world = World::new();
    let entity = world.spawn((LocalTransform::default(), red(0))).unwrap();
    let mut place = |tick, x| {
        let matrix = Mat4::from_translation(Vec3::new(x, 0.0, 0.0));
        world.insert(entity, WorldMatrix(matrix));
        extractor().extract(tick, &world, &alone())
    };
    let (earlier, later) = (place(0, 4.0), place(1, 8.0));
    let between = Snapshot::interpolate(&earlier, &later, 0.5);
    assert_eq!(between.items()[0].item.matrix.w_axis.x, 6.0);
}
