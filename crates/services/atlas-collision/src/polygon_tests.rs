//! Rounded polygons against the shapes they stand for, and against slow sums and walks.

#![expect(clippy::float_cmp, reason = "the compared values are exact")]

use atlas_math::{Pcg32, Real, Vec2};

use super::Polygon;
use crate::precision::wide;
use crate::test_real::{real, tol};
use crate::{Rotation, Shape};

/// Random numbers that are the same in every run.
pub(crate) struct Dice(Pcg32);

impl Dice {
    pub(crate) fn new(seed: u64) -> Self {
        Self(Pcg32::new(seed, 2))
    }

    pub(crate) fn between(&mut self, low: Real, high: Real) -> Real {
        low + (high - low) * real(self.0.next_u32() >> 8) / 16_777_216.0
    }

    pub(crate) fn below(&mut self, count: u32) -> u32 {
        self.0.next_u32() % count
    }

    pub(crate) fn place(&mut self, reach: Real) -> [Real; 2] {
        [self.between(-reach, reach), self.between(-reach, reach)]
    }

    pub(crate) fn turn(&mut self) -> Rotation<2> {
        Rotation::from_angle(self.between(-4.0, 4.0))
    }

    /// One to eight corners with a middle anywhere near the origin, every third one sharp.
    pub(crate) fn polygon(&mut self) -> Polygon {
        for _ in 0..1_000 {
            let count = 1 + self.below(8);
            let (middle, size) = (self.place(0.5), self.place(1.0));
            let mut angles: Vec<Real> = (0..count).map(|_| self.between(0.0, 6.25)).collect();
            angles.sort_by(Real::total_cmp);
            let corners: Vec<[Real; 2]> = angles
                .iter()
                .map(|angle| {
                    let [x, y] = Rotation::from_angle(*angle).axis(0);
                    [middle[0] + size[0] * x, middle[1] + size[1] * y]
                })
                .collect();
            let sharp = count > 2 && self.below(3) == 0;
            let radius = if sharp { 0.0 } else { self.between(0.01, 0.4) };
            if let Ok(polygon) = Polygon::new(&corners, radius) {
                return polygon;
            }
        }
        panic!("no polygon in a thousand outlines");
    }
}

/// How far `p` is from the core of `polygon`, 0 inside: every side and corner is asked.
pub(crate) fn from_core(polygon: &Polygon, p: Vec2) -> Real {
    let corners = polygon.corners();
    let mut inside = corners.len() > 2;
    let mut least = Real::INFINITY;
    for (i, a) in corners.iter().enumerate() {
        let along = corners[(i + 1) % corners.len()] - *a;
        inside &= along.perp_dot(p - *a) >= 0.0;
        let square = along.length_squared();
        let part = if square > 0.0 {
            (along.dot(p - *a) / square).clamp(0.0, 1.0)
        } else {
            0.0
        };
        least = least.min(p.distance(*a + part * along));
    }
    if inside {
        0.0
    } else {
        least
    }
}

fn polygon(corners: &[[Real; 2]], radius: Real) -> Polygon {
    Polygon::new(corners, radius).unwrap()
}

fn near(a: Real, b: Real, most: f64) -> bool {
    (a - b).abs() <= tol(most)
}

#[test]
fn a_capsule_is_two_corners_and_a_radius() {
    let capsule = Polygon::try_from(Shape::capsule(0.5, 0.25)).unwrap();
    let corners = [Vec2::new(0.0, -0.5), Vec2::new(0.0, 0.5)];
    assert_eq!(capsule.corners(), corners);
    assert_eq!(capsule.radius(), 0.25);
    let circle = Polygon::try_from(Shape::ball(0.25)).unwrap();
    assert_eq!(
        (circle.corners(), circle.radius()),
        (&[Vec2::ZERO][..], 0.25)
    );
    // A capsule without a length is a circle.
    let short = Polygon::try_from(Shape::capsule(0.0, 0.25)).unwrap();
    assert_eq!(short, circle);
    let half = Shape::cuboid([1.0, 0.5]);
    let corners = [[-1.0, -0.5], [1.0, -0.5], [1.0, 0.5], [-1.0, 0.5]];
    assert_eq!(Polygon::try_from(half).unwrap(), polygon(&corners, 0.0));
}

#[test]
fn a_shape_without_a_size_is_no_polygon() {
    for shape in [
        Shape::ball(0.0),
        Shape::ball(Real::NAN),
        Shape::cuboid([1.0, 0.0]),
        Shape::cuboid([Real::INFINITY, 1.0]),
        Shape::capsule(1.0, 0.0),
        Shape::capsule(1e-7, 1.0),
    ] {
        let error = Polygon::try_from(shape).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-COLL-0010", "{shape:?}");
    }
}

/// What is said about an outline that is refused.
fn refused(corners: &[[Real; 2]], radius: Real) -> String {
    let error = Polygon::new(corners, radius).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-COLL-0010");
    error.to_string()
}

#[test]
fn an_outline_that_is_not_convex_is_refused_with_its_corner() {
    let mut arrow = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [1.5, 0.5]];
    for first in 0..4 {
        let corner = (3 + 4 - first) % 4;
        let told = refused(&arrow, 0.0);
        assert!(
            told.contains(&format!("not convex at corner {corner}")),
            "{told}"
        );
        let mut other_way = arrow;
        other_way.reverse();
        let told = refused(&other_way, 0.1);
        let corner = 3 - corner;
        assert!(
            told.contains(&format!("not convex at corner {corner}")),
            "{told}"
        );
        arrow.rotate_left(1);
    }
    // Every corner of a star turns the same way, but its sides cross.
    let star: Vec<[Real; 2]> = (0..5_u8)
        .map(|i| Rotation::from_angle(real(i) * 2.513_274).axis(0))
        .collect();
    let told = refused(&star, 0.0);
    assert!(told.contains("not convex at corner 3"), "{told}");
}

#[test]
fn an_outline_without_an_area_is_refused_with_its_corner() {
    for (corners, problem) in [
        (
            &[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]][..],
            "too thin at corner 1",
        ),
        (
            &[[0.0, 0.0], [1.0, 0.0], [0.5, 1e-8]],
            "too thin at corner 1",
        ),
        (
            &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.5, 1.0], [0.0, 1.0]],
            "too thin at corner 3",
        ),
        (
            &[[0.0, 0.0], [1.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            "corner 2 where corner 1 is",
        ),
        (
            &[[1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [1.0, 0.0]],
            "corner 0 where corner 3 is",
        ),
        (&[[3.0, 3.0], [3.0, 3.0]], "too small"),
        (&[[0.0, 0.0], [1e-7, 0.0], [0.0, 1e-7]], "too small"),
    ] {
        let told = refused(corners, 0.5);
        assert!(told.contains(problem), "{told}: not {problem}");
    }
}

#[test]
fn how_thin_an_outline_may_be_goes_with_its_size() {
    let sliver = |long: Real, high: Real| [[0.0, 0.0], [long, 0.0], [0.5 * long, high]];
    let thin = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        1e-5
    } else {
        1e-3
    };
    for long in [1e-3, 1.0, 1e5] {
        assert!(Polygon::new(&sliver(long, thin * long), 0.0).is_ok());
        assert!(refused(&sliver(long, 0.01 * thin * long), 0.0).contains("too thin"));
    }
    assert!(Polygon::new(&[[0.0, 0.0], [1e-6, 0.0]], 1.0).is_ok());
}

#[test]
fn a_count_a_number_or_a_radius_out_of_range_is_refused() {
    let ring = |count: u8| -> Vec<[Real; 2]> {
        let turn = |i| real(i) * std::f64::consts::TAU as Real / real(count);
        (0..count)
            .map(|i| Rotation::from_angle(turn(i)).axis(0))
            .collect()
    };
    assert_eq!(polygon(&ring(8), 0.0).corners().len(), 8);
    assert!(refused(&ring(9), 0.0).contains("has 9 corners"));
    assert!(refused(&[], 1.0).contains("has 0 corners"));
    let square = |x: Real| [[0.0, 0.0], [1.0, 0.0], [1.0, x], [0.0, 1.0]];
    assert!(refused(&square(Real::NAN), 0.0).contains("corner 2 that is not a number"));
    assert!(refused(&square(2e9), 0.0).contains("corner 2 too far from its origin"));
    assert_eq!(polygon(&[[1e9, 0.0]], 1e9).radius(), 1e9);
    for radius in [-0.1, 2e9, Real::NAN, Real::INFINITY] {
        let told = refused(&square(1.0), radius);
        assert!(told.contains(&format!("a radius of {radius}")), "{told}");
    }
    for corners in [&[[0.0, 0.0]][..], &[[0.0, 0.0], [1.0, 0.0]]] {
        assert!(refused(corners, 0.0).contains("a radius of 0"));
        assert_eq!(polygon(corners, 1e-6).radius(), 1e-6);
    }
    assert_eq!(polygon(&square(1.0), 0.0).radius(), 0.0);
}

#[test]
fn an_outline_is_kept_counter_clockwise_from_its_first_corner() {
    let around = [[0.0, 0.0], [3.0, 0.0], [3.0, 1.0], [0.0, 2.0]];
    let clockwise = [around[0], around[3], around[2], around[1]];
    assert_eq!(polygon(&around, 0.5), polygon(&clockwise, 0.5));
    assert_eq!(
        polygon(&clockwise, 0.5).corners(),
        around.map(Vec2::from_array)
    );
}

/// The area, the middle and the turning moment of the outline, drawn with many small sides.
fn slow_mass(polygon: &Polygon) -> [f64; 4] {
    let steps = 40_000_u32;
    let corners = polygon.corners();
    let outline: Vec<[f64; 2]> = (0..steps)
        .map(|i| {
            let (sin, cos) = (f64::from(i) * std::f64::consts::TAU / f64::from(steps)).sin_cos();
            let far = |c: &&Vec2| wide(c.x) * cos + wide(c.y) * sin;
            let corner = corners
                .iter()
                .max_by(|a, b| far(a).total_cmp(&far(b)))
                .unwrap();
            let radius = wide(polygon.radius());
            [wide(corner.x) + radius * cos, wide(corner.y) + radius * sin]
        })
        .collect();
    let mut sums = [0.0; 4];
    for (i, [ax, ay]) in outline.iter().enumerate() {
        let [bx, by] = outline[(i + 1) % outline.len()];
        let cross = ax * by - ay * bx;
        sums[0] += cross / 2.0;
        sums[1] += cross * (ax + bx) / 6.0;
        sums[2] += cross * (ay + by) / 6.0;
        sums[3] += cross * (ax * ax + ax * bx + bx * bx + ay * ay + ay * by + by * by) / 12.0;
    }
    let [area, x, y, about_origin] = sums;
    let (x, y) = (x / area, y / area);
    [area, x, y, about_origin - area * (x * x + y * y)]
}

#[test]
fn the_mass_is_that_of_the_whole_rounded_outline() {
    let mut dice = Dice::new(1);
    for _ in 0..60 {
        let polygon = dice.polygon();
        let slow = slow_mass(&polygon);
        let mass = polygon.mass(2.0);
        let fast = [
            mass.mass / 2.0,
            mass.center.x,
            mass.center.y,
            mass.inertia / 2.0,
        ];
        for (fast, slow) in fast.into_iter().zip(slow) {
            assert!(near(fast, slow as Real, 1e-6), "{fast} {slow} {polygon:?}");
        }
    }
}

#[test]
fn the_mass_of_a_circle_a_box_and_a_capsule_are_the_known_ones() {
    let pi = std::f64::consts::PI as Real;
    let of = |shape| Polygon::try_from(shape).unwrap().mass(3.0);
    let circle = of(Shape::ball(2.0));
    assert!(near(circle.mass, 12.0 * pi, 1e-12) && near(circle.inertia, 24.0 * pi, 1e-12));
    let block = of(Shape::cuboid([1.0, 2.0]));
    assert!(near(block.mass, 24.0, 1e-12) && near(block.inertia, 40.0, 1e-12));
    let capsule = of(Shape::capsule(1.0, 0.5));
    assert!(near(capsule.mass, 3.0 * (2.0 + 0.25 * pi), 1e-12));
    for mass in [circle, block, capsule] {
        assert!(mass.center.length() <= tol(1e-15), "{mass:?}");
    }
    // The middle of a body far from its origin costs nothing: it is told from a corner.
    let far = polygon(
        &[[1e6, 0.0], [1e6 + 2.0, 0.0], [1e6 + 2.0, 4.0], [1e6, 4.0]],
        0.0,
    );
    let far = far.mass(3.0);
    assert!(
        near(far.inertia, 40.0, 1e-12) && near(far.center.x, 1e6 + 1.0, 1e-9),
        "{far:?}"
    );
}

/// A shape and the same as a polygon.
fn same(dice: &mut Dice) -> (Shape<2>, Polygon) {
    let [x, y] = [dice.between(0.05, 1.0), dice.between(0.05, 1.0)];
    let shape = [Shape::ball(x), Shape::cuboid([x, y]), Shape::capsule(x, y)];
    let shape = shape[dice.below(3) as usize];
    (shape, Polygon::try_from(shape).unwrap())
}

#[test]
fn a_shape_as_a_polygon_has_its_box_its_points_and_its_rays() {
    let mut dice = Dice::new(2);
    let (mut inside, mut hits) = (0, 0);
    for _ in 0..20_000 {
        let (shape, polygon) = same(&mut dice);
        let (at, turn) = (dice.place(3.0), dice.turn());
        let (one, other) = (shape.aabb_posed(at, &turn), polygon.aabb_posed(at, &turn));
        for i in 0..2 {
            assert!(near(one.min[i], other.min[i], 1e-14), "{one:?} {other:?}");
            assert!(near(one.max[i], other.max[i], 1e-14), "{one:?} {other:?}");
        }
        let point = [
            at[0] + dice.between(-1.5, 1.5),
            at[1] + dice.between(-1.5, 1.5),
        ];
        let holds = polygon.contains_point_posed(at, &turn, point);
        assert_eq!(
            holds,
            shape.contains_point_posed(at, &turn, point),
            "{shape:?}"
        );
        inside += u32::from(holds);
        let (from, way) = (dice.place(5.0), dice.place(1.0));
        let one = shape.ray_cast_posed(at, &turn, from, way, 6.0);
        let other = polygon.ray_cast_posed(at, &turn, from, way, 6.0);
        match (one, other) {
            (Some(one), Some(other)) => {
                hits += 1;
                // A ray that nearly grazes a round side loses half its digits in both.
                assert!(near(one, other, 1e-6), "{one} {other} {shape:?}");
            }
            (one, other) => assert_eq!(one, other, "{shape:?} {at:?} {turn:?} {from:?} {way:?}"),
        }
    }
    assert!(
        inside > 3_000 && hits > 1_000,
        "{inside} inside, {hits} hits"
    );
}

#[test]
fn a_ray_stops_at_the_first_point_of_a_rounded_outline() {
    let mut dice = Dice::new(3);
    let (mut hits, mut within) = (0, 0);
    for _ in 0..4_000 {
        let polygon = dice.polygon();
        let (at, turn) = (dice.place(2.0), dice.turn());
        let (from, way) = (dice.place(3.0), dice.place(1.0));
        let local = |t: Real| {
            let p = [0, 1].map(|i| from[i] + t * way[i] - at[i]);
            Vec2::from_array(turn.apply_inverse(p))
        };
        let gap = |t: Real| from_core(&polygon, local(t)) - polygon.radius();
        let found = polygon.ray_cast_posed(at, &turn, from, way, 5.0);
        assert_eq!(
            found == Some(0.0),
            polygon.contains_point_posed(at, &turn, from)
        );
        let end = found.unwrap_or(5.0);
        for i in 0..200_u8 {
            let t = end * real(i) / 200.0;
            assert!(
                gap(t) >= -tol(1e-12) || found == Some(0.0),
                "in at {t}, not {found:?}"
            );
        }
        match found {
            Some(0.0) => within += 1,
            Some(t) => {
                hits += 1;
                assert!(near(gap(t), 0.0, 1e-12), "{t}: {} off {polygon:?}", gap(t));
                assert_eq!(
                    polygon.ray_cast_posed(at, &turn, from, way, 0.999 * t),
                    None
                );
            }
            None => {}
        }
    }
    assert!(hits > 200 && within > 50, "{hits} hits, {within} inside");
}

#[test]
fn a_ray_along_a_side_or_past_an_end_is_answered() {
    let id = Rotation::identity();
    let capsule = Polygon::try_from(Shape::capsule(1.0, 0.5)).unwrap();
    let cast = |p: &Polygon, from, way| p.ray_cast_posed([0.0; 2], &id, from, way, 100.0);
    // Along the axis: the round end; beside it: the round end nearer; outside: nothing.
    assert_eq!(cast(&capsule, [0.0, 5.0], [0.0, -1.0]), Some(3.5));
    assert_eq!(cast(&capsule, [0.0, -5.0], [0.0, 2.0]), Some(1.75));
    assert_eq!(cast(&capsule, [0.0, 5.0], [0.0, 1.0]), None);
    assert_eq!(cast(&capsule, [0.6, 5.0], [0.0, -1.0]), None);
    assert_eq!(cast(&capsule, [0.6, 0.0], [0.0, -1.0]), None);
    let square = Polygon::try_from(Shape::cuboid([1.0; 2])).unwrap();
    assert_eq!(cast(&square, [-5.0, 1.0], [1.0, 0.0]), Some(4.0));
    assert_eq!(cast(&square, [-5.0, 1.1], [1.0, 0.0]), None);
    // Between the two planes of a corner, but past its round end.
    let rounded = polygon(&[[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]], 0.5);
    assert_eq!(cast(&rounded, [1.45, 1.45], [1.0, 1.0]), None);
    assert_eq!(cast(&rounded, [1.45, 1.45], [1.0, -1.0]), None);
    assert!(cast(&rounded, [1.45, 1.45], [-1.0, -1.0]).is_some());
}

#[test]
fn a_question_that_is_not_finite_finds_nothing() {
    let id = Rotation::identity();
    let square = Polygon::try_from(Shape::cuboid([1.0; 2])).unwrap();
    let nan = [Real::NAN, 0.0];
    assert!(!square.contains_point_posed([0.0; 2], &id, nan));
    let cast = |from, way| square.ray_cast_posed([0.0; 2], &id, from, way, 100.0);
    assert_eq!(cast(nan, [1.0, 0.0]), None);
    assert_eq!(cast([-5.0, 0.0], nan), None);
    assert_eq!(cast([-5.0, 0.0], [0.0; 2]), None);
    assert_eq!(cast([0.0; 2], [0.0; 2]), None);
    // Where the ray ends counts, and an end that is no number is no end.
    let end = |max_t| square.ray_cast_posed([0.0; 2], &id, [-5.0, 0.0], [1.0, 0.0], max_t);
    assert_eq!(
        (end(4.0), end(3.9), end(Real::NAN)),
        (Some(4.0), None, None)
    );
}

#[test]
fn a_question_far_away_has_the_same_answer() {
    // 1 000 000 km; places there are multiples of 2^-22 m, so what is between them is exact.
    let far = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        1e9
    } else {
        1.0
    };
    let grid = |x: Real| (x * 4_194_304.0).round() / 4_194_304.0;
    let mut dice = Dice::new(4);
    for _ in 0..2_000 {
        let (polygon, turn) = (dice.polygon(), dice.turn());
        let (at, from) = (dice.place(2.0).map(grid), dice.place(3.0).map(grid));
        let way = dice.place(1.0);
        let there = |p: [Real; 2]| p.map(|x| x + far);
        if there(from).map(|x| x - far) != from || there(at).map(|x| x - far) != at {
            continue;
        }
        assert_eq!(
            polygon.ray_cast_posed(at, &turn, from, way, 9.0),
            polygon.ray_cast_posed(there(at), &turn, there(from), way, 9.0)
        );
        assert_eq!(
            polygon.contains_point_posed(at, &turn, from),
            polygon.contains_point_posed(there(at), &turn, there(from))
        );
    }
}
