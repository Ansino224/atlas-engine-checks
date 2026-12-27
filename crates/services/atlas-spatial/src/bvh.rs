//! BVH: bounding volume hierarchy for static or semi-static boxes.

#[path = "bvh_build.rs"]
mod build;
#[path = "bvh_rays.rs"]
mod rays;

use atlas_jobs::{join, JobSystem};
use atlas_math::Real;

use crate::boxn::{larger, smaller, BoxN, Ray};
use rays::{RayCache, Tree};

/// Rays per range in batches.
// tunable: spatial.grain.rays (planned)
const RAY_GRAIN: usize = 1024;
/// Boxes per range when something is kept beside the tree.
// fixed: a range this size is a few microseconds of work, like the other grains
const PLACE_GRAIN: usize = 1024;
/// Nodes from which the two halves are updated on different threads.
// fixed: a range this size is tens of microseconds of work
const BOUNDS_GRAIN: usize = 4096;
/// Boxes from which a refit uses several threads: for fewer, waking them costs more.
// fixed: this many boxes are a few microseconds of work
const REFIT_GRAIN: usize = 512;
/// Boxes a query tests one by one instead of going down to their leaves.
// fixed: it changes the time of a query, never its answer
const SCAN: u32 = 8;

/// The `f32` nearest to a scalar of either precision; with `precision-f32` it is the identity
/// (a cast there would be an `unnecessary_cast`).
trait Single {
    fn single(self) -> f32;
}

impl Single for f32 {
    #[inline]
    fn single(self) -> f32 {
        self
    }
}

impl Single for f64 {
    #[inline]
    fn single(self) -> f32 {
        self as f32
    }
}

/// A node: the boxes `first..first + count` of the box list, whichever its kind. The left child of
/// an inner node is the next node and the right one is `right` nodes further on; in a leaf
/// `right` is 0.
#[derive(Clone, Debug, PartialEq)]
struct Node<const D: usize> {
    bounds: BoxN<D>,
    first: u32,
    count: u32,
    right: u32,
}

impl<const D: usize> Node<D> {
    /// The boxes of the node, out of the whole list.
    fn boxes<'a>(&self, items: &'a [(BoxN<D>, u32)]) -> &'a [(BoxN<D>, u32)] {
        &items[self.first as usize..(self.first + self.count) as usize]
    }
}

/// Result of casting a ray: the nearest box it hits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    /// Identifier of the box.
    pub id: u32,
    /// Distance along the ray until it enters the box.
    pub t: Real,
}

/// Box hierarchy (BVH) in `D` dimensions, split where the surface of both halves is smallest. The
/// nodes are in a flat vector in preorder. With the same input data the tree is identical
/// whether it is built with one thread or many. Boxes may have no end (an infinite coordinate,
/// which only makes rays slower), but one with a `NaN` is never in the tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Bvh<const D: usize> {
    nodes: Vec<Node<D>>,
    items: Vec<(BoxN<D>, u32)>,
    /// What rays read, made when enough of them ask: trees nobody casts rays against pay nothing.
    rays: RayCache<D>,
}

/// Grows `all` to hold `b`. Neither has a `NaN`, so a comparison does (one instruction per side).
#[inline]
fn include<const D: usize>(all: &mut BoxN<D>, b: &BoxN<D>) {
    for i in 0..D {
        all.min[i] = smaller(all.min[i], b.min[i]);
        all.max[i] = larger(all.max[i], b.max[i]);
    }
}

fn union_all<const D: usize>(items: &[(BoxN<D>, u32)]) -> BoxN<D> {
    let mut all = items[0].0;
    for (b, _) in &items[1..] {
        include(&mut all, b);
    }
    all
}

fn is_a_number<const D: usize>(b: &BoxN<D>) -> bool {
    !b.min.iter().chain(&b.max).any(|x| x.is_nan())
}

fn replace<const D: usize>(item: &mut (BoxN<D>, u32), new_box: impl Fn(u32) -> BoxN<D>) {
    let b = new_box(item.1);
    if is_a_number(&b) {
        item.0 = b;
    }
}

/// Recomputes the bounds of a subtree from the boxes of its leaves, bottom-up (children always
/// come after their parent).
fn recompute<const D: usize>(nodes: &mut [Node<D>], items: &[(BoxN<D>, u32)], parallel: bool) {
    if parallel && nodes.len() > BOUNDS_GRAIN {
        if let Some((node, below)) = nodes.split_first_mut() {
            let (left, right) = below.split_at_mut(node.right as usize - 1);
            join(
                || recompute(left, items, true),
                || recompute(right, items, true),
            );
            node.bounds = left[0].bounds;
            include(&mut node.bounds, &right[0].bounds);
        }
        return;
    }
    for index in (0..nodes.len()).rev() {
        let node = &nodes[index];
        let merged = if node.right == 0 {
            union_all(node.boxes(items))
        } else {
            let mut both = nodes[index + 1].bounds;
            include(&mut both, &nodes[index + node.right as usize].bounds);
            both
        };
        nodes[index].bounds = merged;
    }
}

impl<const D: usize> Bvh<D> {
    /// Builds the tree with a single thread. Each item is a box with its identifier.
    #[must_use]
    pub fn build(items: &[(BoxN<D>, u32)]) -> Self {
        Self::from_items(None, items)
    }

    /// Builds the tree splitting the work across the threads of `jobs`; the result is identical
    /// to that of [`Bvh::build`].
    #[must_use]
    pub fn build_parallel(jobs: &JobSystem, items: &[(BoxN<D>, u32)]) -> Self {
        Self::from_items(Some(jobs), items)
    }

    fn from_items(jobs: Option<&JobSystem>, items: &[(BoxN<D>, u32)]) -> Self {
        if !items.iter().all(|(b, _)| is_a_number(b)) {
            let mut kept = items.to_vec();
            kept.retain(|(b, _)| is_a_number(b));
            return Self::from_items(jobs, &kept);
        }
        let (nodes, items) = if items.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            build::build(jobs, items)
        };
        let mut tree = Self {
            nodes,
            items,
            rays: RayCache::default(),
        };
        tree.recompute_bounds(jobs);
        tree
    }

    fn recompute_bounds(&mut self, jobs: Option<&JobSystem>) {
        self.rays.boxes_changed();
        let (nodes, items) = (&mut self.nodes, &self.items);
        match jobs {
            Some(jobs) if nodes.len() > BOUNDS_GRAIN => {
                jobs.run(|| recompute(nodes, items, true));
            }
            _ => recompute(nodes, items, false),
        }
    }

    /// Returns the number of boxes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns whether there are no boxes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Returns the box that contains all of them.
    #[must_use]
    pub fn bounds(&self) -> Option<BoxN<D>> {
        self.nodes.first().map(|n| n.bounds)
    }

    /// Returns the depth of the tree (a lone leaf has depth 1).
    #[must_use]
    pub fn depth(&self) -> usize {
        let mut deepest = 0;
        let mut stack = if self.nodes.is_empty() {
            Vec::new()
        } else {
            vec![(0_usize, 1_usize)]
        };
        while let Some((index, depth)) = stack.pop() {
            deepest = deepest.max(depth);
            let right = self.nodes[index].right as usize;
            if right > 0 {
                stack.push((index + 1, depth + 1));
                stack.push((index + right, depth + 1));
            }
        }
        deepest
    }

    /// Updates the boxes (`new_box` gives the current box of each identifier) and recomputes the
    /// node bounds without changing the shape of the tree (refit). It is much cheaper than
    /// rebuilding when the items move little; if they move a lot, the tree loses quality and
    /// should be rebuilt. A new box with a `NaN` is refused: the item keeps the box it had.
    pub fn refit(&mut self, new_box: impl Fn(u32) -> BoxN<D>) {
        for item in &mut self.items {
            replace(item, &new_box);
        }
        self.recompute_bounds(None);
    }

    /// Same as [`Bvh::refit`], but updates the boxes of the items on the threads of `jobs` (the
    /// tree is in spatial order and the data the closure reads is usually not, so most of the
    /// time goes to cache misses that threads can overlap). The result is the same tree.
    pub fn refit_parallel(&mut self, jobs: &JobSystem, new_box: impl Fn(u32) -> BoxN<D> + Sync) {
        if self.items.len() < REFIT_GRAIN {
            return self.refit(new_box);
        }
        jobs.parallel_for_each_mut(&mut self.items, |item| replace(item, &new_box));
        self.recompute_bounds(Some(jobs));
    }

    /// Appends to `out` the identifiers of the boxes that overlap `query` (tree order).
    ///
    /// A node whose box lies entirely inside the query adds its whole subtree without testing a
    /// single box (the `fully_within` shortcut of the Godot BVH); the boxes of a subtree are
    /// together in the list, so the order is the same as without the shortcut.
    pub fn query_box(&self, query: &BoxN<D>, out: &mut Vec<u32>) {
        self.visit(|b| query.contains_box(b), |b| b.intersects(query), out);
    }

    /// Appends to `out` the identifiers of the boxes that contain the point.
    pub fn query_point(&self, p: [Real; D], out: &mut Vec<u32>) {
        self.visit(|_| false, |b| b.contains_point(p), out);
    }

    /// Appends the boxes that pass `test`, which a box passes whenever one inside it does; all
    /// the boxes inside one that passes `whole` pass.
    fn visit(
        &self,
        whole: impl Fn(&BoxN<D>) -> bool,
        test: impl Fn(&BoxN<D>) -> bool,
        out: &mut Vec<u32>,
    ) {
        let mut stack = Vec::new();
        let mut next = (!self.nodes.is_empty()).then_some(0);
        while let Some(index) = next {
            let node = &self.nodes[index];
            next = None;
            if test(&node.bounds) {
                let boxes = node.boxes(&self.items);
                if whole(&node.bounds) {
                    out.extend(boxes.iter().map(|(_, id)| *id));
                } else if node.count <= SCAN || node.right == 0 {
                    out.extend(boxes.iter().filter(|(b, _)| test(b)).map(|(_, id)| *id));
                } else {
                    stack.push(index + node.right as usize);
                    next = Some(index + 1);
                }
            }
            next = next.or_else(|| stack.pop());
        }
    }

    fn tree(&self) -> Tree<'_, D> {
        Tree {
            nodes: &self.nodes,
            items: &self.items,
            cache: &self.rays,
        }
    }

    /// Returns the nearest box the ray hits before `max_t` (on equal distance, the one with the
    /// lowest identifier). A ray of length zero, one that is not finite and a `max_t` that is `NaN`
    /// hit nothing; `max_t` may be infinite.
    #[must_use]
    pub fn raycast(&self, origin: [Real; D], dir: [Real; D], max_t: Real) -> Option<RayHit> {
        self.raycast_places(origin, dir, max_t, |place, ray, limit| {
            let (b, id) = &self.items[place];
            Some((*id, ray.enter(b, limit)?))
        })
    }

    /// Like [`Bvh::raycast`], but each box the ray hits is refined with `exact(id, limit)`: the
    /// exact distance to the shape the box contains, or `None` if it does not hit it within
    /// `limit` (the best distance found so far, or `max_t`). A distance below the one to the box
    /// counts as the one to the box.
    #[must_use]
    pub fn raycast_with(
        &self,
        origin: [Real; D],
        dir: [Real; D],
        max_t: Real,
        mut exact: impl FnMut(u32, Real) -> Option<Real>,
    ) -> Option<RayHit> {
        self.raycast_places(origin, dir, max_t, |place, ray, limit| {
            let (b, id) = &self.items[place];
            let entry = ray.enter(b, limit)?;
            // Not before the box: the boxes the search skipped were skipped for that distance.
            Some((*id, larger(exact(*id, limit)?, entry)))
        })
    }

    /// Like [`Bvh::raycast_with`], for a caller that keeps what it needs of each box beside the
    /// tree, in the order of [`Bvh::map_places`], so that a candidate is one read of memory and not
    /// two. `test(place, ray, limit)` does the whole test: the identifier and the distance of what
    /// is at `place`, or `None` if the ray misses it or its box within `limit`. The distance must
    /// not be below the one to the box ([`Ray::enter`]); the search skips boxes for that distance.
    #[must_use]
    pub fn raycast_places(
        &self,
        origin: [Real; D],
        dir: [Real; D],
        max_t: Real,
        test: impl FnMut(usize, &Ray<D>, Real) -> Option<(u32, Real)>,
    ) -> Option<RayHit> {
        self.tree().cast(origin, dir, max_t, test)
    }

    /// Fills `out` with `make(id)` for each box, in the order of the tree (the places of
    /// [`Bvh::raycast_places`]), on the threads of `jobs`. A refit keeps the places.
    pub fn map_places<T: Clone + Send>(
        &self,
        jobs: &JobSystem,
        out: &mut Vec<T>,
        make: impl Fn(u32) -> T + Sync,
    ) {
        match self.items.first() {
            Some((_, id)) => out.resize(self.items.len(), make(*id)),
            None => out.clear(),
        }
        jobs.parallel_map_into(&self.items, out, PLACE_GRAIN, |_, (_, id)| make(*id));
    }

    /// Tells the tree that about `rays` rays are coming, so it prepares for them on the threads of
    /// `jobs` if that pays. It changes no answer, only their speed.
    pub fn prepare_rays(&self, jobs: &JobSystem, rays: usize) {
        if !self.is_empty() {
            self.tree().prepare(jobs, rays);
        }
    }

    /// Casts many `(origin, direction)` rays spread across the threads of `jobs`; result `i`
    /// corresponds to ray `i`.
    #[must_use]
    pub fn raycast_batch(
        &self,
        jobs: &JobSystem,
        rays: &[([Real; D], [Real; D])],
        max_t: Real,
    ) -> Vec<Option<RayHit>> {
        self.prepare_rays(jobs, rays.len());
        jobs.parallel_map(rays, RAY_GRAIN, |_, (origin, dir)| {
            self.raycast(*origin, *dir, max_t)
        })
    }
}

#[cfg(test)]
#[path = "bvh_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "bvh_sah_tests.rs"]
mod sah_tests;
