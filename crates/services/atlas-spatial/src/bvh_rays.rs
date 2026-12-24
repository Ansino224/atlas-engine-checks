//! Rays through the box tree. Rays read records of [`LANES`] children at once, in `f32`, whose
//! boxes are a little larger than the real ones: a record only discards what the ray surely
//! misses, and the exact `Real` box of each item decides. A tree that is asked for few rays, a ray
//! of an extreme length and a tree without an end walk the exact nodes instead; every way gives
//! the answer of a scan of all the boxes, bit for bit.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use atlas_jobs::JobSystem;
use atlas_math::Real;

use super::build::small;
use super::{Node, RayHit, Single};
use crate::boxn::larger;
use crate::{BoxN, Ray};

/// Children per record: the `f32` lanes of two instructions on the baseline processor, which it
/// runs side by side. A ray opens fewer records than with four, so it waits for less memory.
// fixed: two SSE2 registers; measured against four (T-01)
pub(super) const LANES: usize = 8;
/// Records per range when they are filled.
// fixed: a range this size is a few microseconds of work, like the other grains
const RECORD_GRAIN: usize = 1024;
/// The records are made once there is a ray for this many boxes; below, they cost more than
/// they save.
// tunable: spatial.bvh.boxes_per_ray (planned)
const BOXES_PER_RAY: usize = 16;
/// Entries of the traversal stack of an ordinary tree: four million even boxes need 49.
// fixed: measured; a larger stack is cleared for every ray
const STACK: usize = 64;
/// Entries for a tree with crowded places (121 for four million boxes); above, it is allocated.
// fixed: measured, see above
const STACK_UNEVEN: usize = 2 * STACK;

/// Relative slack of the `f32` ray: sixteen rounding steps of `f32`, more than the three of the
/// exact test and the five of this one together.
// fixed: 2^-20
const SLACK: Real = 1.0 / 1_048_576.0;
/// Relative and absolute padding of an `f32` coordinate: above its rounding, and above the
/// smallest steps of a product of coordinates.
// fixed: 2^-22, four rounding steps
const PAD: f32 = 1.0 / 4_194_304.0;
// fixed: far above the smallest `f32` (1e-45) and far below any length that matters
const PAD_ZERO: f32 = 1e-36;
/// Largest coordinate the records hold: sums and differences stay inside the range of `f32`.
// fixed: see above
const FAR: Real = 1e30;
/// Directions whose largest component is outside `1 / LONG..LONG` take the exact walk, where
/// nothing is lost if a distance leaves the range of `Real`.
// fixed: keeps a distance to any coordinate up to `FAR` in range
const LONG: Real = if Real::MAX_EXP > f32::MAX_EXP {
    1e30_f64 as Real
} else {
    1e6_f64 as Real
};

/// `LANES` children of the tree as rays see them: 256 bytes in 3D.
#[derive(Clone, Copy, Debug)]
#[repr(align(64))]
struct Record<const D: usize> {
    /// Per axis, the minimum and the maximum of each child, relative to [`Records::zero`]. A lane
    /// without a child holds an inverted box, which nothing hits.
    planes: [[[f32; LANES]; 2]; D],
    /// The record of each child, or the item of each lane in the record of a leaf.
    child: [u32; LANES],
    leaf: bool,
}

/// What a record is made from. It outlives a refit, which keeps the shape of the tree.
#[derive(Clone, Copy, Debug)]
enum Source {
    /// The node and the record of each child ([`u32::MAX`] for none).
    Inner {
        node: [u32; LANES],
        record: [u32; LANES],
    },
    Leaf {
        first: u32,
        count: u32,
    },
}

#[derive(Debug)]
struct Shape {
    sources: Vec<Source>,
    /// Entries the traversal needs at most.
    stack: usize,
}

#[derive(Debug)]
struct Records<const D: usize> {
    list: Vec<Record<D>>,
    /// The point the planes are relative to, so a scene far from the origin keeps its detail.
    zero: [Real; D],
    /// Every coordinate fits (see [`FAR`]).
    usable: bool,
}

/// The records of a tree, made when enough rays ask. A copy starts without them and they never
/// make two trees different: they are derived data.
#[derive(Debug, Default)]
pub(super) struct RayCache<const D: usize> {
    shape: OnceLock<Shape>,
    records: OnceLock<Records<D>>,
    /// Single rays since the last build or refit.
    asked: AtomicU32,
    /// The list of the records before the last refit, to fill again instead of allocating.
    spare: Mutex<Vec<Record<D>>>,
}

impl<const D: usize> Clone for RayCache<D> {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl<const D: usize> PartialEq for RayCache<D> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<const D: usize> RayCache<D> {
    /// The boxes changed and the shape of the tree did not.
    pub(super) fn boxes_changed(&mut self) {
        if let Some(old) = self.records.take() {
            self.spare = Mutex::new(old.list);
        }
        self.asked = AtomicU32::new(0);
    }
}

/// The tree a ray walks.
pub(super) struct Tree<'a, const D: usize> {
    pub(super) nodes: &'a [Node<D>],
    pub(super) items: &'a [(BoxN<D>, u32)],
    pub(super) cache: &'a RayCache<D>,
}

/// How much an `f32` coordinate may have lost on its way from `Real`, and more.
#[inline]
fn padding(x: f32) -> f32 {
    x.abs() * PAD + PAD_ZERO
}

impl<const D: usize> Tree<'_, D> {
    /// Makes the records on the threads of `jobs` if `rays` more rays are worth them.
    pub(super) fn prepare(&self, jobs: &JobSystem, rays: usize) {
        let asked = self.cache.asked.load(Ordering::Relaxed) as usize;
        if self.cache.records.get().is_none()
            && asked.saturating_add(rays) > self.items.len() / BOXES_PER_RAY
        {
            // Not made inside the lock: a thread of the pool may be asking for them too.
            let _ = self.cache.records.set(self.records(Some(jobs)));
        }
    }

    /// The records, if they are worth it. The ray that reaches the limit makes them; nobody waits.
    #[inline]
    fn ready(&self) -> Option<&Records<D>> {
        let records = self.cache.records.get();
        if records.is_some() {
            return records;
        }
        let asked = self.cache.asked.fetch_add(1, Ordering::Relaxed) as usize;
        if asked != self.items.len() / BOXES_PER_RAY {
            return None;
        }
        let _ = self.cache.records.set(self.records(None));
        self.cache.records.get()
    }

    fn records(&self, jobs: Option<&JobSystem>) -> Records<D> {
        let shape = self.shape();
        let bounds = self.nodes[0].bounds;
        let usable = bounds.min.iter().chain(&bounds.max).all(|x| x.abs() <= FAR);
        let zero = if usable { bounds.center() } else { [0.0; D] };
        let mut list = match self.cache.spare.lock() {
            Ok(mut spare) => std::mem::take(&mut *spare),
            Err(_) => Vec::new(),
        };
        if usable {
            let empty = Record {
                planes: [[[f32::INFINITY; LANES], [f32::NEG_INFINITY; LANES]]; D],
                child: [0; LANES],
                leaf: false,
            };
            list.resize(shape.sources.len(), empty);
            let fill = |source: &Source| self.record(source, &zero, empty);
            match jobs {
                Some(jobs) => {
                    jobs.parallel_map_into(&shape.sources, &mut list, RECORD_GRAIN, |_, s| fill(s));
                }
                None => {
                    for (slot, source) in list.iter_mut().zip(&shape.sources) {
                        *slot = fill(source);
                    }
                }
            }
        }
        Records { list, zero, usable }
    }

    fn record(&self, source: &Source, zero: &[Real; D], empty: Record<D>) -> Record<D> {
        let mut out = empty;
        let mut put = |lane: usize, b: &BoxN<D>, child: u32| {
            for (i, [low, high]) in out.planes.iter_mut().enumerate() {
                let (lo, hi) = ((b.min[i] - zero[i]).single(), (b.max[i] - zero[i]).single());
                low[lane] = lo - padding(lo);
                high[lane] = hi + padding(hi);
            }
            out.child[lane] = child;
        };
        match source {
            Source::Inner { node, record } => {
                for lane in 0..LANES {
                    if let Some(n) = self.nodes.get(node[lane] as usize) {
                        put(lane, &n.bounds, record[lane]);
                    }
                }
            }
            Source::Leaf { first, count } => {
                for lane in 0..*count {
                    let (b, _) = &self.items[(first + lane) as usize];
                    put(lane as usize, b, first + lane);
                }
                out.leaf = true;
            }
        }
        out
    }

    fn shape(&self) -> &Shape {
        self.cache.shape.get_or_init(|| {
            let mut sources = Vec::with_capacity(self.nodes.len());
            let stack = self.gather(0, &mut sources).max(1);
            Shape { sources, stack }
        })
    }

    /// Appends the record of the node at `index` and those below it; returns the entries the
    /// traversal needs from there.
    fn gather(&self, index: usize, sources: &mut Vec<Source>) -> usize {
        let Node { first, count, .. } = self.nodes[index];
        if self.nodes[index].right == 0 {
            sources.push(Source::Leaf { first, count });
            return 0;
        }
        // Opens the largest child until the lanes are full or only leaves are left.
        let mut lanes = [index; LANES];
        let mut used = 1;
        while used < LANES {
            let mut open: Option<(usize, usize, Real)> = None;
            for (lane, &at) in lanes[..used].iter().enumerate() {
                let node = &self.nodes[at];
                let size = outline(&node.bounds);
                if node.right > 0 && open.is_none_or(|(_, _, most)| size > most) {
                    open = Some((lane, node.right as usize, size));
                }
            }
            let Some((lane, right, _)) = open else {
                break;
            };
            lanes[used] = lanes[lane] + right;
            lanes[lane] += 1;
            used += 1;
        }
        let at = sources.len();
        let mut node = [u32::MAX; LANES];
        let mut record = [0; LANES];
        sources.push(Source::Inner { node, record });
        let mut below = 0;
        for lane in 0..used {
            node[lane] = small(lanes[lane]);
            record[lane] = small(sources.len());
            below = below.max(self.gather(lanes[lane], sources));
        }
        sources[at] = Source::Inner { node, record };
        used.max(used - 1 + below)
    }

    /// The nearest hit of the ray before `max_t`; see [`super::Bvh::raycast_places`] for `test`.
    pub(super) fn cast(
        &self,
        origin: [Real; D],
        dir: [Real; D],
        max_t: Real,
        test: impl FnMut(usize, &Ray<D>, Real) -> Option<(u32, Real)>,
    ) -> Option<RayHit> {
        let finite = origin.iter().chain(&dir).all(|x| x.is_finite()) && !max_t.is_nan();
        let ray = Ray::new(origin, dir);
        if !finite || !ray.moving || self.nodes.is_empty() {
            return None;
        }
        let mut search = Search {
            ray,
            test,
            limit: max_t,
            best: None,
        };
        let narrow = self.ready().and_then(|records| {
            let narrow = Narrow::new(&search.ray, &dir, records)?;
            Some((records, narrow))
        });
        match narrow {
            Some((records, narrow)) => {
                let need = self.shape().stack;
                if need <= STACK {
                    Self::walk(records, &narrow, &mut search, &mut [(0.0, 0); STACK]);
                } else if need <= STACK_UNEVEN {
                    Self::walk(records, &narrow, &mut search, &mut [(0.0, 0); STACK_UNEVEN]);
                } else {
                    Self::walk(records, &narrow, &mut search, &mut vec![(0.0, 0); need]);
                }
            }
            None => self.walk_exact(&mut search),
        }
        search.best
    }

    fn walk(
        records: &Records<D>,
        ray: &Narrow<D>,
        search: &mut Search<D, impl FnMut(usize, &Ray<D>, Real) -> Option<(u32, Real)>>,
        stack: &mut [(f32, u32)],
    ) {
        let mut limit = ray.limit(search.limit);
        stack[0] = (0.0, 0);
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let (near, index) = stack[top];
            if near > limit {
                continue;
            }
            let record = &records.list[index as usize];
            let (near, mut hit) = ray.enter(record, limit);
            if record.leaf {
                while hit != 0 {
                    let lane = first(hit);
                    hit &= hit - 1;
                    // An earlier lane may have hit something nearer.
                    if near[lane] > limit {
                        continue;
                    }
                    if search.offer(record.child[lane] as usize) {
                        limit = ray.limit(search.limit);
                    }
                }
                continue;
            }
            // The children go in from the farthest to the nearest, which comes out first.
            let start = top;
            while hit != 0 {
                let lane = first(hit);
                hit &= hit - 1;
                let mut at = top;
                while at > start && stack[at - 1].0 < near[lane] {
                    stack[at] = stack[at - 1];
                    at -= 1;
                }
                stack[at] = (near[lane], record.child[lane]);
                top += 1;
            }
        }
    }

    /// The same search over the exact nodes.
    fn walk_exact(
        &self,
        search: &mut Search<D, impl FnMut(usize, &Ray<D>, Real) -> Option<(u32, Real)>>,
    ) {
        let mut stack = vec![(0.0, 0_usize)];
        while let Some((near, index)) = stack.pop() {
            if near > search.limit {
                continue;
            }
            let node = &self.nodes[index];
            if node.right == 0 {
                for place in node.first..node.first + node.count {
                    search.offer(place as usize);
                }
                continue;
            }
            let mut sides = [index + 1, index + node.right as usize].map(|at| {
                let near = search.ray.enter(&self.nodes[at].bounds, search.limit);
                (near, at)
            });
            if sides[0].0 < sides[1].0 {
                sides.swap(0, 1);
            }
            for (near, at) in sides {
                if let Some(near) = near {
                    stack.push((near, at));
                }
            }
        }
    }
}

/// The first lane of the answer of [`Narrow::enter`].
#[inline]
fn first(hit: u64) -> usize {
    (hit.trailing_zeros() / u8::BITS) as usize & (LANES - 1)
}

/// The size that decides which child is opened first: the sum of the sides.
fn outline<const D: usize>(b: &BoxN<D>) -> Real {
    (0..D).map(|i| b.max[i] - b.min[i]).sum()
}

/// The nearest hit so far. The order in which the items come does not change it.
struct Search<const D: usize, F> {
    ray: Ray<D>,
    test: F,
    limit: Real,
    best: Option<RayHit>,
}

impl<const D: usize, F: FnMut(usize, &Ray<D>, Real) -> Option<(u32, Real)>> Search<D, F> {
    /// Tries the item at `place`; returns whether it is the nearest now.
    #[inline]
    fn offer(&mut self, place: usize) -> bool {
        let Some((id, t)) = (self.test)(place, &self.ray, self.limit) else {
            return false;
        };
        let nearer = t <= self.limit
            && self
                .best
                .is_none_or(|h| t.total_cmp(&h.t).then(id.cmp(&h.id)).is_lt());
        if nearer {
            self.best = Some(RayHit { id, t });
            self.limit = t;
        }
        nearer
    }
}

/// A ray for the records: distances are in units of its largest component, and each rounding
/// goes to the side that keeps a box.
struct Narrow<const D: usize> {
    /// Per axis, which plane comes first (0 the minimum, 1 the maximum).
    first: [usize; D],
    near_from: [f32; D],
    near_inverse: [f32; D],
    far_from: [f32; D],
    far_inverse: [f32; D],
    length: Real,
}

impl<const D: usize> Narrow<D> {
    /// `None` if the ray or the tree is out of the range of the records.
    #[inline]
    fn new(ray: &Ray<D>, dir: &[Real; D], records: &Records<D>) -> Option<Self> {
        let length = dir.iter().fold(0.0, |most, d| larger(d.abs(), most));
        let in_range = (1.0 / LONG..=LONG).contains(&length)
            && ray.origin.iter().all(|x| x.abs() <= FAR)
            && records.usable;
        if !in_range {
            return None;
        }
        let mut out = Self {
            first: [0; D],
            near_from: [0.0; D],
            near_inverse: [0.0; D],
            far_from: [0.0; D],
            far_inverse: [0.0; D],
            length,
        };
        for i in 0..D {
            let from = (ray.origin[i] - records.zero[i]).single();
            let inverse = ray.inv[i] * length;
            let back = inverse < 0.0;
            let pad = if back { -padding(from) } else { padding(from) };
            out.first[i] = usize::from(back);
            out.near_from[i] = from + pad;
            out.far_from[i] = from - pad;
            // Too large for `f32`: the largest value is still below, infinity still above.
            let near = (inverse * (1.0 - SLACK)).single();
            out.near_inverse[i] = near.clamp(f32::MIN, f32::MAX);
            out.far_inverse[i] = (inverse * (1.0 + SLACK)).single();
        }
        Some(out)
    }

    /// The limit in the units of the records, rounded up.
    #[inline]
    fn limit(&self, t: Real) -> f32 {
        (t * self.length * (1.0 + SLACK)).single() + PAD_ZERO
    }

    /// Where the ray enters each child, and a byte that is one for each it may hit before `limit`
    /// (the lowest byte is the first lane).
    // Always in line: the answer of a call goes through memory, a tenth of the time of a ray.
    #[expect(clippy::inline_always, reason = "measured, see above")]
    #[inline(always)]
    fn enter(&self, record: &Record<D>, limit: f32) -> ([f32; LANES], u64) {
        let mut near = [0.0_f32; LANES];
        let mut far = [limit; LANES];
        for i in 0..D {
            let side = self.first[i] & 1;
            let (enters, leaves) = (&record.planes[i][side], &record.planes[i][side ^ 1]);
            for lane in 0..LANES {
                let t = (enters[lane] - self.near_from[i]) * self.near_inverse[i];
                near[lane] = if t > near[lane] { t } else { near[lane] };
            }
            for lane in 0..LANES {
                // Zero times infinity is no number: the comparison keeps the limit.
                let t = (leaves[lane] - self.far_from[i]) * self.far_inverse[i];
                far[lane] = if t < far[lane] { t } else { far[lane] };
            }
        }
        let mut hit = [0_u8; LANES];
        for lane in 0..LANES {
            hit[lane] = u8::from(near[lane] <= far[lane]);
        }
        // The value is the same without the hint. With it the compiler keeps the bytes the
        // comparison made; without it, it takes the mask apart bit by bit and joins it again
        // (thirty instructions of the loop, a tenth of the time of a ray).
        (near, u64::from_le_bytes(*std::hint::black_box(&hit)))
    }
}

#[cfg(test)]
#[path = "bvh_rays_tests.rs"]
mod tests;
