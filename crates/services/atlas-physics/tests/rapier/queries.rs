//! Ray casts, shape casts, overlap queries and the capability set.

use crate::common::{per_precision, real, tol};
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, Capabilities, ColliderDesc, JointDesc, JointKind, PhysicsBackend,
    QueryFilter, Shape,
};

use crate::common::{run, weightless};

fn wall_of_boxes(world: &mut dyn PhysicsBackend) -> Vec<BodyId> {
    [5.0, 10.0, 15.0]
        .into_iter()
        .map(|x| {
            world
                .add_body(&BodyDesc::new(
                    BodyKind::Static,
                    Shape::Box {
                        half_extents: Vec3::splat(0.5),
                    },
                    Vec3::new(x, 0.0, 0.0),
                ))
                .unwrap()
        })
        .collect()
}

#[test]
fn ray_cast_hits_nearest() {
    let mut world = weightless();
    let boxes = wall_of_boxes(&mut world);
    run(&mut world, 1);
    let hit = world
        .cast_ray(Vec3::ZERO, Vec3::X, 100.0, QueryFilter::default())
        .unwrap()
        .unwrap();
    assert_eq!(hit.body, boxes[0]);
    assert!((hit.distance - 4.5).abs() < tol(1e-9), "{hit:?}");
    assert!((hit.point - Vec3::new(4.5, 0.0, 0.0)).length() < tol(1e-9));
    assert!((hit.normal - Vec3::new(-1.0, 0.0, 0.0)).length() < tol(1e-9));
    // The direction need not be a unit vector; the distance is in metres all the same.
    let long = world
        .cast_ray(Vec3::ZERO, Vec3::X * 4.0, 100.0, QueryFilter::default())
        .unwrap()
        .unwrap();
    assert!((long.distance - 4.5).abs() < tol(1e-9));
    let past_first = QueryFilter {
        exclude: Some(boxes[0]),
        ..QueryFilter::default()
    };
    let second = world
        .cast_ray(Vec3::ZERO, Vec3::X, 100.0, past_first)
        .unwrap()
        .unwrap();
    assert_eq!(second.body, boxes[1]);
    assert!((second.distance - 9.5).abs() < tol(1e-9));
    assert!(world
        .cast_ray(Vec3::ZERO, Vec3::X, 4.0, QueryFilter::default())
        .unwrap()
        .is_none());
    assert!(world
        .cast_ray(Vec3::ZERO, Vec3::ZERO, 4.0, QueryFilter::default())
        .is_err());
}

#[test]
fn shape_cast_stops_at_first_contact() {
    let mut world = weightless();
    let boxes = wall_of_boxes(&mut world);
    run(&mut world, 1);
    let ball = Shape::Sphere { radius: 0.5 };
    let hit = world
        .cast_shape(
            &ball,
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::X,
            100.0,
            QueryFilter::default(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(hit.body, boxes[0]);
    assert!((hit.distance - 4.0).abs() < tol(1e-6), "{hit:?}");
    assert!((hit.normal - Vec3::new(-1.0, 0.0, 0.0)).length() < tol(1e-6));
    assert!((hit.point.x - 4.5).abs() < tol(1e-6));
    assert!(world
        .cast_shape(
            &ball,
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::X,
            3.0,
            QueryFilter::default(),
        )
        .unwrap()
        .is_none());
}

#[test]
fn overlap_query_finds_bodies() {
    let mut world = weightless();
    let bodies: Vec<BodyId> = [0.0, 2.0, 4.0]
        .into_iter()
        .map(|x| {
            world
                .add_body(&BodyDesc::new(
                    BodyKind::Static,
                    Shape::Sphere { radius: 0.5 },
                    Vec3::new(x, 0.0, 0.0),
                ))
                .unwrap()
        })
        .collect();
    run(&mut world, 1);
    let probe = Shape::Box {
        half_extents: Vec3::new(1.5, 1.0, 1.0),
    };
    let found = world
        .overlap(
            &probe,
            Vec3::new(1.0, 0.0, 0.0),
            Quat::IDENTITY,
            QueryFilter::default(),
        )
        .unwrap();
    assert_eq!(found, vec![bodies[0], bodies[1]]);
    let without_first = world
        .overlap(
            &probe,
            Vec3::new(1.0, 0.0, 0.0),
            Quat::IDENTITY,
            QueryFilter {
                exclude: Some(bodies[0]),
                ..QueryFilter::default()
            },
        )
        .unwrap();
    assert_eq!(without_first, vec![bodies[1]]);
    let nothing = world
        .overlap(
            &probe,
            Vec3::new(1.0, 10.0, 0.0),
            Quat::IDENTITY,
            QueryFilter::default(),
        )
        .unwrap();
    assert!(nothing.is_empty());
}

#[test]
fn capability_set_reports_rapier_features() {
    let mut world = weightless();
    assert_eq!(world.name(), "rapier");
    assert_eq!(
        world.capabilities(),
        Capabilities {
            multibody: true,
            ccd: true,
            snapshot: true,
        }
    );
    // Each capability works: a multibody joint, a CCD body, a saved state.
    let a = world
        .add_body(&BodyDesc::new(
            BodyKind::Static,
            Shape::Sphere { radius: 0.1 },
            Vec3::ZERO,
        ))
        .unwrap();
    let mut fast = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Sphere { radius: 0.1 },
        Vec3::new(1.0, 0.0, 0.0),
    );
    fast.ccd = true;
    let b = world.add_body(&fast).unwrap();
    world
        .add_joint(&JointDesc {
            body_a: a,
            body_b: b,
            anchor_a: Vec3::ZERO,
            anchor_b: Vec3::new(-1.0, 0.0, 0.0),
            rotation: Quat::IDENTITY,
            contacts: true,
            kind: JointKind::Spherical,
            multibody: true,
        })
        .unwrap();
    run(&mut world, 2);
    let state = world.save_state().unwrap();
    assert_eq!(state.backend(), "rapier");
    assert_eq!(state.tick(), 2);
}

#[test]
fn queries_respect_layers_and_skip_sensors_when_asked() {
    let mut world = weightless();
    // A solid box on layer 0 at x = 5, a sensor at 10 and a solid box on layer 1 at 15.
    let place = |x: Real, collider: ColliderDesc| {
        BodyDesc::with_colliders(BodyKind::Static, vec![collider], Vec3::new(x, 0.0, 0.0))
    };
    let unit = || {
        ColliderDesc::new(Shape::Box {
            half_extents: Vec3::splat(0.5),
        })
    };
    let near = world.add_body(&place(5.0, unit())).unwrap();
    let sensor = ColliderDesc {
        sensor: true,
        ..unit()
    };
    let zone = world.add_body(&place(10.0, sensor)).unwrap();
    let on_one = ColliderDesc {
        layers: 0b10,
        ..unit()
    };
    let far = world.add_body(&place(15.0, on_one)).unwrap();
    run(&mut world, 1);
    let ray = |filter: QueryFilter| {
        world
            .cast_ray(Vec3::ZERO, Vec3::X, 100.0, filter)
            .unwrap()
            .map(|hit| hit.body)
    };
    let past_near = QueryFilter {
        exclude: Some(near),
        ..QueryFilter::default()
    };
    // Sensors are skipped unless the filter asks for them.
    assert_eq!(ray(QueryFilter::default()), Some(near));
    assert_eq!(ray(past_near), Some(far));
    let with_sensors = QueryFilter {
        sensors: true,
        ..past_near
    };
    assert_eq!(ray(with_sensors), Some(zone));
    // Only the layers of the mask count.
    let layer_one = QueryFilter {
        mask: 0b10,
        sensors: true,
        ..QueryFilter::default()
    };
    assert_eq!(ray(layer_one), Some(far));
    let no_layer = QueryFilter {
        mask: 0,
        ..QueryFilter::default()
    };
    assert_eq!(ray(no_layer), None);
    // The same rules for overlaps and shape casts.
    let probe = Shape::Box {
        half_extents: Vec3::new(10.0, 1.0, 1.0),
    };
    let overlap = |filter: QueryFilter| {
        world
            .overlap(&probe, Vec3::new(10.0, 0.0, 0.0), Quat::IDENTITY, filter)
            .unwrap()
    };
    assert_eq!(overlap(QueryFilter::default()), vec![near, far]);
    let everything = QueryFilter {
        sensors: true,
        ..QueryFilter::default()
    };
    assert_eq!(overlap(everything), vec![near, zone, far]);
    assert_eq!(overlap(layer_one), vec![far]);
    let ball = Shape::Sphere { radius: 0.1 };
    let sweep = |filter: QueryFilter| {
        world
            .cast_shape(&ball, Vec3::ZERO, Quat::IDENTITY, Vec3::X, 100.0, filter)
            .unwrap()
            .map(|hit| hit.body)
    };
    assert_eq!(sweep(past_near), Some(far));
    assert_eq!(sweep(with_sensors), Some(zone));
    assert_eq!(sweep(layer_one), Some(far));
}

/// Products of three lengths of a shape query overflow past this: the solver under the backend
/// then answered with numbers that are not finite, or panicked.
#[test]
fn a_query_past_the_number_range_is_refused_and_a_big_one_is_finite() {
    let mut world = weightless();
    wall_of_boxes(&mut world);
    let far = per_precision(1e300, 1e37);
    for at in [
        Vec3::new(far, 0.0, 0.0),
        Vec3::new(0.0, per_precision(1e100, 1e15), 0.0),
    ] {
        let cube = Shape::Box {
            half_extents: Vec3::splat(0.5),
        };
        world
            .add_body(&BodyDesc::new(BodyKind::Static, cube, at))
            .unwrap();
    }
    run(&mut world, 1);
    let all = QueryFilter::default;
    let refused = |error: atlas_core::AtlasError| {
        assert_eq!(error.code().to_string(), "ATL-PHYS-0002");
    };
    let ball = |radius| Shape::Sphere { radius };
    let far = per_precision(1e200, 1e30);
    for (probe, at) in [
        (ball(far), Vec3::ZERO),
        (ball(1.0), Vec3::new(0.0, far, 0.0)),
    ] {
        let cast = world.cast_shape(&probe, at, Quat::IDENTITY, Vec3::X, 9.0, all());
        refused(cast.unwrap_err());
        refused(
            world
                .overlap(&probe, at, Quat::IDENTITY, all())
                .unwrap_err(),
        );
    }
    refused(
        world
            .cast_ray(Vec3::X * far, Vec3::X, 9.0, all())
            .unwrap_err(),
    );
    refused(
        world
            .cast_ray(Vec3::ZERO, Vec3::X * far, 9.0, all())
            .unwrap_err(),
    );
    // Up to the limit, with any distance, every answer is finite.
    let big = per_precision(1e50, 1e8);
    for size in [0.01, 1.0, big * 0.01, big * 0.5] {
        for at in [0.0, 1.0, 12.3, -7.0, big * 0.1, -big] {
            for at in [Vec3::new(at, 0.0, 0.0), Vec3::new(0.0, at, at * 0.5)] {
                for probe in [
                    ball(size),
                    Shape::Capsule {
                        half_height: size,
                        radius: size * 0.5,
                    },
                    Shape::Box {
                        half_extents: Vec3::new(size, size * 0.3, size),
                    },
                ] {
                    for way in [Vec3::X, Vec3::Y, Vec3::new(-0.3, 0.2, 0.9)] {
                        let hit = world
                            .cast_shape(&probe, at, Quat::IDENTITY, way, Real::MAX, all())
                            .unwrap();
                        assert!(
                            hit.is_none_or(|h| h.distance.is_finite()
                                && h.point.is_finite()
                                && h.normal.is_finite()),
                            "{probe:?} at {at:?} along {way:?}: {hit:?}"
                        );
                        world.cast_ray(at, way, Real::MAX, all()).unwrap();
                    }
                    world.overlap(&probe, at, Quat::IDENTITY, all()).unwrap();
                }
            }
        }
    }
}

/// A backend may find a new body only after the step that follows it; `refresh_queries` finds it
/// at once (a loaded save answers its first tick as the run that saved it), and the step after
/// it is the same.
#[test]
fn a_refresh_lets_the_queries_see_the_bodies_added_since_the_step() {
    let mut world = weightless();
    let old = wall_of_boxes(&mut world);
    run(&mut world, 1);
    // A body that takes the place of a removed one, far from it.
    world.remove_body(old[0]).unwrap();
    let ball = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Sphere { radius: 0.5 },
        Vec3::new(0.0, 8.0, 0.0),
    );
    let new = world.add_body(&ball).unwrap();
    world.refresh_queries();
    let up = |world: &dyn PhysicsBackend| {
        world
            .cast_ray(Vec3::ZERO, Vec3::Y, 100.0, QueryFilter::default())
            .unwrap()
            .map(|hit| hit.body)
    };
    assert_eq!(up(&world), Some(new));
    let first = world
        .cast_ray(Vec3::ZERO, Vec3::X, 100.0, QueryFilter::default())
        .unwrap()
        .unwrap();
    assert_eq!(first.body, old[1], "the removed body is not found");
    run(&mut world, 1);
    assert_eq!(up(&world), Some(new));

    // Two worlds alike, one refreshed before its first step, go on the same.
    let mut hashes = Vec::new();
    for refresh in [false, true] {
        let mut world = crate::common::world();
        crate::common::ground(&mut world);
        for i in 0..4 {
            let cube = Shape::Box {
                half_extents: Vec3::splat(0.5),
            };
            let at = Vec3::new(0.1 * real(i), 0.5 + real(i), 0.0);
            world
                .add_body(&BodyDesc::new(BodyKind::Dynamic, cube, at))
                .unwrap();
        }
        if refresh {
            world.refresh_queries();
        }
        run(&mut world, 120);
        hashes.push(world.state_hash());
    }
    assert_eq!(hashes[0], hashes[1]);
}
