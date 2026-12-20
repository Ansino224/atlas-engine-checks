//! Dense uniform grid: the fastest structure for points in a bounded domain.

// The loops walk the `D` dimensions of several arrays at once.
#![expect(
    clippy::needless_range_loop,
    reason = "The loops walk the `D` dimensions of several arrays at once"
)]

use std::ops::Range;

use atlas_core::{err, Result};
use atlas_jobs::JobSystem;
use atlas_math::Real;

use crate::errors::{GRID_TOO_LARGE, INVALID_CELL_SIZE};
use crate::query::{distance_sq, nearest_k, reach, run_batch, run_batch_ranges, QueryBatch};
use crate::BoxN;

/// Maximum number of cells in a grid.
// tunable: spatial.grid.max_cells (planned)
const MAX_CELLS: usize = 1 << 26;

/// Queries of a batch whose cell lookups are done together before their elements are scanned.
// fixed: measured best of 1, 8, 16, 32 and 128 (35.8, 33.1, 32.5, 34.0, 36.6 ms)
const PHASE_GROUP: usize = 16;

/// A run of stored positions a query has to look at.
#[derive(Clone, Copy)]
struct Run {
    start: usize,
    end: usize,
    /// Whether the element at `start` is within the radius.
    first_hit: bool,
}

/// Temporary lists of a build, kept by the grid so the next build reuses them. They are not
/// part of the grid's value: two grids are equal whatever their scratch holds.
#[derive(Clone, Debug, Default)]
struct Scratch {
    cell_of: Vec<usize>,
    next: Vec<u32>,
    perm: Vec<u32>,
}

impl PartialEq for Scratch {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// Dense uniform grid in `D` dimensions over a bounded domain.
///
/// Elements are stored contiguously and sorted by cell (stable counting sort) with the last
/// dimension contiguous, in two parallel lists (positions and identifiers): a query walks
/// consecutive runs of positions and only touches the identifiers of those that match. It is
/// the fastest option when the domain is known and bounded; for unbounded data, use
/// [`crate::SpatialHash`]. Points outside the domain are assigned to the border cell (they
/// still answer queries correctly). It is built in one go; for moving elements, it is rebuilt
/// every tick.
#[derive(Clone, Debug, PartialEq)]
pub struct UniformGrid<const D: usize, T> {
    origin: [Real; D],
    cell: Real,
    inv: Real,
    dims: [usize; D],
    strides: [usize; D],
    starts: Vec<u32>,
    pos: Vec<[Real; D]>,
    ids: Vec<T>,
    /// Insertion position of each stored element (breaks ties between equal distances).
    order: Vec<u32>,
    bounds: Option<BoxN<D>>,
    scratch: Scratch,
}

impl<const D: usize, T: Copy> UniformGrid<D, T> {
    /// The cell size that answers queries of `radius` fastest: three times the radius, measured
    /// best with one element in every two cells of twice the radius (two and a half to three
    /// and a half are alike).
    #[must_use]
    pub fn cell_size_for_radius(radius: Real) -> Real {
        3.0 * radius
    }

    /// Builds the grid of `domain` with cells of `cell_size` and distributes the elements.
    ///
    /// # Errors
    /// `ATL-SPATIAL-0001` if the cell size is not positive and finite; `ATL-SPATIAL-0002` if
    /// the grid would need too many cells.
    pub fn build(domain: BoxN<D>, cell_size: Real, items: &[(T, [Real; D])]) -> Result<Self> {
        let mut grid = Self::empty(domain, cell_size)?;
        let cell_of: Vec<usize> = items
            .iter()
            .map(|(_, p)| grid.cell_index(grid.coords(*p)))
            .collect();
        grid.fill(items, &cell_of);
        Ok(grid)
    }

    /// Same as [`UniformGrid::build`], but computes the cells in parallel using the threads of
    /// `jobs`; the result is identical. The counting sort itself stays sequential: it is memory
    /// bound, and a parallel general-purpose sort measured slower (3.7 ms against 2.8 ms for
    /// 100 000 items).
    ///
    /// # Errors
    /// The same as [`UniformGrid::build`].
    pub fn build_parallel(
        jobs: &JobSystem,
        domain: BoxN<D>,
        cell_size: Real,
        items: &[(T, [Real; D])],
    ) -> Result<Self>
    where
        T: Send + Sync,
    {
        let mut grid = Self::empty(domain, cell_size)?;
        grid.rebuild_parallel(jobs, domain, cell_size, items)?;
        Ok(grid)
    }

    /// Builds the grid again in place for a new domain, cell size and set of elements, as
    /// [`UniformGrid::build_parallel`] would, **reusing every buffer** the grid already owns:
    /// for elements that move every tick this avoids allocating, and page-faulting, several
    /// megabytes per rebuild (a fresh 30 MB buffer costs about 6 ms, a reused one almost
    /// nothing). If the arguments are rejected the grid is left exactly as it was.
    ///
    /// # Errors
    /// The same as [`UniformGrid::build`].
    pub fn rebuild_parallel(
        &mut self,
        jobs: &JobSystem,
        domain: BoxN<D>,
        cell_size: Real,
        items: &[(T, [Real; D])],
    ) -> Result<()>
    where
        T: Send + Sync,
    {
        self.reset(domain, cell_size)?;
        let mut cell_of = std::mem::take(&mut self.scratch.cell_of);
        cell_of.clear();
        cell_of.resize(items.len(), 0);
        let grid = &*self;
        jobs.parallel_map_into(items, &mut cell_of, 4096, |_, (_, p)| {
            grid.cell_index(grid.coords(*p))
        });
        self.fill(items, &cell_of);
        self.scratch.cell_of = cell_of;
        Ok(())
    }

    fn empty(domain: BoxN<D>, cell_size: Real) -> Result<Self> {
        let mut grid = Self {
            origin: domain.min,
            cell: cell_size,
            inv: 1.0,
            dims: [1; D],
            strides: [1; D],
            starts: Vec::new(),
            pos: Vec::new(),
            ids: Vec::new(),
            order: Vec::new(),
            bounds: None,
            scratch: Scratch::default(),
        };
        grid.reset(domain, cell_size)?;
        Ok(grid)
    }

    /// Sets the geometry for a new domain and cell size and empties the cell table and the
    /// element lists, keeping their allocations. Nothing changes if the arguments are rejected.
    fn reset(&mut self, domain: BoxN<D>, cell_size: Real) -> Result<()> {
        if !cell_size.is_finite() || cell_size <= 0.0 {
            return Err(err!(INVALID_CELL_SIZE, size = cell_size));
        }
        let inv = 1.0 / cell_size;
        let mut dims = [1_usize; D];
        let mut cells: usize = 1;
        for i in 0..D {
            let span = ((domain.max[i] - domain.min[i]) * inv).ceil();
            dims[i] = if span.is_finite() && span >= 1.0 {
                span as usize
            } else {
                1
            };
            cells = cells.saturating_mul(dims[i]);
        }
        if cells > MAX_CELLS {
            return Err(err!(GRID_TOO_LARGE, cells = cells, limit = MAX_CELLS));
        }
        let mut strides = [1_usize; D];
        for i in (0..D.saturating_sub(1)).rev() {
            strides[i] = strides[i + 1] * dims[i + 1];
        }
        self.origin = domain.min;
        self.cell = cell_size;
        self.inv = inv;
        self.dims = dims;
        self.strides = strides;
        self.starts.clear();
        self.starts.resize(cells + 1, 0);
        self.pos.clear();
        self.ids.clear();
        self.order.clear();
        self.bounds = None;
        Ok(())
    }

    /// Stable counting sort: count, prefix sum and scatter. The temporary lists live in the
    /// grid and are reused by the next build.
    fn fill(&mut self, items: &[(T, [Real; D])], cell_of: &[usize]) {
        let cells = self.starts.len() - 1;
        for &c in cell_of {
            self.starts[c + 1] += 1;
        }
        for c in 0..cells {
            self.starts[c + 1] += self.starts[c];
        }
        let mut next = std::mem::take(&mut self.scratch.next);
        next.clear();
        next.extend_from_slice(&self.starts[..cells]);
        let mut perm = std::mem::take(&mut self.scratch.perm);
        perm.clear();
        perm.resize(items.len(), 0);
        for (i, &c) in cell_of.iter().enumerate() {
            perm[next[c] as usize] = u32::try_from(i).unwrap_or(u32::MAX);
            next[c] += 1;
        }
        self.gather(items, &perm);
        self.scratch.next = next;
        self.scratch.perm = perm;
    }

    fn gather(&mut self, items: &[(T, [Real; D])], perm: &[u32]) {
        self.ids.clear();
        self.ids.extend(perm.iter().map(|&i| items[i as usize].0));
        self.pos.clear();
        self.pos.extend(perm.iter().map(|&i| items[i as usize].1));
        self.bounds = items.iter().fold(None, |acc: Option<BoxN<D>>, (_, p)| {
            let point = BoxN::from_point(*p);
            Some(acc.map_or(point, |b| b.union(&point)))
        });
        self.order.clear();
        self.order.extend_from_slice(perm);
    }

    /// Returns the identifiers in storage order (by cell): position `i` of
    /// [`UniformGrid::query_radius_all`] corresponds to element `ids()[i]`.
    #[must_use]
    pub fn ids(&self) -> &[T] {
        &self.ids
    }

    /// Returns the number of cells per dimension.
    #[must_use]
    pub fn dims(&self) -> [usize; D] {
        self.dims
    }

    /// Returns the cell size.
    #[must_use]
    pub fn cell_size(&self) -> Real {
        self.cell
    }

    /// Returns the number of elements.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Returns whether there are no elements.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Returns the cell coordinates of a point, clamped to the domain.
    #[inline]
    fn coords(&self, p: [Real; D]) -> [usize; D] {
        let mut c = [0_usize; D];
        for i in 0..D {
            // The cast truncates towards zero (the floor of a non-negative value), saturates and
            // takes NaN to 0, so neither `floor` nor a branch is needed. A grid has fewer than
            // 2^31 cells, and the cast to 32 bits is the cheap one.
            let raw = ((p[i] - self.origin[i]) * self.inv) as i32;
            c[i] = (raw.max(0) as usize).min(self.dims[i] - 1);
        }
        c
    }

    #[inline]
    fn cell_index(&self, c: [usize; D]) -> usize {
        let mut index = 0;
        for i in 0..D {
            index += c[i] * self.strides[i];
        }
        index
    }

    /// Calls `f` with the run of stored positions of each row of cells between `lo` and `hi`.
    /// Contiguous cells of the last dimension form a single run of memory.
    #[inline]
    fn rows(&self, lo: [usize; D], hi: [usize; D], mut f: impl FnMut(Range<usize>)) {
        let last = D - 1;
        let mut cur = lo;
        loop {
            let mut base = 0;
            for i in 0..last {
                base += cur[i] * self.strides[i];
            }
            f(self.starts[base + lo[last]] as usize..self.starts[base + hi[last] + 1] as usize);
            let mut axis = last;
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
        let b = reach(center, radius);
        self.rows(self.coords(b.min), self.coords(b.max), |range| {
            for i in range {
                if distance_sq(self.pos[i], center) <= r2 {
                    out.push(self.ids[i]);
                }
            }
        });
    }

    /// Appends to `out` the elements inside the box (boundary included).
    pub fn query_box(&self, b: &BoxN<D>, out: &mut Vec<T>) {
        self.rows(self.coords(b.min), self.coords(b.max), |range| {
            for i in range {
                if b.contains_point(self.pos[i]) {
                    out.push(self.ids[i]);
                }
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
            |b, f| {
                self.rows(self.coords(b.min), self.coords(b.max), |range| {
                    for i in range {
                        f(i);
                    }
                });
            },
            |i| (self.ids[i], self.pos[i], self.order[i] as usize),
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
        run_batch_ranges(jobs, centers.len(), |range, counts, out| {
            let mut runs: Vec<Run> = Vec::new();
            let mut ends: Vec<usize> = Vec::with_capacity(PHASE_GROUP);
            let r2 = radius * radius;
            for group in centers[range].chunks(PHASE_GROUP) {
                // Each phase does one kind of memory read for the whole group, so the reads of
                // several queries overlap: the cell table, the first element of each run, the rest.
                runs.clear();
                ends.clear();
                for &center in group {
                    self.radius_runs(center, radius, &mut runs);
                    ends.push(runs.len());
                }
                // Nothing can predict which runs are empty, so they leave the list without a
                // branch (and read the first element of all, which is in the cache).
                let (mut from, mut kept) = (0, 0);
                for (&center, end) in group.iter().zip(&mut ends) {
                    for i in from..*end {
                        let Run { start, end, .. } = runs[i];
                        let some = start < end;
                        let first = self.pos.get(start * usize::from(some));
                        runs[kept] = Run {
                            start,
                            end,
                            first_hit: first.is_some_and(|p| distance_sq(*p, center) <= r2),
                        };
                        kept += usize::from(some);
                    }
                    from = std::mem::replace(end, kept);
                }
                let mut from = 0;
                for (&center, &end) in group.iter().zip(&ends) {
                    let before = out.len();
                    for run in &runs[from..end] {
                        if run.first_hit {
                            out.push(self.ids[run.start]);
                        }
                        for i in run.start + 1..run.end {
                            if distance_sq(self.pos[i], center) <= r2 {
                                out.push(self.ids[i]);
                            }
                        }
                    }
                    counts.push(u32::try_from(out.len() - before).unwrap_or(u32::MAX));
                    from = end;
                }
            }
        })
    }

    /// Appends to `runs` the runs of stored positions that may hold elements within `radius` of
    /// `center` (none for a negative or NaN radius).
    fn radius_runs(&self, center: [Real; D], radius: Real, runs: &mut Vec<Run>) {
        if radius.is_nan() || radius < 0.0 {
            return;
        }
        let b = reach(center, radius);
        self.rows(self.coords(b.min), self.coords(b.max), |range| {
            runs.push(Run {
                start: range.start,
                end: range.end,
                first_hit: false,
            });
        });
    }

    /// Runs a radius query **for each element of the grid** (including itself), in storage
    /// order ([`UniformGrid::ids`]). It is the fastest way to find the neighbors of all
    /// elements (broadphase, crowds): the queries go in cell order, so each one reuses the
    /// memory of the previous one.
    #[must_use]
    pub fn query_radius_all(&self, jobs: &JobSystem, radius: Real) -> QueryBatch<T>
    where
        T: Send + Sync,
    {
        run_batch_ranges(jobs, self.len(), |range, counts, out| {
            for i in range {
                let before = out.len();
                self.query_radius(self.pos[i], radius, out);
                counts.push(u32::try_from(out.len() - before).unwrap_or(u32::MAX));
            }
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
#[path = "grid_tests.rs"]
mod tests;
