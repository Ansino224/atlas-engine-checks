//! Character depenetration (EP-4): a character that starts a step inside geometry (spawned or
//! teleported into it, or a body moved onto it) is moved out along the shortest way, at most
//! `depenetration_speed * dt` per step, never down into the floor it stands on, through the
//! trait's queries only; the same at every thread count and after a restore.

use crate::common::tol;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, CharacterController, CharacterState, PhysicsBackend, QueryFilter,
    Shape, TeleportVelocity,
};

use crate::common::{bits, ground, world};
use crate::controller::{controller, standing, walk, DT};

/// The default `CharacterSettings::depenetration_speed` (m/s): twice a 2.5 m/s walk.
const OUT_SPEED: Real = 5.0;

/// The farthest one step moves a character out of geometry.
fn per_step() -> Real {
    OUT_SPEED * DT + tol(1e-9)
}

/// The bodies the character's capsule overlaps where it stands.
fn inside(
    world: &dyn PhysicsBackend,
    c: &CharacterController,
    state: &CharacterState,
) -> Vec<BodyId> {
    world
        .overlap(
            &c.shape(),
            state.position,
            c.rotation(),
            QueryFilter::default(),
        )
        .unwrap()
}

fn solid_box(world: &mut dyn PhysicsBackend, kind: BodyKind, center: Vec3, half: Vec3) -> BodyId {
    world
        .add_body(&BodyDesc::new(
            kind,
            Shape::Box { half_extents: half },
            center,
        ))
        .unwrap()
}

/// Walks with no wanted motion for `ticks` ticks and gives each tick's place.
fn stand(
    world: &mut dyn PhysicsBackend,
    c: &CharacterController,
    state: &mut CharacterState,
    ticks: u32,
) -> Vec<Vec3> {
    (0..ticks)
        .map(|_| {
            walk(world, c, state, Vec3::ZERO, 1);
            state.position
        })
        .collect()
}

/// The largest move across `up` (y) between two places in a row, starting at `start`.
fn largest_across(start: Vec3, places: &[Vec3]) -> Real {
    let mut last = start;
    let mut most: Real = 0.0;
    for &p in places {
        let d = p - last;
        most = most.max(Vec3::new(d.x, 0.0, d.z).length());
        last = p;
    }
    most
}

#[test]
fn a_cast_starting_inside_a_body_hits_it_at_zero_with_the_way_out() {
    let mut world = world();
    let block = solid_box(&mut world, BodyKind::Static, Vec3::ZERO, Vec3::splat(0.5));
    world.step().unwrap();
    let c = controller();
    // The capsule's axis is 0.2 m inside the +x face: the shortest way out is +x.
    let hit = world
        .cast_shape(
            &c.shape(),
            Vec3::new(0.3, 0.0, 0.0),
            c.rotation(),
            Vec3::Y,
            0.1,
            QueryFilter::default(),
        )
        .unwrap()
        .expect("a cast that starts inside a body hits it");
    assert_eq!(hit.body, block);
    assert!(hit.distance < tol(1e-9), "{hit:?}");
    assert!((hit.normal - Vec3::X).length() < tol(1e-6), "{hit:?}");
    // Its bottom 0.2 m inside the top face: swept down (not out), the way out is up.
    let hit = world
        .cast_shape(
            &c.shape(),
            Vec3::new(0.0, 1.2, 0.0),
            c.rotation(),
            -Vec3::Y,
            0.1,
            QueryFilter::default(),
        )
        .unwrap()
        .expect("a cast that starts inside a body hits it");
    assert_eq!(hit.body, block);
    assert!(hit.distance < tol(1e-9), "{hit:?}");
    assert!((hit.normal - Vec3::Y).length() < tol(1e-6), "{hit:?}");
}

#[test]
fn a_character_spawned_inside_a_box_is_pushed_out() {
    let mut world = world();
    ground(&mut world);
    let block = solid_box(
        &mut world,
        BodyKind::Static,
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::splat(0.5),
    );
    let c = controller();
    let start = Vec3::new(0.3, standing(0.0), 0.0);
    let mut state = CharacterState::new(start);
    let places = stand(&mut world, &c, &mut state, 10);
    assert!(inside(&world, &c, &state).is_empty(), "{state:?}");
    let radius = c.settings().radius;
    let skin = c.settings().skin;
    // Beside it with the skin kept, to the bisection's precision.
    assert!(
        (state.position.x - (0.5 + radius + skin)).abs() < 1e-3,
        "beside the box, a skin away: {state:?}"
    );
    assert!(
        (c.settings().depenetration_speed - OUT_SPEED).abs() < tol(1e-12),
        "the default speed the tests assume"
    );
    assert!(state.grounded(), "{state:?}");
    assert!((state.position.y - standing(0.0)).abs() < 0.01, "{state:?}");
    assert!(largest_across(start, &places) <= per_step(), "{places:?}");
    assert!(state.ground.is_some_and(|g| g.body != block), "{state:?}");
}

#[test]
fn a_box_pushed_into_the_character_does_not_trap_it() {
    let mut world = world();
    ground(&mut world);
    let half = Vec3::new(0.5, 1.0, 1.0);
    let pusher = solid_box(
        &mut world,
        BodyKind::Kinematic,
        Vec3::new(-1.0, 1.0, 0.0),
        half,
    );
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    stand(&mut world, &c, &mut state, 5);
    // The wall slides +x at 2 m/s for one second, through where the character stands.
    for tick in 1..=60_u8 {
        let x = -1.0 + 2.0 * Real::from(tick) / 60.0;
        world
            .set_kinematic_target(pusher, Vec3::new(x, 1.0, 0.0), Quat::IDENTITY)
            .unwrap();
        walk(&mut world, &c, &mut state, Vec3::ZERO, 1);
        let wall = world.body(pusher).unwrap().position.x;
        assert!(
            inside(&world, &c, &state).is_empty(),
            "tick {tick}: {state:?}"
        );
        assert!(
            state.position.x >= wall + half.x + c.settings().radius - tol(1e-6),
            "tick {tick}: in front of the wall: {state:?}"
        );
        assert!(
            (state.position.y - standing(0.0)).abs() < 0.01,
            "tick {tick}: on the floor: {state:?}"
        );
    }
    assert!(state.position.x > 1.4, "carried along: {state:?}");
}

#[test]
fn a_character_teleported_into_a_wall_is_moved_out_without_a_jump() {
    let mut world = world();
    ground(&mut world);
    // A thick wall: its -x face is at x = 1.
    solid_box(
        &mut world,
        BodyKind::Static,
        Vec3::new(2.0, 1.5, 0.0),
        Vec3::new(1.0, 1.5, 4.0),
    );
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    stand(&mut world, &c, &mut state, 5);
    assert!(state.grounded());
    // Teleported with its axis 0.1 m inside the face: 0.4 m deep.
    let start = Vec3::new(1.1, standing(0.0), 0.0);
    state.position = start;
    let places = stand(&mut world, &c, &mut state, 12);
    assert!(inside(&world, &c, &state).is_empty(), "{state:?}");
    let radius = c.settings().radius;
    assert!(
        state.position.x <= 1.0 - radius && state.position.x > 1.0 - radius - 0.05,
        "out of the near face: {state:?}"
    );
    assert!(largest_across(start, &places) <= per_step(), "{places:?}");
    assert!(
        places.iter().all(|p| (p.y - standing(0.0)).abs() < 0.01),
        "no jump: {places:?}"
    );
}

#[test]
fn a_box_moved_onto_the_character_does_not_bury_it() {
    let mut world = world();
    ground(&mut world);
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    stand(&mut world, &c, &mut state, 5);
    let crate_box = solid_box(
        &mut world,
        BodyKind::Dynamic,
        Vec3::new(5.0, 0.5, 0.0),
        Vec3::splat(0.4),
    );
    walk(&mut world, &c, &mut state, Vec3::ZERO, 1);
    // Put on the character's head, a little to the side.
    world
        .set_pose(
            crate_box,
            Vec3::new(0.2, 1.7, 0.0),
            Quat::IDENTITY,
            TeleportVelocity::Clear,
        )
        .unwrap();
    let places = stand(&mut world, &c, &mut state, 90);
    assert!(
        places.iter().all(|p| p.y > standing(0.0) - 0.01),
        "never pushed into the floor: {places:?}"
    );
    assert!(state.grounded(), "{state:?}");
    assert!(inside(&world, &c, &state).is_empty(), "{state:?}");
    assert!(
        largest_across(Vec3::new(0.0, 0.0, 0.0), &places) <= per_step(),
        "{places:?}"
    );
}

#[test]
#[cfg_attr(
    feature = "rapier-f32",
    ignore = "L-physics-17: in f32 Rapier's cast from 0.3 m inside the floor finds no way out"
)]
fn a_character_spawned_half_inside_the_floor_stands_on_it() {
    let mut world = world();
    ground(&mut world);
    let c = controller();
    let start = Vec3::new(0.0, standing(0.0) - 0.3, 0.0);
    let mut state = CharacterState::new(start);
    let places = stand(&mut world, &c, &mut state, 15);
    assert!(
        places.iter().all(|p| p.y >= start.y - tol(1e-6)),
        "{places:?}"
    );
    assert!(state.grounded(), "{state:?}");
    assert!((state.position.y - standing(0.0)).abs() < 0.01, "{state:?}");
    assert!(inside(&world, &c, &state).is_empty(), "{state:?}");
}

#[test]
fn a_slab_put_on_a_standing_character_never_pushes_it_into_the_floor() {
    let mut world = world();
    ground(&mut world);
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    stand(&mut world, &c, &mut state, 5);
    assert!(state.grounded());
    // A wide slab whose bottom is 0.1 m below the top of the head: the way out is down.
    let top = standing(0.0) + c.settings().half_height + c.settings().radius;
    solid_box(
        &mut world,
        BodyKind::Static,
        Vec3::new(0.0, top - 0.1 + 0.1, 0.0),
        Vec3::new(2.0, 0.1, 2.0),
    );
    let places = stand(&mut world, &c, &mut state, 20);
    assert!(
        places.iter().all(|p| p.y >= standing(0.0) - tol(1e-6)),
        "never down: {places:?}"
    );
    assert!(state.grounded(), "{state:?}");
}

#[test]
fn a_character_in_a_corner_is_moved_out_of_both_walls_in_one_step() {
    let mut world = world();
    ground(&mut world);
    let c = controller();
    let radius = c.settings().radius;
    // Two walls, each 1 cm into the capsule, one across x and one across z.
    let half = Vec3::new(0.5, 1.0, 0.5);
    solid_box(
        &mut world,
        BodyKind::Static,
        Vec3::new(radius - 0.01 + 0.5, 1.0, 0.0),
        half,
    );
    solid_box(
        &mut world,
        BodyKind::Static,
        Vec3::new(-1.0, 1.0, radius - 0.01 + 0.5),
        Vec3::new(2.0, 1.0, 0.5),
    );
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    stand(&mut world, &c, &mut state, 1);
    assert!(inside(&world, &c, &state).is_empty(), "{state:?}");
    assert!(
        state.position.x < -0.01 && state.position.z < -0.01,
        "{state:?}"
    );
}

#[test]
fn a_character_outside_geometry_is_not_moved() {
    let mut world = world();
    ground(&mut world);
    // A wall 1 cm beyond the skin.
    let radius = 0.3;
    solid_box(
        &mut world,
        BodyKind::Static,
        Vec3::new(radius + 0.03 + 0.5, 1.0, 0.0),
        Vec3::new(0.5, 1.0, 1.0),
    );
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    let places = stand(&mut world, &c, &mut state, 10);
    assert!(
        places.iter().all(|p| p.x == 0.0 && p.z == 0.0),
        "{places:?}"
    );
}

/// A kinematic wall sliding into a character for `ticks` ticks: the world's hash and the
/// character's place, bit for bit.
fn depenetration_run(ticks: u8) -> (u64, [u64; 3]) {
    let mut world = world();
    ground(&mut world);
    let pusher = solid_box(
        &mut world,
        BodyKind::Kinematic,
        Vec3::new(-0.9, 1.0, 0.1),
        Vec3::new(0.5, 1.0, 1.0),
    );
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0) - 0.1, 0.0));
    for tick in 1..=ticks {
        let x = -0.9 + 1.5 * Real::from(tick) / 60.0;
        world
            .set_kinematic_target(pusher, Vec3::new(x, 1.0, 0.1), Quat::from_rotation_y(0.3))
            .unwrap();
        walk(&mut world, &c, &mut state, Vec3::ZERO, 1);
    }
    (world.state_hash(), state.position.to_array().map(bits))
}

#[test]
fn depenetration_is_the_same_at_1_and_4_threads() {
    let reference = depenetration_run(60);
    for threads in [1, 4] {
        let jobs = atlas_jobs::JobSystem::new(threads).unwrap();
        let mut runs = vec![(0_u64, [0_u64; 3]); 8];
        jobs.parallel_for_each_mut(&mut runs, |run| *run = depenetration_run(60));
        assert!(
            runs.iter().all(|run| *run == reference),
            "{threads} threads: {runs:?} vs {reference:?}"
        );
    }
}

#[test]
fn depenetration_replays_the_same_after_a_restore() {
    let mut world = world();
    ground(&mut world);
    let block = solid_box(
        &mut world,
        BodyKind::Static,
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::splat(0.5),
    );
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(-1.5, standing(0.0), 0.0));
    stand(&mut world, &c, &mut state, 3);
    assert!(inside(&world, &c, &state).is_empty());
    // Teleported into the box: the replay starts inside it.
    state.position = Vec3::new(-0.25, standing(0.0), 0.1);
    let saved = (world.save_state().unwrap(), state);
    let first = stand(&mut world, &c, &mut state, 20);
    let end = (world.state_hash(), state);
    world.restore_state(&saved.0).unwrap();
    let mut again = saved.1;
    let second = stand(&mut world, &c, &mut again, 20);
    assert_ne!(first[0], saved.1.position, "the first tick moved it out");
    assert_eq!(first, second);
    assert_eq!((world.state_hash(), again), end);
    assert!(inside(&world, &c, &again).is_empty());
    assert!(world.body(block).is_ok());
}
