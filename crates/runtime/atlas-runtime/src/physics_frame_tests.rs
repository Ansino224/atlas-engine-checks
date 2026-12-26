//! The world place of a body entity under parents: composed as propagation composes world
//! matrices, back through the inverse, roots untouched bit for bit, a chain that ends at a
//! parent without a transform or loops counted as it stops.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_ecs::{Entity, World};
use atlas_math::{Mat4, Quat, Transform, Vec3};
use atlas_scene::{LocalTransform, Parent, WorldMatrix};

use crate::physics_frame::{depth, local_pose, world_pose};

fn at(translation: Vec3, rotation: Quat, scale: Vec3) -> LocalTransform {
    LocalTransform(Transform {
        translation,
        rotation,
        scale,
    })
}

/// A quarter turn about y.
fn quarter() -> Quat {
    Quat::from_xyzw(0.0, 0.5_f64.sqrt(), 0.0, 0.5_f64.sqrt())
}

/// A root turned a quarter about y at (10, 0, 0) scaled 2, a middle at (1, 2, 0) of it, and a
/// leaf at (0, 0, 3) of the middle.
fn chain(world: &mut World) -> (Entity, Entity, Entity) {
    let root = world
        .spawn((at(Vec3::new(10.0, 0.0, 0.0), quarter(), Vec3::splat(2.0)),))
        .unwrap();
    let middle = world
        .spawn((
            at(Vec3::new(1.0, 2.0, 0.0), Quat::IDENTITY, Vec3::ONE),
            Parent(root),
        ))
        .unwrap();
    let leaf = world
        .spawn((
            at(Vec3::new(0.0, 0.0, 3.0), Quat::IDENTITY, Vec3::ONE),
            Parent(middle),
        ))
        .unwrap();
    (root, middle, leaf)
}

#[test]
fn a_child_place_is_its_parents_world_matrix_times_its_local_place() {
    let mut world = World::new();
    let (root, middle, leaf) = chain(&mut world);
    atlas_scene::propagate(&mut world).unwrap();
    let local = world.get::<LocalTransform>(leaf).unwrap().0;
    let (position, rotation) = world_pose(&world, leaf, &local);
    let matrix = world.get::<WorldMatrix>(leaf).unwrap().0;
    let expected = matrix.transform_point3(Vec3::ZERO);
    assert!((position - expected).length() < 1e-12, "{position:?}");
    assert!(
        (rotation.dot(quarter()) - 1.0).abs() < 1e-12,
        "{rotation:?}"
    );
    // The scale of the root stretches the places below it: 2 * (1, 2, 3) turned a quarter.
    assert!((position - Vec3::new(16.0, 4.0, -2.0)).length() < 1e-12);
    // Back through the inverse.
    let (back, turn) = local_pose(&world, leaf, position, rotation);
    assert!((back - local.translation).length() < 1e-12, "{back:?}");
    assert!((turn.dot(Quat::IDENTITY) - 1.0).abs() < 1e-12);
    // A root keeps its own transform bit for bit.
    let own = world.get::<LocalTransform>(root).unwrap().0;
    assert_eq!(
        world_pose(&world, root, &own),
        (own.translation, own.rotation)
    );
    let odd = Vec3::new(0.1, 0.2, 0.3);
    assert_eq!(local_pose(&world, root, odd, quarter()), (odd, quarter()));
    assert_eq!(
        (
            depth(&world, root),
            depth(&world, middle),
            depth(&world, leaf)
        ),
        (0, 1, 2)
    );
}

#[test]
fn a_chain_stops_at_a_parent_without_a_transform_or_a_loop() {
    let mut world = World::new();
    let bare = world.spawn((WorldMatrix(Mat4::IDENTITY),)).unwrap();
    let child = world
        .spawn((
            at(Vec3::new(1.0, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE),
            Parent(bare),
        ))
        .unwrap();
    let local = world.get::<LocalTransform>(child).unwrap().0;
    assert_eq!(
        world_pose(&world, child, &local),
        (local.translation, local.rotation),
        "a parent without a transform: a root, as propagation counts it"
    );
    assert_eq!(depth(&world, child), 0);
    // Two entities that are each other's parent: the walk ends.
    let a = world
        .spawn((at(Vec3::X, Quat::IDENTITY, Vec3::ONE),))
        .unwrap();
    let b = world
        .spawn((at(Vec3::Y, Quat::IDENTITY, Vec3::ONE), Parent(a)))
        .unwrap();
    world.insert(a, Parent(b));
    let local = world.get::<LocalTransform>(b).unwrap().0;
    assert_eq!(
        world_pose(&world, b, &local),
        (local.translation, local.rotation)
    );
    assert!(depth(&world, b) >= 1);
}

#[test]
fn a_parent_or_a_transform_turned_off_ends_the_chain_as_the_pass_does() {
    let mut world = World::new();
    let (root, middle, leaf) = chain(&mut world);
    let check = |world: &mut World, parents: usize| {
        atlas_scene::propagate(world).unwrap();
        assert_eq!(depth(world, leaf), parents);
        let local = world.get::<LocalTransform>(leaf).unwrap().0;
        let drawn = world.get::<WorldMatrix>(leaf).unwrap().0.w_axis.truncate();
        let position = world_pose(world, leaf, &local).0;
        assert!(
            (position - drawn).length() < 1e-12,
            "{position:?} {drawn:?}"
        );
    };
    check(&mut world, 2);
    assert!(world.set_enabled::<LocalTransform>(root, false));
    check(&mut world, 1);
    assert!(world.set_enabled::<LocalTransform>(root, true));
    assert!(world.set_enabled::<Parent>(middle, false));
    check(&mut world, 1);
    assert!(world.set_enabled::<Parent>(leaf, false));
    check(&mut world, 0);
}
