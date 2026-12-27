//! What a contact keeps from step to step.

use atlas_math::{Quat, Real, Vec3};

use super::contacts::{Contact, Contacts, Point};
use super::solid::Solid;
use super::{OwnBackend, MARGIN};
use crate::{BodyDesc, BodyKind, PhysicsBackend, PhysicsSettings, Shape};

/// A contact between slots 1 and 2 with points at these places on both bodies, this far apart.
fn contact(points: &[(Vec3, Real)]) -> Contact {
    let mut contact = Contact::new((1, 2), (true, true), Vec3::Y);
    contact.set(points.iter().map(|&(arm, separation)| Point {
        arm_a: arm,
        arm_b: arm - Vec3::Y,
        separation,
        ..Point::default()
    }));
    contact
}

#[test]
fn bodies_touch_when_they_meet_or_pushed() {
    assert!(contact(&[(Vec3::X, 0.0)]).touches());
    let mut near = contact(&[(Vec3::X, 0.01)]);
    assert!(!near.touches());
    near.points_mut()[0].most = 1.0;
    assert!(near.touches());
}

#[test]
fn only_a_contact_deeper_than_asked_becomes_one_point() {
    let points = [(Vec3::X, -0.5), (Vec3::Z, -0.25)];
    for deep in [None, Some(0.5)] {
        let mut kept = contact(&points);
        kept.gather(deep);
        assert_eq!(kept.points().len(), 2, "{deep:?}");
    }
    let mut one = contact(&points);
    one.gather(Some(0.4));
    let [point] = one.points() else {
        unreachable!("one point")
    };
    let middle = Vec3::new(0.5, 0.0, 0.5);
    assert_eq!((point.arm_a, point.arm_b), (middle, middle - Vec3::Y));
    assert!((point.separation + 0.5).abs() < 1e-12);
}

#[test]
fn a_point_is_the_one_it_was_only_within_the_margin() {
    let mut old = contact(&[(Vec3::ZERO, 0.0)]);
    old.points_mut()[0].push = 7.0;
    let push = |far: Real| {
        let mut new = contact(&[(far * Vec3::X, 0.0)]);
        new.inherit(&old);
        new.points()[0].push
    };
    let carried = [0.9 * MARGIN, MARGIN, 5.0 * MARGIN].map(|far| push(far) > 0.0);
    assert_eq!(carried, [true, false, false]);
}

#[test]
fn a_body_is_forgotten_with_its_contacts_and_no_other() {
    let pairs = [(0, 1), (1, 2), (0, 3), (2, 3)];
    let mut contacts = Contacts::<Solid>::default();
    contacts.list = pairs
        .map(|pair| Contact::new(pair, (true, true), Vec3::Y))
        .to_vec();
    contacts.forget(1);
    let left: Vec<_> = contacts.list.iter().map(|c| c.pair).collect();
    assert_eq!(left, [(0, 3), (2, 3)]);
}

#[test]
fn a_contact_that_ends_leaves_the_others_what_they_carry() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    let ball = Shape::Sphere { radius: 0.5 };
    for (kind, y) in [(BodyKind::Static, 0.0), (BodyKind::Dynamic, 1.0)] {
        let mut desc = BodyDesc::new(kind, ball.clone(), y * Vec3::Y);
        desc.rotation = Quat::IDENTITY;
        world.add_body(&desc).unwrap();
    }
    world.step().unwrap();
    let mut kept = world.contacts.list[0];
    kept.points_mut()[0].push = 7.0;
    let mut ended = kept;
    ended.names[1].collider = 0;
    ended.points_mut()[0].push = 3.0;
    assert!(ended.names < kept.names);
    world.contacts.list = vec![ended, kept];
    let solver = &world.settings.solver;
    world.contacts.read(
        &world.near,
        &world.collision,
        &world.bodies,
        &world.parts,
        solver,
        None,
    );
    let [now] = world.contacts.list.as_slice() else {
        unreachable!("one contact")
    };
    assert!((now.points()[0].push - 7.0).abs() < 1e-12);
}

#[test]
fn a_heavy_box_keeps_its_four_corner_contacts_while_it_sinks_past_the_margin() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    let cube = |half: Vec3| Shape::Box { half_extents: half };
    let half = Vec3::splat(0.5);
    let floor = BodyDesc::new(BodyKind::Static, cube(half), -0.5 * Vec3::Y);
    let light = BodyDesc::new(BodyKind::Dynamic, cube(half), 0.5 * Vec3::Y);
    let mut heavy = BodyDesc::new(BodyKind::Dynamic, cube(half), 1.5 * Vec3::Y);
    heavy.colliders[0].material.density *= 1000.0;
    for desc in [&floor, &light, &heavy] {
        world.add_body(desc).unwrap();
    }
    let mut deepest: Real = 0.0;
    for step in 0..300 {
        world.step().unwrap();
        for contact in &world.contacts.list {
            let points = contact.points();
            assert_eq!(points.len(), 4, "step {step}, {:?}", contact.pair);
            deepest = points.iter().fold(deepest, |d, p| d.min(p.separation));
        }
    }
    assert!(deepest < -MARGIN, "sank only {deepest} m");
}
