//! Tests of the extraction of renderables from an `atlas-ecs` world.

#![expect(clippy::float_cmp, reason = "the values are copied, not computed")]
#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_ecs::World;
use atlas_math::{Mat4, Quat, Seed, Transform, Vec3};
use atlas_render::{Camera, Light};
use atlas_scene::{Parent, WorldMatrix};
use atlas_sim::{SimConfig, Simulation, System};

use atlas_scene_render::Part;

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
    let snap = extractor().extract(42, &world);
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
    let snap = extractor().extract(0, &world);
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
    extractor().extract(5, &sim.world)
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
    let snap = extractor().extract(7, &world);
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
        .extract(0, &world)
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
    let snap = extractor().extract(1, &world);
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
    let picture = extractor().extract(5, &world);
    assert!(picture.is_cut(entity_key(cut)));
    assert!(!picture.is_cut(entity_key(plain)));
    for tick in [4, 6] {
        let picture = extractor().extract(tick, &world);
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
    let (carried, apart) = (child(), child());
    let cuts = |world: &World| {
        let picture = extractor().extract(5, world);
        [carrier, carried, apart].map(|entity| picture.is_cut(entity_key(entity)))
    };
    assert_eq!(cuts(&world), [true, true, true]);
    assert!(world.set_enabled::<Parent>(apart, false));
    assert_eq!(cuts(&world), [true, true, false]);
}
