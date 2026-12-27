//! Tests of the search for the way out: the growing solid stays closed, few rounds are needed,
//! and a search that is cut short says so and never tells too much.

use std::collections::BTreeSet;

use atlas_math::{Real, Vec3};

use super::{deepest, first_faces, grow, lowest, widest, Face};
use crate::gjk::{Simplex, SAME};
use crate::solid::testing::{after_rounds, with_cores};
use crate::solid::{Answer, Corner};
use crate::test_real::{real, tol};
use crate::{ConvexHull, Cylinder, Rotation, Shape, Solid};

fn corner(at: Vec3) -> Corner {
    Corner {
        on_a: at,
        on_b: Vec3::ZERO,
        at,
    }
}

/// Points spread over a ball.
fn over_a_ball(count: u32) -> Vec<Vec3> {
    (0..count)
        .map(|i| {
            let y = 1.0 - 2.0 * (real(i) + 0.5) / real(count);
            let (sin, cos) = (real(i) * real(2.399_963_2)).sin_cos();
            let ring = (1.0 - y * y).sqrt();
            Vec3::new(cos * ring, y, sin * ring)
        })
        .collect()
}

#[test]
fn the_growing_solid_stays_closed_and_convex() {
    let points = over_a_ball(40);
    let mut corners: Vec<_> = [0, 11, 23, 39].map(|i| corner(points[i])).to_vec();
    let mut faces = first_faces(&corners);
    for point in &points {
        let Some(from) = faces
            .iter()
            .position(|f| f.normal.dot(*point) - f.height > tol(1e-9))
        else {
            continue;
        };
        let mut edges = Vec::new();
        grow(&mut faces, &mut edges, from, *point);
        corners.push(corner(*point));
        for [i, j] in edges {
            faces.push(Face::new(&corners, [i, j, corners.len() - 1]));
        }
        // Closed: each edge is there once each way. Convex: no corner is above a face.
        let mut seen = BTreeSet::new();
        for f in &faces {
            let [i, j, k] = f.corners;
            assert!([[i, j], [j, k], [k, i]].into_iter().all(|e| seen.insert(e)));
            let above = |c: &Corner| f.normal.dot(c.at) - f.height > tol(1e-9);
            assert!(!corners.iter().any(above));
        }
        assert!(seen.iter().all(|[i, j]| seen.contains(&[*j, *i])));
        // Euler's count for a closed solid of triangles.
        let used: BTreeSet<_> = seen.iter().map(|e| e[0]).collect();
        assert_eq!(faces.len(), 2 * used.len() - 4);
    }
    assert_eq!(corners.len(), 40);
}

#[test]
fn a_solid_that_grows_along_its_own_faces_does_not_fold() {
    // Every point of a grid in a cube, in an order that leaves faces without an area: three in
    // a line, and points on faces that are there already.
    let at = |i: usize| {
        Vec3::new(
            real((i % 3) as u32),
            real((i / 3 % 3) as u32),
            real((i / 9) as u32),
        )
    };
    let point = |i: usize| (at(i) - Vec3::ONE) * real(0.1) + Vec3::splat(real(0.013));
    for step in [1, 2, 4, 5, 7, 8, 10, 11] {
        let mut corners: Vec<_> = [13, 14, 16, 22].map(|i| corner(point(i))).to_vec();
        let mut faces = first_faces(&corners);
        for i in 0..27 {
            let point = point(i * step % 27);
            let above = |f: &Face| f.normal.dot(point) - f.height > SAME;
            let Some(from) = faces.iter().position(above) else {
                continue;
            };
            let mut edges = Vec::new();
            grow(&mut faces, &mut edges, from, point);
            corners.push(corner(point));
            for [i, j] in edges {
                faces.push(Face::new(&corners, [i, j, corners.len() - 1]));
            }
            let mut seen = BTreeSet::new();
            for f in &faces {
                let [i, j, k] = f.corners;
                let once = [[i, j], [j, k], [k, i]].into_iter().all(|e| seen.insert(e));
                assert!(once, "{step} {i} {j} {k}");
                let above = |c: &Corner| f.normal.dot(c.at) - f.height > tol(1e-9);
                assert!(!corners.iter().any(above), "{step}");
            }
            assert!(seen.iter().all(|[i, j]| seen.contains(&[*j, *i])));
        }
        // Six times the volume of a cube of 0.2, from the faces.
        let volume = |f: &Face| {
            let [a, b, c] = f.corners.map(|i| corners[i].at);
            a.cross(b).dot(c)
        };
        let whole: Real = faces.iter().map(volume).sum();
        assert!((whole - 0.048).abs() < tol(1e-9), "{step} {whole}");
    }
}

#[test]
fn a_face_without_an_area_goes_with_those_around_it() {
    // A tetrahedron with a point in the middle of one edge: between the faces on both sides of
    // the edge there is one without an area.
    let places = [[0, 0, 0], [4, 0, 0], [0, 4, 0], [0, 0, 4], [2, 0, 0]];
    let mut corners: Vec<_> = places
        .iter()
        .map(|p| corner(Vec3::from_array(p.map(real))))
        .collect();
    let mut faces: Vec<_> = [
        [0, 2, 1],
        [0, 1, 4],
        [0, 4, 3],
        [4, 1, 3],
        [0, 3, 2],
        [1, 2, 3],
    ]
    .map(|at| Face::new(&corners, at))
    .to_vec();
    assert_eq!(faces[1].normal, Vec3::ZERO);
    // Beyond that edge, above both sides of it.
    let point = Vec3::new(2.0, -1.0, -1.0);
    let mut edges = Vec::new();
    grow(&mut faces, &mut edges, 0, point);
    corners.push(corner(point));
    let left: Vec<_> = faces.iter().map(|f| f.corners).collect();
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(faces.iter().all(|f| f.normal != Vec3::ZERO));
    // The rim is one ring around both sides, without the point in the middle.
    edges.sort_unstable();
    assert_eq!(edges, [[0, 2], [1, 3], [2, 1], [3, 0]]);
}

#[test]
fn a_search_cut_short_asks_the_axes() {
    let (slab, point) = (Shape::cuboid([1.0, 2.0, 3.0]), Shape::ball(0.0));
    let turn = Rotation::identity();
    let s = after_rounds(&slab, (&point, &turn), [0.75, 0.5, 0.25], 1);
    assert!(!s.settled, "{s:?}");
    assert!((s.distance + 0.25).abs() < tol(1e-12), "{s:?}");
    assert!((s.normal - Vec3::X).length() < tol(1e-12), "{s:?}");
}

#[test]
fn a_face_without_an_area_holds_no_answer() {
    let line = [0.0, 1.0, 3.0].map(|x| corner(Vec3::new(real(x), 1.0, 0.0)));
    let face = Face::new(&line, [0, 1, 2]);
    assert_eq!((face.normal, face.height), (Vec3::ZERO, Real::INFINITY));
    assert_eq!(lowest(&[face]), None);
    let up = [[0.0, 0.0], [0.0, 1.0], [1.0, 0.0]].map(|[x, z]| corner(Vec3::new(x, 2.0, z)));
    let up = Face::new(&up, [0, 1, 2]);
    assert_eq!((up.normal, up.height), (Vec3::Y, 2.0));
    assert_eq!(lowest(&[face, up, up]), Some(1));
}

#[test]
fn an_answer_whose_points_are_aside_is_not_settled() {
    // The nearest point is at x = 1, so the gap along it is 1; the points must say the same.
    let answer = |aside: Real, most: f64| Answer {
        normal: -Vec3::X,
        gap: 1.0,
        most: real(most),
        simplex: Simplex::new(&[corner(Vec3::new(1.0, aside, 0.0))]),
    };
    assert!(answer(0.0, 1.0).is_settled());
    assert!(answer(tol(1e-5), 1.0).is_settled());
    assert!(!answer(real(0.02), 1.0).is_settled());
    assert!(!answer(0.0, 1.001).is_settled());
}

#[test]
fn a_miss_to_settle_is_counted() {
    // Round against round, deep: many rounds are needed, so few are not enough.
    let (a, b) = (
        Cylinder::new(0.7, 0.4).unwrap(),
        Cylinder::new(0.3, 0.9).unwrap(),
    );
    let turn = Rotation::from_quaternion([0.3, 0.1, -0.5, 0.8]);
    let offset = [0.1, 0.35, -0.2];
    let whole = after_rounds(&a, (&b, &turn), offset, 64);
    assert!(whole.settled && whole.distance < 0.0, "{whole:?}");
    let answers: Vec<_> = (0..24)
        .map(|rounds| after_rounds(&a, (&b, &turn), offset, rounds))
        .collect();
    let missed = answers.iter().filter(|s| !s.settled).count();
    assert!(missed >= 4, "{missed}");
    for s in &answers {
        // Safe: never less deep than they are, and moving that far along the normal parts them.
        assert!(s.distance <= whole.distance + tol(1e-8), "{s:?} {whole:?}");
        let far = Vec3::from_array(offset) - s.normal * s.distance;
        let after = after_rounds(&a, (&b, &turn), far.to_array(), 64);
        assert!(after.distance > -tol(1e-8), "{s:?} {after:?}");
        assert!((s.normal.length() - 1.0).abs() < tol(1e-12));
        // Not far off either: the axes of the solids are asked when the search is cut short.
        assert!(s.distance > whole.distance - 0.5, "{s:?} {whole:?}");
    }
}

#[test]
fn the_way_out_of_a_box_is_its_nearest_face() {
    let cube = Shape::cuboid([1.0, 2.0, 3.0]);
    let point = Shape::ball(0.0);
    for (at, normal, depth) in [
        ([0.75, 0.0, 0.0], Vec3::X, 0.25),
        ([-0.75, 1.0, 1.0], -Vec3::X, 0.25),
        ([0.25, -1.5, 0.5], -Vec3::Y, 0.5),
        ([0.0, 0.5, 2.875], Vec3::Z, 0.125),
    ] {
        with_cores(&cube, &point, at, |cores| {
            let start = Simplex::new(&[cores.support(Vec3::ONE)]);
            let answer = deepest(cores, &start, 64);
            assert!((answer.normal - normal).length() < tol(1e-12), "{answer:?}");
            assert!((answer.gap + depth).abs() < tol(1e-12), "{answer:?}");
            assert!((answer.most + depth).abs() < tol(1e-12), "{answer:?}");
            let (on_a, on_b) = answer.simplex.points();
            let gap = on_b - on_a - answer.normal * answer.gap;
            assert!(gap.length() < tol(1e-12), "{answer:?}");
        });
    }
}

#[test]
fn a_start_has_a_volume_or_the_ways_across() {
    let ways = |a: &dyn Solid, b: &dyn Solid| {
        with_cores(a, b, [0.0; 3], |cores| {
            widest(cores, &[cores.support(Vec3::ONE)])
        })
    };
    let point = Shape::ball(1.0);
    assert_eq!(ways(&point, &point), Err(vec![Vec3::X]));
    let line = ways(&Shape::capsule(1.0, 0.1), &point).unwrap_err();
    assert_eq!(line.len(), 4);
    assert!(line.iter().all(|n| n.y.abs() < tol(1e-12)));
    let sheet = ways(&Shape::cuboid([1.0, 0.0, 1.0]), &point).unwrap_err();
    assert_eq!(sheet.len(), 2);
    assert!(sheet.iter().all(|n| n.y.abs() > 1.0 - tol(1e-12)));
    let start = ways(&Shape::cuboid([1.0, 0.01, 1.0]), &point).unwrap();
    let from = |i: usize| start[i].at - start[0].at;
    assert!(from(1).cross(from(2)).dot(from(3)).abs() > 0.01);
    // A sheet a ten-millionth as thick as wide has a volume in f64, and none in f32.
    let fine = Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS;
    let sheet = ways(&Shape::cuboid([1.0, 1e-7, 1.0]), &point);
    assert_eq!(sheet.is_ok(), fine);
}

#[test]
fn the_way_out_of_many_faces_is_found_in_few_rounds() {
    let points: Vec<_> = over_a_ball(60).iter().map(Vec3::to_array).collect();
    let hull = ConvexHull::new(&points).unwrap();
    let cylinder = Cylinder::new(0.5, 0.5).unwrap();
    let turn = Rotation::from_quaternion([0.3, 0.1, -0.5, 0.8]);
    let mut worst = [0; 3];
    for i in 0..40 {
        let (sin, cos) = (real(i) * real(0.7)).sin_cos();
        let at = [0.4 * cos, 0.02 * real(i) - 0.4, 0.4 * sin];
        let pairs: [(&dyn Solid, &dyn Solid); 3] =
            [(&hull, &hull), (&hull, &cylinder), (&cylinder, &cylinder)];
        for (worst, (a, b)) in worst.iter_mut().zip(pairs) {
            let settled = |rounds: &usize| after_rounds(a, (b, &turn), at, *rounds).settled;
            *worst = (*worst).max((1..=200).find(settled).unwrap_or(1_000));
        }
    }
    println!("rounds at most: hulls, hull and cylinder, cylinders: {worst:?}");
    assert!(worst.iter().all(|rounds| *rounds <= 64), "{worst:?}");
}
