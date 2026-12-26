//! Contact samples: the pairs that touch or overlap after a step, with point, normal and
//! impulse (GS-3a).

use atlas_jobs::JobSystem;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, ColliderDesc, ContactSample, PhysicsBackend, PhysicsSettings,
    Response, ResponseMatrix, Shape, TeleportVelocity,
};

use crate::common::{bits, run, tol, weightless, world};

fn cube_shape(half: Real) -> Shape {
    Shape::Box {
        half_extents: Vec3::splat(half),
    }
}

/// A static floor whose top face is y = 0; `flagged` asks for contact events.
fn floor(world: &mut dyn PhysicsBackend, flagged: bool) -> BodyId {
    let mut desc = BodyDesc::new(
        BodyKind::Static,
        Shape::Box {
            half_extents: Vec3::new(50.0, 0.5, 50.0),
        },
        Vec3::new(0.0, -0.5, 0.0),
    );
    desc.contact_events = flagged;
    world.add_body(&desc).unwrap()
}

/// A dynamic unit cube (1000 kg) at `position`; `flagged` asks for contact events.
fn cube(world: &mut dyn PhysicsBackend, position: Vec3, flagged: bool) -> BodyId {
    let mut desc = BodyDesc::new(BodyKind::Dynamic, cube_shape(0.5), position);
    desc.contact_events = flagged;
    world.add_body(&desc).unwrap()
}

/// A static sensor cube of half extent 1 at the origin.
fn zone(world: &mut dyn PhysicsBackend) -> BodyId {
    let desc = BodyDesc::with_colliders(
        BodyKind::Static,
        vec![ColliderDesc {
            sensor: true,
            ..ColliderDesc::new(cube_shape(1.0))
        }],
        Vec3::ZERO,
    );
    world.add_body(&desc).unwrap()
}

/// The samples of `ticks` steps, one list per step.
fn log(world: &mut dyn PhysicsBackend, ticks: u32) -> Vec<Vec<ContactSample>> {
    (0..ticks)
        .map(|_| {
            world.step().unwrap();
            world.contact_samples().to_vec()
        })
        .collect()
}

/// The bodies, the sensor flag and the exact bits of a sample's numbers.
type SampleBits = (u64, u64, bool, [u64; 7]);

/// The exact bits of a sample, so two runs compare bit for bit.
fn sample_bits(s: &ContactSample) -> SampleBits {
    let v = |v: Vec3| [bits(v.x), bits(v.y), bits(v.z)];
    let (p, n) = (v(s.point), v(s.normal));
    (
        s.body_a.raw(),
        s.body_b.raw(),
        s.sensor,
        [p[0], p[1], p[2], n[0], n[1], n[2], bits(s.impulse)],
    )
}

fn all_bits(log: &[Vec<ContactSample>]) -> Vec<Vec<SampleBits>> {
    log.iter()
        .map(|step| step.iter().map(sample_bits).collect())
        .collect()
}

#[test]
fn a_resting_box_gives_one_sample_with_its_weight() {
    let mut world = world();
    let ground = floor(&mut world, true);
    let body = cube(&mut world, Vec3::new(0.0, 0.5, 0.0), false);
    let steps = log(&mut world, 120);
    let mass = world.body(body).unwrap().mass;
    let weight_impulse = mass * 9.81 / 60.0;
    for (tick, step) in steps.iter().enumerate().skip(30) {
        assert_eq!(step.len(), 1, "tick {tick}: {step:?}");
        let sample = step[0];
        assert_eq!((sample.body_a, sample.body_b), (ground, body));
        assert!(!sample.sensor);
        // From the floor (lower id) up into the box.
        assert!(
            (sample.normal - Vec3::Y).length() < tol(1e-6),
            "tick {tick}: {sample:?}"
        );
        let error = (sample.impulse - weight_impulse).abs() / weight_impulse;
        assert!(
            error < 0.01,
            "tick {tick}: {sample:?}, weight {weight_impulse}"
        );
        // The point lies on the floor's top face under the box.
        assert!(sample.point.y.abs() < 0.01, "tick {tick}: {sample:?}");
        assert!(sample.point.x.abs() <= 0.5 + tol(1e-6), "{sample:?}");
        assert!(sample.point.z.abs() <= 0.5 + tol(1e-6), "{sample:?}");
    }
}

#[test]
fn a_sample_normal_points_from_a_to_b() {
    // The box made first has the lower id: the normal now points from the box down into the
    // floor.
    let mut world = world();
    let body = cube(&mut world, Vec3::new(0.0, 0.5, 0.0), true);
    let ground = floor(&mut world, false);
    let steps = log(&mut world, 60);
    let sample = steps[59][0];
    assert_eq!((sample.body_a, sample.body_b), (body, ground));
    assert!((sample.normal + Vec3::Y).length() < tol(1e-6), "{sample:?}");
    assert!(sample.impulse > 0.0, "{sample:?}");

    // A box pushed sideways against a wall: the normal is along x, from a to b.
    let mut world = weightless();
    let wall = world
        .add_body(&BodyDesc::new(
            BodyKind::Static,
            cube_shape(0.5),
            Vec3::new(2.0, 0.0, 0.0),
        ))
        .unwrap();
    let mut desc = BodyDesc::new(BodyKind::Dynamic, cube_shape(0.5), Vec3::ZERO);
    desc.contact_events = true;
    desc.linear_velocity = Vec3::new(3.0, 0.0, 0.0);
    let pushed = world.add_body(&desc).unwrap();
    let steps = log(&mut world, 40);
    let sample = steps
        .iter()
        .flatten()
        .find(|s| s.impulse > 0.0)
        .copied()
        .unwrap();
    assert_eq!((sample.body_a, sample.body_b), (wall, pushed));
    assert!(
        (sample.normal - Vec3::NEG_X).length() < tol(1e-6),
        "{sample:?}"
    );
    assert!((sample.point.x - 1.5).abs() < 0.05, "{sample:?}");
}

#[test]
fn a_sensor_overlap_gives_a_sensor_sample_with_zeros() {
    let mut world = weightless();
    let sensor = zone(&mut world);
    // Neither body asked: a sensor always reports.
    let ball = world
        .add_body(&BodyDesc::new(
            BodyKind::Dynamic,
            Shape::Sphere { radius: 0.25 },
            Vec3::new(0.5, 0.0, 0.0),
        ))
        .unwrap();
    for step in log(&mut world, 5) {
        assert_eq!(
            step,
            vec![ContactSample {
                body_a: sensor,
                body_b: ball,
                sensor: true,
                point: Vec3::ZERO,
                normal: Vec3::ZERO,
                impulse: 0.0,
            }]
        );
    }
}

#[test]
fn a_layer_pair_that_only_senses_gives_a_sensor_sample() {
    let mut response = ResponseMatrix::default();
    assert!(response.set(1, 2, Response::Sense));
    let mut world = RapierBackend::new(PhysicsSettings {
        gravity: Vec3::ZERO,
        response,
        ..PhysicsSettings::default()
    })
    .unwrap();
    let on = |layer: u32, position: Vec3| {
        BodyDesc::with_colliders(
            BodyKind::Dynamic,
            vec![ColliderDesc {
                layers: 1 << layer,
                ..ColliderDesc::new(cube_shape(0.5))
            }],
            position,
        )
    };
    let a = world.add_body(&on(1, Vec3::ZERO)).unwrap();
    let b = world.add_body(&on(2, Vec3::new(0.5, 0.0, 0.0))).unwrap();
    let steps = log(&mut world, 3);
    let sample = steps[2][0];
    assert_eq!(steps[2].len(), 1);
    assert_eq!((sample.body_a, sample.body_b, sample.sensor), (a, b, true));
    assert_eq!((sample.point, sample.normal), (Vec3::ZERO, Vec3::ZERO));
    assert_eq!(bits(sample.impulse), bits(0.0));
}

#[test]
fn bodies_that_did_not_ask_give_no_samples() {
    let mut world = world();
    floor(&mut world, false);
    for i in 0..4_u8 {
        cube(&mut world, Vec3::new(Real::from(i) * 2.0, 0.5, 0.0), false);
    }
    for _ in 0..60 {
        let report = world.step().unwrap();
        assert_eq!(report.contact_pairs, 4, "the cubes touch the floor");
        assert!(world.contact_samples().is_empty());
    }
}

#[test]
fn samples_are_sorted_by_pair_and_end_when_the_pair_parts() {
    let mut world = world();
    let ground = floor(&mut world, false);
    let boxes: Vec<BodyId> = (0..3_u8)
        .map(|i| cube(&mut world, Vec3::new(Real::from(i) * 2.0, 0.5, 0.0), i != 1))
        .collect();
    run(&mut world, 30);
    let pairs: Vec<(BodyId, BodyId)> = world
        .contact_samples()
        .iter()
        .map(|s| (s.body_a, s.body_b))
        .collect();
    assert_eq!(pairs, vec![(ground, boxes[0]), (ground, boxes[2])]);
    world
        .set_pose(
            boxes[0],
            Vec3::new(0.0, 10.0, 0.0),
            Quat::IDENTITY,
            TeleportVelocity::Clear,
        )
        .unwrap();
    world.step().unwrap();
    let pairs: Vec<(BodyId, BodyId)> = world
        .contact_samples()
        .iter()
        .map(|s| (s.body_a, s.body_b))
        .collect();
    assert_eq!(pairs, vec![(ground, boxes[2])]);
}

#[test]
fn two_flagged_bodies_give_one_sample_per_pair() {
    // Both bodies asked: the pair is counted once, with the impulse of one box's weight.
    let mut world = world();
    let ground = floor(&mut world, true);
    let body = cube(&mut world, Vec3::new(0.0, 0.5, 0.0), true);
    let steps = log(&mut world, 60);
    let step = &steps[59];
    assert_eq!(step.len(), 1, "{step:?}");
    assert_eq!((step[0].body_a, step[0].body_b), (ground, body));
    let weight_impulse = 1000.0 * 9.81 / 60.0;
    assert!((step[0].impulse - weight_impulse).abs() / weight_impulse < 0.01);
}

/// Three flagged cubes stacked and a fourth falling on them: contacts that start, rest and
/// slide.
fn stack(world: &mut dyn PhysicsBackend) {
    floor(world, true);
    for i in 0..3_u8 {
        cube(world, Vec3::new(0.0, 0.5 + Real::from(i), 0.0), true);
    }
    cube(world, Vec3::new(0.3, 5.0, 0.1), true);
}

#[test]
fn samples_are_the_same_after_a_restore() {
    let mut world = world();
    stack(&mut world);
    run(&mut world, 20);
    let saved = world.save_state().unwrap();
    let first = log(&mut world, 60);
    assert!(first.iter().all(|step| !step.is_empty()));
    world.restore_state(&saved).unwrap();
    assert!(world.contact_samples().is_empty(), "a restore empties them");
    let again = log(&mut world, 60);
    assert_eq!(all_bits(&first), all_bits(&again));
}

#[test]
fn samples_are_the_same_at_1_and_4_threads() {
    let mut world = world();
    stack(&mut world);
    let expected = all_bits(&log(&mut world, 90));
    for threads in [1, 4] {
        let jobs = JobSystem::new(threads).unwrap();
        let mut logs = vec![Vec::new(); 4];
        jobs.parallel_for_each_mut(&mut logs, |out| {
            let mut world = crate::common::world();
            stack(&mut world);
            *out = all_bits(&log(&mut world, 90));
        });
        assert!(logs.iter().all(|l| *l == expected), "{threads} threads");
    }
}

#[test]
fn a_body_with_two_colliders_gives_one_sample_with_its_whole_weight() {
    // A unit cube at x = -1 and a cube of half extent 0.25 at x = 1, bottoms level: the pair
    // touches through both, and most of the 1 125 kg rests on the big cube.
    let mut world = world();
    let ground = floor(&mut world, false);
    let mut desc = BodyDesc::with_colliders(
        BodyKind::Dynamic,
        vec![
            ColliderDesc {
                position: Vec3::new(-1.0, 0.0, 0.0),
                ..ColliderDesc::new(cube_shape(0.5))
            },
            ColliderDesc {
                position: Vec3::new(1.0, -0.25, 0.0),
                ..ColliderDesc::new(cube_shape(0.25))
            },
        ],
        Vec3::new(0.0, 0.5, 0.0),
    );
    desc.contact_events = true;
    let body = world.add_body(&desc).unwrap();
    let steps = log(&mut world, 90);
    let weight_impulse = 1125.0 * 9.81 / 60.0;
    for (tick, step) in steps.iter().enumerate().skip(45) {
        assert_eq!(step.len(), 1, "tick {tick}: {step:?}");
        let sample = step[0];
        assert_eq!((sample.body_a, sample.body_b), (ground, body));
        let error = (sample.impulse - weight_impulse).abs() / weight_impulse;
        assert!(
            error < 0.01,
            "tick {tick}: {sample:?}, weight {weight_impulse}"
        );
        // The strongest point is under the big cube.
        assert!(
            (-1.5 - tol(1e-6)..=-0.5 + tol(1e-6)).contains(&sample.point.x),
            "tick {tick}: {sample:?}"
        );
        assert!((sample.normal - Vec3::Y).length() < tol(1e-6), "{sample:?}");
    }
}

/// A flagged floor and a unit cube turned `tilt` radians about z, its lower edge 1 cm into
/// the floor and its upper edge on it, with these velocities; the samples of its first step.
fn tilted(tilt: Real, linear: Vec3, angular: Vec3) -> Vec<ContactSample> {
    let mut world = world();
    floor(&mut world, true);
    let mut desc = BodyDesc::new(
        BodyKind::Dynamic,
        cube_shape(0.5),
        Vec3::new(0.0, 0.495, 0.0),
    );
    desc.rotation = Quat::from_rotation_z(tilt);
    desc.linear_velocity = linear;
    desc.angular_velocity = angular;
    world.add_body(&desc).unwrap();
    log(&mut world, 1).remove(0)
}

#[test]
fn the_point_is_the_strongest_contact_not_the_deepest() {
    // The -x edge is the deeper one but spins up and away; the +x edge spins down into the
    // floor and takes the impulse.
    let step = tilted(0.01, Vec3::ZERO, Vec3::new(0.0, 0.0, -4.0));
    assert_eq!(step.len(), 1, "{step:?}");
    assert!(step[0].impulse > 0.0, "{step:?}");
    assert!(step[0].point.x > 0.4, "{step:?}");
}

#[test]
fn with_no_impulse_the_point_is_the_deepest() {
    // The cube leaves the floor at 3 m/s: no point pushes, and the lower edge is chosen,
    // whichever way it is turned.
    for (tilt, side) in [(0.01, -1.0), (-0.01, 1.0)] {
        let step = tilted(tilt, Vec3::new(0.0, 3.0, 0.0), Vec3::ZERO);
        assert_eq!(step.len(), 1, "{step:?}");
        assert_eq!(bits(step[0].impulse), bits(0.0), "{step:?}");
        assert!(step[0].point.x * side > 0.4, "tilt {tilt}: {step:?}");
    }
}

#[test]
fn a_pair_whose_first_collider_has_the_higher_body_turns_its_normal() {
    // A removed placeholder frees the first slots, so the cube made last takes the first
    // collider slot with a body id above the floor's.
    let mut world = world();
    let placeholder = cube(&mut world, Vec3::new(10.0, 0.5, 0.0), false);
    let ground = floor(&mut world, false);
    world.remove_body(placeholder).unwrap();
    let body = cube(&mut world, Vec3::new(0.0, 0.5, 0.0), true);
    assert!(body > ground);
    let steps = log(&mut world, 30);
    let sample = steps[29][0];
    assert_eq!((sample.body_a, sample.body_b), (ground, body));
    assert!((sample.normal - Vec3::Y).length() < tol(1e-6), "{sample:?}");
}

#[test]
fn a_sensor_made_after_the_body_still_reports() {
    let mut world = weightless();
    let ball = world
        .add_body(&BodyDesc::new(
            BodyKind::Dynamic,
            Shape::Sphere { radius: 0.25 },
            Vec3::new(0.5, 0.0, 0.0),
        ))
        .unwrap();
    let sensor = zone(&mut world);
    let step = log(&mut world, 2).remove(1);
    let pairs: Vec<(BodyId, BodyId, bool)> = step
        .iter()
        .map(|s| (s.body_a, s.body_b, s.sensor))
        .collect();
    assert_eq!(pairs, vec![(ball, sensor, true)]);
}

#[test]
fn a_near_pair_that_does_not_touch_gives_no_sample() {
    // A ball off a cube's corner and off a sensor zone's corner: their bounds overlap, their
    // shapes do not.
    let mut world = weightless();
    let mut desc = BodyDesc::new(BodyKind::Static, cube_shape(0.5), Vec3::ZERO);
    desc.contact_events = true;
    world.add_body(&desc).unwrap();
    let ball = |at: Real| {
        let mut desc = BodyDesc::new(
            BodyKind::Dynamic,
            Shape::Sphere { radius: 0.5 },
            Vec3::splat(at),
        );
        desc.contact_events = true;
        desc
    };
    world.add_body(&ball(0.9)).unwrap();
    let sensor = BodyDesc::with_colliders(
        BodyKind::Static,
        vec![ColliderDesc {
            sensor: true,
            ..ColliderDesc::new(cube_shape(1.0))
        }],
        Vec3::splat(10.0),
    );
    world.add_body(&sensor).unwrap();
    world.add_body(&ball(10.0 + 1.35)).unwrap();
    for step in log(&mut world, 5) {
        assert!(step.is_empty(), "{step:?}");
    }
}
