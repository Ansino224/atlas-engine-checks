//! What a script asks of its own entity, on worlds made here.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use atlas_ecs::{Entity, World};
use atlas_math::{Quat, Transform, Vec3};
use atlas_scene::{LocalTransform, Parent};
use atlas_script::EntityCall;

use super::{carry_out, shorter};

fn placed(world: &mut World, rotation: Quat, scale: Vec3) -> Entity {
    let local = Transform {
        translation: Vec3::new(1.0, 2.0, 3.0),
        rotation,
        scale,
    };
    world.spawn((LocalTransform(local),)).unwrap()
}

fn rotation(world: &World, entity: Entity) -> Quat {
    world.get::<LocalTransform>(entity).unwrap().0.rotation
}

/// The front of `entity` in its parent after it faced `way` by `turn` at most.
fn faced(from: Quat, way: [f64; 3], turn: f64) -> Vec3 {
    let mut world = World::new();
    let entity = placed(&mut world, from, Vec3::ONE);
    carry_out(&mut world, entity, &EntityCall::Face(way, turn)).unwrap();
    rotation(&world, entity) * Vec3::NEG_Z
}

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-9
}

#[test]
fn an_entity_faces_a_way_by_the_shorter_side() {
    let still = Quat::IDENTITY;
    assert!(
        near(faced(still, [2.0, 9.0, 0.0], TAU), Vec3::X),
        "height does not count"
    );
    assert!(near(faced(still, [-1e-3, 0.0, 0.0], TAU), Vec3::NEG_X));
    assert!(near(faced(still, [0.0, 0.0, 5.0], TAU), Vec3::Z));
    // From 170 degrees to -170: 20 degrees on, not 340 back.
    let (from, to) = (PI * 17.0 / 18.0, -PI * 17.0 / 18.0);
    let way = |angle: f64| Quat::from_rotation_y(angle) * Vec3::NEG_Z;
    let half = PI / 18.0;
    for (from, to, there) in [(from, to, PI), (to, from, PI)] {
        let got = faced(Quat::from_rotation_y(from), way(to).to_array(), half);
        assert!(near(got, way(there)), "{got:?}");
        assert!(near(
            faced(Quat::from_rotation_y(from), way(to).to_array(), 1.0),
            way(to)
        ));
    }
    assert!((shorter(1.5 * PI) + FRAC_PI_2).abs() < 1e-12);
    assert!((shorter(-1.5 * PI) - FRAC_PI_2).abs() < 1e-12);
    assert!((shorter(PI) - PI).abs() < 1e-12 && (shorter(-PI) + PI).abs() < 1e-12);
}

#[test]
fn what_is_not_a_way_turns_nothing_and_writes_nothing() {
    let mut world = World::new();
    let tilted = Quat::from_xyzw(0.1, 0.2, 0.3, 0.9);
    let entity = placed(&mut world, tilted, Vec3::ONE);
    world.advance_tick();
    let tick = world.tick();
    let ways = [[0.0; 3], [0.0, 4.0, 0.0], [0.0, -4.0, 1e-9]];
    for call in ways.map(|way| EntityCall::Face(way, 1.0)) {
        carry_out(&mut world, entity, &call).unwrap();
    }
    let front = (tilted * Vec3::NEG_Z).to_array();
    for call in [EntityCall::RotateY(0.0), EntityCall::Face(front, 0.0)] {
        carry_out(&mut world, entity, &call).unwrap();
    }
    assert_eq!(rotation(&world, entity), tilted);
    let id = std::any::TypeId::of::<LocalTransform>();
    assert_ne!(world.changed_tick_id(entity, id), Some(tick));
}

#[test]
fn an_entity_that_looks_up_turns_by_its_side() {
    // Looking straight up with its right along x: it faces -z.
    let up = Quat::from_rotation_x(FRAC_PI_2);
    let mut world = World::new();
    let entity = placed(&mut world, up, Vec3::ONE);
    carry_out(&mut world, entity, &EntityCall::Face([1.0, 0.0, 0.0], TAU)).unwrap();
    let side = rotation(&world, entity) * Vec3::X;
    assert!(near(side, Vec3::Z), "right of x is z: {side:?}");
    // The same from another side.
    let entity = placed(&mut world, Quat::from_rotation_y(0.7) * up, Vec3::ONE);
    carry_out(&mut world, entity, &EntityCall::Face([1.0, 0.0, 0.0], TAU)).unwrap();
    let side = rotation(&world, entity) * Vec3::X;
    assert!(near(side, Vec3::Z), "right of x is z: {side:?}");
}

#[test]
fn a_direction_of_the_world_is_faced_under_any_parents() {
    let turned = Quat::from_rotation_y(0.7);
    for scale in [
        Vec3::ONE,
        Vec3::new(2.0, 3.0, 0.5),
        Vec3::new(-1.0, 1.0, 1.0),
    ] {
        let mut world = World::new();
        let top = placed(&mut world, turned, scale);
        let middle = placed(&mut world, turned, Vec3::ONE);
        let entity = placed(&mut world, turned, Vec3::ONE);
        assert!(world.insert(middle, Parent(top)) && world.insert(entity, Parent(middle)));
        carry_out(&mut world, entity, &EntityCall::Face([1.0, 0.0, 1.0], TAU)).unwrap();
        let matrix = |e: Entity| world.get::<LocalTransform>(e).unwrap().0.matrix();
        let all = matrix(top) * matrix(middle) * matrix(entity);
        let front = all.transform_vector3(Vec3::NEG_Z).normalize();
        let wanted = Vec3::new(1.0, 0.0, 1.0).normalize();
        assert!(near(front, wanted), "{scale:?}: {front:?}");
    }
}

#[test]
fn a_turn_is_about_the_vertical_of_the_parent() {
    let mut world = World::new();
    let tilted = Quat::from_rotation_x(0.4);
    let entity = placed(&mut world, tilted, Vec3::ONE);
    carry_out(&mut world, entity, &EntityCall::RotateY(FRAC_PI_2)).unwrap();
    let wanted = Quat::from_rotation_y(FRAC_PI_2) * tilted;
    assert!(rotation(&world, entity).dot(wanted).abs() > 1.0 - 1e-12);
}

#[test]
fn an_entity_without_the_part_is_named() {
    let mut world = World::new();
    let bare = world.spawn((7_u8,)).unwrap();
    for call in [
        EntityCall::RotateY(1.0),
        EntityCall::Face([1.0, 0.0, 0.0], 1.0),
        EntityCall::Play("Walk".to_owned()),
    ] {
        let said = carry_out(&mut world, bare, &call).unwrap_err();
        assert_eq!(said.code().to_string(), "ATL-SCR-0080");
        assert!(said.to_string().contains(call.name()), "{said}");
    }
    #[cfg(feature = "anim")]
    {
        let animator = crate::anim::Animator {
            graph: "walk.atl".to_owned(),
            ..Default::default()
        };
        world.insert(bare, animator);
        let play = EntityCall::Play("Walk".to_owned());
        let said = carry_out(&mut world, bare, &play).unwrap_err().to_string();
        assert!(said.contains("graph"), "{said}");
    }
}
