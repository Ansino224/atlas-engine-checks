//! BVH: bounding volume hierarchy for static or semi-static boxes.

// The loops walk the `D` dimensions of several arrays at once.

use std::sync::OnceLock;

use atlas_jobs::{join, JobSystem};
use atlas_math::Real;

use crate::BoxN;

/// Maximum boxes per leaf.
// tunable: spatial.bvh.leaf_size (planned)
const LEAF_SIZE: usize = 8;
/// Rays per range in batches.
// tunable: spatial.grain.rays (planned)
const RAY_GRAIN: usize = 1024;
/// Nodes per range when the ray records are built.
// fixed: a range this size is a few microseconds of work, like the other grains
const RAY_NODE_GRAIN: usize = 4096;
/// Range size from which the build is split across threads.
// tunable: spatial.grain.build (planned)
const PARALLEL_GRAIN: usize = 2048;

#[derive(Clone, Debug, PartialEq)]
enum Node<const D: usize> {
    /// Inner node: the left child is the next node and the right one is at `right`.
    Inner { bounds: BoxN<D>, right: u32 },
    /// Leaf: `count` boxes starting at `first` in the box list.
    Leaf {
        bounds: BoxN<D>,
        first: u32,
        count: u32,
    },
}

impl<const D: usize> Node<D> {
    fn bounds(&self) -> &BoxN<D> {
        match self {
            Self::Inner { bounds, .. } | Self::Leaf { bounds, .. } => bounds,
        }
    }
}

/// Lazily built ray records. Always equal to another cache: it is derived data.
#[derive(Clone, Debug, Default)]
struct RayCache<const D: usize>(OnceLock<Vec<RayNode<D>>>);

impl<const D: usize> PartialEq for RayCache<D> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Reference to a child in a [`RayNode`]: an inner node (`count == 0`, `index` is its position)
/// or a leaf (`index` is the first box and `count` how many).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Child {
    index: u32,
    count: u32,
}

/// Inner node as rays see it, 64 bytes for `D = 3` in `f64` precision: the bounds of both
/// children (rounded **outwards** to `f32`, so a ray never misses a box it would hit; the
/// exact `Real` boxes of the items decide the result) and what each child is, so a ray never
/// loads a child to find out it is a leaf.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RayNode<const D: usize> {
    /// Minimum corners: per axis, `[left, right]`.
    lo: [[f32; 2]; D],
    /// Maximum corners: per axis, `[left, right]`.
    hi: [[f32; 2]; D],
    child: [Child; 2],
}

/// The `f32` nearest to a scalar of either precision; with `precision-f32` it is the identity
/// (a cast there would be an `unnecessary_cast`).
trait NearestF32 {
    fn nearest_f32(self) -> f32;
}

impl NearestF32 for f32 {
    fn nearest_f32(self) -> f32 {
        self
    }
}

impl NearestF32 for f64 {
    fn nearest_f32(self) -> f32 {
        self as f32
    }
}

/// The `f32` nearest to `x`.
fn nearest_f32(x: Real) -> f32 {
    x.nearest_f32()
}

/// Largest `f32` not above `x`.
fn round_down(x: Real) -> f32 {
    let f = nearest_f32(x);
    if Real::from(f) > x {
        f.next_down()
    } else {
        f
    }
}

/// Smallest `f32` not below `x`.
fn round_up(x: Real) -> f32 {
    let f = nearest_f32(x);
    if Real::from(f) < x {
        f.next_up()
    } else {
        f
    }
}

/// A ray prepared for the traversal (same arithmetic as [`crate::Ray`]): it tests the two children of
/// a node at once, in two lanes the compiler turns into packed instructions.
struct Probe<const D: usize> {
    origin: [Real; D],
    inv: [Real; D],
    moving: bool,
}

// The inverse used for axes parallel to the ray is the one of `Ray`, so both give identical
// distances.
use crate::boxn::PARALLEL_INVERSE;

#[inline]
fn larger(a: Real, b: Real) -> Real {
    if a > b {
        a
    } else {
        b
    }
}

#[inline]
fn smaller(a: Real, b: Real) -> Real {
    if a < b {
        a
    } else {
        b
    }
}

impl<const D: usize> Probe<D> {
    fn new(origin: [Real; D], dir: [Real; D]) -> Self {
        let mut inv = [PARALLEL_INVERSE; D];
        let mut moving = false;
        for i in 0..D {
            if dir[i].abs() > Real::MIN_POSITIVE {
                inv[i] = 1.0 / dir[i];
                moving = true;
            }
        }
        Self {
            origin,
            inv,
            moving,
        }
    }

    /// Distance until the ray enters `b` within `max_t` (the same value as `Ray::enter`).
    #[inline]
    fn enter(&self, b: &BoxN<D>, max_t: Real) -> Option<Real> {
        let mut t_near: Real = 0.0;
        let mut t_far = max_t;
        for i in 0..D {
            let t1 = (b.min[i] - self.origin[i]) * self.inv[i];
            let t2 = (b.max[i] - self.origin[i]) * self.inv[i];
            t_near = larger(t_near, smaller(t1, t2));
            t_far = smaller(t_far, larger(t1, t2));
        }
        (self.moving && t_near <= t_far).then_some(t_near)
    }

    /// Entry distances into both children of `node`, infinity for a miss.
    #[inline]
    fn enter_children(&self, node: &RayNode<D>, max_t: Real) -> [Real; 2] {
        let mut t_near = [0.0; 2];
        let mut t_far = [max_t; 2];
        for i in 0..D {
            for side in 0..2 {
                let t1 = (Real::from(node.lo[i][side]) - self.origin[i]) * self.inv[i];
                let t2 = (Real::from(node.hi[i][side]) - self.origin[i]) * self.inv[i];
                t_near[side] = larger(t_near[side], smaller(t1, t2));
                t_far[side] = smaller(t_far[side], larger(t1, t2));
            }
        }
        [0, 1].map(|side| {
            if self.moving && t_near[side] <= t_far[side] {
                t_near[side]
            } else {
                Real::INFINITY
            }
        })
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

/// Box hierarchy (BVH) in `D` dimensions, built by splitting at the median of the longest
/// axis. The nodes are in a flat vector in preorder. With the same input data the tree is
/// identical whether it is built with one thread or many.
#[derive(Clone, Debug, PartialEq)]
pub struct Bvh<const D: usize> {
    nodes: Vec<Node<D>>,
    items: Vec<(BoxN<D>, u32)>,
    /// What rays read: one compact record per inner node (same index as in `nodes`), made by
    /// the first ray after a build or refit, so trees nobody casts rays against pay nothing.
    rays: RayCache<D>,
}

fn union_all<const D: usize>(items: &[(BoxN<D>, u32)]) -> BoxN<D> {
    items
        .iter()
        .skip(1)
        .fold(items[0].0, |acc, (b, _)| acc.union(b))
}

/// Build element: only the center and the indices, to move little memory. The boxes are
/// gathered once at the end and the node bounds are computed bottom-up.
#[derive(Clone, Copy)]
struct Key<const D: usize> {
    center: [Real; D],
    /// Position of the element in the input list.
    index: u32,
    /// Identifier of the element (breaks ties between equal centers).
    id: u32,
}

/// Returns the node count of the subtree of `n` boxes (depends only on `n`: the split is in
/// half).
fn node_count(n: usize, memo: &mut Vec<(usize, usize)>) -> usize {
    if n <= LEAF_SIZE {
        return 1;
    }
    if let Some(&(_, count)) = memo.iter().find(|(size, _)| *size == n) {
        return count;
    }
    let count = 1 + node_count(n / 2, memo) + node_count(n - n / 2, memo);
    memo.push((n, count));
    count
}

/// Builds the shape of the subtree of `keys` (which start at position `base` of the global
/// list) inside `nodes`, whose first node is number `node_base` of the tree. It does not copy
/// nodes: each subtree writes into its own range. The bounds are filled in afterwards.
fn build_range<const D: usize>(
    keys: &mut [Key<D>],
    base: usize,
    nodes: &mut [Node<D>],
    node_base: usize,
    parallel: bool,
) {
    let placeholder = BoxN::from_point([0.0; D]);
    if keys.len() <= LEAF_SIZE {
        nodes[0] = Node::Leaf {
            bounds: placeholder,
            first: u32::try_from(base).unwrap_or(u32::MAX),
            count: u32::try_from(keys.len()).unwrap_or(u32::MAX),
        };
        return;
    }
    let mut lo = [Real::INFINITY; D];
    let mut hi = [Real::NEG_INFINITY; D];
    for k in keys.iter() {
        for i in 0..D {
            lo[i] = lo[i].min(k.center[i]);
            hi[i] = hi[i].max(k.center[i]);
        }
    }
    let mut axis = 0;
    for i in 1..D {
        if hi[i] - lo[i] > hi[axis] - lo[axis] {
            axis = i;
        }
    }
    let mid = keys.len() / 2;
    keys.select_nth_unstable_by(mid, |a, b| {
        a.center[axis]
            .total_cmp(&b.center[axis])
            .then(a.id.cmp(&b.id))
    });
    let left_nodes = node_count(mid, &mut Vec::new());
    nodes[0] = Node::Inner {
        bounds: placeholder,
        right: u32::try_from(node_base + 1 + left_nodes).unwrap_or(u32::MAX),
    };
    let (left_keys, right_keys) = keys.split_at_mut(mid);
    let (left_slots, right_slots) = nodes[1..].split_at_mut(left_nodes);
    if parallel && left_keys.len() + right_keys.len() >= PARALLEL_GRAIN {
        join(
            || build_range(left_keys, base, left_slots, node_base + 1, true),
            || {
                build_range(
                    right_keys,
                    base + mid,
                    right_slots,
                    node_base + 1 + left_nodes,
                    true,
                );
            },
        );
    } else {
        build_range(left_keys, base, left_slots, node_base + 1, false);
        build_range(
            right_keys,
            base + mid,
            right_slots,
            node_base + 1 + left_nodes,
            false,
        );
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
        if items.is_empty() {
            return Self {
                nodes: Vec::new(),
                items: Vec::new(),
                rays: RayCache::default(),
            };
        }
        let mut keys: Vec<Key<D>> = items
            .iter()
            .enumerate()
            .map(|(index, (bounds, id))| Key {
                center: bounds.center(),
                index: u32::try_from(index).unwrap_or(u32::MAX),
                id: *id,
            })
            .collect();
        let total = node_count(keys.len(), &mut Vec::new());
        let placeholder = Node::Leaf {
            bounds: items[0].0,
            first: 0,
            count: 0,
        };
        let mut nodes = vec![placeholder; total];
        match jobs {
            Some(jobs) => jobs.run(|| build_range(&mut keys, 0, &mut nodes, 0, true)),
            None => build_range(&mut keys, 0, &mut nodes, 0, false),
        }
        let mut tree = Self {
            nodes,
            items: keys.iter().map(|k| items[k.index as usize]).collect(),
            rays: RayCache::default(),
        };
        tree.recompute_bounds();
        tree
    }

    /// Recomputes the bounds of all nodes from the leaf boxes, bottom-up (children always have
    /// a higher index than their parent).
    fn recompute_bounds(&mut self) {
        self.rays = RayCache::default();
        for index in (0..self.nodes.len()).rev() {
            let merged = match &self.nodes[index] {
                Node::Leaf { first, count, .. } => union_all(self.leaf_items(*first, *count)),
                Node::Inner { right, .. } => self.nodes[index + 1]
                    .bounds()
                    .union(self.nodes[*right as usize].bounds()),
            };
            match &mut self.nodes[index] {
                Node::Leaf { bounds, .. } | Node::Inner { bounds, .. } => *bounds = merged,
            }
        }
    }

    /// The ray records, built now (on the threads of `jobs` if given) if no ray has asked yet.
    fn ray_nodes(&self, jobs: Option<&JobSystem>) -> &[RayNode<D>] {
        self.rays.0.get_or_init(|| {
            let mut nodes = vec![self.ray_node(usize::MAX); self.nodes.len()];
            let fill = |(base, chunk): &mut (usize, &mut [RayNode<D>])| {
                for (offset, slot) in chunk.iter_mut().enumerate() {
                    *slot = self.ray_node(*base + offset);
                }
            };
            let mut work: Vec<_> = nodes
                .chunks_mut(RAY_NODE_GRAIN)
                .enumerate()
                .map(|(i, chunk)| (i * RAY_NODE_GRAIN, chunk))
                .collect();
            match jobs {
                Some(jobs) => jobs.parallel_for_each_mut(&mut work, |item| fill(item)),
                None => work.iter_mut().for_each(fill),
            }
            nodes
        })
    }

    /// The record rays read for the node at `index` (an empty one for a leaf or no node).
    fn ray_node(&self, index: usize) -> RayNode<D> {
        let Some(Node::Inner { right, .. }) = self.nodes.get(index) else {
            return RayNode {
                lo: [[0.0; 2]; D],
                hi: [[0.0; 2]; D],
                child: [Child { index: 0, count: 0 }; 2],
            };
        };
        let sides = [index + 1, *right as usize];
        let mut node = RayNode {
            lo: [[0.0; 2]; D],
            hi: [[0.0; 2]; D],
            child: sides.map(|at| match &self.nodes[at] {
                Node::Leaf { first, count, .. } => Child {
                    index: *first,
                    count: *count,
                },
                Node::Inner { .. } => Child {
                    index: u32::try_from(at).unwrap_or(u32::MAX),
                    count: 0,
                },
            }),
        };
        for (side, at) in sides.into_iter().enumerate() {
            let b = self.nodes[at].bounds();
            for i in 0..D {
                node.lo[i][side] = round_down(b.min[i]);
                node.hi[i][side] = round_up(b.max[i]);
            }
        }
        node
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
        self.nodes.first().map(|n| *n.bounds())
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
            if let Node::Inner { right, .. } = &self.nodes[index] {
                stack.push((index + 1, depth + 1));
                stack.push((*right as usize, depth + 1));
            }
        }
        deepest
    }

    /// Updates the boxes (`new_box` gives the current box of each identifier) and recomputes the
    /// node bounds without changing the shape of the tree (refit). It is much cheaper than
    /// rebuilding when the items move little; if they move a lot, the tree loses quality and
    /// should be rebuilt.
    pub fn refit(&mut self, new_box: impl Fn(u32) -> BoxN<D>) {
        for (b, id) in &mut self.items {
            *b = new_box(*id);
        }
        self.recompute_bounds();
    }

    /// Same as [`Bvh::refit`], but updates the boxes of the items on the threads of `jobs` (the
    /// tree is in spatial order and the data the closure reads is usually not, so most of the
    /// time goes to cache misses that threads can overlap). The result is the same tree.
    pub fn refit_parallel(&mut self, jobs: &JobSystem, new_box: impl Fn(u32) -> BoxN<D> + Sync) {
        jobs.parallel_for_each_mut(&mut self.items, |(b, id)| *b = new_box(*id));
        self.recompute_bounds();
    }

    fn leaf_items(&self, first: u32, count: u32) -> &[(BoxN<D>, u32)] {
        &self.items[first as usize..(first + count) as usize]
    }

    /// Appends to `out` the identifiers of the boxes that overlap `query` (tree order).
    ///
    /// A node whose box lies entirely inside the query adds its whole subtree without testing a
    /// single box (the `fully_within` shortcut of the Godot BVH); the leaves of a subtree are
    /// contiguous in the box list, so the order is the same as without the shortcut.
    pub fn query_box(&self, query: &BoxN<D>, out: &mut Vec<u32>) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = vec![0_u32];
        while let Some(index) = stack.pop() {
            match &self.nodes[index as usize] {
                Node::Inner { bounds, right } => {
                    if query.contains_box(bounds) {
                        out.extend(self.subtree_items(index).iter().map(|(_, id)| *id));
                    } else if bounds.intersects(query) {
                        stack.push(*right);
                        stack.push(index + 1);
                    }
                }
                Node::Leaf {
                    bounds,
                    first,
                    count,
                } => {
                    let items = self.leaf_items(*first, *count);
                    if query.contains_box(bounds) {
                        out.extend(items.iter().map(|(_, id)| *id));
                    } else if bounds.intersects(query) {
                        out.extend(
                            items
                                .iter()
                                .filter(|(b, _)| b.intersects(query))
                                .map(|(_, id)| *id),
                        );
                    }
                }
            }
        }
    }

    /// The boxes under the node at `index`: from the first box of its leftmost leaf to the end
    /// of its rightmost leaf (nodes are stored depth first, left child next, so the leaves of a
    /// subtree are consecutive).
    fn subtree_items(&self, index: u32) -> &[(BoxN<D>, u32)] {
        let mut left = index;
        let first = loop {
            match &self.nodes[left as usize] {
                Node::Inner { .. } => left += 1,
                Node::Leaf { first, .. } => break *first,
            }
        };
        let mut right = index;
        let end = loop {
            match &self.nodes[right as usize] {
                Node::Inner { right: r, .. } => right = *r,
                Node::Leaf { first, count, .. } => break first + count,
            }
        };
        &self.items[first as usize..end as usize]
    }

    /// Appends to `out` the identifiers of the boxes that contain the point.
    pub fn query_point(&self, p: [Real; D], out: &mut Vec<u32>) {
        self.visit(|b| b.contains_point(p), |b| b.contains_point(p), out);
    }

    fn visit(
        &self,
        node_test: impl Fn(&BoxN<D>) -> bool,
        item_test: impl Fn(&BoxN<D>) -> bool,
        out: &mut Vec<u32>,
    ) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = vec![0_u32];
        while let Some(index) = stack.pop() {
            match &self.nodes[index as usize] {
                Node::Inner { bounds, right } => {
                    if node_test(bounds) {
                        stack.push(*right);
                        stack.push(index + 1);
                    }
                }
                Node::Leaf {
                    bounds,
                    first,
                    count,
                } => {
                    if node_test(bounds) {
                        out.extend(
                            self.leaf_items(*first, *count)
                                .iter()
                                .filter(|(b, _)| item_test(b))
                                .map(|(_, id)| *id),
                        );
                    }
                }
            }
        }
    }

    /// Returns the nearest box the ray hits before `max_t` (on equal distance, the one with the
    /// lowest identifier).
    #[must_use]
    pub fn raycast(&self, origin: [Real; D], dir: [Real; D], max_t: Real) -> Option<RayHit> {
        self.cast(&Probe::new(origin, dir), max_t, |_, entry, _| Some(entry))
    }

    /// Like [`Bvh::raycast`], but each box the ray hits is refined with `exact(id, limit)`: the
    /// exact distance to the shape the box contains, or `None` if it does not hit it. `exact`
    /// must return a distance **not smaller** than the box entry distance and receives the
    /// current limit (the best distance found so far, or `max_t`).
    #[must_use]
    pub fn raycast_with(
        &self,
        origin: [Real; D],
        dir: [Real; D],
        max_t: Real,
        mut exact: impl FnMut(u32, Real) -> Option<Real>,
    ) -> Option<RayHit> {
        self.cast(&Probe::new(origin, dir), max_t, |id, _, limit| {
            exact(id, limit)
        })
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
        let _ = self.ray_nodes(Some(jobs));
        let mut hits = vec![None; rays.len()];
        let mut work: Vec<_> = hits
            .chunks_mut(RAY_GRAIN)
            .zip(rays.chunks(RAY_GRAIN))
            .collect();
        jobs.parallel_for_each_mut(&mut work, |(out, rays)| {
            for (slot, (origin, dir)) in out.iter_mut().zip(rays.iter()) {
                *slot = self.raycast(*origin, *dir, max_t);
            }
        });
        hits
    }

    fn cast(
        &self,
        ray: &Probe<D>,
        max_t: Real,
        mut refine: impl FnMut(u32, Real, Real) -> Option<Real>,
    ) -> Option<RayHit> {
        if self.nodes.is_empty() {
            return None;
        }
        let ray_nodes = self.ray_nodes(None);
        let mut best: Option<RayHit> = None;
        // The tree depth is logarithmic: 64 entries are plenty for any size.
        let mut stack = [Child { index: 0, count: 0 }; 64];
        let mut top = 1;
        if let Node::Leaf { first, count, .. } = &self.nodes[0] {
            stack[0] = Child {
                index: *first,
                count: *count,
            };
        }
        while top > 0 {
            top -= 1;
            let child = stack[top];
            if child.count == 0 {
                let node = &ray_nodes[child.index as usize];
                let limit = best.map_or(max_t, |h| h.t);
                let [tl, tr] = ray.enter_children(node, limit);
                // The farthest is pushed first so that the nearest is popped first.
                let (near, far, t_near, t_far) = if tl <= tr {
                    (node.child[0], node.child[1], tl, tr)
                } else {
                    (node.child[1], node.child[0], tr, tl)
                };
                if t_far < Real::INFINITY && top < stack.len() {
                    stack[top] = far;
                    top += 1;
                }
                if t_near < Real::INFINITY && top < stack.len() {
                    stack[top] = near;
                    top += 1;
                }
            } else {
                for (b, id) in self.leaf_items(child.index, child.count) {
                    let limit = best.map_or(max_t, |h| h.t);
                    let Some(entry) = ray.enter(b, limit) else {
                        continue;
                    };
                    let Some(t) = refine(*id, entry, limit) else {
                        continue;
                    };
                    if best.is_none_or(|h| t.total_cmp(&h.t).then(id.cmp(&h.id)).is_lt()) {
                        best = Some(RayHit { id: *id, t });
                    }
                }
            }
        }
        best
    }
}

#[cfg(test)]
#[path = "bvh_tests.rs"]
mod tests;
