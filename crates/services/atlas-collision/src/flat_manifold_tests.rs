//! The points of a contact in the plane against a slow method that tries every side and every
//! pair of corners, and against pairs whose points are known.

#![expect(clippy::float_cmp, reason = "the compared values are exact")]

use atlas_math::{Real, Vec2};

use super::{flat_manifold, FlatManifold, FlatSpot};
use crate::polygon::tests::{from_core, Dice};
use crate::test_real::{real, tol};
use crate::{contact_posed, Polygon, Rotation, Shape};

const MARGIN: Real = 0.02;

type Turned<'a> = (&'a Polygon, &'a Rotation<2>);

fn vec(v: [Real; 2]) -> Vec2 {
    Vec2::from_array(v)
}

/// The corners from the centre of the first solid.
fn corners((polygon, turn): Turned<'_>, offset: Vec2) -> Vec<Vec2> {
    let place = |c: &Vec2| offset + vec(turn.apply(c.to_array()));
    polygon.corners().iter().map(place).collect()
}

/// Across every side, both ways.
fn across(corners: &[Vec2]) -> Vec<Vec2> {
    let side = |i: usize| (corners[(i + 1) % corners.len()] - corners[i]).perp();
    let sides = (0..corners.len()).map(side);
    sides.flat_map(|n| [n, -n]).collect()
}

/// How far the cores are apart along `normal`, less than nothing when they overlap there.
fn gap(a: &[Vec2], b: &[Vec2], normal: Vec2) -> Real {
    let far = |a: &[Vec2], n: Vec2| a.iter().map(|p| p.dot(n)).fold(-Real::INFINITY, Real::max);
    -far(b, -normal) - far(a, normal)
}

/// The gap of two cores: of two convex outlines it is the greatest along any direction, and that
/// is across a side of one of them or from a corner to a corner. All of them are tried.
fn slow_gap(a: &[Vec2], b: &[Vec2]) -> Real {
    let mut ways = [
        across(a),
        across(b),
        vec![Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y],
    ]
    .concat();
    for p in a {
        ways.extend(b.iter().map(|q| *q - *p));
    }
    let ways = ways.into_iter().filter_map(Vec2::try_normalize);
    ways.map(|way| gap(a, b, way))
        .fold(-Real::INFINITY, Real::max)
}

/// The side that looks most along `normal`, as its two ends, and the cosine between them. `None`
/// when two sides look as much along it: either may carry the contact.
fn facing(corners: &[Vec2], normal: Vec2) -> Option<([Vec2; 2], Real)> {
    let side = |i: usize| {
        let ends = [corners[i], corners[(i + 1) % corners.len()]];
        let out = -(ends[1] - ends[0]).perp().normalize_or_zero();
        (ends, out.dot(normal))
    };
    let mut sides: Vec<_> = (0..corners.len()).map(side).collect();
    sides.sort_by(|x, y| y.1.total_cmp(&x.1));
    let tied = sides.len() > 1 && sides[0].1 - sides[1].1 < tol(ALONG);
    (!tied).then(|| sides[0])
}

/// The points along `normal` where the two sides that face each other begin and end together,
/// with the gap of the cores there; of one side, if the ends of it are in one place.
fn slow_points(sides: [[Vec2; 2]; 2], normal: Vec2) -> Vec<(Vec2, Real)> {
    let along = normal.perp();
    let place = |side: [Vec2; 2]| {
        let [p, q] = side.map(|p| p.dot(along));
        (p.min(q), p.max(q))
    };
    let ((a_low, a_high), (b_low, b_high)) = (place(sides[0]), place(sides[1]));
    let (low, high) = (a_low.max(b_low), a_high.min(b_high));
    let height = |[p, q]: [Vec2; 2], at: Real| {
        let long = (q - p).dot(along);
        let part = if long == 0.0 {
            0.0
        } else {
            (at - p.dot(along)) / long
        };
        p.lerp(q, part.clamp(0.0, 1.0)).dot(normal)
    };
    let point = |at: Real| {
        let [on_a, on_b] = sides.map(|side| height(side, at));
        (at * along + 0.5 * (on_a + on_b) * normal, on_b - on_a)
    };
    if high - low > tol(ALONG).sqrt() {
        vec![point(low), point(high)]
    } else {
        Vec::new()
    }
}

/// How near the fast answer is to the slow one.
const NEAR: f64 = 1e-12;

/// How near one the cosine is of a normal that is that of a side; an angle is its square root.
const ALONG: f64 = 1e-14;

/// Checks a pair against the slow method and gives how many points it has.
fn check(a: Turned<'_>, b: Turned<'_>, offset: Vec2) -> usize {
    let (outline_a, outline_b) = (corners(a, Vec2::ZERO), corners(b, offset));
    let radii = a.0.radius() + b.0.radius();
    let slow = slow_gap(&outline_a, &outline_b) - radii;
    let found = flat_manifold(a, b, offset, MARGIN);
    let what = || format!("{a:?} {b:?} {offset:?}: {found:?}, slow {slow}");
    let Some(found) = found else {
        assert!(slow >= MARGIN - tol(NEAR), "{}", what());
        return 0;
    };
    let normal = found.normal;
    assert!((normal.length() - 1.0).abs() < tol(1e-14), "{}", what());
    assert!(
        (gap(&outline_a, &outline_b, normal) - radii - slow).abs() < tol(NEAR),
        "{}",
        what()
    );
    let spots = found.spots();
    let least = spots
        .iter()
        .map(|s| s.separation)
        .fold(Real::INFINITY, Real::min);
    assert!((least - slow).abs() < tol(NEAR), "{}", what());
    for spot in spots {
        // Half the gap to each side is a point of each solid.
        let on = |(polygon, turn): Turned<'_>, from: Vec2, side: Real| {
            let p = spot.offset + 0.5 * side * spot.separation * normal - from;
            let off = from_core(polygon, vec(turn.apply_inverse(p.to_array())));
            assert!(off - polygon.radius() < tol(NEAR), "{off} {}", what());
        };
        on(a, Vec2::ZERO, -1.0);
        on(b, offset, 1.0);
        assert!(spot.separation < MARGIN, "{}", what());
    }
    // Where a side carries the contact, both ends of what the two sides share are told.
    // The same where two sides nearly face each other past the end of one, corner to corner.
    let sides = (facing(&outline_a, normal), facing(&outline_b, -normal));
    let (Some((of_a, one)), Some((of_b, other))) = sides else {
        return spots.len();
    };
    if one.max(other) > 1.0 - tol(ALONG) || one.min(other) > 0.9999 {
        let shift = 0.5 * (a.0.radius() - b.0.radius());
        for (point, apart) in slow_points([of_a, of_b], normal) {
            if apart - radii < MARGIN - tol(1e-9) {
                let at = point + shift * normal;
                let known = |s: &&FlatSpot| s.offset.distance(at) < tol(ALONG).sqrt();
                let spot = spots.iter().find(known);
                let spot = spot.unwrap_or_else(|| panic!("no {at}: {}", what()));
                assert!(
                    (spot.separation - apart + radii).abs() < tol(1e-9),
                    "{}",
                    what()
                );
            }
        }
    }
    spots.len()
}

/// A place for `b` where `gap` is about what is left between it and `a`.
fn beside(a: Turned<'_>, b: Turned<'_>, way: Vec2, left: Real) -> Vec2 {
    let radii = a.0.radius() + b.0.radius();
    let from = corners(a, Vec2::ZERO);
    let apart = |t: Real| slow_gap(&from, &corners(b, t * way)) - radii;
    let (mut low, mut high) = (0.0, 10.0);
    for _ in 0..50 {
        let middle = 0.5 * (low + high);
        if apart(middle) < left {
            low = middle;
        } else {
            high = middle;
        }
    }
    high * way
}

#[test]
fn every_flat_pair_equals_the_slow_method() {
    let mut dice = Dice::new(5);
    let mut counts = [0_u32; 3];
    for i in 0..30_000 {
        let (a, b) = (dice.polygon(), dice.polygon());
        let (turn_a, mut turn_b) = (dice.turn(), dice.turn());
        if i % 3 == 0 && a.corners().len() > 1 && b.corners().len() > 1 {
            // A side of one flat against a side of the other, but for a hair.
            let along = |p: &Polygon| (p.corners()[1] - p.corners()[0]).normalize();
            let (x, y) = (along(&a), -along(&b));
            let between =
                Rotation::from_matrix([[x.dot(y), -y.perp_dot(x)], [y.perp_dot(x), x.dot(y)]]);
            let hair = Rotation::from_angle([0.0, 1e-9, 1e-3][(i / 3) as usize % 3]);
            let turned = |v: Vec2| turn_a.apply(hair.apply(between.apply(v.to_array())));
            let (x, y) = (turned(Vec2::X), turned(Vec2::Y));
            turn_b = Rotation::from_matrix([[x[0], y[0]], [x[1], y[1]]]);
        }
        let (a, b) = ((&a, &turn_a), (&b, &turn_b));
        let offset = match i % 4 {
            0 => vec(dice.place(0.6)),
            1 => vec(dice.place(2.5)),
            _ => {
                let way = vec(dice.turn().axis(0));
                let left = dice.between(-0.03, 0.021);
                beside(a, b, way, if i % 8 == 2 { 0.0 } else { left })
            }
        };
        counts[check(a, b, offset)] += 1;
    }
    let [none, one, two] = counts;
    assert!(none > 3_000 && one > 5_000 && two > 5_000, "{counts:?}");
}

/// A manifold, bit for bit.
fn told(found: Option<FlatManifold>) -> Option<(Vec2, Vec<FlatSpot>)> {
    found.map(|m| (m.normal, m.spots().to_vec()))
}

#[test]
fn the_order_of_the_pair_does_not_matter() {
    let mut dice = Dice::new(6);
    let mut met = 0;
    for i in 0..20_000 {
        let (a, b) = (dice.polygon(), dice.polygon());
        let (turn_a, turn_b) = (dice.turn(), dice.turn());
        let offset = match i % 10 {
            0 => Vec2::ZERO,
            1 => Vec2::new(0.0, dice.between(-1.0, 1.0)),
            _ => vec(dice.place(1.2)),
        };
        let one = flat_manifold((&a, &turn_a), (&b, &turn_b), offset, MARGIN);
        let other = flat_manifold((&b, &turn_b), (&a, &turn_a), -offset, MARGIN);
        let Some(one) = one else {
            assert!(other.is_none());
            continue;
        };
        met += 1;
        let other = other.unwrap();
        assert_eq!(one.normal, -other.normal);
        assert_eq!(one.spots().len(), other.spots().len());
        for (x, y) in one.spots().iter().zip(other.spots()) {
            assert_eq!((x.separation, x.corner), (y.separation, y.corner));
            assert!((x.offset - offset).distance(y.offset) < tol(1e-15));
        }
    }
    assert!(met > 5_000, "{met}");
}

#[test]
fn a_polygon_far_away_has_the_same_bits() {
    // 1 000 000 km, where a place is rounded to 2^-23 m: on that grid what is between two places
    // is exact, so the contact cannot know where it is.
    let far = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        Vec2::new(1e9, -1e9)
    } else {
        Vec2::new(1.0, -1.0)
    };
    let grid = |p: [Real; 2]| vec(p.map(|x| (x * 4_194_304.0).round() / 4_194_304.0));
    let mut dice = Dice::new(7);
    let mut met = 0;
    for _ in 0..5_000 {
        let (a, b) = (dice.polygon(), dice.polygon());
        let (turn_a, turn_b) = (dice.turn(), dice.turn());
        let (at, to) = (grid(dice.place(1.0)), grid(dice.place(1.0)));
        if (at + far) - far != at || (to + far) - far != to {
            continue;
        }
        let find = |offset| told(flat_manifold((&a, &turn_a), (&b, &turn_b), offset, MARGIN));
        let here = find(to - at);
        met += u32::from(here.is_some());
        assert_eq!(here, find((to + far) - (at + far)));
    }
    assert!(
        met > 1_000 || Real::MANTISSA_DIGITS == f32::MANTISSA_DIGITS,
        "{met}"
    );
}

#[test]
fn a_box_as_a_polygon_gives_what_a_box_gives() {
    let mut dice = Dice::new(8);
    let mut met = 0;
    for _ in 0..20_000 {
        let mut shape = || {
            let [x, y] = [dice.between(0.05, 1.0), dice.between(0.05, 1.0)];
            [Shape::ball(x), Shape::cuboid([x, y]), Shape::capsule(x, y)][dice.below(3) as usize]
        };
        let (a, b) = (shape(), shape());
        let (turn_a, turn_b, offset) = (dice.turn(), dice.turn(), dice.place(1.5));
        // Two capsules whose middles cross get a push that need not part them (L-collision-03).
        let long = |s: &Shape<2>| matches!(s, Shape::Capsule { .. });
        if long(&a) && long(&b) {
            continue;
        }
        let known = contact_posed(&a, [0.0; 2], &turn_a, &b, offset, &turn_b);
        let (a, b) = (Polygon::try_from(a).unwrap(), Polygon::try_from(b).unwrap());
        let found = flat_manifold((&a, &turn_a), (&b, &turn_b), vec(offset), 0.0);
        assert_eq!(known.is_some(), found.is_some());
        let (Some(known), Some(found)) = (known, found) else {
            continue;
        };
        met += 1;
        let deepest = found
            .spots()
            .iter()
            .map(|s| -s.separation)
            .fold(0.0, Real::max);
        assert!(
            (deepest - known.depth).abs() < tol(1e-12),
            "{known:?} {found:?}"
        );
    }
    assert!(met > 5_000, "{met}");
}

fn solid(shape: Shape<2>) -> Polygon {
    Polygon::try_from(shape).unwrap()
}

/// The place, the gap and the corner of every point.
fn points(found: &FlatManifold) -> Vec<([Real; 2], Real, usize)> {
    let point = |s: &FlatSpot| (s.offset.to_array(), s.separation, s.corner);
    found.spots().iter().map(point).collect()
}

#[test]
fn a_box_on_a_box_has_two_points() {
    let id = Rotation::identity();
    let floor = solid(Shape::cuboid([10.0, 1.0]));
    let crate_ = solid(Shape::cuboid([0.5, 0.25]));
    for gap in [-0.015_625, 0.0, 0.015_625] {
        let offset = Vec2::new(2.0, 1.25 + gap);
        let found = flat_manifold((&floor, &id), (&crate_, &id), offset, MARGIN).unwrap();
        assert_eq!(found.normal, Vec2::Y);
        let up = 1.0 + 0.5 * gap;
        assert_eq!(points(&found), [([2.5, up], gap, 1), ([1.5, up], gap, 0)]);
        let other = flat_manifold((&crate_, &id), (&floor, &id), -offset, MARGIN).unwrap();
        assert_eq!(other.normal, -Vec2::Y);
        let up = -0.25 - 0.5 * gap;
        assert_eq!(points(&other), [([0.5, up], gap, 1), ([-0.5, up], gap, 0)]);
    }
    let apart = |gap: Real| {
        let offset = Vec2::new(2.0, 1.25 + gap);
        flat_manifold((&floor, &id), (&crate_, &id), offset, MARGIN).is_some()
    };
    assert!(apart(0.99 * MARGIN) && !apart(1.01 * MARGIN));
}

#[test]
fn a_box_over_an_edge_is_held_to_where_the_floor_ends() {
    let id = Rotation::identity();
    let floor = solid(Shape::cuboid([2.0, 1.0]));
    let crate_ = solid(Shape::cuboid([0.5, 0.5]));
    let found = flat_manifold((&floor, &id), (&crate_, &id), Vec2::new(2.25, 1.5), MARGIN);
    assert_eq!(
        points(&found.unwrap()),
        [([2.0, 1.0], 0.0, 1), ([1.75, 1.0], 0.0, 0)]
    );
}

#[test]
fn round_solids_touch_in_one_point_and_a_lying_capsule_in_two() {
    let id = Rotation::identity();
    let floor = solid(Shape::cuboid([10.0, 1.0]));
    let ball = solid(Shape::ball(0.5));
    let on = |body: &Polygon, turn: &Rotation<2>, up: Real| {
        points(&flat_manifold((&floor, &id), (body, turn), Vec2::new(3.0, up), MARGIN).unwrap())
    };
    assert_eq!(on(&ball, &id, 1.5), [([3.0, 1.0], 0.0, 0)]);
    let capsule = solid(Shape::capsule(1.0, 0.5));
    assert_eq!(on(&capsule, &id, 2.5), [([3.0, 1.0], 0.0, 0)]);
    let lying = Rotation::from_matrix([[0.0, 1.0], [-1.0, 0.0]]);
    let two = [([4.0, 1.0], 0.0, 1), ([2.0, 1.0], 0.0, 0)];
    assert_eq!(on(&capsule, &lying, 1.5), two);
    // Two circles, near, in each other and with one middle.
    let pair = |x: Real| flat_manifold((&ball, &id), (&ball, &id), Vec2::new(x, 0.0), MARGIN);
    assert_eq!(points(&pair(0.75).unwrap()), [([0.375, 0.0], -0.25, 0)]);
    let same = pair(0.0).unwrap();
    assert_eq!(
        (same.normal, points(&same)),
        (Vec2::X, vec![([0.0, 0.0], -1.0, 0)])
    );
    assert!(pair(1.0 + 1.01 * MARGIN).is_none());
}

#[test]
fn two_capsules_in_one_line_push_along_it() {
    let id = Rotation::identity();
    let capsule = solid(Shape::capsule(1.0, 0.5));
    let above =
        |y: Real| flat_manifold((&capsule, &id), (&capsule, &id), Vec2::new(0.0, y), MARGIN);
    let found = above(2.75).unwrap();
    assert_eq!(
        (found.normal, points(&found)),
        (Vec2::Y, vec![([0.0, 1.375], -0.25, 0)])
    );
    // Their middles over each other: out to a side, which is nearer than the end.
    let found = above(0.5).unwrap();
    assert_eq!((found.normal.x.abs(), found.spots().len()), (1.0, 2));
    assert_eq!(found.spots()[0].separation, -1.0);
}

#[test]
fn a_pair_that_is_not_finite_has_no_contact() {
    let id = Rotation::identity();
    let ball = solid(Shape::ball(0.5));
    let block = solid(Shape::cuboid([1.0; 2]));
    let broken = Rotation::from_matrix([[Real::NAN; 2]; 2]);
    for a in [&ball, &block] {
        for b in [&ball, &block] {
            for offset in [[Real::NAN, 0.0], [0.0, Real::NAN], [Real::INFINITY, 0.0]] {
                assert!(flat_manifold((a, &id), (b, &id), vec(offset), MARGIN).is_none());
            }
            let find = |margin| flat_manifold((a, &id), (b, &id), Vec2::ZERO, margin);
            assert!(find(Real::NAN).is_none() && find(MARGIN).is_some());
        }
    }
    assert!(flat_manifold((&block, &broken), (&block, &id), Vec2::X, MARGIN).is_none());
    assert!(flat_manifold((&block, &id), (&block, &broken), Vec2::X, MARGIN).is_none());
}

/// The corners a contact names, in order.
fn names(found: Option<FlatManifold>) -> Vec<usize> {
    let mut names: Vec<usize> = found
        .iter()
        .flat_map(FlatManifold::spots)
        .map(|s| s.corner)
        .collect();
    names.sort_unstable();
    names
}

#[test]
fn a_contact_keeps_its_corners_between_steps() {
    let mut dice = Dice::new(9);
    let id = Rotation::identity();
    let crate_ = solid(Shape::cuboid([0.5; 2]));
    let floor = solid(Shape::cuboid([50.0, 1.0]));
    let mut hair = |size: f64| dice.between(-1.0, 1.0) * size as Real;
    for _ in 0..2_000 {
        // Two equal crates on each other, off by rounding: which of the two carries changes.
        let (turn, offset) = (Rotation::from_angle(hair(1e-9)), Vec2::new(hair(1e-9), 1.0));
        let held = flat_manifold((&crate_, &id), (&crate_, &turn), offset, MARGIN);
        assert_eq!(names(held), [0, 1], "{held:?}");
        // A crate that slides over a floor, and out over a crate as large.
        let offset = Vec2::new(hair(40.0), 1.5 + hair(1e-3));
        let slides = flat_manifold((&floor, &id), (&crate_, &turn), offset, MARGIN);
        assert_eq!(names(slides), [0, 1], "{slides:?}");
        let offset = Vec2::new(hair(0.95), 1.0 + hair(1e-3));
        let out = flat_manifold((&crate_, &id), (&crate_, &turn), offset, MARGIN);
        assert_eq!(names(out), [0, 1], "{out:?}");
        // A capsule that stands and sways, and a crate that tips over its corner, first or second.
        let capsule = solid(Shape::capsule(1.0, 0.5));
        let sway = Rotation::from_angle(hair(0.5));
        let lean = Rotation::from_angle(real(-0.785) + hair(0.7));
        for (body, turn, up) in [(&capsule, sway, 2.35), (&crate_, lean, 1.45)] {
            let offset = Vec2::new(3.0, up);
            let stands = flat_manifold((&floor, &id), (body, &turn), offset, MARGIN);
            let deepest = |m: &FlatManifold| {
                let spots = m.spots().iter().copied();
                spots.reduce(|a, b| if b.separation < a.separation { b } else { a })
            };
            let known = usize::from(body.corners().len() == 4);
            assert_eq!(stands.and_then(|m| deepest(&m)).unwrap().corner, known);
            let other = flat_manifold((body, &turn), (&floor, &id), -offset, MARGIN);
            assert_eq!(names(other), names(stands));
        }
        // A circle has one corner, whatever side or corner of a crate it is on.
        let ball = solid(Shape::ball(0.5));
        let offset = 0.9 * vec(Rotation::from_angle(hair(3.0)).axis(0));
        let round = flat_manifold((&crate_, &id), (&ball, &id), offset, MARGIN);
        assert_eq!(names(round), [0]);
    }
}

#[test]
fn a_pair_apart_by_the_margin_has_no_contact() {
    let id = Rotation::identity();
    let (ball, block) = (solid(Shape::ball(0.5)), solid(Shape::cuboid([0.5; 2])));
    let find = |p: &Polygon, offset, margin| flat_manifold((p, &id), (p, &id), offset, margin);
    assert!(find(&ball, Vec2::new(1.25, 0.0), 0.25).is_none());
    assert!(find(&ball, Vec2::new(1.25, 0.0), 0.251).is_some());
    // Corner to corner, 0.375 aside and 0.5 up.
    let offset = Vec2::new(1.375, 1.5);
    assert!(find(&block, offset, 0.625).is_none());
    let found = find(&block, offset, 0.626).unwrap();
    assert_eq!(points(&found), [([0.6875, 0.75], 0.625, 0)]);
}

#[test]
fn corners_that_nearly_touch_tell_the_way_until_rounding_hides_it() {
    if Real::MANTISSA_DIGITS == f32::MANTISSA_DIGITS {
        return;
    }
    let id = Rotation::identity();
    let find = |half: Real, apart: Real| {
        let block = solid(Shape::cuboid([half; 2]));
        let offset = Vec2::new(2.0 * half + 0.6 * apart, 2.0 * half + 0.8 * apart);
        let found = flat_manifold((&block, &id), (&block, &id), offset, MARGIN).unwrap();
        (found.normal, found.spots()[0].separation)
    };
    let (normal, separation) = find(0.5, 1e-6);
    assert!(normal.distance(Vec2::new(0.6, 0.8)) < 1e-9 as Real);
    assert!((separation - 1e-6 as Real).abs() < 1e-15 as Real);
    assert_eq!(find(1000.0, 1e-8).0, Vec2::Y);
}

#[test]
fn a_block_as_large_as_a_house_lies_on_both_ends() {
    // Its sides lie along no axis of its own, so every number of them is rounded.
    let own = Rotation::from_angle(0.3);
    let corners = [[-1e3, -1e3], [1e3, -1e3], [1e3, 1e3], [-1e3, 1e3]].map(|c| own.apply(c));
    let block = Polygon::new(&corners, 0.0).unwrap();
    for step in 0..2_000_u16 {
        // The two turns are off by a few roundings: which corner is the lowest is their noise.
        let angle = real(step) * 0.003 as Real;
        let turn = Rotation::from_angle(angle);
        let other = Rotation::from_angle(angle + real(step % 7) * Real::EPSILON);
        let offset = vec(turn.apply(own.apply([700.0, 2000.0])));
        let found = flat_manifold((&block, &turn), (&block, &other), offset, MARGIN);
        assert_eq!(names(found), [0, 1], "{turn:?} {found:?}");
    }
}

#[test]
fn solids_that_share_only_the_end_of_a_side_are_named_by_their_corners() {
    let id = Rotation::identity();
    let block = solid(Shape::cuboid([0.5; 2]));
    for (x, corner) in [(1.0, 0), (-1.0, 1)] {
        let find = |offset| flat_manifold((&block, &id), (&block, &id), offset, MARGIN).unwrap();
        let up = find(Vec2::new(x, 1.007_812_5));
        assert_eq!(up.normal, Vec2::Y);
        assert_eq!(
            points(&up),
            [([0.5 * x, 0.503_906_25], 0.007_812_5, corner)]
        );
        // As far past the end or short of it as rounding goes, it is the same point.
        for hair in [-1.0, 1.0] {
            let near = find(Vec2::new(x + hair * Real::EPSILON, 1.007_812_5));
            assert_eq!(near.spots()[0].corner, corner);
        }
    }
}

#[test]
fn a_capsule_stands_on_either_end() {
    let id = Rotation::identity();
    let floor = solid(Shape::cuboid([10.0, 1.0]));
    let capsule = solid(Shape::capsule(1.0, 0.5));
    let over = Rotation::from_matrix([[-1.0, 0.0], [0.0, -1.0]]);
    for (turn, corner) in [(id, 0), (over, 1)] {
        let found = flat_manifold(
            (&floor, &id),
            (&capsule, &turn),
            Vec2::new(3.0, 2.5),
            MARGIN,
        );
        assert_eq!(points(&found.unwrap()), [([3.0, 1.0], 0.0, corner)]);
    }
}

/// Two rounded crates as wide as each other, the upper one tipped a little: its low corner goes
/// off the end of the lower one and back, and the far end holds all the way.
#[test]
fn a_solid_that_rocks_at_the_end_of_another_keeps_its_far_point() {
    let id = Rotation::identity();
    let corners = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]];
    let block = Polygon::new(&corners, 0.25).unwrap();
    let tipped = Rotation::from_angle(-0.01);
    for step in 0..400_u16 {
        let x = real(step) * 5e-5 as Real;
        let found = flat_manifold((&block, &id), (&block, &tipped), Vec2::new(x, 1.5), MARGIN);
        assert_eq!(names(found), [0, 1], "{x}: {found:?}");
        let found = found.unwrap();
        let low = found
            .spots()
            .iter()
            .map(|s| s.separation)
            .fold(1.0, Real::min);
        assert!((-0.0051..-0.0045).contains(&low), "{x}: {low}");
    }
}

/// The part of T-434 that is the contact's: over 100 m of 1 000 tiles a solid at rest is held
/// straight up, from the same height as by one long floor, by every tile its middle is over.
#[test]
fn a_solid_that_slides_over_tiles_is_held_as_by_one_floor() {
    let id = Rotation::identity();
    let tile = solid(Shape::cuboid([0.05, 0.05]));
    let floor = solid(Shape::cuboid([60.0, 0.05]));
    let capsule = Rotation::from_matrix([[0.0, 1.0], [-1.0, 0.0]]);
    for (shape, turn, half, low) in [
        (Shape::cuboid([0.3, 0.2]), id, 0.3, 0.2),
        (Shape::capsule(0.3, 0.2), capsule, 0.3, 0.2),
        (Shape::ball(0.2), id, 0.0, 0.2),
    ] {
        let body = solid(shape);
        for step in 0..5_000_u16 {
            let x = real(step) * 0.02 - 50.0 + 0.0003;
            // Deep by less than a solver leaves, and as far as it keeps a speculative point.
            for gap in [-0.0001, 0.0, 0.01] {
                let up = low + 0.05 + gap;
                let whole = flat_manifold((&floor, &id), (&body, &turn), Vec2::new(x, up), MARGIN);
                let whole = whole.unwrap();
                assert_eq!(whole.normal, Vec2::Y);
                let first = ((x - half + 50.0) / 0.1).floor();
                for tile_index in 0..8_u8 {
                    let middle = (first + real(tile_index)) * 0.1 - 49.95;
                    let (left, right) = (x - half - middle, x + half - middle);
                    let over =
                        left.max(-0.05) <= right.min(0.05) && right > -0.0498 && left < 0.0498;
                    if !over {
                        continue;
                    }
                    let offset = Vec2::new(x - middle, up);
                    let one = flat_manifold((&tile, &id), (&body, &turn), offset, MARGIN).unwrap();
                    assert_eq!(one.normal, Vec2::Y, "{x} over {middle}: {one:?}");
                    for spot in one.spots() {
                        let known = whole.spots()[0].separation;
                        assert!((spot.separation - known).abs() <= tol(1e-15), "{one:?}");
                    }
                }
            }
        }
    }
}
