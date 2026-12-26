//! Tests of the shape descriptions: what each refuses, with its code and its reason, and that the
//! bounds hold every point.

use atlas_core::Result;
use atlas_math::Real;
use proptest::prelude::*;

use super::{Cylinder, Heightfield, TriangleMesh, LARGEST, SMALLEST};
use crate::hull::FLAT;
use crate::test_real::real;
use crate::ConvexHull;

/// The text of the error of `made`, or nothing if there was none.
fn refused<T>(made: Result<T>) -> String {
    made.err().map(|e| e.to_string()).unwrap_or_default()
}

/// Whether `made` was refused with that code, for a reason with these words.
fn says<T>(made: Result<T>, code: &str, words: &str) -> bool {
    let text = refused(made);
    text.contains(code) && text.contains(words)
}

/// The corners of a box with these sizes, one corner at the origin.
fn corners(x: Real, y: Real, z: Real) -> Vec<[Real; 3]> {
    (0..8)
        .map(|i| {
            let at = |bit: u32, size: Real| if i & bit == 0 { 0.0 } else { size };
            [at(1, x), at(2, y), at(4, z)]
        })
        .collect()
}

fn hull(points: &[[Real; 3]]) -> Result<ConvexHull> {
    ConvexHull::new(points)
}

#[test]
fn a_flat_or_tiny_hull_is_a_coded_error() {
    const CODE: &str = "ATL-COLL-0006";
    assert!(says(hull(&[]), CODE, "four points"));
    assert!(says(
        hull(&corners(1.0, 1.0, 1.0)[..3]),
        CODE,
        "four points"
    ));
    // One place, one line, one plane: four points or more, and no volume.
    assert!(says(hull(&[[2.0; 3]; 5]), CODE, "too small"));
    let line: Vec<_> = (0..5).map(|i| [real(i), real(i) * 2.0, 0.5]).collect();
    assert!(says(hull(&line), CODE, "flat"));
    assert!(says(hull(&corners(1.0, 0.0, 1.0)), CODE, "flat"));
    // Nearly flat: refused under the limit, kept over it, on each axis.
    for turn in 0..3 {
        let turned = |thin: Real| -> Vec<_> {
            let mut points = corners(1.0, 1.0, thin);
            for point in &mut points {
                point.rotate_left(turn);
            }
            points
        };
        assert!(says(hull(&turned(0.5 * FLAT)), CODE, "flat"), "{turn}");
        assert!(hull(&turned(4.0 * FLAT)).is_ok(), "{turn}");
    }
    // A plate a thousand times wider than thick is no flat hull; in f64 a sheet is none either.
    assert!(hull(&corners(1.0, 0.001, 1.0)).is_ok());
    let fine = Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS;
    assert_eq!(hull(&corners(1.0, 0.000_01, 1.0)).is_ok(), fine);
    // Far from the origin, and a narrow plate: the width takes nothing from the thickness.
    let off: Vec<_> = corners(1.0, 0.0, 1.0)
        .iter()
        .map(|p| p.map(|x| x + 5.0))
        .collect();
    assert!(says(hull(&off), CODE, "flat"));
    assert!(hull(&corners(1.0, 0.01, 4.0 * FLAT)).is_ok());
    // Tiny as a whole, whatever its form.
    let cube = |size: Real| corners(size, size, size);
    assert!(says(hull(&cube(0.5 * SMALLEST)), CODE, "too small"));
    assert!(hull(&cube(2.0 * SMALLEST)).is_ok());
    assert!(hull(&cube(LARGEST)).is_ok());
    assert!(says(hull(&cube(2.0 * LARGEST)), CODE, "too far"));
    for bad in [Real::NAN, Real::INFINITY, Real::NEG_INFINITY] {
        for axis in 0..3 {
            let mut points = cube(1.0);
            points[7][axis] = bad;
            assert!(says(hull(&points), CODE, "point 7"), "{bad} {axis}");
        }
    }
}

/// Two triangles that make a square on the ground.
fn square() -> (Vec<[Real; 3]>, Vec<[u32; 3]>) {
    let points = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
    ];
    (points, vec![[0, 2, 1], [0, 3, 2]])
}

#[test]
fn a_mesh_with_an_index_out_of_range_is_a_coded_error() {
    const CODE: &str = "ATL-COLL-0007";
    let (points, triangles) = square();
    let mesh = TriangleMesh::new(&points, &triangles).unwrap();
    assert_eq!(mesh.points(), points);
    assert_eq!(mesh.triangles(), triangles);
    for corner in 0..3 {
        for index in [4, u32::MAX] {
            let mut bad = triangles.clone();
            bad[1][corner] = index;
            let made = TriangleMesh::new(&points, &bad);
            assert!(says(made, CODE, "triangle 1"), "{corner} {index}");
        }
    }
    assert!(says(TriangleMesh::new(&points, &[]), CODE, "no triangle"));
    assert!(says(TriangleMesh::new(&[], &triangles), CODE, "triangle 0"));
}

#[test]
fn a_mesh_with_a_triangle_without_area_is_a_coded_error() {
    const CODE: &str = "ATL-COLL-0007";
    let (mut points, triangles) = square();
    // A corner named twice, and three corners on a line.
    for flat in [[0, 1, 1], [1, 0, 1], [1, 1, 0], [2, 2, 2]] {
        let made = TriangleMesh::new(&points, &[triangles[0], flat]);
        assert!(says(made, CODE, "triangle 1"), "{flat:?}");
    }
    points.push([0.25, 0.0, 0.25]);
    let made = TriangleMesh::new(&points, &[[0, 4, 2]]);
    assert!(says(made, CODE, "no area"));
    // The line need not pass by the origin.
    let line = [[1.0, 5.0, 0.0], [2.0, 5.0, 1.0], [4.0, 5.0, 3.0]];
    let made = TriangleMesh::new(&line, &[[0, 1, 2]]);
    assert!(says(made, CODE, "no area"));
    // A thin one is a triangle still, and so is a tiny one.
    points.push([0.5, 0.01, 0.5]);
    assert!(TriangleMesh::new(&points, &[[0, 5, 2]]).is_ok());
    let tiny: Vec<_> = points.iter().map(|p| p.map(|x| x * 1e-5)).collect();
    assert!(TriangleMesh::new(&tiny, &triangles).is_ok());
    points[3][1] = Real::NAN;
    let made = TriangleMesh::new(&points, &[[0, 2, 1]]);
    assert!(says(made, CODE, "point 3"));
    points[3][1] = -2.0 * LARGEST;
    let made = TriangleMesh::new(&points, &[[0, 2, 1]]);
    assert!(says(made, CODE, "too far"));
}

#[test]
fn a_heightfield_with_a_non_finite_height_is_a_coded_error() {
    const CODE: &str = "ATL-COLL-0008";
    let flat = [0.0; 6];
    assert!(Heightfield::new(3, 2, &flat, [1.0, 2.0]).is_ok());
    for bad in [Real::NAN, Real::INFINITY, Real::NEG_INFINITY] {
        for at in [0, 4, 5] {
            let mut heights = flat;
            heights[at] = bad;
            let made = Heightfield::new(3, 2, &heights, [1.0, 2.0]);
            assert!(says(made, CODE, &format!("height {at} ")), "{bad} {at}");
        }
    }
    let mut high = flat;
    high[2] = -2.0 * LARGEST;
    assert!(says(
        Heightfield::new(3, 2, &high, [1.0; 2]),
        CODE,
        "too far"
    ));
}

#[test]
fn a_heightfield_with_a_bad_grid_is_a_coded_error() {
    const CODE: &str = "ATL-COLL-0008";
    let made = |columns, rows, cell| Heightfield::new(columns, rows, &[0.0; 6], cell);
    for (columns, rows) in [(1, 6), (6, 1), (0, 0)] {
        assert!(says(made(columns, rows, [1.0; 2]), CODE, "two columns"));
    }
    for (columns, rows) in [(2, 2), (4, 2), (usize::MAX, 2)] {
        assert!(says(made(columns, rows, [1.0; 2]), CODE, "6 heights"));
    }
    for bad in [0.0, -1.0, Real::NAN, Real::INFINITY, 0.5 * SMALLEST] {
        assert!(says(made(3, 2, [bad, 1.0]), CODE, "cell"), "{bad}");
        assert!(says(made(3, 2, [1.0, bad]), CODE, "cell"), "{bad}");
    }
    assert!(made(3, 2, [SMALLEST; 2]).is_ok());
    // Two cells of the largest size are too far across, one is not.
    assert!(says(made(3, 2, [2.0 * LARGEST, 1.0]), CODE, "too far"));
    assert!(says(made(2, 3, [1.0, 2.0 * LARGEST]), CODE, "too far"));
    assert!(made(3, 2, [LARGEST, 1.0]).is_ok());
}

#[test]
fn a_heightfield_has_its_middle_at_the_origin() {
    let heights = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let field = Heightfield::new(3, 2, &heights, [1.0, 4.0]).unwrap();
    assert_eq!((field.columns(), field.rows()), (3, 2));
    assert_eq!(field.heights(), heights);
    assert_eq!(field.cell().to_vec(), [1.0, 4.0]);
    assert_eq!(field.point(0, 0), Some([-1.0, 1.0, -2.0]));
    assert_eq!(field.point(2, 0), Some([1.0, 3.0, -2.0]));
    assert_eq!(field.point(1, 1), Some([0.0, 5.0, 2.0]));
    assert_eq!(field.point(3, 0), None);
    assert_eq!(field.point(0, 2), None);
    let bounds = atlas_spatial::BoxN::new([-1.0, 1.0, -2.0], [1.0, 6.0, 2.0]);
    assert_eq!(field.bounds(), bounds);
}

#[test]
fn a_cylinder_without_a_size_is_a_coded_error() {
    const CODE: &str = "ATL-COLL-0009";
    let fine = Cylinder::new(2.0, 0.5).unwrap();
    assert_eq!((fine.half_height(), fine.radius()), (2.0, 0.5));
    let bad = [
        0.0,
        -1.0,
        Real::NAN,
        Real::INFINITY,
        0.4 * SMALLEST,
        2.0 * LARGEST,
    ];
    for bad in bad {
        assert!(says(Cylinder::new(bad, 1.0), CODE, "half height"), "{bad}");
        assert!(says(Cylinder::new(1.0, bad), CODE, "radius"), "{bad}");
    }
    assert!(Cylinder::new(SMALLEST, LARGEST).is_ok());
}

#[test]
fn a_copy_of_a_shape_shares_its_points() {
    let mut points = corners(1.0, 2.0, 3.0);
    let hull = hull(&points).unwrap();
    points.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(hull.points(), points);
    assert_eq!(hull.clone().points().as_ptr(), hull.points().as_ptr());
}

fn points(least: usize) -> impl Strategy<Value = Vec<[Real; 3]>> {
    let axis = || (-1_000_i32..1_000).prop_map(|x| real(x) * 0.013);
    prop::collection::vec([axis(), axis(), axis()], least..40)
}

proptest! {
    #[test]
    fn bounds_hold_every_point_of_each_shape(
        points in points(9),
        half_height in 0.1_f64..9.0,
        radius in 0.1_f64..9.0,
        angle in 0.0_f64..6.3,
    ) {
        // The bounds hold each point and touch the outermost: no smaller box would do.
        let tight = |bounds: atlas_spatial::BoxN<3>, points: &[[Real; 3]]| {
            points.iter().all(|p| bounds.contains_point(*p))
                && (0..3).all(|i| {
                    points.iter().any(|p| p[i] <= bounds.min[i])
                        && points.iter().any(|p| p[i] >= bounds.max[i])
                })
        };
        if let Ok(hull) = ConvexHull::new(&points) {
            // Its corners, which every point is near by the gap.
            prop_assert!(tight(hull.bounds(), hull.points()));
            let held = hull.bounds().expanded(hull.gap() * real(1.001));
            prop_assert!(points.iter().all(|p| held.contains_point(*p)));
        }
        if let Ok(mesh) = TriangleMesh::new(&points, &[[0, 1, 2]]) {
            prop_assert!(tight(mesh.bounds(), &points));
        }
        let heights: Vec<Real> = points.iter().take(9).map(|p| p[1]).collect();
        let field = Heightfield::new(3, 3, &heights, [0.7, 1.3]).unwrap();
        let samples: Vec<_> = (0..9).filter_map(|i| field.point(i % 3, i / 3)).collect();
        prop_assert_eq!(samples.len(), 9);
        prop_assert!(tight(field.bounds(), &samples));
        let (h, r) = (real(half_height), real(radius));
        let bounds = Cylinder::new(h, r).unwrap().bounds();
        prop_assert_eq!((bounds.min, bounds.max), ([-r, -h, -r], [r, h, r]));
        let rim = [r * 0.999 * real(angle.cos()), h, r * 0.999 * real(angle.sin())];
        prop_assert!(bounds.contains_point(rim));
    }
}
