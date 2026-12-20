//! Spatial hash: uniform cells for dense, moving entities.

// The loops walk the `D` dimensions of several arrays at once.

use std::collections::HashMap; // api-style: allow(hash) fixed hasher: the order depends only on the inserted data
use std::hash::{BuildHasherDefault, Hasher};

use atlas_core::{err, Result};
use atlas_jobs::JobSystem;
use atlas_math::Real;

use crate::errors::INVALID_CELL_SIZE;
use crate::query::{distance_sq, nearest_k, run_batch, QueryBatch};
use crate::BoxN;

/// Fast (non-cryptographic) hash for cell coordinates.
#[derive(Default)]
struct CellHasher(u64);

impl CellHasher {
    fn mix(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for CellHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.mix(u64::from(*byte));
        }
    }

    fn write_i64(&mut self, value: i64) {
        self.mix(value as u64);
    }

    fn write_usize(&mut self, value: usize) {
        self.mix(value as u64);
    }
}

type Cells<const D: usize> = HashMap<[i64; D], Vec<usize>, BuildHasherDefault<CellHasher>>;

/// Spatial hash in `D` dimensions: each element goes to the cell that contains its position.
///
/// Designed for dense, moving elements: it is emptied and refilled every tick (`clear` and
/// `insert`) and queried by radius, by box or by nearest neighbors. Queries walk the cells in
/// a fixed order, so the order of the results depends only on the inserted data. Positions
/// must be finite.
pub struct SpatialHash<const D: usize, T> {
    cell: Real,
    inv: Real,
    cells: Cells<D>,
    items: Vec<(T, [Real; D])>,
    bounds: Option<BoxN<D>>,
}

impl<const D: usize, T: Copy> SpatialHash<D, T> {
    /// Creates an empty hash. A cell size close to the typical query radius is the fastest.
    ///
    /// # Errors
    /// `ATL-SPATIAL-0001` if the size is not positive and finite.
    pub fn new(cell_size: Real) -> Result<Self> {
        if !cell_size.is_finite() || cell_size <= 0.0 {
            return Err(err!(INVALID_CELL_SIZE, size = cell_size));
        }
        Ok(Self {
            cell: cell_size,
            inv: 1.0 / cell_size,
            cells: Cells::default(),
            items: Vec::new(),
            bounds: None,
        })
    }

    /// Returns the cell size.
    #[must_use]
    pub fn cell_size(&self) -> Real {
        self.cell
    }

    /// Returns the number of elements.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns whether there are no elements.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Removes all elements.
    pub fn clear(&mut self) {
        self.cells.clear();
        self.items.clear();
        self.bounds = None;
    }

    fn cell_of(&self, p: [Real; D]) -> [i64; D] {
        let mut cell = [0_i64; D];
        for i in 0..D {
            cell[i] = (p[i] * self.inv).floor() as i64;
        }
        cell
    }

    /// Adds an element at a position.
    pub fn insert(&mut self, item: T, pos: [Real; D]) {
        let index = self.items.len();
        self.cells.entry(self.cell_of(pos)).or_default().push(index);
        self.items.push((item, pos));
        let point = BoxN::from_point(pos);
        self.bounds = Some(self.bounds.map_or(point, |b| b.union(&point)));
    }

    /// Adds many elements.
    pub fn extend(&mut self, items: impl IntoIterator<Item = (T, [Real; D])>) {
        for (item, pos) in items {
            self.insert(item, pos);
        }
    }

    /// Calls `f` with the index of each element that may be inside the box (it may include
    /// others: the caller filters). With huge boxes it walks all elements instead of the cells.
    fn candidates(&self, b: &BoxN<D>, mut f: impl FnMut(usize)) {
        let lo = self.cell_of(b.min);
        let hi = self.cell_of(b.max);
        let mut count: usize = 1;
        for i in 0..D {
            let span = usize::try_from(hi[i].saturating_sub(lo[i]).saturating_add(1))
                .unwrap_or(usize::MAX);
            count = count.saturating_mul(span);
        }
        if count > self.items.len() {
            (0..self.items.len()).for_each(f);
            return;
        }
        let mut cur = lo;
        loop {
            if let Some(list) = self.cells.get(&cur) {
                for &i in list {
                    f(i);
                }
            }
            let mut axis = D;
            loop {
                if axis == 0 {
                    return;
                }
                axis -= 1;
                if cur[axis] < hi[axis] {
                    cur[axis] += 1;
                    break;
                }
                cur[axis] = lo[axis];
            }
        }
    }

    /// Appends to `out` the elements at distance `radius` or less from `center` (boundary
    /// included).
    pub fn query_radius(&self, center: [Real; D], radius: Real, out: &mut Vec<T>) {
        if radius.is_nan() || radius < 0.0 {
            return;
        }
        let r2 = radius * radius;
        self.candidates(&BoxN::from_center_half(center, [radius; D]), |i| {
            let (item, pos) = self.items[i];
            if distance_sq(pos, center) <= r2 {
                out.push(item);
            }
        });
    }

    /// Appends to `out` the elements inside the box (boundary included).
    pub fn query_box(&self, b: &BoxN<D>, out: &mut Vec<T>) {
        self.candidates(b, |i| {
            let (item, pos) = self.items[i];
            if b.contains_point(pos) {
                out.push(item);
            }
        });
    }

    /// Returns the `k` elements nearest to `center` within `max_dist`, from smallest to largest
    /// distance (on equal distance, in insertion order).
    #[must_use]
    pub fn nearest_k(&self, center: [Real; D], k: usize, max_dist: Real) -> Vec<(T, Real)> {
        let Some(bounds) = &self.bounds else {
            return Vec::new();
        };
        nearest_k(
            bounds,
            self.cell,
            center,
            k,
            max_dist,
            |b, f| self.candidates(b, f),
            |i| (self.items[i].0, self.items[i].1, i),
        )
    }

    /// Runs radius queries for many centers at once, spread across the threads of `jobs`.
    #[must_use]
    pub fn query_radius_batch(
        &self,
        jobs: &JobSystem,
        centers: &[[Real; D]],
        radius: Real,
    ) -> QueryBatch<T>
    where
        T: Send + Sync,
    {
        run_batch(jobs, centers.len(), |i, out| {
            self.query_radius(centers[i], radius, out);
        })
    }

    /// Runs `k`-nearest searches for many centers at once, spread across the threads.
    #[must_use]
    pub fn nearest_k_batch(
        &self,
        jobs: &JobSystem,
        centers: &[[Real; D]],
        k: usize,
        max_dist: Real,
    ) -> QueryBatch<(T, Real)>
    where
        T: Send + Sync,
    {
        run_batch(jobs, centers.len(), |i, out| {
            out.extend(self.nearest_k(centers[i], k, max_dist));
        })
    }
}

#[cfg(test)]
#[path = "hash_tests.rs"]
mod tests;
