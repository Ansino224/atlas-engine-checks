//! Tests of `contact`.

#![expect(clippy::float_cmp, reason = "the compared values are exact")]

use crate::test_real::tol;
use atlas_math::Real;
use proptest::prelude::*;

use super::{contact, Contact};
use crate::Shape;

fn near(a: Real, b: Real) -> bool {
    (a - b).abs() < tol(1e-9)
}

#[test]
fn two_balls_overlap_along_the_line_between_centres() {
    let c = contact(
        &Shape::<2>::ball(1.0),
        [0.0, 0.0],
        &Shape::ball(1.0),
        [1.5, 0.0],
    )
    .unwrap();
    assert_eq!(c.normal, [1.0, 0.0]);
    assert!(near(c.depth, 0.5));
    assert!(
        near(c.point[0], 0.75) && near(c.point[1], 0.0),
        "{:?}",
        c.point
    );
}

#[test]
fn touching_and_separated_balls_have_no_contact() {
    let a = Shape::<3>::ball(1.0);
    assert!(
        contact(&a, [0.0; 3], &a, [2.0, 0.0, 0.0]).is_none(),
        "touching is not an overlap"
    );
    assert!(contact(&a, [0.0; 3], &a, [3.0, 0.0, 0.0]).is_none());
}

#[test]
fn coincident_centres_get_a_deterministic_normal() {
    let c = contact(
        &Shape::<3>::ball(1.0),
        [1.0; 3],
        &Shape::ball(2.0),
        [1.0; 3],
    )
    .unwrap();
    assert_eq!(c.normal, [1.0, 0.0, 0.0]);
    assert!(near(c.depth, 3.0));
}

#[test]
fn zero_sized_shapes_never_collide() {
    let dot = Shape::<2>::ball(0.0);
    assert!(contact(&dot, [0.0, 0.0], &dot, [0.0, 0.0]).is_none());
}

#[test]
fn ball_against_box_outside_uses_the_closest_point() {
    let ball = Shape::<2>::ball(1.0);
    let cuboid = Shape::<2>::cuboid([1.0, 1.0]);
    // The ball at (-1.5, 0) touches the left face of the box at the origin.
    let c = contact(&ball, [-1.5, 0.0], &cuboid, [0.0, 0.0]).unwrap();
    assert_eq!(c.normal, [1.0, 0.0], "from the ball towards the box");
    assert!(near(c.depth, 0.5));
    assert!(contact(&ball, [-2.5, 0.0], &cuboid, [0.0, 0.0]).is_none());
    // Contact with a corner.
    let d = 1.0 + (0.5 as Real).sqrt();
    let corner = contact(&ball, [-d - 0.01, -d - 0.01], &cuboid, [0.0, 0.0]);
    assert!(corner.is_none(), "just outside the corner");
    let c = contact(&ball, [-d + 0.1, -d + 0.1], &cuboid, [0.0, 0.0]).unwrap();
    assert!(near(c.normal[0], c.normal[1]) && c.normal[0] > 0.0);
}

#[test]
fn ball_centre_inside_a_box_is_pushed_out_through_the_nearest_face() {
    let ball = Shape::<2>::ball(0.5);
    let cuboid = Shape::<2>::cuboid([2.0, 2.0]);
    let c = contact(&ball, [1.5, 0.0], &cuboid, [0.0, 0.0]).unwrap();
    // The right face is at 0.5: the ball exits towards +x, so the normal (ball to box) is -x.
    assert_eq!(c.normal, [-1.0, 0.0]);
    assert!(near(c.depth, 1.0), "{}", c.depth);
}

#[test]
fn box_against_ball_is_the_mirror_of_ball_against_box() {
    let ball = Shape::<3>::ball(1.0);
    let cuboid = Shape::<3>::cuboid([1.0, 2.0, 1.0]);
    let ab = contact(&ball, [-1.5, 0.3, 0.2], &cuboid, [0.0; 3]).unwrap();
    let ba = contact(&cuboid, [0.0; 3], &ball, [-1.5, 0.3, 0.2]).unwrap();
    assert!(near(ab.depth, ba.depth));
    for i in 0..3 {
        assert!(near(ab.normal[i], -ba.normal[i]));
    }
}

#[test]
fn boxes_separate_along_the_axis_of_least_penetration() {
    let cuboid = Shape::<2>::cuboid([1.0, 1.0]);
    let c = contact(&cuboid, [0.0, 0.0], &cuboid, [1.5, 0.2]).unwrap();
    assert_eq!(c.normal, [1.0, 0.0]);
    assert!(near(c.depth, 0.5));
    let c = contact(&cuboid, [0.0, 0.0], &cuboid, [0.2, -1.2]).unwrap();
    assert_eq!(c.normal, [0.0, -1.0]);
    assert!(near(c.depth, 0.8));
    assert!(
        contact(&cuboid, [0.0, 0.0], &cuboid, [2.0, 0.0]).is_none(),
        "touching faces"
    );
}

#[test]
fn the_contact_type_is_plain_data() {
    let c = Contact {
        normal: [0.0, 1.0],
        depth: 0.1,
        point: [0.0, 0.0],
    };
    assert_eq!(c, c);
}

fn shape3() -> impl Strategy<Value = Shape<3>> {
    prop_oneof![
        (0.1..(3.0 as Real)).prop_map(Shape::ball),
        proptest::array::uniform3(0.1..(3.0 as Real)).prop_map(Shape::cuboid),
    ]
}

/// Squared distance between two boxes (0 if they overlap), per axis.
fn overlap_by_brute_force(a: &Shape<3>, pa: [Real; 3], b: &Shape<3>, pb: [Real; 3]) -> bool {
    let (ba, bb) = (a.aabb(pa), b.aabb(pb));
    match (a, b) {
        (Shape::Ball { radius: ra }, Shape::Ball { radius: rb }) => {
            (0..3).map(|i| (pa[i] - pb[i]).powi(2)).sum::<Real>().sqrt() < ra + rb
        }
        (Shape::Ball { radius }, Shape::Box { .. }) => bb.distance_sq_to_point(pa).sqrt() < *radius,
        (Shape::Box { .. }, Shape::Ball { radius }) => ba.distance_sq_to_point(pb).sqrt() < *radius,
        (Shape::Box { .. }, Shape::Box { .. }) => {
            (0..3).all(|i| ba.min[i] < bb.max[i] && bb.min[i] < ba.max[i])
        }
        // `shape3` makes no capsules; they are tested in `contact_posed_tests`.
        _ => unreachable!("no capsules here"),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn contact_exists_exactly_when_the_shapes_overlap(
        a in shape3(), b in shape3(),
        pa in proptest::array::uniform3(-4.0..(4.0 as Real)),
        pb in proptest::array::uniform3(-4.0..(4.0 as Real)),
    ) {
        let expected = overlap_by_brute_force(&a, pa, &b, pb);
        let got = contact(&a, pa, &b, pb);
        // A contact of almost zero depth can land on either side because of rounding.
        if got.is_some() != expected {
            let depth = got.map_or(0.0, |c| c.depth);
            prop_assert!(depth < tol(1e-9), "depth {depth}, expected overlap {expected}");
        }
    }

    #[test]
    fn pushing_apart_along_the_normal_by_the_depth_resolves_the_contact(
        a in shape3(), b in shape3(),
        pa in proptest::array::uniform3(-4.0..(4.0 as Real)),
        pb in proptest::array::uniform3(-4.0..(4.0 as Real)),
    ) {
        if let Some(c) = contact(&a, pa, &b, pb) {
            prop_assert!(c.depth > 0.0);
            let length: Real = c.normal.iter().map(|x| x * x).sum::<Real>().sqrt();
            prop_assert!((length - 1.0).abs() < tol(1e-9), "unit normal, got {length}");
            let moved = [
                pb[0] + c.normal[0] * (c.depth + tol(1e-7)),
                pb[1] + c.normal[1] * (c.depth + tol(1e-7)),
                pb[2] + c.normal[2] * (c.depth + tol(1e-7)),
            ];
            prop_assert!(contact(&a, pa, &b, moved).is_none(), "still overlapping after the push");
        }
    }

    #[test]
    fn swapping_the_shapes_flips_the_normal_and_keeps_the_depth(
        a in shape3(), b in shape3(),
        pa in proptest::array::uniform3(-4.0..(4.0 as Real)),
        pb in proptest::array::uniform3(-4.0..(4.0 as Real)),
    ) {
        // With centers that coincide on some axis the axis choice may tie.
        prop_assume!((0..3).all(|i| (pa[i] - pb[i]).abs() > tol(1e-6)));
        let ab = contact(&a, pa, &b, pb);
        let ba = contact(&b, pb, &a, pa);
        prop_assert_eq!(ab.is_some(), ba.is_some());
        if let (Some(x), Some(y)) = (ab, ba) {
            prop_assert!((x.depth - y.depth).abs() < tol(1e-9));
            for i in 0..3 {
                prop_assert!((x.normal[i] + y.normal[i]).abs() < tol(1e-9), "axis {i}: {:?} vs {:?}", x.normal, y.normal);
            }
        }
    }
}

#[test]
fn coincident_centers_give_a_finite_unit_normal_and_the_same_one_every_time() {
    let shapes = [
        (Shape::<3>::ball(1.0), Shape::<3>::ball(2.0)),
        (Shape::ball(1.0), Shape::cuboid([1.0, 2.0, 3.0])),
        (Shape::cuboid([1.0, 2.0, 3.0]), Shape::ball(1.0)),
        (
            Shape::cuboid([1.0, 2.0, 3.0]),
            Shape::cuboid([2.0, 1.0, 1.0]),
        ),
    ];
    for (a, b) in shapes {
        let first = contact(&a, [4.0, 5.0, 6.0], &b, [4.0, 5.0, 6.0]).expect("they overlap");
        let again = contact(&a, [4.0, 5.0, 6.0], &b, [4.0, 5.0, 6.0]).unwrap();
        assert_eq!(first, again, "deterministic");
        let length: Real = first.normal.iter().map(|x| x * x).sum::<Real>().sqrt();
        assert!(
            (length - 1.0).abs() < tol(1e-12),
            "unit normal, got {length}"
        );
        assert!(first.depth.is_finite() && first.depth > 0.0);
        assert!(first.point.iter().all(|x| x.is_finite()));
    }
}

#[test]
fn touching_zero_size_shapes_never_produce_nan() {
    let dot = Shape::<2>::ball(0.0);
    let cases = [
        contact(&dot, [1.0, 1.0], &dot, [1.0, 1.0]),
        contact(&dot, [1.0, 1.0], &Shape::ball(1.0), [1.0, 1.0]),
        contact(&dot, [1.0, 1.0], &Shape::cuboid([0.0, 0.0]), [1.0, 1.0]),
        contact(
            &Shape::cuboid([0.0, 0.0]),
            [1.0, 1.0],
            &Shape::cuboid([0.0, 0.0]),
            [1.0, 1.0],
        ),
    ];
    for found in cases.into_iter().flatten() {
        assert!(found.normal.iter().all(|x| x.is_finite()));
        assert!(found.depth.is_finite() && found.depth >= 0.0);
        assert!(found.point.iter().all(|x| x.is_finite()));
    }
}

#[test]
fn far_from_the_origin_the_depth_is_still_accurate() {
    // At a distance of 1e9 the f64 step is ~1e-7: the depth must still be accurate. In f32
    // (`precision-f32`) the step at 1e9 is 64, so the same check runs at 1e3 (step ~6e-5).
    let far: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        1.0e9
    } else {
        1.0e3
    };
    let a = Shape::<3>::ball(1.0);
    let found = contact(&a, [far, far, far], &a, [far + 1.5, far, far]).unwrap();
    assert!((found.depth - 0.5).abs() < tol(1e-6), "{}", found.depth);
    assert!((found.normal[0] - 1.0).abs() < tol(1e-12));
    let boxy = Shape::<3>::cuboid([1.0, 1.0, 1.0]);
    let found = contact(&boxy, [far, 0.0, 0.0], &boxy, [far + 1.75, 0.0, 0.0]).unwrap();
    assert!((found.depth - 0.25).abs() < tol(1e-6), "{}", found.depth);
}
