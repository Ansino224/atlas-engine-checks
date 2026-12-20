//! Ray casts, shape casts, overlap queries and the capability set.

use crate::common::tol;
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
