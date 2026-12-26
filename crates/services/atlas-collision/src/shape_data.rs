//! Descriptions of the solids and surfaces that are more than a few numbers: a convex hull, a
//! triangle mesh, a heightfield and a cylinder, in three dimensions and in their own frame. Each
//! is checked when made and never changes after, so whoever holds one need not check it again. A
//! clone shares the points.

use std::sync::Arc;

use atlas_core::{err, Result};
use atlas_math::{Real, Vec3};
use atlas_spatial::BoxN;

use crate::errors::{INVALID_HEIGHTFIELD, INVALID_HULL, INVALID_MESH, INVALID_SIZE};

/// The smallest size of a shape, a cell of a grid or a radius.
// fixed: a micrometre; its cube is still a normal number in f32
const SMALLEST: Real = 1e-6;

/// The farthest a point may be from the origin of its shape, on each axis.
// fixed: 1e9 km holds any body; its cube is still a finite number in f32
pub(crate) const LARGEST: Real = 1e12;

/// The thickness of a hull, as a part of its length, under which it counts as flat.
// fixed: well over the rounding of its points in each precision, well under any real plate
const FLAT: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
    1e-6
} else {
    1e-4
};

/// The sine between two edges of a triangle under which it has no area.
// fixed: a few times the rounding of a cross product in each precision
const NO_AREA: Real = 16.0 * Real::EPSILON;

/// A convex hull: the smallest convex solid that holds some points.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvexHull {
    points: Arc<[[Real; 3]]>,
    bounds: BoxN<3>,
}

impl ConvexHull {
    /// The hull of `points`. They are kept as they come, those inside the hull too.
    ///
    /// # Errors
    /// `ATL-COLL-0006` with fewer than four points, one that is not finite or too far from the
    /// origin, or points on one plane (or line, or place): such a hull has no volume.
    pub fn new(points: &[[Real; 3]]) -> Result<Self> {
        let refuse = |problem: String| err!(INVALID_HULL, problem = problem);
        if points.len() < 4 {
            return Err(refuse("needs at least four points".to_owned()));
        }
        let bounds = bounds_of(points).map_err(refuse)?;
        let size = (0..3).map(|i| bounds.max[i] - bounds.min[i]);
        let size = size.fold(0.0, Real::max);
        if size < SMALLEST {
            return Err(refuse("is too small".to_owned()));
        }
        if thickness(points, size) < FLAT {
            return Err(refuse("is flat: it has no volume".to_owned()));
        }
        Ok(Self {
            points: points.into(),
            bounds,
        })
    }

    /// The points it was made from.
    #[must_use]
    pub fn points(&self) -> &[[Real; 3]] {
        &self.points
    }

    /// The box that holds it, in its own frame.
    #[must_use]
    pub fn bounds(&self) -> BoxN<3> {
        self.bounds
    }
}

/// Triangles that share their points: a surface, with no inside.
#[derive(Clone, Debug, PartialEq)]
pub struct TriangleMesh {
    points: Arc<[[Real; 3]]>,
    triangles: Arc<[[u32; 3]]>,
    bounds: BoxN<3>,
}

impl TriangleMesh {
    /// The mesh of `triangles`, each the places of its corners in `points`.
    ///
    /// # Errors
    /// `ATL-COLL-0007` without a triangle, with a corner that is not in `points`, with a triangle
    /// that has no area, or with a point that is not finite or too far from the origin.
    pub fn new(points: &[[Real; 3]], triangles: &[[u32; 3]]) -> Result<Self> {
        let refuse = |problem: String| err!(INVALID_MESH, problem = problem);
        if triangles.is_empty() {
            return Err(refuse("has no triangle".to_owned()));
        }
        let bounds = bounds_of(points).map_err(refuse)?;
        for (i, corners) in triangles.iter().enumerate() {
            let point = |k: u32| points.get(usize::try_from(k).ok()?).copied();
            let [Some(a), Some(b), Some(c)] = corners.map(point) else {
                let count = points.len();
                return Err(refuse(format!(
                    "has triangle {i} with a corner outside its {count} points"
                )));
            };
            if !has_area([a, b, c].map(Vec3::from_array)) {
                return Err(refuse(format!("has triangle {i} with no area")));
            }
        }
        Ok(Self {
            points: points.into(),
            triangles: triangles.into(),
            bounds,
        })
    }

    /// The points.
    #[must_use]
    pub fn points(&self) -> &[[Real; 3]] {
        &self.points
    }

    /// The triangles, each the places of its corners in [`Self::points`].
    #[must_use]
    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    /// The box that holds every point, in its own frame.
    #[must_use]
    pub fn bounds(&self) -> BoxN<3> {
        self.bounds
    }
}

/// Heights along local y over a grid on x (the columns) and z (the rows), whose middle is the
/// origin: a surface, with no inside.
#[derive(Clone, Debug, PartialEq)]
pub struct Heightfield {
    columns: usize,
    rows: usize,
    heights: Arc<[Real]>,
    cell: [Real; 2],
    bounds: BoxN<3>,
}

impl Heightfield {
    /// The field of `heights`, row after row, `cell` apart on x and on z.
    ///
    /// # Errors
    /// `ATL-COLL-0008` with fewer than two columns or rows, a count of heights that is not that
    /// of the grid, a height that is not finite, a cell without a size, or a point too far from
    /// the origin.
    pub fn new(columns: usize, rows: usize, heights: &[Real], cell: [Real; 2]) -> Result<Self> {
        let refuse = |problem: String| err!(INVALID_HEIGHTFIELD, problem = problem);
        if columns < 2 || rows < 2 {
            return Err(refuse("needs at least two columns and two rows".to_owned()));
        }
        let count = heights.len();
        if columns.checked_mul(rows) != Some(count) {
            return Err(refuse(format!(
                "has {count} heights for {columns} columns and {rows} rows"
            )));
        }
        if !cell.iter().all(|c| c.is_finite() && *c >= SMALLEST) {
            return Err(refuse("has a cell without a size".to_owned()));
        }
        if let Some(i) = heights.iter().position(|h| !h.is_finite()) {
            return Err(refuse(format!("has height {i} that is not a number")));
        }
        let (low, high) = heights
            .iter()
            .fold((Real::INFINITY, Real::NEG_INFINITY), |(low, high), h| {
                (low.min(*h), high.max(*h))
            });
        let (x, z) = (
            from_middle(0, columns, cell[0]),
            from_middle(0, rows, cell[1]),
        );
        let bounds = BoxN::new([x, low, z], [-x, high, -z]);
        if !near_enough(&bounds.min) || !near_enough(&bounds.max) {
            return Err(refuse("has a point too far from its origin".to_owned()));
        }
        Ok(Self {
            columns,
            rows,
            heights: heights.into(),
            cell,
            bounds,
        })
    }

    /// How many heights a row has (along x).
    #[must_use]
    pub fn columns(&self) -> usize {
        self.columns
    }

    /// How many rows it has (along z).
    #[must_use]
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// The heights, row after row.
    #[must_use]
    pub fn heights(&self) -> &[Real] {
        &self.heights
    }

    /// How far apart the heights are on x and on z.
    #[must_use]
    pub fn cell(&self) -> [Real; 2] {
        self.cell
    }

    /// The point of the surface at a place of the grid, or `None` outside it.
    #[must_use]
    pub fn point(&self, column: usize, row: usize) -> Option<[Real; 3]> {
        if column >= self.columns || row >= self.rows {
            return None;
        }
        let height = *self.heights.get(row * self.columns + column)?;
        Some([
            from_middle(column, self.columns, self.cell[0]),
            height,
            from_middle(row, self.rows, self.cell[1]),
        ])
    }

    /// The box that holds it, in its own frame.
    #[must_use]
    pub fn bounds(&self) -> BoxN<3> {
        self.bounds
    }
}

/// A cylinder along local y.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cylinder {
    half_height: Real,
    radius: Real,
}

impl Cylinder {
    /// The cylinder from `-half_height` to `half_height` with that radius.
    ///
    /// # Errors
    /// `ATL-COLL-0009` with a size that is not finite, or less than a micrometre, or too large.
    pub fn new(half_height: Real, radius: Real) -> Result<Self> {
        for (name, size) in [("half height", half_height), ("radius", radius)] {
            if !(SMALLEST..=LARGEST).contains(&size) {
                return Err(err!(
                    INVALID_SIZE,
                    shape = "cylinder",
                    name = name,
                    size = size
                ));
            }
        }
        Ok(Self {
            half_height,
            radius,
        })
    }

    /// Half its length.
    #[must_use]
    pub fn half_height(&self) -> Real {
        self.half_height
    }

    /// Its radius.
    #[must_use]
    pub fn radius(&self) -> Real {
        self.radius
    }

    /// The box that holds it, in its own frame.
    #[must_use]
    pub fn bounds(&self) -> BoxN<3> {
        BoxN::from_center_half([0.0; 3], [self.radius, self.half_height, self.radius])
    }
}

/// Where column (or row) `i` of `count` is, `cell` apart, from the middle of them all.
fn from_middle(i: usize, count: usize, cell: Real) -> Real {
    (i as Real - 0.5 * (count - 1) as Real) * cell
}

fn near_enough(p: &[Real; 3]) -> bool {
    p.iter().all(|x| x.abs() <= LARGEST)
}

/// The box that holds `points`, or what is wrong with one of them.
fn bounds_of(points: &[[Real; 3]]) -> std::result::Result<BoxN<3>, String> {
    let mut bounds = BoxN::from_point(points.first().copied().unwrap_or_default());
    for (i, p) in points.iter().enumerate() {
        if !p.iter().all(|x| x.is_finite()) {
            return Err(format!("has point {i} that is not a number"));
        }
        if !near_enough(p) {
            return Err(format!("has point {i} too far from its origin"));
        }
        bounds = bounds.union(&BoxN::from_point(*p));
    }
    Ok(bounds)
}

/// How far the points leave the best line and the best plane through some of them, the least of
/// both, as a part of `size`.
fn thickness(points: &[[Real; 3]], size: Real) -> Real {
    let Some(first) = points.first().map(|p| Vec3::from_array(*p)) else {
        return 0.0;
    };
    // Measured from the first point and in sizes, so nothing overflows.
    let from_first = || points.iter().map(|p| (Vec3::from_array(*p) - first) / size);
    let far = |measure: &dyn Fn(Vec3) -> Real| {
        from_first().fold((0.0, Vec3::ZERO), |best, p| {
            let far = measure(p);
            if far > best.0 {
                (far, p)
            } else {
                best
            }
        })
    };
    let (_, along) = far(&|p| p.length());
    let (area, across) = far(&|p| along.cross(p).length());
    if area < FLAT {
        return 0.0;
    }
    let normal = along.cross(across);
    let (volume, _) = far(&|p| normal.dot(p).abs());
    volume / area
}

/// Whether a triangle has an area that rounding did not make.
fn has_area([a, b, c]: [Vec3; 3]) -> bool {
    let (along, across) = ((b - a).normalize_or_zero(), (c - b).normalize_or_zero());
    along.cross(across).length() > NO_AREA
}

#[cfg(test)]
#[path = "shape_data_tests.rs"]
mod tests;
