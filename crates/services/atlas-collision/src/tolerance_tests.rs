//! The tolerances of the closest points and of the ball sweep against an independent answer, in
//! either precision: segments near parallel, and balls that pass a box close by.

use atlas_math::{Pcg32, Real};

use crate::geometry::{add_scaled, closest_between_segments, dot, sub};
use crate::test_real::real;
use crate::Shape;

type Vec3 = [Real; 3];

/// The larger of the two in `f32`, the smaller in `f64`.
fn by_precision(double: f64, single: f64) -> Real {
    if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        real(double)
    } else {
        real(single)
    }
}

fn within(rng: &mut Pcg32, reach: f64) -> Real {
    real((rng.next_f64() * 2.0 - 1.0) * reach)
}

fn direction(rng: &mut Pcg32) -> Vec3 {
    loop {
        let v = [within(rng, 1.0), within(rng, 1.0), within(rng, 1.0)];
        let length = dot(&v, &v).sqrt();
        if length > 0.1 && length <= 1.0 {
            return v.map(|x| x / length);
        }
    }
}

#[test]
fn near_parallel_segments_are_as_close_as_a_search_finds_them() {
    let mut rng = Pcg32::new(7, 1);
    for angle in [0.0, 1.0e-7, 1.0e-5, 1.0e-4, 1.0e-3, 1.0e-2, 0.3] {
        for length in [1.0, 10.0, 50.0] {
            for _ in 0..60 {
                let (way, aside) = (direction(&mut rng), direction(&mut rng));
                let p1 = [0, 1, 2].map(|_| within(&mut rng, length));
                let d1 = way.map(|x| x * real(length));
                let slide = within(&mut rng, length);
                let gap = direction(&mut rng).map(|x| x * 0.5);
                let p2 = add_scaled(&add_scaled(&p1, slide, &way), 1.0, &gap);
                let d2 = add_scaled(&way, real(angle), &aside).map(|x| x * real(length));
                let distance = |s: Real, t: Real| {
                    let apart = sub(&add_scaled(&p1, s, &d1), &add_scaled(&p2, t, &d2));
                    dot(&apart, &apart).sqrt()
                };
                let (s, t) = closest_between_segments(&p1, &d1, &p2, &d2);
                assert!((0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t));
                let steps = 100_u16;
                let share = |k: u16| Real::from(k) / Real::from(steps);
                let searched = (0..=steps)
                    .flat_map(|i| (0..=steps).map(move |j| (i, j)))
                    .map(|(i, j)| distance(share(i), share(j)))
                    .fold(Real::INFINITY, Real::min);
                let slack = by_precision(1.0e-6, 5.0e-4) * real(length);
                assert!(
                    distance(s, t) <= searched + slack,
                    "angle {angle}, length {length}: {} against {searched}",
                    distance(s, t)
                );
            }
        }
    }
}

#[test]
fn a_swept_ball_touches_a_box_exactly_when_it_comes_near_enough() {
    let mut rng = Pcg32::new(11, 1);
    let (mut touched, mut passed) = (0, 0);
    for round in 0..3000 {
        let far = [2.0, 30.0, 300.0][round % 3];
        let half = [0, 1, 2].map(|_| real(0.05 + rng.next_f64() * 2.0));
        let radius = real(rng.next_f64() * 0.5);
        let aim = [0, 1, 2].map(|_| within(&mut rng, 3.0));
        let way = direction(&mut rng);
        let origin = add_scaled(&aim, -real(far + 10.0), &way);
        let end = real(2.0 * far + 24.0);
        let gap = |t: Real| {
            let p = add_scaled(&origin, t, &way);
            let outside = [0, 1, 2].map(|i| (p[i].abs() - half[i]).max(0.0));
            dot(&outside, &outside).sqrt() - radius
        };
        // The distance is convex along the way: its least value by halving the search.
        let (mut lo, mut hi) = (0.0, end);
        for _ in 0..200 {
            let third = (hi - lo) / 3.0;
            if gap(lo + third) < gap(hi - third) {
                hi -= third;
            } else {
                lo += third;
            }
        }
        let least = gap(0.5 * (lo + hi));
        let slack = by_precision(1.0e-9, 2.0e-6) * end;
        let hit = Shape::<3>::cuboid(half).sweep_ball([0.0; 3], origin, way, radius, end);
        if least > slack {
            passed += 1;
            assert_eq!(hit, None, "round {round}: it passes {least} away");
        } else if least < -slack {
            touched += 1;
            let t = hit.unwrap_or(Real::NAN);
            assert!(
                gap(t).abs() <= slack,
                "round {round}: at {t}, gap {}",
                gap(t)
            );
            assert!(
                gap(t - 4.0 * slack) > -slack,
                "round {round}: the first touch"
            );
        }
    }
    assert!(touched > 500 && passed > 500, "{touched} {passed}");
}
