//! Tests of the search for the nearest point: the point of a simplex is the nearest one by the
//! condition that proves it, and few rounds are needed.

use atlas_math::{Real, Vec3};
use proptest::prelude::*;

use super::{nearest, Found, Simplex};
use crate::solid::testing::{after_rounds, with_cores};
use crate::solid::Corner;
use crate::test_real::{real, tol};
use crate::{Cylinder, Rotation, Shape};

fn corner(at: Vec3) -> Corner {
    Corner {
        on_a: at,
        on_b: Vec3::ZERO,
        at,
    }
}

/// Whether `place` is the point nearest the origin of the solid of `corners`: no corner is
/// farther towards the origin than it is. That is the whole condition.
fn is_nearest(place: Vec3, corners: &[Vec3]) -> bool {
    let square = place.length_squared();
    corners.iter().all(|p| p.dot(place) >= square - tol(1e-12))
}

fn coordinate() -> impl Strategy<Value = Real> {
    // Whole numbers over eight, so that corners fall on one line, plane or place often.
    (-8_i32..=8).prop_map(|x| real(x) * 0.125)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    #[test]
    fn a_simplex_settles_on_its_nearest_point(
        points in prop::collection::vec([coordinate(), coordinate(), coordinate()], 1..5),
        shift in 0.0_f64..0.01,
    ) {
        let points: Vec<_> = points
            .into_iter()
            .map(|p| Vec3::from_array(p) + Vec3::splat(real(shift)))
            .collect();
        let corners: Vec<_> = points.iter().map(|p| corner(*p)).collect();
        let simplex = Simplex::new(&corners);
        prop_assert!(is_nearest(simplex.place(), &points), "{simplex:?}");
        let whole: Real = simplex.parts.iter().sum();
        prop_assert!((whole - 1.0).abs() < tol(1e-12));
        prop_assert!(simplex.parts[simplex.len..].iter().all(|x| *x == 0.0));
        prop_assert!(simplex.parts[..simplex.len].iter().all(|x| *x > 0.0));
        // Every corner that is left is one of those given, and the two points are its parts.
        prop_assert!(simplex.corners().iter().all(|c| corners.contains(c)));
        let (on_a, on_b) = simplex.points();
        prop_assert_eq!(on_a, simplex.place());
        prop_assert_eq!(on_b, Vec3::ZERO);
    }
}

#[test]
fn the_nearest_point_of_a_face_and_of_an_edge_drop_the_rest() {
    let at = |x: f64, y: f64, z: f64| corner(Vec3::new(real(x), real(y), real(z)));
    // Over the inside of a face.
    let face = [at(-1.0, -1.0, 2.0), at(1.0, -1.0, 2.0), at(0.0, 1.0, 2.0)];
    let simplex = Simplex::new(&face);
    assert_eq!(simplex.corners(), face);
    assert_eq!(simplex.parts.to_vec(), [0.25, 0.25, 0.5, 0.0]);
    assert_eq!(simplex.place(), Vec3::Z * 2.0);
    // With a fourth corner beyond it, the face is still the nearest.
    let mut four = [face[0], face[1], face[2], at(0.0, 0.0, 5.0)];
    assert_eq!(Simplex::new(&four).corners(), face);
    four[3] = at(0.0, 0.0, -1.0);
    let mut inside = Simplex::default();
    (inside.corners, inside.len) = (four, 4);
    assert!(inside.settle());
    assert_eq!(inside.len, 4);
    // Beside an edge, and beyond a corner.
    let edge = [at(1.0, -1.0, 0.0), at(1.0, 3.0, 0.0), at(4.0, 0.0, 0.0)];
    let simplex = Simplex::new(&edge);
    assert_eq!(simplex.corners(), &edge[..2]);
    assert_eq!(simplex.parts.to_vec(), [0.75, 0.25, 0.0, 0.0]);
    let simplex = Simplex::new(&[at(3.0, 1.0, 0.0), at(2.0, 0.0, 0.0), at(3.0, -1.0, 1.0)]);
    assert_eq!(simplex.corners(), &[at(2.0, 0.0, 0.0)]);
}

#[test]
fn the_way_from_a_face_is_its_normal_towards_the_origin() {
    let at = |x: f64, y: f64, z: f64| corner(Vec3::new(real(x), real(y), real(z)));
    // On the plane 2x + y + 2z = 9, three from the origin; its nearest point is inside.
    let face = [at(4.5, 0.0, 0.0), at(0.0, 9.0, 0.0), at(-1.0, -1.0, 6.0)];
    let way = Vec3::new(-2.0, -1.0, -2.0) / 3.0;
    for order in [[0, 1, 2], [1, 0, 2]] {
        let simplex = Simplex::new(&order.map(|i: usize| face[i]));
        assert_eq!(simplex.corners().len(), 3);
        assert!((simplex.place() + way * 3.0).length() < tol(1e-12));
        let across = simplex.across().unwrap();
        assert!((across - way).length() < tol(1e-12), "{across}");
    }
    assert_eq!(Simplex::new(&face[..2]).across(), None);
}

/// How many rounds a pair apart takes to settle.
fn rounds_of(a: &dyn crate::Solid, b: &dyn crate::Solid, turn: &Rotation<3>, at: Vec3) -> usize {
    (1..64)
        .find(|rounds| after_rounds(a, (b, turn), at.to_array(), *rounds).settled)
        .unwrap_or(64)
}

#[test]
fn the_nearest_point_is_found_in_few_rounds() {
    let turn = Rotation::from_quaternion([0.3, 0.1, -0.5, 0.8]);
    let cube = Shape::cuboid([0.5; 3]);
    let cylinder = Cylinder::new(0.5, 0.5).unwrap();
    let (mut boxes, mut rims) = (0, 0);
    for i in 0..50 {
        let (sin, cos) = (real(i) * 0.7).sin_cos();
        let at = Vec3::new(2.0 * cos, 0.1 * real(i) - 2.5, 2.0 * sin);
        boxes = boxes.max(rounds_of(&cube, &cube, &turn, at));
        rims = rims.max(rounds_of(&cylinder, &cylinder, &turn, at));
    }
    println!("boxes settle in {boxes} rounds at most, cylinders in {rims}");
    assert!(boxes <= 10, "{boxes}");
    assert!(rims <= 32, "{rims}");
}

#[test]
fn cores_that_touch_meet() {
    let cube = Shape::cuboid([0.5; 3]);
    let meets = |x: f64| {
        with_cores(&cube, &cube, [real(x), 0.0, 0.0], |cores| {
            matches!(nearest(cores, 64), Found::Meet(_))
        })
    };
    assert!(meets(0.0) && meets(0.5) && meets(1.0));
    assert!(!meets(1.0 + f64::from(1.0e-5_f32)) && !meets(3.0));
}
