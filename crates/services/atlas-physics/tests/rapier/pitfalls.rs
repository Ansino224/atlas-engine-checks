//! Engine pitfalls on the Rapier backend (PF-1 of `engine-pitfalls.md`): tunnelling through a
//! thin wall, a tall stack that must settle and sleep, a body spawned inside the floor
//! and a box dropped flat, which must rest where they were put (PH-1).

use atlas_jobs::JobSystem;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, BodyState, PhysicsBackend, PhysicsSettings, Shape, SolverSettings,
};

use crate::common::{cube, ground, weightless, world, world_with};

/// The x of the wall's centre; the wall is 5 cm thick.
const WALL_X: Real = 9.0;
/// Half the wall's thickness.
const WALL_HALF: Real = 0.025;
/// The ball's radius (a 0.5 m ball).
const BALL_RADIUS: Real = 0.25;
/// The ball's speed toward the wall (m/s): 3.3 m per tick at 60 Hz.
const BALL_SPEED: Real = 200.0;

/// The walls of the test: a static one, and a kinematic one standing still (a door). Rapier
/// sweeps every fast body against fixed geometry by itself; only a body with `ccd` is also swept
/// against bodies that move.
const WALLS: [BodyKind; 2] = [BodyKind::Static, BodyKind::Kinematic];

/// A weightless world with a thin wall of `wall` kind across +X and a ball flying at it.
fn ball_and_wall(wall: BodyKind, ccd: bool) -> (RapierBackend, BodyId) {
    let mut world = weightless();
    world
        .add_body(&BodyDesc::new(
            wall,
            Shape::Box {
                half_extents: Vec3::new(WALL_HALF, 5.0, 5.0),
            },
            Vec3::new(WALL_X, 0.0, 0.0),
        ))
        .unwrap();
    let mut desc = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Sphere {
            radius: BALL_RADIUS,
        },
        Vec3::ZERO,
    );
    desc.linear_velocity = Vec3::new(BALL_SPEED, 0.0, 0.0);
    desc.ccd = ccd;
    let ball = world.add_body(&desc).unwrap();
    (world, ball)
}

/// One second of flight: the largest x the ball's centre reached, its last x, the final hash.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Flight {
    furthest: Real,
    last: Real,
    hash: u64,
}

fn fly(wall: BodyKind, ccd: bool) -> Flight {
    let (mut world, ball) = ball_and_wall(wall, ccd);
    let mut furthest = Real::MIN;
    for _ in 0..60 {
        world.step().unwrap();
        furthest = furthest.max(world.body(ball).unwrap().position.x);
    }
    Flight {
        furthest,
        last: world.body(ball).unwrap().position.x,
        hash: world.state_hash(),
    }
}

/// The ball never reached the wall's far face and ends in front of the wall.
fn stopped(flight: Flight) -> bool {
    flight.furthest + BALL_RADIUS < WALL_X + WALL_HALF
        && flight.last + BALL_RADIUS <= WALL_X - WALL_HALF + 0.005
}

#[test]
fn ccd_fast_ball_does_not_cross_thin_wall_at_1_to_8_threads() {
    for wall in WALLS {
        let reference = fly(wall, true);
        assert!(stopped(reference), "{wall:?} wall: {reference:?}");
        for threads in [1, 2, 4, 8] {
            let jobs = JobSystem::new(threads).unwrap();
            let mut runs = vec![
                Flight {
                    furthest: 0.0,
                    last: 0.0,
                    hash: 0
                };
                8
            ];
            jobs.parallel_for_each_mut(&mut runs, |run| *run = fly(wall, true));
            assert!(
                runs.iter().all(|r| *r == reference),
                "{wall:?} wall, {threads} threads: {runs:?}"
            );
        }
    }
}

#[test]
fn ccd_off_lets_the_same_ball_through() {
    let through = fly(BodyKind::Kinematic, false);
    assert!(
        through.last > WALL_X + WALL_HALF + BALL_RADIUS,
        "without CCD the ball tunnels through the door: {through:?}"
    );
    // Fixed geometry is swept for every fast body (Rapier 0.36's automatic tier); pinned so a
    // backend change that drops it shows here.
    let fixed = fly(BodyKind::Static, false);
    assert!(stopped(fixed), "{fixed:?}");
}

/// The number of boxes in the stack.
const STACK: u8 = 20;
/// Ticks in five seconds at 60 Hz.
const FIVE_SECONDS: u32 = 300;
/// Ticks in sixty seconds at 60 Hz.
const SIXTY_SECONDS: u32 = 3_600;

#[test]
fn stack_of_20_boxes_settles_and_sleeps() {
    let mut world = world();
    ground(&mut world);
    let spawn: Vec<Vec3> = (0..STACK)
        .map(|i| Vec3::new(0.0, 0.5 + Real::from(i), 0.0))
        .collect();
    let boxes: Vec<BodyId> = spawn.iter().map(|p| cube(&mut world, *p)).collect();
    let mut asleep_at = None;
    for tick in 1..=SIXTY_SECONDS {
        world.step().unwrap();
        let all_asleep = boxes.iter().all(|b| world.body(*b).unwrap().sleeping);
        if all_asleep && asleep_at.is_none() {
            asleep_at = Some(tick);
        }
    }
    let asleep_at = asleep_at.unwrap_or(u32::MAX);
    assert!(
        asleep_at <= FIVE_SECONDS,
        "the stack fell asleep at tick {asleep_at}, not within {FIVE_SECONDS}"
    );
    for (i, (body, start)) in boxes.iter().zip(&spawn).enumerate() {
        let state = world.body(*body).unwrap();
        assert!(state.sleeping, "box {i} woke up: {state:?}");
        let drift = (state.position - *start).length();
        assert!(
            drift < 0.01,
            "box {i} drifted {drift} m from where it was stacked: {state:?}"
        );
    }
}

#[test]
fn a_body_spawned_half_inside_the_floor_rises_gently() {
    let mut world = world();
    ground(&mut world);
    // The cube's centre on the floor's top face: half of it inside the floor.
    let body = cube(&mut world, Vec3::ZERO);
    let mut fastest: Real = 0.0;
    for _ in 0..FIVE_SECONDS {
        world.step().unwrap();
        fastest = fastest.max(world.body(body).unwrap().linear_velocity.length());
    }
    assert!(fastest < 5.0, "it was pushed out at {fastest} m/s");
    let rest = world.body(body).unwrap();
    assert!(
        (rest.position.y - 0.5).abs() < 0.02,
        "it ends on the floor, not in it: {rest:?}"
    );
    assert!(rest.linear_velocity.length() < 0.01, "{rest:?}");
}

/// How far a spawned body may come to rest from where it was put, along X and along Z (PH-1).
const SPAWN_SLIDE: Real = 0.02;
/// How far a box dropped flat may land from below where it was dropped (PH-1).
const LANDING_SLIDE: Real = 0.005;

/// Five seconds of cubes spawned on the ground.
struct Settled {
    /// Each cube's final state.
    states: Vec<BodyState>,
    /// The highest each cube's centre reached.
    highest: Vec<Real>,
    hash: u64,
}

/// Cubes spawned at `spawn` on the ground of a world with `solver`, stepped five seconds.
fn settle_with(solver: SolverSettings, spawn: &[Vec3]) -> Settled {
    let mut world = world_with(solver);
    ground(&mut world);
    let boxes: Vec<BodyId> = spawn.iter().map(|p| cube(&mut world, *p)).collect();
    let mut highest = vec![Real::MIN; boxes.len()];
    for _ in 0..FIVE_SECONDS {
        world.step().unwrap();
        for (top, body) in highest.iter_mut().zip(&boxes) {
            *top = top.max(world.body(*body).unwrap().position.y);
        }
    }
    let states = boxes.iter().map(|b| world.body(*b).unwrap()).collect();
    Settled {
        states,
        highest,
        hash: world.state_hash(),
    }
}

fn settle(spawn: &[Vec3]) -> Settled {
    settle_with(SolverSettings::default(), spawn)
}

/// A cube half inside the floor and two more standing on it.
const STACK_OF_THREE: [Vec3; 3] = [
    Vec3::ZERO,
    Vec3::new(0.0, 1.0, 0.0),
    Vec3::new(0.0, 2.0, 0.0),
];

/// The furthest a cube rested from its spawn along X or along Z.
fn slide(settled: &Settled, spawn: &[Vec3]) -> Real {
    settled
        .states
        .iter()
        .zip(spawn)
        .fold(0.0, |most, (state, start)| {
            let (dx, dz) = (state.position.x - start.x, state.position.z - start.z);
            most.max(dx.abs()).max(dz.abs())
        })
}

/// Every cube sleeps level at `height[i]`, within `slide` of its spawn along X and along Z.
fn rests_in_place(spawn: &[Vec3], heights: &[Real], slide: Real) {
    let states = settle(spawn).states;
    for (i, ((state, start), height)) in states.iter().zip(spawn).zip(heights).enumerate() {
        assert!(state.sleeping, "box {i} comes to rest: {state:?}");
        let (dx, dz) = (state.position.x - start.x, state.position.z - start.z);
        assert!(
            dx.abs() < slide && dz.abs() < slide,
            "box {i} rests {dx:+.4} m along X and {dz:+.4} m along Z from where it was put: {state:?}"
        );
        assert!(
            (state.position.y - height).abs() < 0.01,
            "box {i} rests on what is under it: {state:?}"
        );
        assert!(
            state.rotation.angle_between(Quat::IDENTITY) < 0.01,
            "box {i} rests level: {state:?}"
        );
    }
}

#[test]
fn a_body_spawned_inside_the_floor_rests_where_it_was_put() {
    // The cube's centre on the floor's top face: half of it inside the floor.
    rests_in_place(&[Vec3::ZERO], &[0.5], SPAWN_SLIDE);
}

#[test]
fn a_spawned_stack_of_three_rests_in_its_column() {
    rests_in_place(&STACK_OF_THREE, &[0.5, 1.5, 2.5], SPAWN_SLIDE);
    // The bottom cube lifts the two on it out of the floor without throwing them.
    let top = settle(&STACK_OF_THREE).highest[2];
    assert!(top < 2.55, "the top cube was thrown to {top} m");
}

#[test]
fn pushing_every_point_of_a_deep_contact_tips_the_spawned_cube() {
    // The cause of the slide, kept visible: without the one-point push the cube tips while it
    // rises and comes to rest centimetres away.
    let every_point = SolverSettings {
        deep_contact: None,
        ..SolverSettings::default()
    };
    let spawn = [Vec3::ZERO];
    let slid = slide(&settle_with(every_point, &spawn), &spawn);
    assert!(slid > SPAWN_SLIDE, "{slid}");
    assert!(slide(&settle(&spawn), &spawn) < 0.01);
}

#[test]
fn a_fast_depenetration_throws_what_stands_on_the_spawned_cube() {
    let fast = SolverSettings {
        depenetration_speed: 3.0,
        ..SolverSettings::default()
    };
    let top = settle_with(fast, &STACK_OF_THREE).highest[2];
    assert!(top > 2.7, "at Rapier's 3 m/s the top cube flies: {top}");
}

#[test]
fn a_plank_over_a_ledge_rests_level_on_every_contact_point() {
    // A shallow contact keeps every point: pushed at the middle of its contact patch alone,
    // a plank whose centre is not over that middle would tip.
    let mut world = world();
    let ledge = Shape::Box {
        half_extents: Vec3::new(5.0, 0.5, 5.0),
    };
    world
        .add_body(&BodyDesc::new(
            BodyKind::Static,
            ledge,
            Vec3::new(-5.0, -0.5, 0.0),
        ))
        .unwrap();
    // From x = -1.6 to 0.4: it touches the ledge from -1.6 to its edge at 0, the middle of
    // that patch is at -0.8 and its centre at -0.6.
    let plank = Shape::Box {
        half_extents: Vec3::new(1.0, 0.1, 0.5),
    };
    let start = Vec3::new(-0.6, 0.1, 0.0);
    let body = world
        .add_body(&BodyDesc::new(BodyKind::Dynamic, plank, start))
        .unwrap();
    for _ in 0..FIVE_SECONDS {
        world.step().unwrap();
    }
    let rest = world.body(body).unwrap();
    assert!(rest.sleeping, "{rest:?}");
    assert!(
        rest.rotation.angle_between(Quat::IDENTITY) < 0.01,
        "{rest:?}"
    );
    assert!((rest.position - start).length() < 0.01, "{rest:?}");
}

#[test]
fn depenetration_settings_are_checked() {
    let with = |depenetration_speed, deep_contact| PhysicsSettings {
        solver: SolverSettings {
            depenetration_speed,
            deep_contact,
            ..SolverSettings::default()
        },
        ..PhysicsSettings::default()
    };
    assert!(with(0.5, None).validate().is_ok());
    assert!(with(3.0, Some(0.001)).validate().is_ok());
    for bad in [
        with(0.0, Some(0.02)),
        with(-1.0, Some(0.02)),
        with(Real::NAN, Some(0.02)),
        with(Real::INFINITY, Some(0.02)),
        with(0.5, Some(0.0)),
        with(0.5, Some(-0.02)),
        with(0.5, Some(Real::NAN)),
    ] {
        let error = bad.validate().unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PHYS-0002", "{bad:?}");
    }
}

#[test]
fn a_box_dropped_flat_lands_where_it_was_dropped() {
    // Its bottom face 3.5 m above the floor, level: it lands at about 8.3 m/s.
    rests_in_place(&[Vec3::new(0.0, 4.0, 0.0)], &[0.5], LANDING_SLIDE);
}

#[test]
fn spawned_bodies_rest_the_same_at_1_and_4_threads() {
    let scenes = [
        vec![Vec3::ZERO],
        STACK_OF_THREE.to_vec(),
        vec![Vec3::new(0.0, 4.0, 0.0)],
    ];
    for spawn in &scenes {
        let reference = settle(spawn).hash;
        for threads in [1, 4] {
            let jobs = JobSystem::new(threads).unwrap();
            let mut runs = vec![0_u64; 4];
            jobs.parallel_for_each_mut(&mut runs, |run| *run = settle(spawn).hash);
            assert!(
                runs.iter().all(|hash| *hash == reference),
                "{threads} threads, {spawn:?}: {runs:?} vs {reference}"
            );
        }
    }
}
