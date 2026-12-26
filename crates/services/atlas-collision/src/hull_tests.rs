//! Tests of the convex hull: the same whatever the order of the points, closed and convex, near
//! every point by the gap it tells, and equal to a slow method that tries every plane.

use std::collections::{BTreeMap, BTreeSet};

use atlas_math::{Pcg32, Real, Vec3};
use proptest::prelude::*;

use super::{ConvexHull, FLAT, MOST_POINTS};
use crate::test_real::real;
use crate::{separation, Rotation, Shape, Solid};

/// Whether `Real` is `f64`.
const FINE: bool = Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS;

/// The largest gap of a hull without a limit, as a part of its size: the points it leaves out
/// (`FLAT / 4`) and what the corners taken out of its edges add.
const LARGEST_GAP: Real = FLAT / 2.0;

/// Clouds of each kind that is hard for a hull.
const KINDS: u32 = 10;

fn cloud(kind: u32, count: usize, seed: u64) -> Vec<[Real; 3]> {
    let mut rng = Pcg32::new(seed, u64::from(kind));
    let turn = turned(&mut rng);
    let mut point = || {
        let mut unit = || rng.next_f64() * 2.0 - 1.0;
        let [x, y, z] = [unit(), unit(), unit()];
        let round = (x * x + y * y + z * z).sqrt().max(1e-3);
        let snap = |v: f64, steps: f64| (v * steps).round() / steps;
        let on_box = |[x, y, z]: [f64; 3]| {
            let far = x.abs().max(y.abs()).max(z.abs());
            [x, y, z].map(|v| {
                if v.abs() >= far {
                    v.signum()
                } else {
                    snap(v, 2.0)
                }
            })
        };
        let (at, turns) = match kind {
            // Anywhere in a box; on a ball; at the places of a small grid.
            0 => ([x, y, z], false),
            1 => ([x, y, z].map(|v| 2.0 * v / round), true),
            2 => ([x, y, z].map(|v| snap(v, 3.0) * 3.0), false),
            // On the sides of a turned box: corners, middles of edges, middles of sides.
            3 => (on_box([x, y, z]), true),
            // A plate and a needle.
            4 => ([x, y * 1e-3, z], true),
            5 => ([x * 1e-2, y, z * 1e-3], true),
            // The rims of a coin of 16 sides.
            6 => {
                let angle = snap(x, 8.0) * std::f64::consts::PI;
                ([angle.cos(), 0.1 * z.signum(), angle.sin()], true)
            }
            // The same box with a hair on it, less and more than what counts as flat.
            7 => (on_box([x, y, z]).map(|v| v + 1e-9 * x), true),
            8 => (on_box([x, y, z]).map(|v| v + 3e-6 * y), true),
            // A small ball and a few points far from it.
            _ => {
                let far = if z > 0.9 { 50.0 } else { 0.05 };
                ([x, y, z].map(|v| v * far), false)
            }
        };
        let at = at.map(real);
        if turns {
            turn.apply(at)
        } else {
            at
        }
    };
    (0..count).map(|_| point()).collect()
}

fn turned(rng: &mut Pcg32) -> Rotation<3> {
    let mut unit = || real(rng.next_f64()) - 0.5;
    Rotation::from_quaternion([unit(), unit(), unit(), unit()])
}

fn shuffled(points: &[[Real; 3]], seed: u64) -> Vec<[Real; 3]> {
    let mut rng = Pcg32::new(seed, 7);
    let mut points = points.to_vec();
    for i in (1..points.len()).rev() {
        let j = rng.next_u32() as usize % (i + 1);
        points.swap(i, j);
    }
    points
}

fn size(points: &[[Real; 3]]) -> Real {
    let span = |i: usize| {
        let all = || points.iter().map(|p| p[i]);
        all().fold(Real::NEG_INFINITY, Real::max) - all().fold(Real::INFINITY, Real::min)
    };
    span(0).max(span(1)).max(span(2))
}

/// Every bit of a hull.
fn bits(hull: &ConvexHull) -> Vec<u64> {
    let real = |x: Real| f64::from_bits(0) + Into::<f64>::into(x);
    let mut out = vec![real(hull.gap()).to_bits()];
    out.extend(hull.points().iter().flatten().map(|x| real(*x).to_bits()));
    for face in hull.faces() {
        out.extend(face.normal.map(|x| real(x).to_bits()));
        out.extend([u64::from(face.first), u64::from(face.count)]);
    }
    for edge in hull.edges() {
        out.extend([edge.corner, edge.twin, edge.face].map(u64::from));
    }
    out
}

fn at(p: [Real; 3]) -> Vec3 {
    Vec3::from_array(p)
}

/// Checks that `hull` is a closed convex solid, with faces that say what they are, near every
/// point of `cloud` by its gap. Gives what is wrong.
fn check(hull: &ConvexHull, cloud: &[[Real; 3]]) -> Result<(), String> {
    let wrong = |what: &str| Err(what.to_owned());
    let (points, faces, edges) = (hull.points(), hull.faces(), hull.edges());
    let size = size(cloud);
    let far = cloud
        .iter()
        .flatten()
        .fold(0.0, |m: Real, x| m.max(x.abs()));
    let rounding = 16.0 * Real::EPSILON * (size + far);
    let flat = FLAT / 4.0 * size + rounding;
    if points.len() + faces.len() != edges.len() / 2 + 2 {
        return wrong("Euler's formula");
    }
    if !points.is_sorted() || !points.iter().all(|p| cloud.contains(p)) {
        return wrong("a corner that is no point, or out of order");
    }
    let mut next_edge = 0;
    let mut used = BTreeSet::new();
    for (f, face) in faces.iter().enumerate() {
        let ring = hull.edges_of(face);
        if face.first != next_edge || face.count < 3 || ring.len() != face.count as usize {
            return wrong("the edges of a face");
        }
        next_edge += face.count;
        let normal = at(face.normal);
        if (normal.length() - 1.0).abs() > 8.0 * Real::EPSILON {
            return wrong("a normal that is not of length one");
        }
        let corner = |i: usize| at(points[ring[i % ring.len()].corner as usize]);
        let height = |p: &[Real; 3]| normal.dot(at(*p) - corner(0));
        if points.iter().any(|p| height(p) > rounding) {
            return wrong("a corner outside a face");
        }
        if cloud.iter().any(|p| height(p) > hull.gap() + rounding) {
            return wrong("a point outside a face by more than the gap");
        }
        let mut corners = BTreeSet::new();
        for (i, edge) in ring.iter().enumerate() {
            let place = face.first + i as u32;
            let twin = edges[edge.twin as usize];
            let after = ring[(i + 1) % ring.len()];
            if edge.face as usize != f || twin.twin != place || twin.corner != after.corner {
                return wrong("an edge and its twin");
            }
            if twin.face == edge.face || !corners.insert(edge.corner) {
                return wrong("a face that touches itself");
            }
            if height(&points[edge.corner as usize]) < -flat {
                return wrong("a corner that is not on its face");
            }
            // Convex: no corner lies inside of the line of those beside it.
            let along = corner(i + 2) - corner(i);
            let inward = normal.cross(along).normalize_or_zero();
            if inward.dot(corner(i + 1) - corner(i)) > flat {
                return wrong("a face with a corner that points inwards");
            }
        }
        used.extend(corners);
    }
    if used.len() != points.len() {
        return wrong("a corner of no face");
    }
    // Another method: how far each point is from the solid of the corners.
    for p in cloud {
        let apart = separation(
            (hull, &Rotation::identity()),
            (&Shape::ball(0.0), &Rotation::identity()),
            *p,
        );
        // An answer of `separation` is settled to a part in 1e8 of the pair (1e4 in f32).
        let slack = rounding + size * if FINE { 4e-8 } else { 4e-4 };
        if apart.settled && apart.distance > hull.gap() + slack {
            return Err(format!(
                "a point {} away and a gap of {}",
                apart.distance,
                hull.gap()
            ));
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn hull_is_the_same_for_shuffled_points(
        kind in 0..KINDS,
        count in 8_usize..120,
        seed in any::<u64>(),
        limit in prop_oneof![Just(usize::MAX), 4_usize..20],
    ) {
        let points = cloud(kind, count, seed);
        let first = ConvexHull::at_most(&points, limit).map(|h| bits(&h)).ok();
        // In another order, with some points told twice, and on several threads at once.
        let mut again = shuffled(&points, seed);
        again.extend_from_slice(&points[..count / 3]);
        std::thread::scope(|scope| {
            let runs: Vec<_> = (0..3)
                .map(|i| {
                    let again = shuffled(&again, seed ^ i);
                    scope.spawn(move || ConvexHull::at_most(&again, limit).map(|h| bits(&h)).ok())
                })
                .collect();
            for run in runs {
                prop_assert_eq!(&run.join().unwrap(), &first);
            }
            Ok(())
        })?;
    }

    #[test]
    fn hull_contains_every_point(
        kind in 0..KINDS,
        count in 8_usize..160,
        seed in any::<u64>(),
    ) {
        let points = cloud(kind, count, seed);
        if let Ok(hull) = ConvexHull::new(&points) {
            prop_assert_eq!(check(&hull, &points), Ok(()));
            prop_assert!(hull.gap() <= LARGEST_GAP * size(&points), "{}", hull.gap());
        } else {
            // Only a few points of a kind on a grid, or a plate, may be flat.
            prop_assert!(count < 30, "{count} points of kind {kind} refused");
        }
    }

    #[test]
    fn capped_hull_reports_its_largest_gap(
        kind in 0..KINDS,
        count in 30_usize..200,
        seed in any::<u64>(),
        limit in 4_usize..24,
    ) {
        let points = cloud(kind, count, seed);
        let hull = ConvexHull::at_most(&points, limit).unwrap();
        prop_assert!(hull.points().len() <= limit);
        prop_assert_eq!(check(&hull, &points), Ok(()));
        // The gap is that of a point, not only a bound.
        let apart = |p: &[Real; 3]| {
            let still = Rotation::identity();
            separation((&hull, &still), (&Shape::ball(0.0), &still), *p).distance
        };
        let farthest = points.iter().map(apart).fold(0.0, Real::max);
        let slack = size(&points) * if FINE { 2.0 * FLAT } else { 1e-2 };
        prop_assert!((hull.gap() - farthest).abs() <= slack, "{} {farthest}", hull.gap());
    }

    #[test]
    fn hull_equals_the_slow_method(count in 5_usize..24, seed in any::<u64>()) {
        let mut rng = Pcg32::new(seed, 1);
        let mut whole = || i64::from(rng.next_u32() % 9) - 4;
        let points: Vec<[i64; 3]> = (0..count).map(|_| [whole(), whole(), whole()]).collect();
        let slow = slow_faces(&points);
        let cloud: Vec<_> = points.iter().map(|p| p.map(|x| x as Real)).collect();
        let Ok(hull) = ConvexHull::new(&cloud) else {
            // The slow method finds two sides of a flat cloud, or none.
            prop_assert!(slow.len() < 4);
            return Ok(());
        };
        prop_assert!(hull.gap() <= 0.0);
        let fast: BTreeSet<BTreeSet<[i64; 3]>> = hull
            .faces()
            .iter()
            .map(|f| {
                let corner = |e: &super::HullEdge| hull.points()[e.corner as usize];
                hull.edges_of(f).iter().map(|e| corner(e).map(|x| x as i64)).collect()
            })
            .collect();
        prop_assert_eq!(fast, slow);
    }

    #[test]
    fn a_hull_far_away_is_the_one_at_the_origin(
        count in 8_usize..60,
        seed in any::<u64>(),
        limit in prop_oneof![Just(usize::MAX), 4_usize..12],
    ) {
        // Points on a grid that stays exact out there: 1/1024 m at 1 000 000 km in f64.
        let (far, grid) = if FINE { (real(1e9), 1024.0) } else { (64.0, 128.0) };
        let mut rng = Pcg32::new(seed, 2);
        let mut place = || ((real(rng.next_f64()) * 4.0 - 2.0) * grid).round() / grid;
        let near: Vec<_> = (0..count).map(|_| [place(), place(), place()]).collect();
        let offset = [far, -far, far];
        let there: Vec<_> = near
            .iter()
            .map(|p| [p[0] + offset[0], p[1] + offset[1], p[2] + offset[2]])
            .collect();
        let (near, there) = (
            ConvexHull::at_most(&near, limit).unwrap(),
            ConvexHull::at_most(&there, limit).unwrap(),
        );
        let back: Vec<_> = there
            .points()
            .iter()
            .map(|p| [p[0] - offset[0], p[1] - offset[1], p[2] - offset[2]])
            .collect();
        prop_assert_eq!(back, near.points());
        prop_assert_eq!(there.faces(), near.faces());
        prop_assert_eq!(there.edges(), near.edges());
        prop_assert_eq!(there.gap().to_bits(), near.gap().to_bits());
    }
}

/// The corners of each side of the solid of `points`, by trying every plane through three.
fn slow_faces(points: &[[i64; 3]]) -> BTreeSet<BTreeSet<[i64; 3]>> {
    let sub = |a: [i64; 3], b: [i64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [i64; 3], b: [i64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [i64; 3], b: [i64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut faces = BTreeSet::new();
    for a in points {
        for b in points {
            for c in points {
                let normal = cross(sub(*b, *a), sub(*c, *a));
                let side = |p: &[i64; 3]| dot(normal, sub(*p, *a));
                if normal == [0; 3] || points.iter().any(|p| side(p) > 0) {
                    continue;
                }
                let on: BTreeSet<_> = points.iter().copied().filter(|p| side(p) == 0).collect();
                // A corner is between no two others: some line has every other to one side.
                let corner = |p: &[i64; 3]| {
                    on.iter().filter(|q| *q != p).any(|q| {
                        let across = cross(normal, sub(*q, *p));
                        on.iter().all(|r| {
                            let out = dot(across, sub(*r, *p));
                            out > 0 || out == 0 && dot(sub(*q, *p), sub(*r, *p)) >= 0
                        })
                    })
                };
                faces.insert(on.iter().copied().filter(corner).collect());
            }
        }
    }
    faces
}

/// The places of a grid of `n` cells on each side of a box from -1 to 1.
fn box_grid(n: i32) -> Vec<[Real; 3]> {
    let place = |i: i32| real(2 * i) / real(n) - 1.0;
    let mut points = Vec::new();
    for x in 0..=n {
        for y in 0..=n {
            for z in 0..=n {
                points.push([place(x), place(y), place(z)]);
            }
        }
    }
    points
}

#[test]
fn a_box_has_six_whole_faces_whatever_its_turn_and_its_points() {
    let mut rng = Pcg32::new(5, 5);
    for n in 1..5 {
        for round in 0..40 {
            let turn = if round == 0 {
                Rotation::identity()
            } else {
                turned(&mut rng)
            };
            let mut hair = || (real(rng.next_f64()) - 0.5) * FLAT * 0.1;
            let place = |p: [Real; 3]| {
                turn.apply(p)
                    .map(|x| if round % 2 == 0 { x } else { x + hair() })
            };
            let points: Vec<_> = box_grid(n).into_iter().map(place).collect();
            let hull = ConvexHull::new(&points).unwrap();
            assert_eq!(check(&hull, &points), Ok(()));
            assert_eq!(hull.points().len(), 8, "{n} {round}");
            assert_eq!(hull.edges().len(), 24);
            assert!(hull.faces().iter().all(|f| f.count == 4));
        }
    }
}

#[test]
fn the_edges_of_a_box_know_their_neighbours() {
    let hull = ConvexHull::new(&box_grid(1)).unwrap();
    let mut beside: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for edge in hull.edges() {
        let twin = hull.edges()[edge.twin as usize];
        beside.entry(edge.face).or_default().insert(twin.face);
        // The two faces of an edge of a box are square to each other.
        let normal = |f: u32| at(hull.faces()[f as usize].normal);
        assert!(normal(edge.face).dot(normal(twin.face)).abs() <= 0.0);
    }
    assert_eq!(beside.len(), 6);
    assert!(beside.values().all(|faces| faces.len() == 4));
    // From outside, the corners of a face go round against the clock.
    for face in hull.faces() {
        let corner = |i: usize| at(hull.points()[hull.edges_of(face)[i].corner as usize]);
        let turn = (corner(1) - corner(0)).cross(corner(2) - corner(1));
        assert!(turn.dot(at(face.normal)) > 0.0);
        assert!(at(face.normal).dot(corner(0)) > 0.0);
    }
    assert_eq!(hull.bounds(), atlas_spatial::BoxN::new([-1.0; 3], [1.0; 3]));
}

/// Plates, needles and grains from far under to over what counts as flat: refused or right.
#[test]
fn a_hair_of_thickness_is_a_coded_error_or_a_right_hull() {
    let mut rng = Pcg32::new(9, 9);
    let (mut kept, mut refused) = (0, 0);
    for round in 0..600 {
        let turn = turned(&mut rng);
        let thin = FLAT * real(10.0_f64.powf(rng.next_f64() * 3.0 - 1.5));
        let half = if round % 2 == 0 {
            [1.0, thin, 1.0]
        } else {
            [thin, 1.0, thin]
        };
        let mut unit = || real(rng.next_f64()) * 2.0 - 1.0;
        let points: Vec<_> = (0..40)
            .map(|_| turn.apply([unit() * half[0], unit() * half[1], unit() * half[2]]))
            .collect();
        match ConvexHull::new(&points) {
            Ok(hull) => {
                kept += 1;
                assert_eq!(check(&hull, &points), Ok(()), "{thin}");
                assert!(hull.gap() <= LARGEST_GAP * size(&points), "{thin}");
            }
            Err(error) => {
                refused += 1;
                assert!(error.to_string().contains("is flat"), "{error}");
                assert!(thin < 4.0 * FLAT, "{thin}");
            }
        }
    }
    assert!(kept > 100 && refused > 100, "{kept} {refused}");
}

/// Points along lines and planes but for the last bits: the slivers that break a hull.
#[test]
fn points_on_one_line_but_for_a_rounding_make_a_right_hull() {
    let mut rng = Pcg32::new(3, 3);
    for _ in 0..300 {
        let mut place = || real(rng.next_f64()) * 2.0 - 1.0;
        let ends: Vec<Vec3> = (0..6)
            .map(|_| Vec3::new(place(), place(), place()))
            .collect();
        let mut points: Vec<_> = ends.iter().map(Vec3::to_array).collect();
        for i in 0..6 {
            for j in 0..i {
                for k in 1..5 {
                    points.push((ends[i] + (ends[j] - ends[i]) * (real(k) / 5.0)).to_array());
                }
            }
        }
        let hull = ConvexHull::new(&points).unwrap();
        assert_eq!(check(&hull, &points), Ok(()));
        // Only an end can be a corner.
        assert!(hull.points().len() <= 6);
    }
}

#[test]
fn a_limit_keeps_the_farthest_corners() {
    let points = cloud(1, 3000, 11);
    let whole = ConvexHull::new(&points).unwrap();
    assert!(whole.points().len() > 200);
    let mut last = Real::INFINITY;
    for limit in [4, 8, 16, 32, 64, 128] {
        let hull = ConvexHull::at_most(&points, limit).unwrap();
        assert_eq!(hull.points().len(), limit);
        assert!(hull.gap() < last, "{limit}: {}", hull.gap());
        last = hull.gap();
    }
    // A ball of radius 2 by 64 corners.
    assert!(last < 0.1, "{last}");
    // A limit that is not met changes nothing.
    let same = ConvexHull::at_most(&points, points.len()).unwrap();
    assert_eq!(bits(&same), bits(&whole));
}

#[test]
fn a_limit_under_four_and_too_many_points_are_coded_errors() {
    let says = |made: atlas_core::Result<ConvexHull>, words: &str| {
        let text = made.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(
            text.contains("ATL-COLL-0006") && text.contains(words),
            "{text}"
        );
    };
    says(ConvexHull::at_most(&box_grid(1), 3), "four corners");
    assert_eq!(
        ConvexHull::at_most(&box_grid(1), 4).unwrap().points().len(),
        4
    );
    // Asked of the system and never touched, so it costs no memory.
    says(ConvexHull::new(&vec![[0.0; 3]; MOST_POINTS + 1]), "points");
}

#[test]
fn four_points_make_a_hull_of_four_faces() {
    let points = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let hull = ConvexHull::new(&points).unwrap();
    assert_eq!(check(&hull, &points), Ok(()));
    assert_eq!((hull.points().len(), hull.faces().len()), (4, 4));
    // The smallest size there is still counts.
    let least = |x: Real| x * crate::shape_data::SMALLEST;
    let points = points.map(|p| p.map(least));
    assert!(ConvexHull::new(&points).is_ok());
}

/// So far away that a coordinate is rounded by more than a hair of the size.
#[test]
fn a_box_whose_place_rounds_its_points_has_six_faces_still() {
    let far = if FINE { real(1e10) } else { 1000.0 };
    let mut rng = Pcg32::new(6, 6);
    for _ in 0..40 {
        let turn = turned(&mut rng);
        let place = |p: [Real; 3]| turn.apply(p).map(|x| x + far);
        let points: Vec<_> = box_grid(4).into_iter().map(place).collect();
        let hull = ConvexHull::new(&points).unwrap();
        assert_eq!((hull.points().len(), hull.faces().len()), (8, 6));
    }
}

/// The farthest points from the wide side are a whole side: a rounding picks one in the middle
/// of it, which is no corner in the end.
#[test]
fn a_point_in_the_middle_of_a_side_is_no_corner_whenever_it_came() {
    let mut rng = Pcg32::new(14, 14);
    for _ in 0..200 {
        let turn = turned(&mut rng);
        let mut hair = || (real(rng.next_f64()) - 0.5) * FLAT * 0.1;
        // A block with sloping sides: a wide foot, and a top with points all over.
        let foot = box_grid(1).into_iter().filter(|p| p[1] < 0.0);
        let foot = foot.map(|p| [p[0] * 2.0, p[1], p[2] * 2.0]);
        let top = box_grid(4).into_iter().filter(|p| p[1] > 0.9);
        let points: Vec<_> = foot
            .chain(top)
            .map(|p| turn.apply(p).map(|x| x + hair()))
            .collect();
        let hull = ConvexHull::new(&points).unwrap();
        assert_eq!(check(&hull, &points), Ok(()));
        assert_eq!((hull.points().len(), hull.faces().len()), (8, 6));
    }
}

#[test]
fn of_two_corners_side_by_side_on_an_edge_one_stays_a_round() {
    // A strip told as two faces: 1 and 2 are on the straight edge from 0 to 3.
    let mut points: Vec<[f64; 3]> = (0..4).map(|i| [f64::from(i), 0.0, 0.0]).collect();
    points.extend([[4.0, 1.0, 0.0], [5.0, 1.0, 1.0]]);
    let solid = super::Builder::grow(&points, |_| true, 1e-6, 9).unwrap();
    let needed = |ring: &[u32]| {
        let face = ([0.0; 3], ring.to_vec());
        super::needed_corners(&solid, &[face.clone(), face])
    };
    assert_eq!(needed(&[0, 1, 2, 3, 4]), [0, 2, 3, 4]);
    // From another start the second goes first, and then the first stays.
    assert_eq!(needed(&[1, 2, 3, 4, 0]), [0, 1, 3, 4]);
    // On one face or on three it is a corner of something else.
    let face = ([0.0; 3], vec![0, 1, 3, 4]);
    let faces = vec![face; 3];
    assert_eq!(super::needed_corners(&solid, &faces), [0, 1, 3, 4]);
}

#[test]
fn nothing_has_no_direction() {
    assert!(super::unit([0.0; 3]).iter().all(|x| x.to_bits() == 0));
}

#[test]
fn a_zero_with_a_sign_is_a_zero() {
    let signed: Vec<_> = box_grid(2)
        .into_iter()
        .map(|p| p.map(|x| if x == 0.0 { -0.0 } else { x + 1.0 }))
        .collect();
    let plain: Vec<_> = signed.iter().map(|p| p.map(|x| x + 0.0)).collect();
    let (signed, plain) = (
        ConvexHull::new(&signed).unwrap(),
        ConvexHull::new(&plain).unwrap(),
    );
    assert_eq!(bits(&signed), bits(&plain));
}

#[test]
fn the_farthest_corner_of_a_hull_is_that_of_its_points() {
    let points = cloud(0, 300, 21);
    let hull = ConvexHull::new(&points).unwrap();
    let mut rng = Pcg32::new(1, 1);
    for _ in 0..200 {
        let direction = turned(&mut rng).axis(0);
        let far = |p: &[Real; 3]| at(*p).dot(at(direction));
        let farthest = points.iter().map(far).fold(Real::NEG_INFINITY, Real::max);
        let found = hull.support(at(direction)).dot(at(direction));
        assert!((farthest - found).abs() <= hull.gap() + 8.0 * Real::EPSILON);
    }
}
