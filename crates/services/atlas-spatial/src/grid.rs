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

/// Elements whose cells one task finds.
// fixed: a unit of work of some microseconds; it changes no answer
const CELL_GRAIN: usize = 4096;

/// Fewer elements than this are sorted on one thread.
// fixed: at 10 000 the two ways cost about the same, at 30 000 twelve threads take 0.7 of the time
const SPLIT_FROM: usize = 16_384;

/// Elements of a block of the parallel build.
// fixed: a quarter and a half of it were slower for 100 000 elements, four times it alike for a million
const BLOCK: usize = 1 << 16;

/// Elements for each bucket, until there are [`BUCKETS`].
// fixed: 256, 512 and 2 048 were no faster for 100 000 elements
const BUCKET_ELEMENTS: usize = 1024;

/// Most buckets of consecutive cells in the parallel build.
// fixed: 4 096 was slower for a million elements and alike for ten million, 256 alike for a million
const BUCKETS: usize = 1024;

/// A run of stored positions a query has to look at; it is not empty.
#[derive(Clone, Copy)]
struct Run {
    start: u32,
    end: u32,
    /// Whether the element at `start` is within the radius.
    first_hit: bool,
}

/// Lists kept by the grid so the next build reuses them. They are not part of the grid's value:
/// two grids are equal whatever their scratch holds.
#[derive(Clone, Debug, Default)]
struct Scratch {
    /// The cell of each element given to the last [`UniformGrid::rebuild_parallel`].
    cell_of: Vec<u32>,
    /// The cell and the place among the elements given of each one, by block and bucket.
    by_bucket: Vec<(u32, u32)>,
    /// For each block, where each of its buckets starts.
    offsets: Vec<u32>,
}

impl PartialEq for Scratch {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// The part of the grid that one bucket fills: a run of cells and the elements in them.
struct Bucket<'a, const D: usize, T> {
    index: usize,
    /// Stored position of its first element.
    base: u32,
    starts: &'a mut [u32],
    pos: &'a mut [[Real; D]],
    ids: &'a mut [T],
    order: &'a mut [u32],
}

/// Turns the count of each cell into the end of its run; `base` is the start of the first one.
fn ends_from_counts(counts: &mut [u32], base: u32) {
    let mut end = base;
    for count in counts {
        end += *count;
        *count = end;
    }
}

fn union<const D: usize>(a: Option<BoxN<D>>, b: Option<BoxN<D>>) -> Option<BoxN<D>> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.union(&b)),
        (a, b) => a.or(b),
    }
}

fn bounds_of<const D: usize, T>(items: &[(T, [Real; D])]) -> Option<BoxN<D>> {
    items.iter().fold(None, |bounds, (_, p)| {
        union(bounds, Some(BoxN::from_point(*p)))
    })
}

fn index32(i: usize) -> u32 {
    u32::try_from(i).unwrap_or(u32::MAX)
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
        let cell_of: Vec<u32> = items.iter().map(|(_, p)| grid.cell_of(*p)).collect();
        grid.bounds = bounds_of(items);
        grid.fill(items, &cell_of);
        Ok(grid)
    }

    /// Same as [`UniformGrid::build`], using the threads of `jobs`; the result is identical with
    /// any number of them.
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
    /// nothing). When no element left its cell since the last call, nothing is sorted. If the arguments are rejected the grid is left exactly as it was.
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
        self.refresh(jobs, domain, cell_size, items).map(|_| ())
    }

    /// Does the work of [`UniformGrid::rebuild_parallel`] and returns how many elements were put
    /// into place again.
    fn refresh(
        &mut self,
        jobs: &JobSystem,
        domain: BoxN<D>,
        cell_size: Real,
        items: &[(T, [Real; D])],
    ) -> Result<usize>
    where
        T: Send + Sync,
    {
        let cells = self.starts.len();
        self.reset(domain, cell_size)?;
        let mut cell_of = std::mem::take(&mut self.scratch.cell_of);
        // With as many cells and each element in the cell of the same index, the order holds even
        // if the cells are other ones.
        let known = self.starts.len() == cells && cell_of.len() == items.len();
        cell_of.resize(items.len(), 0);
        let moved = self.find_cells(jobs, items, &mut cell_of);
        let still = known && !moved;
        if still {
            self.refill(jobs, items);
        } else if items.len() < SPLIT_FROM {
            self.fill(items, &cell_of);
        } else {
            self.fill_parallel(jobs, items, &cell_of);
        }
        self.scratch.cell_of = cell_of;
        Ok(if still { 0 } else { items.len() })
    }

    /// Writes the cell of each element and the bounds of all; returns whether any cell differs
    /// from the one that was there.
    fn find_cells(
        &mut self,
        jobs: &JobSystem,
        items: &[(T, [Real; D])],
        cell_of: &mut [u32],
    ) -> bool
    where
        T: Send + Sync,
    {
        let grid = &*self;
        let mut parts: Vec<_> = items
            .chunks(CELL_GRAIN)
            .zip(cell_of.chunks_mut(CELL_GRAIN))
            .map(|(items, cells)| (items, cells, false, None))
            .collect();
        jobs.parallel_for_each_mut(&mut parts, |(items, cells, moved, bounds)| {
            for ((_, p), cell) in items.iter().zip(cells.iter_mut()) {
                let now = grid.cell_of(*p);
                *moved |= now != *cell;
                *cell = now;
            }
            *bounds = bounds_of(items);
        });
        let (moved, bounds) = parts
            .into_iter()
            .fold((false, None), |(moved, bounds), part| {
                (moved | part.2, union(bounds, part.3))
            });
        self.bounds = bounds;
        moved
    }

    /// Every element is still in its cell: only the positions and the identifiers are read again.
    fn refill(&mut self, jobs: &JobSystem, items: &[(T, [Real; D])])
    where
        T: Send + Sync,
    {
        let mut parts: Vec<_> = self
            .order
            .chunks(CELL_GRAIN)
            .zip(self.pos.chunks_mut(CELL_GRAIN))
            .zip(self.ids.chunks_mut(CELL_GRAIN))
            .collect();
        jobs.parallel_for_each_mut(&mut parts, |((order, pos), ids)| {
            for ((&i, pos), id) in order.iter().zip(pos.iter_mut()).zip(ids.iter_mut()) {
                (*id, *pos) = items[i as usize];
            }
        });
    }

    /// The same result as [`UniformGrid::fill`] in two passes over memory that is close together.
    /// The cells are cut into buckets of consecutive cells. Each block of elements is sorted by
    /// bucket on its own; then each bucket takes its elements from the blocks, in the order of
    /// the blocks, and sorts them by cell into its part of the grid. Blocks and buckets do not
    /// depend on the number of threads, and no two of them write the same place.
    fn fill_parallel(&mut self, jobs: &JobSystem, items: &[(T, [Real; D])], cell_of: &[u32])
    where
        T: Send + Sync,
    {
        let Some(&(some_id, _)) = items.first() else {
            return self.fill(items, cell_of);
        };
        let (n, cells) = (items.len(), self.starts.len() - 1);
        let most = (n / BUCKET_ELEMENTS).clamp(1, BUCKETS);
        let mut shift = 0;
        while (cells - 1) >> shift >= most {
            shift += 1;
        }
        let buckets = ((cells - 1) >> shift) + 1;
        let row = buckets + 1;

        let Scratch {
            by_bucket, offsets, ..
        } = &mut self.scratch;
        by_bucket.resize(n, (0, 0));
        offsets.resize(n.div_ceil(BLOCK) * row, 0);
        let mut blocks: Vec<_> = by_bucket
            .chunks_mut(BLOCK)
            .zip(offsets.chunks_mut(row))
            .zip(cell_of.chunks(BLOCK))
            .enumerate()
            .collect();
        jobs.parallel_for_each_mut(&mut blocks, |(b, ((by_bucket, offsets), cells))| {
            offsets.fill(0);
            for &cell in *cells {
                offsets[(cell >> shift) as usize] += 1;
            }
            ends_from_counts(offsets, 0);
            let first = *b * BLOCK;
            for (i, &cell) in cells.iter().enumerate().rev() {
                let slot = &mut offsets[(cell >> shift) as usize];
                *slot -= 1;
                by_bucket[*slot as usize] = (cell, index32(first + i));
            }
        });

        self.pos.resize(n, [0.0; D]);
        self.ids.resize(n, some_id);
        self.order.resize(n, 0);
        self.starts[cells] = index32(n);
        let mut parts = Vec::with_capacity(buckets);
        let (mut pos, mut ids) = (&mut self.pos[..], &mut self.ids[..]);
        let (mut order, mut base) = (&mut self.order[..], 0);
        for (index, starts) in self.starts[..cells].chunks_mut(1 << shift).enumerate() {
            let len: u32 = offsets
                .chunks(row)
                .map(|block| block[index + 1] - block[index])
                .sum();
            let part = Bucket {
                index,
                base,
                starts,
                pos: pos.split_off_mut(..len as usize).unwrap_or_default(),
                ids: ids.split_off_mut(..len as usize).unwrap_or_default(),
                order: order.split_off_mut(..len as usize).unwrap_or_default(),
            };
            base += len;
            parts.push(part);
        }
        let (by_bucket, offsets) = (&by_bucket[..], &offsets[..]);
        jobs.parallel_for_each_mut(&mut parts, |part| {
            let first = part.index << shift;
            let runs = by_bucket
                .chunks(BLOCK)
                .zip(offsets.chunks(row))
                .map(|(block, at)| &block[at[part.index] as usize..at[part.index + 1] as usize]);
            part.starts.fill(0);
            for run in runs.clone() {
                for &(cell, _) in run {
                    part.starts[cell as usize - first] += 1;
                }
            }
            ends_from_counts(part.starts, part.base);
            for run in runs.rev() {
                for &(cell, i) in run.iter().rev() {
                    let slot = &mut part.starts[cell as usize - first];
                    *slot -= 1;
                    let at = (*slot - part.base) as usize;
                    (part.ids[at], part.pos[at]) = items[i as usize];
                    part.order[at] = i;
                }
            }
        });
    }

    fn empty(domain: BoxN<D>, cell_size: Real) -> Result<Self> {
        let mut grid = Self {
            origin: domain.min,
            cell: cell_size,
            inv: 1.0,
            dims: [1; D],
            strides: [1; D],
            starts: vec![0; 2],
            pos: Vec::new(),
            ids: Vec::new(),
            order: Vec::new(),
            bounds: None,
            scratch: Scratch::default(),
        };
        grid.reset(domain, cell_size)?;
        Ok(grid)
    }

    /// Sets the geometry for a new domain and cell size; the elements stay as they are. Nothing
    /// changes if the arguments are rejected.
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
        self.starts.resize(cells + 1, 0);
        Ok(())
    }

    /// Stable counting sort: count, ends of the runs, and placing from the last element to the
    /// first, which leaves the start of each run in the table.
    fn fill(&mut self, items: &[(T, [Real; D])], cell_of: &[u32]) {
        self.starts.fill(0);
        for &c in cell_of {
            self.starts[c as usize] += 1;
        }
        ends_from_counts(&mut self.starts, 0);
        self.order.resize(items.len(), 0);
        for (i, &c) in cell_of.iter().enumerate().rev() {
            let slot = &mut self.starts[c as usize];
            *slot -= 1;
            self.order[*slot as usize] = index32(i);
        }
        self.ids.clear();
        self.pos.clear();
        self.ids
            .extend(self.order.iter().map(|&i| items[i as usize].0));
        self.pos
            .extend(self.order.iter().map(|&i| items[i as usize].1));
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

    /// Returns the index of the cell of a point.
    #[inline]
    fn cell_of(&self, p: [Real; D]) -> u32 {
        // Below `MAX_CELLS`, so it fits.
        self.cell_index(self.coords(p)) as u32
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
                let mut from = 0;
                for (&center, &end) in group.iter().zip(&ends) {
                    for run in &mut runs[from..end] {
                        run.first_hit = distance_sq(self.pos[run.start as usize], center) <= r2;
                    }
                    from = end;
                }
                let mut from = 0;
                for (&center, &end) in group.iter().zip(&ends) {
                    let before = out.len();
                    for run in &runs[from..end] {
                        if run.first_hit {
                            out.push(self.ids[run.start as usize]);
                        }
                        for i in run.start as usize + 1..run.end as usize {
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
            if !range.is_empty() {
                runs.push(Run {
                    start: u32::try_from(range.start).unwrap_or(u32::MAX),
                    end: u32::try_from(range.end).unwrap_or(u32::MAX),
                    first_hit: false,
                });
            }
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
