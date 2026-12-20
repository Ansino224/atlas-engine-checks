//! Shared pieces of the point structures: query batches and nearest neighbors.

// The loops walk the `D` dimensions of several arrays at once.
#![expect(
    clippy::needless_range_loop,
    reason = "The loops walk the `D` dimensions of several arrays at once"
)]

use atlas_jobs::JobSystem;
use atlas_math::Real;

use crate::BoxN;

/// Results of many queries in CSR format: those of query `i` are
/// `items[offsets[i]..offsets[i + 1]]`. The order is that of the queries and, within each one,
/// the same a standalone query would give, with any number of threads.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryBatch<T> {
    /// Offsets: `len() + 1` increasing values.
    pub offsets: Vec<u32>,
    /// Results of all the queries, back to back.
    pub items: Vec<T>,
}

impl<T> QueryBatch<T> {
    /// Returns the number of queries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    /// Returns whether there are no queries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the results of query `i` (empty if `i` does not exist).
    #[must_use]
    pub fn results(&self, i: usize) -> &[T] {
        match (self.offsets.get(i), self.offsets.get(i + 1)) {
            (Some(&start), Some(&end)) => &self.items[start as usize..end as usize],
            _ => &[],
        }
    }
}

/// Queries are grouped into ranges of this size across the threads.
// tunable: spatial.grain.queries (planned)
const QUERY_GRAIN: usize = 256;

/// Runs `queries` queries spread across the threads and gathers their results in order.
pub(crate) fn run_batch<R: Send>(
    jobs: &JobSystem,
    queries: usize,
    run: impl Fn(usize, &mut Vec<R>) + Sync,
) -> QueryBatch<R> {
    run_batch_ranges(jobs, queries, |range, counts, items| {
        for i in range {
            let before = items.len();
            run(i, items);
            counts.push(u32::try_from(items.len() - before).unwrap_or(u32::MAX));
        }
    })
}

/// Like [`run_batch`], but `run` receives a whole range of queries and appends to `counts`
/// how many results each one gave (in order) and to `items` the results. This lets a structure
/// process several queries at once (for example, in two phases) so that the memory accesses of
/// several queries are issued in parallel instead of one after another.
pub(crate) fn run_batch_ranges<R: Send>(
    jobs: &JobSystem,
    queries: usize,
    run: impl Fn(std::ops::Range<usize>, &mut Vec<u32>, &mut Vec<R>) + Sync,
) -> QueryBatch<R> {
    let parts: Vec<(Vec<u32>, Vec<R>)> = jobs.parallel_reduce(
        queries,
        QUERY_GRAIN,
        Vec::new(),
        |range| {
            let mut counts = Vec::with_capacity(range.len());
            let mut items = Vec::new();
            run(range, &mut counts, &mut items);
            vec![(counts, items)]
        },
        |mut all, part| {
            all.extend(part);
            all
        },
    );
    // Both lists are made once, at their final size.
    let mut items = Vec::with_capacity(parts.iter().map(|(_, items)| items.len()).sum());
    let mut offsets = Vec::with_capacity(queries + 1);
    let mut total = 0_u32;
    offsets.push(0);
    for (counts, part) in parts {
        for count in counts {
            total = total.saturating_add(count);
            offsets.push(total);
        }
        items.extend(part);
    }
    QueryBatch { offsets, items }
}

/// Relative margin of the box of a radius query: more than the rounding of the distance it
/// stands for.
// fixed: eight rounding steps
const REACH: Real = 8.0 * Real::EPSILON;
/// Absolute margin: distances below it square to zero, so they are within any radius.
// fixed: above the square root of the smallest positive value (2e-162 in f64, 4e-23 in f32)
const REACH_ZERO: Real = if Real::MAX_EXP > f32::MAX_EXP {
    1e-160_f64 as Real
} else {
    1e-22_f64 as Real
};

/// A box that holds every point whose computed distance to `center` is at most `radius`: a
/// little larger than the exact one, because that distance is rounded.
#[inline]
pub(crate) fn reach<const D: usize>(center: [Real; D], radius: Real) -> BoxN<D> {
    let wide = radius + radius * REACH + REACH_ZERO;
    let far = center.map(|c| c.abs() * REACH + wide);
    BoxN {
        min: std::array::from_fn(|i| center[i] - far[i]),
        max: std::array::from_fn(|i| center[i] + far[i]),
    }
}

/// Returns the squared distance between two points.
pub(crate) fn distance_sq<const D: usize>(a: [Real; D], b: [Real; D]) -> Real {
    let mut total = 0.0;
    for i in 0..D {
        let d = a[i] - b[i];
        total += d * d;
    }
    total
}

/// Searches for the `k` nearest by growing rings: asks `candidates` for candidates (which may
/// include elements outside the box) and stops when the `k`-th can no longer improve.
/// `item(i)` gives the element, its position and the number that breaks ties between equal
/// distances.
pub(crate) fn nearest_k<const D: usize, T: Copy>(
    bounds: &BoxN<D>,
    cell: Real,
    center: [Real; D],
    k: usize,
    max_dist: Real,
    candidates: impl Fn(&BoxN<D>, &mut dyn FnMut(usize)),
    item: impl Fn(usize) -> (T, [Real; D], usize),
) -> Vec<(T, Real)> {
    if k == 0 || max_dist.is_nan() || max_dist < 0.0 {
        return Vec::new();
    }
    let mut far_sq = 0.0;
    for i in 0..D {
        let d = (center[i] - bounds.min[i])
            .abs()
            .max((center[i] - bounds.max[i]).abs());
        far_sq += d * d;
    }
    let limit = max_dist.min(far_sq.sqrt());
    let mut radius = cell;
    loop {
        let within = radius.min(limit);
        let mut found: Vec<(T, Real, usize)> = Vec::new();
        candidates(&reach(center, within), &mut |i| {
            let (value, pos, tie) = item(i);
            let distance = distance_sq(pos, center).sqrt();
            if distance <= within {
                found.push((value, distance, tie));
            }
        });
        found.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)));
        let complete = found.len() >= k && found[k - 1].1 <= within;
        if complete || within >= limit {
            found.truncate(k);
            return found.into_iter().map(|(v, d, _)| (v, d)).collect();
        }
        radius *= 2.0;
    }
}
