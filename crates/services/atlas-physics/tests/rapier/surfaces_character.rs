//! One-way colliders and surfaces that move, with the character controller (PH-14).

use atlas_math::{Quat, Real, Vec3};
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, CharacterMove, CharacterState, ColliderDesc, OneWay,
    PhysicsBackend, QueryFilter, Shape,
};

use crate::common::{ground, per_precision, world};
use crate::controller::{controller, standing, DT};
use crate::surfaces::{belt, boxed, platform};

/// The top of the platform of these tests, 2 m above the floor.
const TOP: Real = 2.0;

fn shelf(world: &mut dyn PhysicsBackend, kind: BodyKind) -> BodyId {
    platform(world, kind, Vec3::new(0.0, TOP - 0.1, 0.0))
}

fn step(world: &mut dyn PhysicsBackend, state: &mut CharacterState, wanted: CharacterMove) {
    world.step().unwrap();
    controller()
        .step(world, state, wanted, DT, QueryFilter::default())
        .unwrap();
}

fn still() -> CharacterMove {
    CharacterMove::default()
}

fn jump(speed: Real) -> CharacterMove {
    CharacterMove {
        jump_speed: speed,
        ..CharacterMove::default()
    }
}

fn dropping() -> CharacterMove {
    CharacterMove {
        drop: true,
        ..CharacterMove::default()
    }
}

/// A character at rest on the floor, or on the shelf.
fn at_rest(world: &mut dyn PhysicsBackend, floor: Real) -> CharacterState {
    let mut state = CharacterState::new(Vec3::new(0.0, standing(floor), 0.0));
    for _ in 0..5 {
        step(world, &mut state, still());
    }
    assert!(state.ground.is_some(), "{state:?}");
    state
}

#[test]
fn the_character_jumps_through_a_one_way_platform() {
    // The speed moves the moment of the step in which the platform is met and passed.
    for i in 0..12u8 {
        let speed = 9.0 + 0.1 * Real::from(i);
        let mut world = world();
        ground(&mut world);
        let shelf = shelf(&mut world, BodyKind::Static);
        let mut state = at_rest(&mut world, 0.0);
        let floor = state.position.y;
        step(&mut world, &mut state, jump(speed));
        let (mut top, mut before) = (state.position.y, state.position.y);
        let mut landed = false;
        for tick in 0..240 {
            step(&mut world, &mut state, still());
            top = top.max(state.position.y);
            let moved = (state.position.y - before).abs();
            assert!(moved < 0.25, "{speed} {tick}: no jump of {moved}");
            before = state.position.y;
            landed |= state.ground.is_some();
        }
        // As high as without the platform.
        let free = floor + speed * speed / (2.0 * 9.81);
        assert!((top - free).abs() < 0.1, "{speed}: {top} {free}");
        let on = state.ground.expect("it landed");
        assert!(landed && on.body == shelf, "{speed}: {state:?}");
        let off = (state.position.y - standing(TOP)).abs();
        assert!(off < 0.002, "{speed}: {state:?}");
    }
}

#[test]
fn a_jump_too_low_falls_back_to_the_floor() {
    // The head, the middle and nearly the feet get above the platform.
    for speed in [4.0, 5.0, 6.0] {
        let mut world = world();
        ground(&mut world);
        shelf(&mut world, BodyKind::Static);
        let mut state = at_rest(&mut world, 0.0);
        step(&mut world, &mut state, jump(speed));
        for _ in 0..120 {
            step(&mut world, &mut state, still());
        }
        let off = (state.position.y - standing(0.0)).abs();
        assert!(off < 0.002, "{speed}: {state:?}");
    }
}

#[test]
fn the_character_walks_under_and_into_a_one_way_platform() {
    // One whose top is at its knees: too high for a step, so it goes through the edge.
    let mut world = world();
    ground(&mut world);
    platform(&mut world, BodyKind::Static, Vec3::new(5.0, 0.7, 0.0));
    let mut state = at_rest(&mut world, 0.0);
    let walk = CharacterMove {
        velocity: Vec3::new(4.0, 0.0, 0.0),
        ..CharacterMove::default()
    };
    for _ in 0..150 {
        step(&mut world, &mut state, walk);
        assert!(
            (state.position.y - standing(0.0)).abs() < 0.002,
            "{state:?}"
        );
    }
    assert!((state.position.x - 10.0).abs() < 0.02, "{state:?}");
}

#[test]
fn the_character_drops_through_on_purpose() {
    let mut world = world();
    let floor = ground(&mut world);
    let shelf = shelf(&mut world, BodyKind::Static);
    let mut state = at_rest(&mut world, TOP);
    assert_eq!(state.ground.unwrap().body, shelf);
    // Asked for in one tick, with a jump: it goes down, and stays gone.
    let both = CharacterMove {
        drop: true,
        ..jump(5.0)
    };
    step(&mut world, &mut state, both);
    assert!(state.ground.is_none(), "{state:?}");
    let mut before = state.position.y;
    while state.ground.is_none() {
        step(&mut world, &mut state, still());
        assert!(state.position.y <= before + 1e-6, "{state:?}");
        assert!(before > -5.0, "it found the floor");
        before = state.position.y;
    }
    assert_eq!(state.ground.unwrap().body, floor);
    assert!(
        (state.position.y - standing(0.0)).abs() < 0.002,
        "{state:?}"
    );
}

#[test]
fn a_drop_on_solid_ground_does_nothing() {
    let mut world = world();
    ground(&mut world);
    // A one-way one laid on the floor, its top level with it, is solid ground too.
    platform(&mut world, BodyKind::Static, Vec3::new(0.0, -0.1, 0.0));
    let mut state = at_rest(&mut world, 0.0);
    let start = state.position;
    for _ in 0..30 {
        step(&mut world, &mut state, dropping());
        assert!(state.ground.is_some(), "{state:?}");
        assert!((state.position - start).length() < 0.002, "{state:?}");
    }
    // And a jump asked for with it goes up.
    let both = CharacterMove {
        drop: true,
        ..jump(5.0)
    };
    step(&mut world, &mut state, both);
    assert!(state.position.y > start.y + 0.05, "{state:?}");
}

#[test]
fn a_drop_held_passes_every_one_way_platform_below() {
    let mut world = world();
    ground(&mut world);
    for height in [3.0, 6.0, 9.0] {
        platform(&mut world, BodyKind::Static, Vec3::new(0.0, height, 0.0));
    }
    let mut state = at_rest(&mut world, 9.1);
    for _ in 0..180 {
        step(&mut world, &mut state, dropping());
    }
    assert!(
        (state.position.y - standing(0.0)).abs() < 0.002,
        "{state:?}"
    );
    // Let go between two of them, it lands on the next.
    let mut state = at_rest(&mut world, 9.1);
    step(&mut world, &mut state, dropping());
    for _ in 0..180 {
        step(&mut world, &mut state, still());
    }
    assert!(
        (state.position.y - standing(6.1)).abs() < 0.002,
        "{state:?}"
    );
}

#[test]
fn the_character_rides_a_one_way_platform_that_moves() {
    for velocity in [
        Vec3::new(0.0, 2.0, 0.0),
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(1.0, 1.0, -1.0),
    ] {
        let mut world = world();
        let start = Vec3::new(0.0, TOP - 0.1, 0.0);
        let shelf = shelf(&mut world, BodyKind::Kinematic);
        let mut state = at_rest(&mut world, TOP);
        for tick in 1..=180u8 {
            let target = start + velocity * DT * Real::from(tick);
            world
                .set_kinematic_target(shelf, target, Quat::IDENTITY)
                .unwrap();
            step(&mut world, &mut state, still());
            let on = state.position - (target + Vec3::new(0.0, standing(0.1), 0.0));
            assert!(on.length() < 0.02, "{velocity:?} {tick}: {on:?}");
            assert!(state.ground.is_some(), "{velocity:?} {tick}");
        }
    }
}

#[test]
fn a_one_way_platform_that_rises_from_below_takes_the_character() {
    for speed in [0.5, 2.0, 5.0] {
        let mut world = world();
        ground(&mut world);
        let low = Vec3::new(0.0, -1.0, 0.0);
        let lift = platform(&mut world, BodyKind::Kinematic, low);
        let mut state = at_rest(&mut world, 0.0);
        let ticks = (3.0 / (speed * DT)) as u16;
        for tick in 1..=ticks {
            let target = low + Vec3::Y * (speed * DT * Real::from(tick));
            world
                .set_kinematic_target(lift, target, Quat::IDENTITY)
                .unwrap();
            step(&mut world, &mut state, still());
        }
        let top = world.body(lift).unwrap().position.y + 0.1;
        let off = (state.position.y - standing(top)).abs();
        assert!(off < 0.02, "{speed}: {state:?} on {top}");
        assert_eq!(state.ground.unwrap().body, lift, "{speed}");
    }
}

#[test]
fn a_one_way_wall_holds_the_character_from_its_side() {
    // Turned a quarter: its up is +x, so it can be passed towards +x only.
    for (from, passes) in [(-2.0, true), (2.0, false)] {
        let mut world = world();
        ground(&mut world);
        let collider = ColliderDesc {
            one_way: Some(OneWay::default()),
            ..boxed(Vec3::new(3.0, 0.1, 3.0))
        };
        let at = Vec3::new(0.0, 1.0, 0.0);
        let mut gate = BodyDesc::with_colliders(BodyKind::Static, vec![collider], at);
        gate.rotation = Quat::from_rotation_z(-std::f64::consts::FRAC_PI_2 as Real);
        world.add_body(&gate).unwrap();
        let mut state = CharacterState::new(Vec3::new(from, standing(0.0), 0.0));
        let walk = CharacterMove {
            velocity: Vec3::new(-2.0 * from, 0.0, 0.0),
            ..CharacterMove::default()
        };
        for _ in 0..60 {
            step(&mut world, &mut state, walk);
        }
        let x = state.position.x;
        if passes {
            // Once through, it is given its skin (2 cm) at once.
            assert!((x - 2.0).abs() < 0.03, "{state:?}");
        } else {
            assert!(x > 0.3 && x < 0.6, "{state:?}");
        }
    }
}

#[test]
fn a_conveyor_carries_the_character() {
    for degrees in [0.0, 15.0, -15.0] {
        let mut world = world();
        let lean = Quat::from_rotation_z((degrees as Real).to_radians());
        belt(&mut world, Vec3::new(2.0, 0.0, 0.0), lean);
        let mut state = CharacterState::new(Vec3::new(0.0, standing(0.1), 0.0));
        for _ in 0..30 {
            step(&mut world, &mut state, still());
        }
        let start = state.position;
        for _ in 0..60 {
            step(&mut world, &mut state, still());
            assert!(state.ground.is_some(), "{degrees}: {state:?}");
        }
        let moved = state.position - start;
        let off = (moved - lean * Vec3::new(2.0, 0.0, 0.0)).length();
        assert!(off < per_precision(0.005, 0.02), "{degrees}: {moved:?}");
        // Walking against it at its speed holds the place.
        let start = state.position;
        let against = CharacterMove {
            velocity: lean * Vec3::new(-2.0, 0.0, 0.0),
            ..CharacterMove::default()
        };
        for _ in 0..60 {
            step(&mut world, &mut state, against);
        }
        let moved = (state.position - start).length();
        assert!(moved < 0.15, "{degrees}: {moved}");
    }
}

#[test]
fn a_conveyor_does_not_push_the_character_through_a_wall() {
    let mut world = world();
    belt(&mut world, Vec3::new(3.0, 0.0, 0.0), Quat::IDENTITY);
    let half = Vec3::new(0.1, 2.0, 2.0);
    let shape = Shape::Box { half_extents: half };
    let wall = BodyDesc::new(BodyKind::Static, shape, Vec3::new(1.5, 2.0, 0.0));
    world.add_body(&wall).unwrap();
    let mut state = at_rest(&mut world, 0.0);
    for _ in 0..120 {
        step(&mut world, &mut state, still());
    }
    assert!(state.position.x < 1.4, "{state:?}");
    assert!(state.position.x > 0.9, "{state:?}");
    assert!(
        (state.position.y - standing(0.0)).abs() < 0.002,
        "{state:?}"
    );
}
