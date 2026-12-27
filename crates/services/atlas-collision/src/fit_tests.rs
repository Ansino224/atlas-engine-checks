//! Tests of the primitives fitted to a cloud: each holds every point, none is larger than it
//! need be, and a shape is found again from its own points.

use atlas_math::{Pcg32, Real, Vec3};
use proptest::prelude::*;

use super::{fit_ball, fit_box, fit_capsule, fit_cylinder, Fit, Fitted};
use crate::shape_data::{LARGEST, SMALLEST};
use crate::test_real::real;
use crate::{Cylinder, Rotation, Shape};

/// How far a point may be outside, as a part of the size of the cloud and its distance.
const SLACK: Real = 64.0 * Real::EPSILON;

fn at(p: [Real; 3]) -> Vec3 {
    Vec3::from_array(p)
}

fn turned(rng: &mut Pcg32) -> Rotation<3> {
    let mut unit = || real(rng.next_f64()) - 0.5;
    Rotation::from_quaternion([unit(), unit(), unit(), unit()])
}

/// Points in a turned box with these half extents, off the origin.
fn cloud(half: [Real; 3], count: usize, seed: u64) -> Vec<[Real; 3]> {
    let mut rng = Pcg32::new(seed, 4);
    let turn = turned(&mut rng);
    let mut place = |i: usize| (real(rng.next_f64()) * 2.0 - 1.0) * half[i];
    (0..count)
        .map(|_| {
            let p = turn.apply([place(0), place(1), place(2)]);
            [p[0] + 3.0, p[1] - 2.0, p[2] + 0.5]
        })
        .collect()
}

/// How far the farthest of `points` is outside of a fitted solid, by its own measure.
fn outside<S: Copy>(
    fitted: &Fitted<S>,
    points: &[[Real; 3]],
    measure: impl Fn(S, Vec3) -> Real,
) -> Real {
    let local = |p: &[Real; 3]| {
        let from = at(*p) - at(fitted.position);
        at(fitted.rotation.apply_inverse(from.to_array()))
    };
    points
        .iter()
        .map(|p| measure(fitted.solid, local(p)))
        .fold(Real::NEG_INFINITY, Real::max)
}

fn past_shape(shape: Shape<3>, p: Vec3) -> Real {
    match shape {
        Shape::Ball { radius } => p.length() - radius,
        Shape::Box { half } => (p.abs() - at(half)).max_element(),
        Shape::Capsule {
            half_height,
            radius,
        } => (p - Vec3::Y * p.y.clamp(-half_height, half_height)).length() - radius,
    }
}

fn past_cylinder(solid: Cylinder, p: Vec3) -> Real {
    let across = Vec3::new(p.x, 0.0, p.z).length() - solid.radius();
    across.max(p.y.abs() - solid.half_height())
}

fn volume(shape: &Shape<3>) -> Real {
    let pi = real(std::f64::consts::PI);
    match *shape {
        Shape::Ball { radius } => 4.0 / 3.0 * pi * radius * radius * radius,
        Shape::Box { half } => 8.0 * half[0] * half[1] * half[2],
        Shape::Capsule {
            half_height,
            radius,
        } => pi * radius * radius * (2.0 * half_height + 4.0 / 3.0 * radius),
    }
}

fn near(a: Real, b: Real, slack: Real) -> bool {
    (a - b).abs() <= slack
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn fitted_box_holds_every_point(
        half in [0.0_f64..2.0, 0.0_f64..2.0, 0.0_f64..2.0],
        flat in 0_usize..4,
        count in 1_usize..60,
        seed in any::<u64>(),
    ) {
        let mut half = half.map(real);
        // Also clouds on a plane.
        if flat < 3 {
            half[flat] = 0.0;
        }
        let points = cloud(half, count, seed);
        // The size of the cloud and its place, over 1.
        let slack = SLACK * 12.0;
        let aligned = fit_box(&points, Fit::Aligned).unwrap();
        prop_assert!(aligned.rotation.is_identity());
        let oriented = fit_box(&points, Fit::Oriented).unwrap();
        // A side under a hair of the size (at most 7 m here) counts as one.
        let counted = |fitted: &Fitted<Shape<3>>| match fitted.solid {
            Shape::Box { half } => half.map(|h| h.max(crate::hull::hair_of(7.0))),
            _ => [Real::NAN; 3],
        };
        let [small, large] = [&oriented, &aligned].map(|b| volume(&Shape::cuboid(counted(b))));
        prop_assert!(small <= large * (1.0 + SLACK), "{small} {large}");
        for fitted in [&aligned, &oriented] {
            prop_assert!(outside(fitted, &points, past_shape) <= slack);
        }
        let ball = fit_ball(&points).unwrap();
        prop_assert!(outside(&ball, &points, past_shape) <= slack);
        for fit in [Fit::Aligned, Fit::Oriented] {
            let capsule = fit_capsule(&points, fit).unwrap();
            prop_assert!(outside(&capsule, &points, past_shape) <= slack);
            // A capsule of no length is a ball: never larger than the best ball.
            prop_assert!(volume(&capsule.solid) <= volume(&ball.solid) * real(1.001));
            let cylinder = fit_cylinder(&points, fit).unwrap();
            prop_assert!(outside(&cylinder, &points, past_cylinder) <= slack);
            let turn = cylinder.rotation;
            prop_assert!(turn.is_orthonormal() || Real::MANTISSA_DIGITS < 30);
            let [x, y, z] = [0, 1, 2].map(|i| at(turn.axis(i)));
            prop_assert!(x.cross(y).dot(z) > 0.99);
        }
        // Bits do not depend on the order.
        let mut back = points.clone();
        back.reverse();
        prop_assert_eq!(fit_box(&back, Fit::Oriented).unwrap(), oriented);
        prop_assert_eq!(fit_ball(&back).unwrap(), ball);
        prop_assert_eq!(
            fit_cylinder(&back, Fit::Oriented).unwrap(),
            fit_cylinder(&points, Fit::Oriented).unwrap()
        );
    }

    #[test]
    fn oriented_box_of_a_turned_cube_is_the_cube(
        half in [0.05_f64..2.0, 0.05_f64..2.0, 0.05_f64..2.0],
        cube in any::<bool>(),
        seed in any::<u64>(),
    ) {
        let mut half = half.map(real);
        if cube {
            half = [half[0]; 3];
        }
        let mut rng = Pcg32::new(seed, 8);
        let turn = turned(&mut rng);
        let points: Vec<_> = (0..8)
            .map(|i| {
                let side = |bit: usize| if i & (1 << bit) == 0 { -half[bit] } else { half[bit] };
                let p = turn.apply([side(0), side(1), side(2)]);
                [p[0] + 5.0, p[1], p[2] - 1.0]
            })
            .collect();
        let fitted = fit_box(&points, Fit::Oriented).unwrap();
        let Shape::Box { half: found } = fitted.solid else {
            return Err(TestCaseError::fail("no box"));
        };
        let slack = if Real::MANTISSA_DIGITS > 30 { 1e-12 } else { 1e-5 };
        let sorted = |mut sizes: [Real; 3]| {
            sizes.sort_by(Real::total_cmp);
            sizes
        };
        for (a, b) in sorted(found).into_iter().zip(sorted(half)) {
            prop_assert!(near(a, b, slack), "{found:?} {half:?}");
        }
        prop_assert!((at(fitted.position) - Vec3::new(5.0, 0.0, -1.0)).length() < slack);
    }

    #[test]
    fn the_ball_is_the_least_one(count in 1_usize..8, flat in any::<bool>(), seed in any::<u64>()) {
        let half = if flat { [1.0, 0.0, 2.0] } else { [1.0, 1.0, 1.0] };
        let points = cloud(half, count, seed);
        let Shape::Ball { radius } = fit_ball(&points).unwrap().solid else {
            return Err(TestCaseError::fail("no ball"));
        };
        // No smaller ball holds them: its centre is in the hull of the points it touches, so
        // moving the centre any way makes some point farther.
        let centre = at(fit_ball(&points).unwrap().position);
        let mut rng = Pcg32::new(seed, 6);
        for step in [1e-3, 1e-2, 0.1] {
            for _ in 0..40 {
                let moved = centre + at(turned(&mut rng).axis(0)) * real(step);
                let far = points.iter().map(|p| (at(*p) - moved).length());
                let far = far.fold(0.0, Real::max);
                prop_assert!(far > radius - 64.0 * SLACK, "{far} {radius}");
            }
        }
    }
}

/// Points on the skin of a capsule or a cylinder along x, y or z.
fn skin(axis: usize, half_height: Real, radius: Real, round_ends: bool) -> Vec<[Real; 3]> {
    let mut points = Vec::new();
    for i in 0..24 {
        let (sin, cos) = (real(i) * real(std::f64::consts::PI / 12.0)).sin_cos();
        for end in [-1.0, 1.0] {
            points.push([radius * cos, end * half_height, radius * sin]);
        }
    }
    if round_ends {
        points.push([0.0, half_height + radius, 0.0]);
        points.push([0.0, -half_height - radius, 0.0]);
    }
    for p in &mut points {
        // Local y becomes `axis`.
        p.rotate_left((4 - axis) % 3);
    }
    points
}

#[test]
fn a_wheel_and_a_pill_are_found_along_each_axis() {
    let slack = if Real::MANTISSA_DIGITS > 30 {
        1e-9
    } else {
        1e-4
    };
    let mut rng = Pcg32::new(2, 2);
    for axis in 0..3 {
        for (half_height, radius) in [(0.1, 0.5), (1.5, 0.4)] {
            let wheel = skin(axis, half_height, radius, false);
            let fitted = fit_cylinder(&wheel, Fit::Aligned).unwrap();
            assert!(near(fitted.solid.radius(), radius, slack), "{fitted:?}");
            assert!(near(fitted.solid.half_height(), half_height, slack));
            assert!(near(fitted.rotation.axis(1)[axis].abs(), 1.0, slack));
        }
        let pill = skin(axis, 1.5, 0.4, true);
        let turn = turned(&mut rng);
        let lying: Vec<_> = pill.iter().map(|p| turn.apply(*p)).collect();
        // Along the axes it is found exactly; turned, by a side of its hull, which is near.
        for (points, fit, slack) in [(pill, Fit::Aligned, slack), (lying, Fit::Oriented, 0.02)] {
            let Shape::Capsule {
                half_height,
                radius,
            } = fit_capsule(&points, fit).unwrap().solid
            else {
                panic!("no capsule");
            };
            assert!(near(radius, 0.4, slack), "{radius}");
            assert!(near(half_height, 1.5, slack), "{half_height}");
        }
    }
}

/// The corners of a box with these half extents.
fn corners(half: [Real; 3]) -> Vec<[Real; 3]> {
    let side = |i: usize, bit: usize| {
        if i & (1 << bit) == 0 {
            -half[bit]
        } else {
            half[bit]
        }
    };
    (0..8)
        .map(|i| [side(i, 0), side(i, 1), side(i, 2)])
        .collect()
}

#[test]
fn of_solids_as_small_the_one_along_the_axes_is_taken() {
    let cube = corners([1.0; 3]);
    let turned = |rotation: Rotation<3>| !rotation.is_identity();
    assert!(!turned(fit_box(&cube, Fit::Oriented).unwrap().rotation));
    assert!(!turned(
        fit_cylinder(&cube, Fit::Oriented).unwrap().rotation
    ));
    let mut star = Vec::new();
    for i in 0..3 {
        for end in [-1.0, 1.0] {
            let mut p = [0.0; 3];
            p[i] = end;
            star.push(p);
        }
    }
    let ball = fit_capsule(&star, Fit::Oriented).unwrap();
    assert!(!turned(ball.rotation));
    assert_eq!(ball.solid, Shape::capsule(0.0, 1.0));
}

#[test]
fn the_cylinder_lies_along_the_axis_where_it_is_least() {
    let mut rng = Pcg32::new(12, 12);
    for _ in 0..200 {
        let half = [0, 1, 2].map(|_| 0.05 + real(rng.next_f64()) * 2.0);
        let found = fit_cylinder(&corners(half), Fit::Aligned).unwrap().solid;
        let size = |radius_squared: Real, half_height: Real| radius_squared * half_height;
        let along = |i: usize| {
            let [a, b] = [half[(i + 1) % 3], half[(i + 2) % 3]];
            size(a * a + b * b, half[i])
        };
        let least = along(0).min(along(1)).min(along(2));
        let found = size(found.radius() * found.radius(), found.half_height());
        assert!(near(found / least, 1.0, 1e-5), "{half:?}");
    }
}

#[test]
fn a_turned_sheet_of_any_size_gets_its_own_sides() {
    let mut rng = Pcg32::new(13, 13);
    for size in [2e-4, 0.01, 1.0, 100.0, 1e7] {
        for round in 0..8 {
            // Also turned around y alone, where the normal has a part that is zero.
            let turn = if round == 0 {
                Rotation::from_quaternion([0.0, 0.3, 0.0, 0.9])
            } else {
                turned(&mut rng)
            };
            let sheet = corners([size, 0.0, 0.4 * size]);
            let points: Vec<_> = sheet.iter().map(|p| turn.apply(*p)).collect();
            let Shape::Box { mut half } = fit_box(&points, Fit::Oriented).unwrap().solid else {
                panic!("no box");
            };
            half.sort_by(Real::total_cmp);
            assert!(half[0] <= 1e-6 * size + SMALLEST, "{size} {half:?}");
            assert!(near(half[1] / size, 0.4, 1e-5), "{size} {half:?}");
            assert!(near(half[2] / size, 1.0, 1e-5), "{size} {half:?}");
        }
    }
}

#[test]
fn a_box_around_a_line_lies_along_it() {
    let mut rng = Pcg32::new(15, 15);
    for _ in 0..200 {
        let along = at(turned(&mut rng).axis(0));
        let line: Vec<_> = (0..7).map(|i| (along * real(i)).to_array()).collect();
        let fitted = fit_box(&line, Fit::Oriented).unwrap();
        let [x, y, z] = [0, 1, 2].map(|i| at(fitted.rotation.axis(i)));
        let slack = if Real::MANTISSA_DIGITS > 30 {
            1e-9
        } else {
            1e-5
        };
        assert!(x.dot(y).abs().max(y.dot(z).abs()).max(z.dot(x).abs()) < slack);
        let Shape::Box { mut half } = fitted.solid else {
            panic!("no box");
        };
        half.sort_by(Real::total_cmp);
        assert!(half[1] < 1e-5 && near(half[2], 3.0, 1e-5), "{half:?}");
    }
}

#[test]
fn a_line_nearly_along_an_axis_has_a_true_turn() {
    for axis in 0..3 {
        let line: Vec<_> = (0..5)
            .map(|i| {
                let mut p = [real(i) * 2500.0, 0.0, 0.0];
                p[1] = p[0] * 1e-9;
                p.rotate_right(axis);
                p
            })
            .collect();
        let turn = fit_box(&line, Fit::Oriented).unwrap().rotation;
        assert!(turn.is_orthonormal(), "{turn:?}");
    }
}

#[test]
fn a_cloud_without_a_volume_has_the_thinnest_solids() {
    let line: Vec<_> = (0..5).map(|i| [real(i), real(i), 1.0]).collect();
    let clouds = [
        vec![[1.0, 2.0, 3.0]; 3],
        line,
        cloud([1.0, 0.0, 1.0], 30, 1),
    ];
    for points in clouds {
        for fit in [Fit::Aligned, Fit::Oriented] {
            let Shape::Box { half } = fit_box(&points, fit).unwrap().solid else {
                panic!("no box");
            };
            assert!(half.iter().all(|h| *h >= SMALLEST), "{half:?}");
            assert!(fit_cylinder(&points, fit).is_ok());
            assert!(fit_capsule(&points, fit).is_ok());
        }
        let Shape::Ball { radius } = fit_ball(&points).unwrap().solid else {
            panic!("no ball");
        };
        assert!(radius >= SMALLEST);
    }
    // A turned sheet gets a thin box, and a line one along it.
    let sheet = fit_box(&cloud([1.0, 0.0, 1.0], 30, 1), Fit::Oriented).unwrap();
    let Shape::Box { half } = sheet.solid else {
        panic!("no box");
    };
    assert!(half[0].min(half[1]).min(half[2]) <= 1e-5, "{half:?}");
}

#[test]
fn a_cloud_without_points_or_with_a_bad_one_is_a_coded_error() {
    let clouds: [&[[Real; 3]]; 4] = [
        &[],
        &[[0.0; 3], [Real::NAN, 0.0, 0.0]],
        &[[0.0, Real::INFINITY, 0.0]],
        &[[0.0, 0.0, 2.0 * LARGEST]],
    ];
    for (points, words) in clouds
        .iter()
        .zip(["no point", "point 1", "point 0", "too far"])
    {
        for fit in [Fit::Aligned, Fit::Oriented] {
            let errors = [
                fit_ball(points).err(),
                fit_box(points, fit).err(),
                fit_capsule(points, fit).err(),
                fit_cylinder(points, fit).err(),
            ];
            for error in errors {
                let text = error.map(|e| e.to_string()).unwrap_or_default();
                assert!(
                    text.contains("ATL-COLL-0011") && text.contains(words),
                    "{text}"
                );
            }
        }
    }
}

#[test]
fn a_fit_far_away_is_the_one_at_the_origin() {
    let (far, grid) = if Real::MANTISSA_DIGITS > 30 {
        (real(1e9), 1024.0)
    } else {
        (64.0, 128.0)
    };
    let near: Vec<_> = cloud([1.0, 0.3, 0.6], 50, 3)
        .into_iter()
        .map(|p| p.map(|x| (x * grid).round() / grid))
        .collect();
    let there: Vec<_> = near.iter().map(|p| p.map(|x| x + far)).collect();
    let same = |a: Fitted<Shape<3>>, b: Fitted<Shape<3>>| {
        assert_eq!((a.solid, a.rotation), (b.solid, b.rotation));
        let moved = at(b.position) - at(a.position) - Vec3::splat(far);
        assert!(moved.abs().max_element() <= 2.0 * far * Real::EPSILON);
    };
    same(fit_ball(&near).unwrap(), fit_ball(&there).unwrap());
    for fit in [Fit::Aligned, Fit::Oriented] {
        same(fit_box(&near, fit).unwrap(), fit_box(&there, fit).unwrap());
        same(
            fit_capsule(&near, fit).unwrap(),
            fit_capsule(&there, fit).unwrap(),
        );
    }
}
