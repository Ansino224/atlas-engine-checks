//! Materials: how two colliders' friction and restitution combine at a contact (PX-1).

use atlas_jobs::JobSystem;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::{BodyDesc, BodyKind, CombineRule, Material, PhysicsBackend, Shape};

use crate::common::{bits, pyramid, run, world};

/// The rules in their order of precedence: of two colliders, the later one wins.
const RULES: [CombineRule; 4] = [
    CombineRule::Average,
    CombineRule::Min,
    CombineRule::Multiply,
    CombineRule::Max,
];

/// A material with `friction`, `restitution` and both combine rules `rule`.
fn surface(friction: Real, restitution: Real, rule: CombineRule) -> Material {
    Material {
        friction,
        restitution,
        friction_combine: rule,
        restitution_combine: rule,
        ..Material::default()
    }
}

/// Drops a 0.5 m ball from 5 m onto a static floor whose top face is y = 0; the highest centre
/// height after the first bounce.
fn apex(floor: Material, ball: Material) -> Real {
    let mut world = world();
    let mut slab = BodyDesc::new(
        BodyKind::Static,
        Shape::Box {
            half_extents: Vec3::new(50.0, 0.5, 50.0),
        },
        Vec3::new(0.0, -0.5, 0.0),
    );
    slab.colliders[0].material = floor;
    world.add_body(&slab).unwrap();
    let mut desc = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Sphere { radius: 0.5 },
        Vec3::new(0.0, 5.0, 0.0),
    );
    desc.colliders[0].material = ball;
    let ball = world.add_body(&desc).unwrap();
    let mut touched = false;
    let mut apex: Real = 0.0;
    for _ in 0..240 {
        world.step().unwrap();
        let state = world.body(ball).unwrap();
        if state.linear_velocity.y > 0.0 {
            touched = true;
        }
        if touched {
            apex = apex.max(state.position.y);
        }
    }
    apex
}

#[test]
fn max_restitution_bounces_a_dead_ball_off_a_bouncy_floor() {
    let dead = surface(0.5, 0.0, CombineRule::Average);
    // Max: 1.0, an elastic bounce back near the 5 m start (the contact loses a little).
    let bouncy = apex(surface(0.5, 1.0, CombineRule::Max), dead);
    assert!(bouncy > 4.0 && bouncy < 5.2, "max apex {bouncy}");
    // Average: 0.5, about 0.5^2 of the 4.5 m drop above the resting height.
    let averaged = apex(surface(0.5, 1.0, CombineRule::Average), dead);
    assert!(averaged > 1.2 && averaged < 2.5, "average apex {averaged}");
}

/// How far a flat box lying on a 30 degree ramp slides down in 2 s.
fn slide(ramp: Material, block: Material) -> Real {
    let mut world = world();
    let tilt = Quat::from_rotation_z(30.0_f64.to_radians() as Real);
    let normal = tilt * Vec3::Y;
    let downhill = -(tilt * Vec3::X);
    let mut slope = BodyDesc::new(
        BodyKind::Static,
        Shape::Box {
            half_extents: Vec3::new(50.0, 0.5, 5.0),
        },
        -normal * 0.5,
    );
    slope.rotation = tilt;
    slope.colliders[0].material = ramp;
    world.add_body(&slope).unwrap();
    let start = normal * 0.21;
    let mut desc = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Box {
            half_extents: Vec3::new(0.5, 0.2, 0.5),
        },
        start,
    );
    desc.rotation = tilt;
    desc.colliders[0].material = block;
    let body = world.add_body(&desc).unwrap();
    run(&mut world, 120);
    (world.body(body).unwrap().position - start).dot(downhill)
}

#[test]
fn min_friction_slides_a_box_on_a_rough_ramp() {
    let rough = surface(1.0, 0.0, CombineRule::Average);
    // Average: (1.0 + 0.2) / 2 = 0.6 > tan 30 = 0.58: it holds.
    let held = slide(rough, surface(0.2, 0.0, CombineRule::Average));
    assert!(held.abs() < 0.1, "average {held}");
    // Min: 0.2, a = g (sin 30 - 0.2 cos 30) = 3.2 m/s2: about 6.4 m in 2 s.
    let slid = slide(rough, surface(0.2, 0.0, CombineRule::Min));
    assert!(slid > 4.5 && slid < 8.0, "min {slid}");
}

#[test]
fn the_later_combine_rule_wins() {
    // The rule of a pair, both ways round: the later one in the list.
    for (i, a) in RULES.iter().enumerate() {
        for (j, b) in RULES.iter().enumerate() {
            let later = RULES[i.max(j)];
            assert_eq!(CombineRule::of(*a, *b), later, "{a:?} {b:?}");
        }
    }
    // The combined value of each rule, exact at the boundaries.
    let exact = |got: Real, want: Real| assert_eq!(bits(got), bits(want), "{got} {want}");
    let value = |rule| CombineRule::combine(0.8, rule, 0.25, rule);
    exact(value(CombineRule::Average), 0.525);
    exact(value(CombineRule::Min), 0.25);
    exact(value(CombineRule::Multiply), 0.8 * 0.25);
    exact(value(CombineRule::Max), 0.8);
    exact(
        CombineRule::combine(0.8, CombineRule::Min, 0.25, CombineRule::Multiply),
        0.8 * 0.25,
    );
    exact(
        CombineRule::combine(0.25, CombineRule::Max, 0.8, CombineRule::Average),
        0.8,
    );
    // In the backend: the floor's Max beats the ball's Min whichever collider holds it.
    let floor_max = apex(
        surface(0.5, 1.0, CombineRule::Max),
        surface(0.5, 0.0, CombineRule::Min),
    );
    let ball_max = apex(
        surface(0.5, 0.0, CombineRule::Min),
        surface(0.5, 1.0, CombineRule::Max),
    );
    assert!(floor_max > 4.0, "floor max {floor_max}");
    assert!(ball_max > 4.0, "ball max {ball_max}");
    // The ball's Min beats the floor's Average: a dead ball (Average would give 0.5).
    let min_wins = apex(
        surface(0.5, 1.0, CombineRule::Average),
        surface(0.5, 0.0, CombineRule::Min),
    );
    assert!(min_wins < 0.6, "min apex {min_wins}");
    // Friction and restitution keep separate rules: Max on friction alone bounces as Average.
    let friction_only = Material {
        restitution: 1.0,
        friction_combine: CombineRule::Max,
        ..Material::default()
    };
    let separate = apex(friction_only, Material::default());
    assert!(
        separate > 1.2 && separate < 2.5,
        "friction max apex {separate}"
    );
}

/// A pile of cubes, a ball dropped on it and a box sent sliding over the ground, each with its
/// own friction and restitution and the combine rules `rules` sets; the hash after 180 ticks.
fn mixed_scene_hash(rules: impl Fn(&mut Material)) -> u64 {
    let mut world = world();
    pyramid(&mut world, 3);
    let mut ball = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Sphere { radius: 0.4 },
        Vec3::new(0.6, 6.0, 0.1),
    );
    ball.colliders[0].material.friction = 0.2;
    ball.colliders[0].material.restitution = 0.7;
    rules(&mut ball.colliders[0].material);
    world.add_body(&ball).unwrap();
    let mut slider = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Box {
            half_extents: Vec3::new(0.5, 0.2, 0.5),
        },
        Vec3::new(-6.0, 0.21, 3.0),
    );
    slider.linear_velocity = Vec3::new(4.0, 0.0, 0.0);
    slider.colliders[0].material.friction = 0.9;
    slider.colliders[0].material.restitution = 0.2;
    rules(&mut slider.colliders[0].material);
    world.add_body(&slider).unwrap();
    run(&mut world, 180);
    world.state_hash()
}

/// The hash of [`mixed_scene_hash`] with default materials before PX-1 (f64, Rapier 0.36.1,
/// taken on main at 0323db1e). A Rapier upgrade may move it on purpose; a combine rule never.
const BEFORE_PX1: u64 = 0xfa3a_8198_5b74_a2c0; // fixed: the golden of main before PX-1

#[test]
fn default_combine_keeps_the_state_hash() {
    assert_eq!(Material::default().friction_combine, CombineRule::Average);
    assert_eq!(
        Material::default().restitution_combine,
        CombineRule::Average
    );
    let reference = mixed_scene_hash(|_| {});
    if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        assert_eq!(reference, BEFORE_PX1, "{reference:#x}");
    }
    let average = mixed_scene_hash(|m| {
        m.friction_combine = CombineRule::Average;
        m.restitution_combine = CombineRule::Average;
    });
    assert_eq!(average, reference);
    // The rules reach the simulation: another rule gives another hash.
    let max = mixed_scene_hash(|m| m.restitution_combine = CombineRule::Max);
    assert_ne!(max, reference);
    assert_ne!(
        mixed_scene_hash(|m| m.friction_combine = CombineRule::Min),
        reference
    );
    // The same hash at 1 and 4 threads, with a rule other than the default.
    for threads in [1, 4] {
        let jobs = JobSystem::new(threads).unwrap();
        let mut hashes = vec![0_u64; 4];
        jobs.parallel_for_each_mut(&mut hashes, |hash| {
            *hash = mixed_scene_hash(|m| m.restitution_combine = CombineRule::Max);
        });
        assert!(hashes.iter().all(|h| *h == max), "{threads} threads");
    }
}
