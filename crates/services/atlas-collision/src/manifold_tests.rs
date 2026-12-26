//! The points of a contact, against pairs whose points are known.

use atlas_math::{Quat, Real, Vec3};
use proptest::array::{uniform3, uniform4};
use proptest::prelude::*;

use super::{manifold, Manifold, Spot};
use crate::{contact_posed, Rotation, Shape};

const MARGIN: Real = 0.02;

/// A shape where it is.
#[derive(Clone, Copy)]
struct Placed {
    shape: Shape<3>,
    position: Vec3,
    rotation: Rotation<3>,
}

fn close(a: Real, b: Real) -> bool {
    let most = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        1e-9
    } else {
        1e-5
    };
    (a - b).abs() < most as Real
}

fn placed(shape: Shape<3>, position: Vec3, rotation: Quat) -> Placed {
    Placed {
        shape,
        position,
        rotation: Rotation::from_quaternion(rotation.to_array()),
    }
}

/// The manifold of a pair, by itself and with the normal of the contact a world finds, a little
/// farther out: the same points.
fn found(a: &Placed, b: &Placed) -> Option<Manifold> {
    let of = |p: &Placed| (p.shape, p.rotation);
    let ((shape_a, turn_a), (shape_b, turn_b)) = (of(a), of(b));
    let offset = b.position - a.position;
    let points = |towards| {
        let (a, b) = ((&shape_a, &turn_a), (&shape_b, &turn_b));
        manifold(a, b, offset, MARGIN, towards)
    };
    let alone = points(None);
    let larger = |p: &Placed| p.shape.grown(0.51 * MARGIN);
    let contact = contact_posed(
        &larger(a),
        a.position.to_array(),
        &a.rotation,
        &larger(b),
        b.position.to_array(),
        &b.rotation,
    );
    if let Some(contact) = contact {
        let known = points(Some(Vec3::from_array(contact.normal)));
        let told = |m: Option<Manifold>| m.map(|m| (m.normal, m.spots().to_vec()));
        assert_eq!(told(known), told(alone));
    } else {
        assert!(alone.is_none(), "{alone:?}");
    }
    alone
}

/// Checks the points of `a` and `b`, in any order, from the centre of `a`; and of the pair the
/// other way round.
fn check(a: &Placed, b: &Placed, normal: Vec3, separation: Real, points: &[Vec3]) {
    for (first, second, sign) in [(a, b, 1.0), (b, a, -1.0)] {
        let manifold = found(first, second).unwrap();
        let off = manifold.normal - sign * normal;
        assert!(close(off.length(), 0.0), "{manifold:?}");
        let spots = manifold.spots();
        assert_eq!(spots.len(), points.len(), "{manifold:?}");
        for point in points {
            let from = a.position + *point - first.position;
            let at = |spot: &&Spot| close((spot.offset - from).length(), 0.0);
            let spot = spots.iter().find(at);
            let spot = spot.unwrap_or_else(|| panic!("no {from} in {manifold:?}"));
            assert!(close(spot.separation, separation), "{spot:?}");
        }
    }
}

const FLOOR: Shape<3> = Shape::Box {
    half: [10.0, 1.0, 10.0],
};

#[test]
fn a_box_on_a_floor_has_its_four_corners() {
    let half = Vec3::new(0.5, 0.25, 0.75);
    let cube = Shape::cuboid(half.to_array());
    for gap in [-0.015, 0.0, 0.015] {
        let floor = placed(FLOOR, Vec3::new(5.0, 2.0, 3.0), Quat::IDENTITY);
        let at = Vec3::new(1.0, 1.25 + gap, -4.0);
        let up = 1.0 + 0.5 * gap;
        let corners = [(0.5, 0.75), (0.5, -0.75), (-0.5, 0.75), (-0.5, -0.75)]
            .map(|(x, z)| Vec3::new(1.0 + x, up, -4.0 + z));
        let body = placed(cube, floor.position + at, Quat::IDENTITY);
        check(&floor, &body, Vec3::Y, gap, &corners);
    }
}

#[test]
fn boxes_apart_by_more_than_the_margin_have_no_contact() {
    let cube = Shape::cuboid([0.5; 3]);
    let floor = placed(FLOOR, Vec3::ZERO, Quat::IDENTITY);
    let at = |gap: Real| placed(cube, Vec3::new(0.0, 1.5 + gap, 0.0), Quat::IDENTITY);
    assert!(found(&floor, &at(0.99 * MARGIN)).is_some());
    assert!(found(&floor, &at(1.01 * MARGIN)).is_none());
}

#[test]
fn a_box_over_an_edge_is_held_where_the_faces_meet() {
    let cube = Shape::cuboid([0.5; 3]);
    let floor = placed(FLOOR, Vec3::ZERO, Quat::IDENTITY);
    let body = placed(cube, Vec3::new(9.8, 1.49, 9.9), Quat::IDENTITY);
    let corners =
        [(9.3, 9.4), (10.0, 9.4), (10.0, 10.0), (9.3, 10.0)].map(|(x, z)| Vec3::new(x, 0.995, z));
    check(&floor, &body, Vec3::Y, -0.01, &corners);
}

#[test]
fn a_turned_box_on_a_box_keeps_four_points_that_surround_the_middle() {
    let cube = Shape::cuboid([0.5; 3]);
    let low = placed(cube, Vec3::ZERO, Quat::IDENTITY);
    let turn = Quat::from_rotation_y(std::f64::consts::FRAC_PI_4 as Real);
    let high = placed(cube, Vec3::new(0.0, 0.999, 0.0), turn);
    let manifold = found(&low, &high).unwrap();
    let spots = manifold.spots();
    assert_eq!(spots.len(), 4, "{manifold:?}");
    let area: Real = (0..4)
        .flat_map(|i| (0..i).map(move |j| (i, j)))
        .map(|(i, j)| spots[i].offset.distance(spots[j].offset))
        .fold(0.0, Real::max);
    assert!(area > 1.0, "as wide as the box: {manifold:?}");
    for side in [Vec3::X, Vec3::Z, -Vec3::X, -Vec3::Z] {
        let reach = spots.iter().map(|s| s.offset.dot(side));
        let reach = reach.fold(-1.0, Real::max);
        assert!(reach > 0.2, "nothing towards {side}: {manifold:?}");
    }
}

#[test]
fn the_deepest_corner_of_a_tilted_box_is_the_first_to_touch() {
    let cube = Shape::cuboid([0.5; 3]);
    let floor = placed(FLOOR, Vec3::ZERO, Quat::IDENTITY);
    let tilt: Real = 0.1;
    let turn = Quat::from_rotation_z(tilt);
    // The low edge is 1 cm deep; the other is far above the margin.
    let low = 0.5 * (tilt.sin() + tilt.cos());
    let body = placed(cube, Vec3::new(3.0, 1.0 + low - 0.01, 0.0), turn);
    let x = 3.0 - 0.5 * tilt.cos() + 0.5 * tilt.sin();
    let corners = [0.5, -0.5].map(|z| Vec3::new(x, 0.995, z));
    let manifold = found(&floor, &body).unwrap();
    assert_eq!(manifold.spots().len(), 2, "{manifold:?}");
    for spot in manifold.spots() {
        let off = corners.map(|corner| (spot.offset - corner).length());
        assert!(off[0].min(off[1]) < 0.01, "{manifold:?}");
        assert!((spot.separation + 0.01).abs() < 1e-3, "{manifold:?}");
    }
}

#[test]
fn two_edges_that_cross_have_one_point() {
    let cube = Shape::cuboid([0.5; 3]);
    let eighth = std::f64::consts::FRAC_PI_4 as Real;
    let (along_x, along_z) = (Quat::from_rotation_x(eighth), Quat::from_rotation_z(eighth));
    let a = placed(cube, Vec3::ZERO, along_x);
    let apart = std::f64::consts::SQRT_2 as Real;
    for gap in [-0.01, 0.01] {
        let b = placed(cube, Vec3::new(0.1, apart + gap, 0.2), along_z);
        let point = Vec3::new(0.1, 0.5 * (apart + gap), 0.0);
        let manifold = found(&a, &b).unwrap();
        let [spot] = manifold.spots() else {
            panic!("{manifold:?}")
        };
        assert!(close(manifold.normal.dot(Vec3::Y), 1.0), "{manifold:?}");
        assert!(close(spot.separation, gap), "{manifold:?}");
        assert!((spot.offset - point).length() < 0.1, "{manifold:?}");
    }
}

#[test]
fn a_ball_has_one_point_halfway_in_the_gap() {
    let ball = Shape::ball(0.5);
    let floor = placed(FLOOR, Vec3::ZERO, Quat::from_rotation_y(0.3));
    for gap in [-0.3, -0.01, 0.0, 0.015] {
        let body = placed(ball, Vec3::new(2.0, 1.5 + gap, 1.0), Quat::IDENTITY);
        let point = Vec3::new(2.0, 1.0 + 0.5 * gap, 1.0);
        check(&floor, &body, Vec3::Y, gap, &[point]);
    }
    let small = placed(Shape::ball(0.25), Vec3::ZERO, Quat::IDENTITY);
    let body = placed(ball, 0.76 * Vec3::X, Quat::IDENTITY);
    check(&small, &body, Vec3::X, 0.01, &[0.255 * Vec3::X]);
}

#[test]
fn a_ball_off_the_edge_of_a_box_meets_the_edge_and_not_a_larger_box() {
    let floor = placed(FLOOR, Vec3::ZERO, Quat::IDENTITY);
    let (sin, cos): (Real, Real) = (0.6, 0.8);
    let out = Vec3::new(sin, cos, 0.0);
    let edge = Vec3::new(10.0, 1.0, 0.0);
    let body = placed(Shape::ball(0.5), edge + 0.51 * out, Quat::IDENTITY);
    check(&floor, &body, out, 0.01, &[edge + 0.005 * out]);
}

#[test]
fn a_capsule_on_its_side_has_two_points_cut_at_the_edge_and_upright_one() {
    let floor = placed(FLOOR, Vec3::ZERO, Quat::IDENTITY);
    let capsule = Shape::capsule(1.0, 0.5);
    let quarter = std::f64::consts::FRAC_PI_2 as Real;
    let lying = Quat::from_rotation_z(quarter);
    let body = placed(capsule, Vec3::new(2.0, 1.49, 3.0), lying);
    let ends = [1.0, 3.0].map(|x| Vec3::new(x, 0.995, 3.0));
    check(&floor, &body, Vec3::Y, -0.01, &ends);
    let body = placed(capsule, Vec3::new(9.6, 1.49, 3.0), lying);
    let ends = [8.6, 10.0].map(|x| Vec3::new(x, 0.995, 3.0));
    check(&floor, &body, Vec3::Y, -0.01, &ends);
    let body = placed(capsule, Vec3::new(2.0, 2.49, 3.0), Quat::IDENTITY);
    check(&floor, &body, Vec3::Y, -0.01, &[Vec3::new(2.0, 0.995, 3.0)]);
}

/// How far a hair moves a body: a step of the grid of places of `atlas-physics`.
const HAIR: Real = 0.24e-6;

/// Fails unless `now` has the points of `was`, in the same order, each no farther off than `most`.
fn assert_same_points(was: &Manifold, now: &Manifold, most: Real) {
    let (from, to) = (was.spots(), now.spots());
    assert_eq!(from.len(), to.len(), "{was:?}\n{now:?}");
    for (p, q) in from.iter().zip(to) {
        let off = (p.offset - q.offset).length() + (p.separation - q.separation).abs();
        assert!(off <= most, "{off:e} over {most:e}\n{was:?}\n{now:?}");
    }
}

/// `body` on `floor`, then a hair aside in every direction and turned a hair either way.
fn assert_steady(floor: &Placed, body: &Placed, turn: Quat) -> usize {
    let was = found(floor, body).unwrap();
    for i in 0..27_u8 {
        let [x, y, z] = [i % 3, i / 3 % 3, i / 9].map(|k| (Real::from(k) - 1.0) * HAIR);
        for yaw in [-HAIR, 0.0, HAIR] {
            let to = body.position + Vec3::new(x, y, z);
            let now = found(
                floor,
                &placed(body.shape, to, Quat::from_rotation_y(yaw) * turn),
            );
            assert_same_points(&was, &now.unwrap(), 20.0 * HAIR.max(Real::EPSILON));
        }
    }
    was.spots().len()
}

#[test]
fn flush_sides_give_the_same_points_on_both_sides_of_a_hair() {
    let quarter = std::f64::consts::FRAC_PI_2 as Real;
    let cube = Shape::cuboid([0.5; 3]);
    let low = placed(cube, Vec3::ZERO, Quat::IDENTITY);
    // Whole faces, and faces that share one side or one corner.
    for (x, z) in [(0.0, 0.0), (0.25, 0.0), (0.0, -0.25), (-0.25, 0.25)] {
        for k in 0..4_u8 {
            let turn = Quat::from_rotation_y(quarter * Real::from(k));
            let body = placed(cube, Vec3::new(x, 0.999, z), turn);
            assert_eq!(assert_steady(&low, &body, turn), 4, "{x} {z} {k}");
        }
    }
}

#[test]
fn a_face_cut_through_its_corners_or_evenly_gives_the_same_points_on_both_sides_of_a_hair() {
    let turn = Quat::from_rotation_y(std::f64::consts::FRAC_PI_4 as Real);
    let cube = Shape::cuboid([0.5; 3]);
    let block = placed(Shape::cuboid([2.0; 3]), Vec3::ZERO, Quat::IDENTITY);
    // A cube turned by an eighth, with its middle on each side of a block, and a little inside.
    for (over, points) in [(0.0, 3), (0.2, 4)] {
        for side in [Vec3::X, Vec3::Z, -Vec3::X, -Vec3::Z] {
            let at = (2.0 - over) * side + 2.499 * Vec3::Y;
            assert_eq!(assert_steady(&block, &placed(cube, at, turn), turn), points);
        }
    }
    let equal = placed(cube, Vec3::ZERO, Quat::IDENTITY);
    let above = placed(cube, 0.999 * Vec3::Y, turn);
    assert_eq!(assert_steady(&equal, &above, turn), 4);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    /// Thin capsules around the top edge of a box, where a box a little larger has its edge
    /// elsewhere.
    #[test]
    fn a_capsule_at_an_edge_has_the_same_points_with_a_known_normal(
        x in 0.8..(1.2 as Real),
        y in 0.9..(1.3 as Real),
        way in [-1.0..(1.0 as Real), -1.0..(1.0 as Real), -1.0..(1.0 as Real)],
        turn in 0.1..(3.0 as Real),
        radius in 0.02..(0.2 as Real),
    ) {
        let axis = Vec3::from_array(way);
        prop_assume!(axis.length_squared() > 0.01);
        let body = placed(
            Shape::capsule(0.3, radius),
            Vec3::new(x, y, 0.0),
            Quat::from_axis_angle(axis.normalize(), turn),
        );
        found(&placed(Shape::cuboid([1.0; 3]), Vec3::ZERO, Quat::IDENTITY), &body);
    }

    /// Boxes with one side, or two, a nudge from flush: every point moves with the nudge.
    #[test]
    fn a_nudge_of_a_box_near_flush_nudges_its_points(
        low in [0.2..(2.0 as Real), 0.2..(2.0 as Real), 0.2..(2.0 as Real)],
        high in [0.2..(2.0 as Real), 0.2..(2.0 as Real), 0.2..(2.0 as Real)],
        ends in [-1.0..(1.0 as Real), -1.0..(1.0 as Real)],
        flush in 1..4_u8,
        quarters in 0..4_u8,
        gap in -0.01..(0.01 as Real),
        nudges in uniform4(uniform3(-1e-7..(1e-7 as Real))),
    ) {
        let quarter = std::f64::consts::FRAC_PI_2 as Real;
        let turn = Quat::from_rotation_y(quarter * Real::from(quarters));
        // Along x and z of the world.
        let wide = if quarters % 2 == 0 { [high[0], high[2]] } else { [high[2], high[0]] };
        let place = |k: usize| {
            let (low, wide) = ([low[0], low[2]][k], wide[k]);
            if flush >> k & 1 == 1 {
                (low - wide) * ends[k].signum()
            } else {
                0.8 * (low + wide) * ends[k]
            }
        };
        let at = Vec3::new(place(0), low[1] + high[1] + gap, place(1));
        let floor = placed(Shape::cuboid(low), Vec3::ZERO, Quat::IDENTITY);
        let nudged = |[by, about]: [[Real; 3]; 2]| {
            let turn = Quat::from_scaled_axis(Vec3::from_array(about)) * turn;
            found(&floor, &placed(Shape::cuboid(high), at + Vec3::from_array(by), turn))
        };
        // Not where another side is as near as the top.
        let was = nudged([nudges[0], nudges[1]]).unwrap();
        prop_assume!(was.normal.y > 0.9);
        let now = nudged([nudges[2], nudges[3]]).unwrap();
        // Two nudges, each of place and of angle, on boxes no longer than 4 m.
        let most = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS { 3e-6 } else { 3e-5 };
        assert_same_points(&was, &now, most as Real);
    }
}
