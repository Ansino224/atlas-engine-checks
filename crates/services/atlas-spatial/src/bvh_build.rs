//! Build of the box tree: splits that keep the surface of both halves small, found by putting the
//! centers in bins (binned surface-area heuristic). It works on compact keys (28 bytes in 3D) and
//! gathers the boxes once at the end. The halves are built on several threads and joined in
//! order, so the tree does not depend on how many there are.

use atlas_jobs::{join, JobSystem};
use atlas_math::Real;

use super::{Node, Single};
use crate::BoxN;

/// Maximum boxes per leaf: the lanes of one ray record.
// fixed: a leaf fills one record of `bvh_rays.rs`
const LEAF_SIZE: usize = super::rays::LANES;
/// Bins of a split.
// tunable: spatial.bvh.bins (planned)
const BINS: usize = 16;
/// Up to this many boxes are sorted and split so that the leaves are full, which is quicker than
/// bins and leaves fewer nodes.
// fixed: four leaves; measured against eight
const FEW: usize = 4 * LEAF_SIZE;
/// Range size from which the two halves are built on different threads.
// tunable: spatial.grain.build (planned)
const PARALLEL_GRAIN: usize = 2048;
/// Range size from which one split is measured on several threads.
// fixed: a range this size is tens of microseconds of work
const MEASURE_GRAIN: usize = 1 << 15;
/// Keys and boxes copied per range.
// fixed: a range this size is a few microseconds of work, like the other grains
const COPY_GRAIN: usize = 4096;

/// Build element: the box in `f32`, relative to the scene and scaled to about 1, and its place in
/// the input. Only the shape of the tree depends on it, never an answer.
#[derive(Clone, Copy)]
struct Key<const D: usize> {
    lo: [f32; D],
    hi: [f32; D],
    index: u32,
}

impl<const D: usize> Key<D> {
    /// Twice the center.
    #[inline]
    fn center(&self, axis: usize) -> f32 {
        self.lo[axis] + self.hi[axis]
    }
}

/// An `f32` box that starts empty and grows.
#[derive(Clone, Copy)]
struct Extent<const D: usize> {
    lo: [f32; D],
    hi: [f32; D],
}

impl<const D: usize> Extent<D> {
    // fixed: the empty box, the identity of `add`
    const EMPTY: Self = Self {
        lo: [f32::INFINITY; D],
        hi: [f32::NEG_INFINITY; D],
    };

    #[inline]
    fn add(&mut self, lo: &[f32; D], hi: &[f32; D]) {
        for i in 0..D {
            self.lo[i] = if lo[i] < self.lo[i] {
                lo[i]
            } else {
                self.lo[i]
            };
            self.hi[i] = if hi[i] > self.hi[i] {
                hi[i]
            } else {
                self.hi[i]
            };
        }
    }

    fn area(&self) -> f32 {
        half_area::<D>(std::array::from_fn(|i| self.hi[i] - self.lo[i]))
    }
}

/// What a ray's chance of crossing a box of these sizes is proportional to: half its surface (half
/// its outline in 2D, its length in 1D).
fn half_area<const D: usize>(size: [f32; D]) -> f32 {
    if D < 3 {
        return size.iter().sum();
    }
    let mut total = 0.0;
    for i in 0..D {
        for j in i + 1..D {
            total += size[i] * size[j];
        }
    }
    total
}

#[derive(Clone, Copy)]
struct Bin<const D: usize> {
    extent: Extent<D>,
    count: u32,
}

impl<const D: usize> Bin<D> {
    // fixed: the empty bin, the identity of `merge`
    const EMPTY: Self = Self {
        extent: Extent::EMPTY,
        count: 0,
    };

    fn add(&mut self, keys: &[Key<D>]) {
        for key in keys {
            self.extent.add(&key.lo, &key.hi);
            self.count += 1;
        }
    }

    fn merge(&mut self, other: &Self) {
        self.extent.add(&other.extent.lo, &other.extent.hi);
        self.count += other.count;
    }

    /// The leaves the boxes fill times the chance of a ray reaching them; no boxes are no half.
    fn cost(&self) -> f32 {
        if self.count == 0 {
            return f32::INFINITY;
        }
        self.count.div_ceil(small(LEAF_SIZE)) as f32 * self.extent.area()
    }
}

/// How the centers of a range map to bins along one axis.
#[derive(Clone, Copy)]
struct Binning {
    axis: usize,
    from: f32,
    scale: f32,
}

impl Binning {
    #[inline]
    fn of<const D: usize>(&self, key: &Key<D>) -> usize {
        // The cast saturates, so a center on the far border goes to the last bin.
        (((key.center(self.axis) - self.from) * self.scale) as usize).min(BINS - 1)
    }
}

/// Bounds of the centers of `keys` (minimum and maximum are exact, so the split in ranges does
/// not change them).
fn centers<const D: usize>(keys: &[Key<D>], parallel: bool) -> Extent<D> {
    if parallel && keys.len() > MEASURE_GRAIN {
        let (left, right) = keys.split_at(keys.len() / 2);
        let (mut a, b) = join(|| centers(left, true), || centers(right, true));
        a.add(&b.lo, &b.hi);
        return a;
    }
    let mut bounds = Extent::EMPTY;
    for key in keys {
        let center = std::array::from_fn(|i| key.center(i));
        bounds.add(&center, &center);
    }
    bounds
}

fn fill_bins<const D: usize>(keys: &[Key<D>], by: Binning, parallel: bool) -> [Bin<D>; BINS] {
    if parallel && keys.len() > MEASURE_GRAIN {
        let (left, right) = keys.split_at(keys.len() / 2);
        let (mut a, b) = join(|| fill_bins(left, by, true), || fill_bins(right, by, true));
        for (a, b) in a.iter_mut().zip(&b) {
            a.merge(b);
        }
        return a;
    }
    let mut bins = [Bin::EMPTY; BINS];
    for key in keys {
        let bin = &mut bins[by.of(key)];
        bin.extent.add(&key.lo, &key.hi);
        bin.count += 1;
    }
    bins
}

/// The first bin of the right half of the cheapest split, or `None` if one bin holds everything.
fn cheapest<const D: usize>(bins: &[Bin<D>; BINS]) -> Option<usize> {
    let mut right = [0.0_f32; BINS];
    let mut sum = Bin::EMPTY;
    for i in (1..BINS).rev() {
        sum.merge(&bins[i]);
        right[i] = sum.cost();
    }
    let (mut best, mut best_cost) = (None, f32::INFINITY);
    let mut left = Bin::EMPTY;
    for i in 1..BINS {
        left.merge(&bins[i - 1]);
        let cost = left.cost() + right[i];
        if cost < best_cost {
            (best, best_cost) = (Some(i), cost);
        }
    }
    best
}

/// Levels of inner nodes that halving needs to get `n` boxes into leaves.
fn halvings(n: usize) -> usize {
    n.div_ceil(LEAF_SIZE).next_power_of_two().ilog2() as usize
}

/// A range to turn into a subtree.
struct Range<'a, const D: usize> {
    keys: &'a mut [Key<D>],
    /// Where the range starts in the box list.
    first: usize,
    /// Bounds of the centers.
    centers: Extent<D>,
    /// Levels of inner nodes that are left, the one of the whole range included.
    levels: usize,
}

impl<'a, const D: usize> Range<'a, D> {
    /// Splits the range in two, both with something in them. When halving needs every level that
    /// is left the split is in the middle, which bounds the depth whatever the boxes are.
    fn split(self, parallel: bool) -> [Self; 2] {
        let size = |i: usize| self.centers.hi[i] - self.centers.lo[i];
        let axis = (1..D).fold(0, |best, i| if size(i) > size(best) { i } else { best });
        let count = self.keys.len();
        // The middle, at a whole number of leaves.
        let middle = count.div_ceil(LEAF_SIZE).div_ceil(2) * LEAF_SIZE;
        if size(axis) <= 0.0 {
            return self.parts(middle, None, parallel);
        }
        let by_center = |a: &Key<D>, b: &Key<D>| a.center(axis).total_cmp(&b.center(axis));
        let uneven = self.levels > halvings(count);
        if uneven && count <= FEW {
            self.keys.sort_unstable_by(by_center);
            let at = cheapest_full(self.keys);
            return self.parts(at, None, parallel);
        }
        if uneven {
            let by = Binning {
                axis,
                from: self.centers.lo[axis],
                scale: BINS as f32 / size(axis),
            };
            if let Some(first_right) = cheapest(&fill_bins(self.keys, by, parallel)) {
                let (at, halves) = partition(self.keys, by, first_right);
                return self.parts(at, Some(halves), parallel);
            }
        }
        self.keys.select_nth_unstable_by(middle, by_center);
        self.parts(middle, None, parallel)
    }

    fn parts(self, at: usize, halves: Option<[Extent<D>; 2]>, parallel: bool) -> [Self; 2] {
        let (left, right) = self.keys.split_at_mut(at);
        let halves = halves.unwrap_or_else(|| [centers(left, parallel), centers(right, parallel)]);
        let levels = self.levels.saturating_sub(1);
        [
            Self {
                keys: left,
                first: self.first,
                centers: halves[0],
                levels,
            },
            Self {
                keys: right,
                first: self.first + at,
                centers: halves[1],
                levels,
            },
        ]
    }

    /// Appends the subtree of the range to `nodes`, in preorder. The bounds are filled in
    /// afterwards.
    fn grow(self, nodes: &mut Vec<Node<D>>) {
        let bounds = BoxN::from_point([0.0; D]);
        if self.keys.len() <= LEAF_SIZE {
            nodes.push(Node::Leaf {
                bounds,
                first: small(self.first),
                count: small(self.keys.len()),
            });
            return;
        }
        let [left, right] = self.split(false);
        let at = nodes.len();
        nodes.push(Node::Inner { bounds, right: 0 });
        left.grow(nodes);
        let distance = small(nodes.len() - at);
        nodes[at] = Node::Inner {
            bounds,
            right: distance,
        };
        right.grow(nodes);
    }

    /// Like [`Range::grow`] on several threads: the runs of nodes, to put one after another.
    /// Nodes refer to each other by distance, so a run means the same wherever it goes.
    fn grow_parallel(self) -> Vec<Vec<Node<D>>> {
        if self.keys.len() < PARALLEL_GRAIN {
            let mut nodes = Vec::with_capacity(self.keys.len());
            self.grow(&mut nodes);
            return vec![nodes];
        }
        let [left, right] = self.split(true);
        let (left, right) = join(|| left.grow_parallel(), || right.grow_parallel());
        let distance = 1 + left.iter().map(Vec::len).sum::<usize>();
        let mut runs = vec![vec![Node::Inner {
            bounds: BoxN::from_point([0.0; D]),
            right: small(distance),
        }]];
        runs.extend(left);
        runs.extend(right);
        runs
    }
}

/// Where to split a few sorted keys: the cheapest place that leaves full leaves on the left.
fn cheapest_full<const D: usize>(keys: &[Key<D>]) -> usize {
    let mut right = [0.0_f32; FEW / LEAF_SIZE];
    let mut sum = Bin::EMPTY;
    for (i, leaf) in keys.chunks(LEAF_SIZE).enumerate().skip(1).rev() {
        sum.add(leaf);
        right[i] = sum.cost();
    }
    let (mut best, mut best_cost) = (LEAF_SIZE, f32::INFINITY);
    let mut left = Bin::EMPTY;
    for (i, leaf) in keys.chunks_exact(LEAF_SIZE).enumerate() {
        left.add(leaf);
        let at = (i + 1) * LEAF_SIZE;
        if at < keys.len() && left.cost() + right[i + 1] < best_cost {
            (best, best_cost) = (at, left.cost() + right[i + 1]);
        }
    }
    best
}

/// Puts the keys of the bins before `first_right` in front; returns how many there are and the
/// bounds of the centers of both halves.
fn partition<const D: usize>(
    keys: &mut [Key<D>],
    by: Binning,
    first_right: usize,
) -> (usize, [Extent<D>; 2]) {
    let mut halves = [Extent::EMPTY; 2];
    let mut left = 0;
    for i in 0..keys.len() {
        let key = keys[i];
        let goes_left = by.of(&key) < first_right;
        let center = std::array::from_fn(|axis| key.center(axis));
        halves[usize::from(!goes_left)].add(&center, &center);
        if goes_left {
            keys[i] = keys[left];
            keys[left] = key;
            left += 1;
        }
    }
    (left, halves)
}

/// Boxes and nodes are counted in `u32`.
pub(super) fn small(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The nodes (without their bounds) and the boxes of the tree of `items`, which holds at least
/// one box and none with a `NaN`.
pub(super) fn build<const D: usize>(
    jobs: Option<&JobSystem>,
    items: &[(BoxN<D>, u32)],
) -> (Vec<Node<D>>, Vec<(BoxN<D>, u32)>) {
    let (zero, scale) = frame(items);
    let key = |index: usize, (b, _): &(BoxN<D>, u32)| Key {
        lo: std::array::from_fn(|i| ((b.min[i] - zero[i]) * scale).single()),
        hi: std::array::from_fn(|i| ((b.max[i] - zero[i]) * scale).single()),
        index: small(index),
    };
    // Twice the depth of a tree of halves leaves room for uneven splits.
    let levels = 2 * halvings(items.len()) + 4;
    let Some(jobs) = jobs else {
        let mut keys: Vec<_> = items.iter().enumerate().map(|(i, x)| key(i, x)).collect();
        let mut nodes = Vec::new();
        whole(&mut keys, levels, false).grow(&mut nodes);
        let boxes = keys.iter().map(|k| items[k.index as usize]).collect();
        return (nodes, boxes);
    };
    let mut keys = vec![key(0, &items[0]); items.len()];
    jobs.parallel_map_into(items, &mut keys, COPY_GRAIN, key);
    let runs = jobs.run(|| whole(&mut keys, levels, true).grow_parallel());
    let nodes = runs.concat();
    let mut boxes = vec![items[0]; items.len()];
    jobs.parallel_map_into(&keys, &mut boxes, COPY_GRAIN, |_, k| {
        items[k.index as usize]
    });
    (nodes, boxes)
}

fn whole<const D: usize>(keys: &mut [Key<D>], levels: usize, parallel: bool) -> Range<'_, D> {
    Range {
        first: 0,
        centers: centers(keys, parallel),
        levels,
        keys,
    }
}

/// The point and the factor that bring the boxes near the origin at a size of about 1, so `f32`
/// tells them apart wherever the scene is. Boxes without an end are left as they are.
fn frame<const D: usize>(items: &[(BoxN<D>, u32)]) -> ([Real; D], Real) {
    let bounds = super::union_all(items);
    let size = (0..D).fold(0.0, |s: Real, i| s.max(bounds.max[i] - bounds.min[i]));
    let scale = 1.0 / size;
    if size.is_finite() && scale.is_finite() {
        (bounds.center(), scale)
    } else {
        ([0.0; D], 1.0)
    }
}
