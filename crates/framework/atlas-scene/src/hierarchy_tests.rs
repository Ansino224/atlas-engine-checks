//! Tests of `hierarchy`.

#![expect(
    clippy::float_cmp,
    reason = "the compared values are sums of small integers, exact in f64"
)]

use atlas_ecs::{Entity, World};
use atlas_math::{Mat4, Quat, Transform, Vec3};
use proptest::prelude::*;

use super::{propagate, LocalTransform, Parent, WorldMatrix};

fn at(x: f64, y: f64, z: f64) -> LocalTransform {
    LocalTransform(Transform {
        translation: Vec3::new(x, y, z),
        ..Transform::default()
    })
}

fn world_of(world: &World, entity: Entity) -> Mat4 {
    world.get::<WorldMatrix>(entity).unwrap().0
}

#[test]
fn a_root_gets_its_local_matrix() {
    let mut world = World::new();
    let root = world.spawn((at(1.0, 2.0, 3.0),)).unwrap();
    let report = propagate(&mut world).unwrap();
    assert_eq!(world_of(&world, root), at(1.0, 2.0, 3.0).0.matrix());
    assert_eq!((report.updated, report.depth), (1, 0));
    assert!(report.orphans.is_empty());
}

#[test]
fn a_child_is_placed_relative_to_its_parent() {
    let mut world = World::new();
    let parent = world
        .spawn((LocalTransform(Transform {
            translation: Vec3::new(10.0, 0.0, 0.0),
            rotation: Quat::from_rotation_z(std::f64::consts::FRAC_PI_2),
            scale: Vec3::splat(2.0),
        }),))
        .unwrap();
    let child = world.spawn((at(1.0, 0.0, 0.0), Parent(parent))).unwrap();
    let report = propagate(&mut world).unwrap();
    // The child's x axis is the parent's y axis, doubled by the scale.
    let point = world_of(&world, child).transform_point3(Vec3::ZERO);
    assert!(
        (point - Vec3::new(10.0, 2.0, 0.0)).length() < 1e-12,
        "{point:?}"
    );
    assert_eq!(report.depth, 1);
}

#[test]
fn the_order_of_creation_does_not_matter() {
    let build = |children_first: bool| {
        let mut world = World::new();
        let (parent, child, grandchild);
        if children_first {
            // The parents do not exist yet, so link them after spawning.
            child = world.spawn((at(0.0, 1.0, 0.0),)).unwrap();
            grandchild = world.spawn((at(0.0, 0.0, 1.0),)).unwrap();
            parent = world.spawn((at(1.0, 0.0, 0.0),)).unwrap();
        } else {
            parent = world.spawn((at(1.0, 0.0, 0.0),)).unwrap();
            child = world.spawn((at(0.0, 1.0, 0.0),)).unwrap();
            grandchild = world.spawn((at(0.0, 0.0, 1.0),)).unwrap();
        }
        world.insert(child, Parent(parent));
        world.insert(grandchild, Parent(child));
        propagate(&mut world).unwrap();
        world_of(&world, grandchild)
    };
    assert_eq!(build(true), build(false));
    assert_eq!(
        build(true).transform_point3(Vec3::ZERO),
        Vec3::new(1.0, 1.0, 1.0)
    );
}

#[test]
fn editing_a_local_transform_moves_every_descendant_on_the_next_pass() {
    let mut world = World::new();
    let root = world.spawn((at(0.0, 0.0, 0.0),)).unwrap();
    let mid = world.spawn((at(1.0, 0.0, 0.0), Parent(root))).unwrap();
    let leaf = world.spawn((at(1.0, 0.0, 0.0), Parent(mid))).unwrap();
    propagate(&mut world).unwrap();
    assert_eq!(world_of(&world, leaf).transform_point3(Vec3::ZERO).x, 2.0);
    world
        .get_mut::<LocalTransform>(root)
        .unwrap()
        .0
        .translation
        .x = 5.0;
    propagate(&mut world).unwrap();
    assert_eq!(world_of(&world, leaf).transform_point3(Vec3::ZERO).x, 7.0);
    // Moving a child to another parent is a change of the Parent component.
    world.insert(leaf, Parent(root));
    propagate(&mut world).unwrap();
    assert_eq!(world_of(&world, leaf).transform_point3(Vec3::ZERO).x, 6.0);
}

#[test]
fn a_chain_linked_from_the_leaf_up_is_placed_the_same() {
    // Linking the deepest entity first puts it before its ancestors in storage, so the walk up
    // from it passes nodes whose level is not known yet.
    let mut world = World::new();
    let chain: Vec<Entity> = (0..6)
        .map(|_| world.spawn((at(1.0, 0.0, 0.0),)).unwrap())
        .collect();
    for k in (1..chain.len()).rev() {
        world.insert(chain[k], Parent(chain[k - 1]));
    }
    let report = propagate(&mut world).unwrap();
    assert_eq!(report.depth, 5);
    for (k, entity) in chain.iter().enumerate() {
        let x = world_of(&world, *entity).transform_point3(Vec3::ZERO).x;
        assert_eq!(x, (k + 1) as f64, "link {k}");
    }
}

#[test]
fn a_second_pass_changes_nothing() {
    let mut world = World::new();
    let root = world.spawn((at(1.0, 2.0, 3.0),)).unwrap();
    let child = world.spawn((at(4.0, 5.0, 6.0), Parent(root))).unwrap();
    propagate(&mut world).unwrap();
    let first = (world_of(&world, root), world_of(&world, child));
    propagate(&mut world).unwrap();
    assert_eq!(first, (world_of(&world, root), world_of(&world, child)));
}

#[test]
fn a_cycle_is_an_error_that_names_an_entity_and_changes_nothing() {
    let mut world = World::new();
    let a = world.spawn((at(1.0, 0.0, 0.0),)).unwrap();
    let b = world.spawn((at(2.0, 0.0, 0.0), Parent(a))).unwrap();
    let fine = world.spawn((at(9.0, 0.0, 0.0),)).unwrap();
    world.insert(a, Parent(b));
    let error = propagate(&mut world).unwrap_err().to_string();
    assert!(error.contains("SCENE-0001"), "{error}");
    assert!(
        error.contains(&format!("{}v{}", a.index(), a.generation()))
            || error.contains(&format!("{}v{}", b.index(), b.generation())),
        "{error}"
    );
    assert!(!world.contains::<WorldMatrix>(fine), "nothing was written");
}

#[test]
fn an_entity_whose_parent_is_gone_is_a_root_and_is_reported() {
    let mut world = World::new();
    let parent = world.spawn((at(100.0, 0.0, 0.0),)).unwrap();
    let child = world.spawn((at(1.0, 0.0, 0.0), Parent(parent))).unwrap();
    world.despawn(parent);
    let report = propagate(&mut world).unwrap();
    assert_eq!(report.orphans, [child]);
    assert_eq!(world_of(&world, child).transform_point3(Vec3::ZERO).x, 1.0);
}

#[test]
fn a_parent_slot_reused_by_another_entity_is_not_mistaken_for_the_parent() {
    let mut world = World::new();
    let parent = world.spawn((at(100.0, 0.0, 0.0),)).unwrap();
    let child = world.spawn((at(1.0, 0.0, 0.0), Parent(parent))).unwrap();
    world.despawn(parent);
    let stranger = world.spawn((at(500.0, 0.0, 0.0),)).unwrap();
    assert_eq!(stranger.index(), parent.index(), "the slot was reused");
    let report = propagate(&mut world).unwrap();
    assert_eq!(report.orphans, [child]);
    assert_eq!(world_of(&world, child).transform_point3(Vec3::ZERO).x, 1.0);
}

#[test]
fn a_parent_without_a_transform_makes_its_child_an_orphan() {
    let mut world = World::new();
    let bare = world.spawn((7_u32,)).unwrap();
    let child = world.spawn((at(1.0, 0.0, 0.0), Parent(bare))).unwrap();
    let report = propagate(&mut world).unwrap();
    assert_eq!(report.orphans, [child]);
}

/// A random forest: entity `i` may have the parent `parents[i]` (an earlier or later index),
/// built so that no cycle exists (a parent has a lower rank in `rank`).
fn forest() -> impl Strategy<Value = Vec<(Option<usize>, [f64; 3], f64)>> {
    proptest::collection::vec(
        (
            proptest::option::of(0_usize..40),
            proptest::array::uniform3(-5.0..5.0_f64),
            0.5..2.0_f64,
        ),
        1..40,
    )
}

fn naive(nodes: &[(Option<usize>, [f64; 3], f64)], parents: &[Option<usize>], i: usize) -> Mat4 {
    let local = Transform {
        translation: Vec3::from(nodes[i].1),
        rotation: Quat::from_rotation_y(nodes[i].2),
        scale: Vec3::splat(nodes[i].2),
    }
    .matrix();
    match parents[i] {
        Some(p) => naive(nodes, parents, p) * local,
        None => local,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// The pass equals the recursive definition, bit for bit, whatever the order of the
    /// entities (a parent is always an entity with a lower position in a shuffled order).
    #[test]
    fn the_pass_equals_the_recursive_definition(nodes in forest(), shuffle in proptest::collection::vec(any::<u32>(), 40)) {
        let count = nodes.len();
        // `order[k]` is the position in `nodes` of the entity spawned k-th.
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by_key(|&i| (shuffle[i % shuffle.len()], i));
        // Parents must be acyclic: only link to a node with a smaller index.
        let parents: Vec<Option<usize>> = (0..count)
            .map(|i| nodes[i].0.filter(|&p| p < i))
            .collect();
        let mut world = World::new();
        let mut entity_of = vec![None; count];
        for &i in &order {
            let local = LocalTransform(Transform {
                translation: Vec3::from(nodes[i].1),
                rotation: Quat::from_rotation_y(nodes[i].2),
                scale: Vec3::splat(nodes[i].2),
            });
            entity_of[i] = Some(world.spawn((local,)).unwrap());
        }
        for (i, parent) in parents.iter().enumerate() {
            if let Some(p) = parent {
                world.insert(entity_of[i].unwrap(), Parent(entity_of[*p].unwrap()));
            }
        }
        propagate(&mut world).unwrap();
        for (i, entity) in entity_of.iter().enumerate() {
            prop_assert_eq!(world_of(&world, entity.unwrap()), naive(&nodes, &parents, i));
        }
    }
}

mod incremental {
    use atlas_ecs::World;
    use atlas_math::Vec3;

    use super::{at, world_of};
    use crate::{propagate, propagate_if_changed, HierarchyCache, LocalTransform, Parent};

    /// A change made to the scene: the world, the root and the child.
    type Edit = fn(&mut World, atlas_ecs::Entity, atlas_ecs::Entity);

    fn scene() -> (World, atlas_ecs::Entity, atlas_ecs::Entity) {
        let mut world = World::new();
        let root = world.spawn((at(1.0, 0.0, 0.0),)).unwrap();
        let child = world.spawn((at(0.0, 2.0, 0.0), Parent(root))).unwrap();
        (world, root, child)
    }

    #[test]
    fn the_first_call_computes_and_an_untouched_world_is_skipped() {
        let (mut world, _, child) = scene();
        let mut cache = HierarchyCache::default();
        assert!(propagate_if_changed(&mut world, &mut cache)
            .unwrap()
            .is_some());
        world.advance_tick();
        let _ = propagate_if_changed(&mut world, &mut cache).unwrap(); // the matrices were added
        world.advance_tick();
        assert!(propagate_if_changed(&mut world, &mut cache)
            .unwrap()
            .is_none());
        world.advance_tick();
        assert!(propagate_if_changed(&mut world, &mut cache)
            .unwrap()
            .is_none());
        assert_eq!(
            world_of(&world, child).transform_point3(Vec3::ZERO),
            Vec3::new(1.0, 2.0, 0.0)
        );
    }

    #[test]
    fn every_kind_of_change_is_seen() {
        let edits: [(&str, Edit); 5] = [
            ("local edited", |w, root, _| {
                w.get_mut::<LocalTransform>(root).unwrap().0.translation.x = 9.0;
            }),
            ("parent changed in place", |w, root, child| {
                let other = w.spawn((at(5.0, 5.0, 5.0),)).unwrap();
                let _ = root;
                w.get_mut::<Parent>(child).unwrap().0 = other;
            }),
            ("parent removed", |w, _, child| {
                w.remove::<Parent>(child);
            }),
            ("parent despawned", |w, root, _| {
                w.despawn(root);
            }),
            ("entity added", |w, root, _| {
                w.spawn((at(3.0, 0.0, 0.0), Parent(root))).unwrap();
            }),
        ];
        for (name, edit) in edits {
            let (mut world, root, child) = scene();
            let mut cache = HierarchyCache::default();
            for _ in 0..3 {
                let _ = propagate_if_changed(&mut world, &mut cache).unwrap();
                world.advance_tick();
            }
            assert!(
                propagate_if_changed(&mut world, &mut cache)
                    .unwrap()
                    .is_none(),
                "{name}: settled"
            );
            world.advance_tick();
            edit(&mut world, root, child);
            let report = propagate_if_changed(&mut world, &mut cache).unwrap();
            assert!(report.is_some(), "{name}: the change was missed");
            // Whatever was skipped or computed, the matrices equal a full pass.
            let snapshot: Vec<_> = world
                .iter_entities()
                .filter_map(|e| world.get::<crate::WorldMatrix>(e).map(|m| (e, m.0)))
                .collect();
            propagate(&mut world).unwrap();
            for (e, m) in snapshot {
                assert_eq!(world_of(&world, e), m, "{name}");
            }
        }
    }

    #[test]
    fn a_parent_link_edited_in_place_is_seen_without_any_other_change() {
        let mut world = World::new();
        let a = world.spawn((at(10.0, 0.0, 0.0),)).unwrap();
        let b = world.spawn((at(20.0, 0.0, 0.0),)).unwrap();
        let child = world.spawn((at(1.0, 0.0, 0.0), Parent(a))).unwrap();
        let mut cache = HierarchyCache::default();
        for _ in 0..3 {
            let _ = propagate_if_changed(&mut world, &mut cache).unwrap();
            world.advance_tick();
        }
        assert_eq!(world_of(&world, child).transform_point3(Vec3::ZERO).x, 11.0);
        world.get_mut::<Parent>(child).unwrap().0 = b;
        assert!(propagate_if_changed(&mut world, &mut cache)
            .unwrap()
            .is_some());
        assert_eq!(world_of(&world, child).transform_point3(Vec3::ZERO).x, 21.0);
    }

    #[test]
    fn a_change_in_the_same_tick_after_a_pass_is_not_lost() {
        let (mut world, root, child) = scene();
        let mut cache = HierarchyCache::default();
        for _ in 0..3 {
            let _ = propagate_if_changed(&mut world, &mut cache).unwrap();
            world.advance_tick();
        }
        let _ = propagate_if_changed(&mut world, &mut cache).unwrap();
        world
            .get_mut::<LocalTransform>(root)
            .unwrap()
            .0
            .translation
            .x = 4.0;
        assert!(propagate_if_changed(&mut world, &mut cache)
            .unwrap()
            .is_some());
        assert_eq!(world_of(&world, child).transform_point3(Vec3::ZERO).x, 4.0);
    }
}

#[test]
fn a_swapped_world_is_propagated_in_full_even_at_an_older_tick() {
    use crate::{propagate_if_changed, HierarchyCache};
    let build = |tick: u64, x: f64| {
        let mut world = World::new();
        world.set_tick(tick);
        let root = world.spawn((at(x, 0.0, 0.0),)).unwrap();
        let child = world.spawn((at(1.0, 0.0, 0.0), Parent(root))).unwrap();
        (world, child)
    };
    let (mut world, _) = build(10, 2.0);
    let mut cache = HierarchyCache::default();
    assert!(propagate_if_changed(&mut world, &mut cache)
        .unwrap()
        .is_some());
    world.advance_tick();
    let _ = propagate_if_changed(&mut world, &mut cache).unwrap(); // the matrices were added
    world.advance_tick();
    assert!(propagate_if_changed(&mut world, &mut cache)
        .unwrap()
        .is_none());
    // A loaded save: the same shape, an older tick, other places.
    let (loaded, child) = build(3, 5.0);
    let _ = world.replace(loaded);
    assert!(propagate_if_changed(&mut world, &mut cache)
        .unwrap()
        .is_some());
    assert_eq!(world_of(&world, child), at(6.0, 0.0, 0.0).0.matrix());
}

#[test]
fn a_tick_set_back_on_the_same_world_is_propagated_in_full() {
    // L-scene-12: a host that restores a tick in place (no swap) leaves the cache ahead of
    // the world; a change stamped with the older tick must still be seen.
    use crate::{propagate_if_changed, HierarchyCache};
    let mut world = World::new();
    world.set_tick(10);
    let root = world.spawn((at(2.0, 0.0, 0.0),)).unwrap();
    let child = world.spawn((at(1.0, 0.0, 0.0), Parent(root))).unwrap();
    let mut cache = HierarchyCache::default();
    for _ in 0..3 {
        let _ = propagate_if_changed(&mut world, &mut cache).unwrap();
        world.advance_tick();
    }
    // The same tick again (no change) stays incremental: only a tick below the last pass is
    // a full pass.
    let _ = propagate_if_changed(&mut world, &mut cache).unwrap();
    assert!(propagate_if_changed(&mut world, &mut cache)
        .unwrap()
        .is_none());
    world.set_tick(4);
    world
        .get_mut::<LocalTransform>(root)
        .unwrap()
        .0
        .translation
        .x = 7.0;
    assert!(propagate_if_changed(&mut world, &mut cache)
        .unwrap()
        .is_some());
    assert_eq!(world_of(&world, child), at(8.0, 0.0, 0.0).0.matrix());
}

#[test]
fn a_rewound_world_or_one_assigned_over_it_is_propagated_in_full() {
    use crate::{propagate_if_changed, HierarchyCache};
    // Propagated once by hand, so every matrix is there and no later pass adds one.
    let build = |x: f64| {
        let mut world = World::new();
        let root = world.spawn((at(x, 0.0, 0.0),)).unwrap();
        let child = world.spawn((at(1.0, 0.0, 0.0), Parent(root))).unwrap();
        propagate(&mut world).unwrap();
        (world, root, child)
    };
    let (mut world, root, child) = build(2.0);
    let mut cache = HierarchyCache::default();
    world.set_tick(10);
    assert!(propagate_if_changed(&mut world, &mut cache)
        .unwrap()
        .is_some());
    world.set_tick(12);
    assert!(propagate_if_changed(&mut world, &mut cache)
        .unwrap()
        .is_none());
    // A write at an old tick, with the clock back where it was.
    world.set_tick(4);
    world
        .get_mut::<LocalTransform>(root)
        .unwrap()
        .0
        .translation
        .x = 7.0;
    world.set_tick(12);
    assert!(propagate_if_changed(&mut world, &mut cache)
        .unwrap()
        .is_some());
    assert_eq!(world_of(&world, child), at(8.0, 0.0, 0.0).0.matrix());
    // Another world in its place, with the same entities, clock and generation; its own
    // matrices are old.
    let (mut other, root, child) = build(2.0);
    other
        .get_mut::<LocalTransform>(root)
        .unwrap()
        .0
        .translation
        .x = 5.0;
    other.set_tick(12);
    assert_eq!(other.generation(), world.generation());
    world = other;
    assert!(propagate_if_changed(&mut world, &mut cache)
        .unwrap()
        .is_some());
    assert_eq!(world_of(&world, child), at(6.0, 0.0, 0.0).0.matrix());
}
