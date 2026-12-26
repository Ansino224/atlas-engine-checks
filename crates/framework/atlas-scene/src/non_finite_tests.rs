//! Tests of non-finite local transforms in propagation (EP-5 of `engine-pitfalls.md`): a local
//! transform with a NaN or an infinity is refused, the entity keeps its last world matrix, its
//! children are placed from that matrix, the full and the incremental pass agree, and the
//! propagation system names the entity once.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_ecs::{Entity, World};
use atlas_math::{Mat4, Quat, Seed, Transform, Vec3};
use atlas_sim::{SimConfig, Simulation, System};

use crate::{
    add_propagation, propagate, propagate_if_changed, HierarchyCache, LocalTransform, Parent,
    WorldMatrix,
};

fn at(x: f64) -> LocalTransform {
    LocalTransform(Transform {
        translation: Vec3::new(x, 0.0, 0.0),
        ..Transform::default()
    })
}

fn world_of(world: &World, entity: Entity) -> Mat4 {
    world.get::<WorldMatrix>(entity).unwrap().0
}

fn bits(m: Mat4) -> Vec<u64> {
    m.to_cols_array().iter().map(|v| v.to_bits()).collect()
}

/// The local transforms that must be refused: a NaN or an infinity in each part.
fn broken() -> Vec<LocalTransform> {
    let base = at(1.0).0;
    vec![
        LocalTransform(Transform {
            translation: Vec3::new(f64::NAN, 0.0, 0.0),
            ..base
        }),
        LocalTransform(Transform {
            translation: Vec3::new(0.0, f64::INFINITY, 0.0),
            ..base
        }),
        LocalTransform(Transform {
            rotation: Quat::from_xyzw(0.0, f64::NAN, 0.0, 1.0),
            ..base
        }),
        LocalTransform(Transform {
            scale: Vec3::new(1.0, 1.0, f64::NEG_INFINITY),
            ..base
        }),
    ]
}

/// A root at x = 1 with a child one unit to its right, propagated once.
fn pair() -> (World, Entity, Entity) {
    let mut world = World::new();
    let root = world.spawn((at(1.0),)).unwrap();
    let child = world.spawn((at(1.0), Parent(root))).unwrap();
    propagate(&mut world).unwrap();
    (world, root, child)
}

#[test]
fn a_non_finite_local_keeps_the_last_world_matrix_in_the_full_pass() {
    for bad in broken() {
        let (mut world, root, child) = pair();
        let (root_before, child_before) = (world_of(&world, root), world_of(&world, child));
        *world.get_mut::<LocalTransform>(root).unwrap() = bad;
        propagate(&mut world).unwrap();
        assert_eq!(bits(world_of(&world, root)), bits(root_before), "{bad:?}");
        assert_eq!(bits(world_of(&world, child)), bits(child_before), "{bad:?}");
        // The child moves on, placed from the kept matrix of its parent.
        world
            .get_mut::<LocalTransform>(child)
            .unwrap()
            .0
            .translation
            .x = 2.0;
        propagate(&mut world).unwrap();
        let x = world_of(&world, child).transform_point3(Vec3::ZERO).x;
        assert!((x - 3.0).abs() < 1e-12, "{x}");
    }
}

#[test]
fn a_refused_child_keeps_its_world_matrix_and_is_reported() {
    for bad in broken() {
        let (mut world, root, child) = pair();
        let child_before = world_of(&world, child);
        *world.get_mut::<LocalTransform>(child).unwrap() = bad;
        world
            .get_mut::<LocalTransform>(root)
            .unwrap()
            .0
            .translation
            .x = 5.0;
        let report = propagate(&mut world).unwrap();
        assert_eq!(report.non_finite, vec![child], "{bad:?}");
        assert_eq!(
            bits(world_of(&world, child)),
            bits(child_before),
            "not moved by its parent: {bad:?}"
        );
        let mut cache = HierarchyCache::default();
        let report = propagate_if_changed(&mut world, &mut cache)
            .unwrap()
            .unwrap();
        assert_eq!(report.non_finite, vec![child], "{bad:?}");
    }
}

#[test]
fn the_incremental_pass_refuses_the_same_way_as_the_full_pass() {
    for bad in broken() {
        let (mut world, root, child) = pair();
        let mut cache = HierarchyCache::default();
        let _ = propagate_if_changed(&mut world, &mut cache).unwrap();
        world.advance_tick();
        let root_before = world_of(&world, root);
        *world.get_mut::<LocalTransform>(root).unwrap() = bad;
        world
            .get_mut::<LocalTransform>(child)
            .unwrap()
            .0
            .translation
            .x = 2.0;
        let _ = propagate_if_changed(&mut world, &mut cache).unwrap();
        let incremental = (world_of(&world, root), world_of(&world, child));
        assert_eq!(bits(incremental.0), bits(root_before), "{bad:?}");
        propagate(&mut world).unwrap();
        assert_eq!(bits(world_of(&world, root)), bits(incremental.0), "{bad:?}");
        assert_eq!(
            bits(world_of(&world, child)),
            bits(incremental.1),
            "{bad:?}"
        );
        let x = incremental.1.transform_point3(Vec3::ZERO).x;
        assert!((x - 3.0).abs() < 1e-12, "{x}");
    }
}

#[test]
fn a_new_entity_with_a_non_finite_local_is_placed_at_its_parent() {
    for bad in broken() {
        let (mut world, root, _) = pair();
        let stray = world.spawn((bad, Parent(root))).unwrap();
        let lone = world.spawn((bad,)).unwrap();
        propagate(&mut world).unwrap();
        assert_eq!(
            bits(world_of(&world, stray)),
            bits(world_of(&world, root)),
            "{bad:?}"
        );
        assert_eq!(
            bits(world_of(&world, lone)),
            bits(Mat4::IDENTITY),
            "{bad:?}"
        );
    }
}

#[test]
fn the_propagation_system_names_a_non_finite_local_once() {
    let mut sim = Simulation::new(SimConfig {
        seed: Seed::new(5),
        rate_hz: 60,
        threads: 1,
    })
    .unwrap();
    let keep = sim.world.spawn((at(4.0),)).unwrap();
    let bad = sim.world.spawn((at(7.0),)).unwrap();
    sim.add(System::new("vandal", move |ctx| {
        if ctx.tick >= 2 {
            if let Some(local) = ctx.world.get_mut::<LocalTransform>(bad) {
                local.0.translation.x = f64::NAN;
            }
            if let Some(local) = ctx.world.get_mut::<LocalTransform>(keep) {
                local.0.translation.y += 1.0;
            }
        }
        Ok(())
    }));
    add_propagation(&mut sim).unwrap();
    for _ in 0..8 {
        sim.step().unwrap();
    }
    let named: Vec<_> = sim
        .diagnostics
        .recent()
        .into_iter()
        .filter(|d| d.code.to_string() == "ATL-SCENE-0018")
        .collect();
    assert_eq!(named.len(), 1, "{named:?}");
    assert_eq!(named[0].count, 1, "named once, not once per tick");
    let slot = format!("{}v{}", bad.index(), bad.generation());
    assert!(named[0].message.contains(&slot), "{}", named[0].message);
    let x = world_of(&sim.world, bad).transform_point3(Vec3::ZERO).x;
    assert!((x - 7.0).abs() < 1e-12, "the last good place is kept: {x}");
    let y = world_of(&sim.world, keep).transform_point3(Vec3::ZERO).y;
    assert!((y - 6.0).abs() < 1e-12, "the others move on: {y}");
}
