//! Broadphase: pairs of colliders whose boxes overlap.

use atlas_jobs::JobSystem;
use atlas_math::{Fnv1a64, Real};
use atlas_spatial::{BoxN, Bvh, UniformGrid};

use crate::{Collider, Response, ResponseMatrix};

/// Strategy used to find candidate pairs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Broadphase {
    /// Bounding volume hierarchy: good with very different sizes and uneven scenes.
    Bvh,
    /// Uniform grid over the centers: the fastest with many similarly sized colliders. The
    /// default `cell_size` is twice the largest half extent; if the grid would need too many
    /// cells, the hierarchy is used instead.
    Grid {
        /// Cell size (`None` = automatic).
        cell_size: Option<Real>,
    },
}

/// Colliders per work chunk.
// tunable: collision.grain.broadphase (planned)
const GRAIN: usize = 256;
/// Colliders per chunk when preparing boxes (cheap work per collider).
// tunable: collision.grain.prepare (planned)
const PREPARE_GRAIN: usize = 4096;
/// How many steps of the observed motion a new margin is sized for: a margin of
/// `REBUILD_EVERY * speed` lasts about that many steps of steady motion.
// tunable: collision.margin_steps
pub(crate) const REBUILD_EVERY: Real = 8.0;
/// Largest margin, as a multiple of the largest half extent of any collider. A larger margin
/// would make the candidate list so much longer that reusing it stops paying.
// tunable: collision.max_margin
pub(crate) const MAX_MARGIN: Real = 1.0;

/// Buffers a broadphase reuses from one step to the next. Allocating several megabytes anew on
/// every step is expensive (a fresh 30 MB buffer costs about 6 ms of page faults, a reused one
/// almost nothing), so the world keeps these and only refills them.
pub(crate) struct BroadphaseScratch<const D: usize> {
    boxes: Vec<BoxN<D>>,
    centers: Vec<(u32, [Real; D])>,
    grid: Option<UniformGrid<D, u32>>,
    /// The tree of the fixed colliders with the fingerprint of what it was built from.
    fixed_tree: Option<(u64, Bvh<D>)>,
}

impl<const D: usize> BroadphaseScratch<D> {
    pub(crate) fn new() -> Self {
        Self {
            boxes: Vec::new(),
            centers: Vec::new(),
            grid: None,
            fixed_tree: None,
        }
    }
}

/// Candidate pairs kept from step to step while nothing has moved far (temporal coherence).
///
/// A rebuild computes the pairs from boxes enlarged by a **margin** and remembers where every
/// collider was (its *anchor*). On later steps the list is reused as long as no collider is
/// farther than the margin from its anchor: then every real overlap is still inside an
/// enlarged overlap, so the list is complete, and the narrow phase (exact, run every step)
/// discards the pairs that are only close. The margin is sized from the speed seen at the last
/// rebuild, so slow motion rebuilds every few steps and fast motion every step (margin 0:
/// exactly what a world without reuse does). Results never depend on this cache.
pub(crate) struct PairCache<const D: usize> {
    enabled: bool,
    valid: bool,
    anchors: Vec<[Real; D]>,
    pairs: Vec<(u32, u32)>,
    margin: Real,
    steps_since_rebuild: u32,
    rebuilds: u64,
    /// Steps of steady motion a new margin is sized for (see [`REBUILD_EVERY`]).
    margin_steps: Real,
    /// Largest margin, as a multiple of the largest half extent (see [`MAX_MARGIN`]).
    max_margin: Real,
}

impl<const D: usize> PairCache<D> {
    pub(crate) fn new() -> Self {
        Self {
            enabled: true,
            valid: false,
            anchors: Vec::new(),
            pairs: Vec::new(),
            margin: 0.0,
            steps_since_rebuild: 0,
            rebuilds: 0,
            margin_steps: REBUILD_EVERY,
            max_margin: MAX_MARGIN,
        }
    }

    /// Sets how far ahead a new margin looks and how large it may grow; the candidate list is
    /// forgotten, since it was made with the old margin. The results never depend on these two
    /// numbers, only the cost does.
    pub(crate) fn set_margin_tuning(&mut self, margin_steps: Real, max_margin: Real) {
        self.margin_steps = margin_steps;
        self.max_margin = max_margin;
        self.valid = false;
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.valid = false;
    }

    /// Forgets the pairs (colliders were added, removed or reordered).
    pub(crate) fn invalidate(&mut self) {
        self.valid = false;
    }

    pub(crate) fn rebuilds(&self) -> u64 {
        self.rebuilds
    }

    /// The candidate pairs for this step: the cached ones if they are still complete, otherwise
    /// freshly computed ones (and the cache is refilled). Pairs whose layers ignore each other in
    /// `response` are dropped here, before the narrow phase.
    pub(crate) fn pairs_for_step(
        &mut self,
        jobs: &JobSystem,
        colliders: &[Collider<D>],
        kind: Broadphase,
        response: &ResponseMatrix,
        scratch: &mut BroadphaseScratch<D>,
    ) -> &[(u32, u32)] {
        let farthest_sq = (self.enabled && self.valid && self.anchors.len() == colliders.len())
            .then(|| farthest_from_anchor_sq(jobs, colliders, &self.anchors));
        if let Some(d2) = farthest_sq {
            if d2 <= self.margin * self.margin {
                self.steps_since_rebuild += 1;
                return &self.pairs;
            }
        }
        // Rebuild. The speed seen since the anchors were taken sizes the next margin.
        let wanted = match farthest_sq {
            Some(d2) if self.enabled => {
                self.margin_steps * d2.sqrt() / (f64::from(self.steps_since_rebuild + 1) as Real)
            }
            _ => 0.0,
        };
        let (mut pairs, margin) =
            candidate_pairs_in(jobs, colliders, kind, scratch, (wanted, self.max_margin));
        if !response.is_default() {
            pairs.retain(|&(a, b)| {
                let (a, b) = (&colliders[a as usize], &colliders[b as usize]);
                response.response(a.layers, b.layers) != Response::Ignore
            });
        }
        self.pairs = pairs;
        self.margin = margin;
        self.anchors.clear();
        self.anchors.resize(colliders.len(), [0.0; D]);
        jobs.parallel_map_into(colliders, &mut self.anchors, PREPARE_GRAIN, |_, c| {
            c.position
        });
        self.steps_since_rebuild = 0;
        self.valid = self.enabled;
        self.rebuilds += 1;
        &self.pairs
    }
}

/// The largest squared distance between a collider and its anchor (exact: a maximum of
/// per-element values, independent of the number of threads).
fn farthest_from_anchor_sq<const D: usize>(
    jobs: &JobSystem,
    colliders: &[Collider<D>],
    anchors: &[[Real; D]],
) -> Real {
    jobs.parallel_reduce(
        colliders.len(),
        PREPARE_GRAIN,
        0.0,
        |range| {
            let mut farthest: Real = 0.0;
            for i in range {
                let d2: Real = colliders[i]
                    .position
                    .iter()
                    .zip(&anchors[i])
                    .map(|(now, before)| (now - before) * (now - before))
                    .sum();
                farthest = farthest.max(d2);
            }
            farthest
        },
        Real::max,
    )
}

/// Like [`candidate_pairs_in`] with fresh buffers and no margin (tests).
#[cfg(test)]
pub(crate) fn candidate_pairs<const D: usize>(
    jobs: &JobSystem,
    colliders: &[Collider<D>],
    kind: Broadphase,
) -> Vec<(u32, u32)> {
    candidate_pairs_in(
        jobs,
        colliders,
        kind,
        &mut BroadphaseScratch::new(),
        (0.0, MAX_MARGIN),
    )
    .0
}

/// Returns `(position, position)` pairs of colliders that see each other by layers and whose
/// boxes overlap (or touch). Each pair appears once, with the lower id first, and the list is
/// sorted by ids: it does not depend on storage order or on threads.
///
/// When the colliders are stored sorted by id (as `CollisionWorld::step` leaves them), the pairs
/// come out already in order: chunks are processed by ascending first element and the few
/// neighbours of one collider are sorted locally, so no global sort is needed. Otherwise the
/// list is sorted by ids at the end.
///
/// With a **margin** above zero every box is enlarged by that much on every side, so the list
/// also holds pairs that are merely close: it stays complete for as long as no collider moves
/// farther than the margin from where it was (see [`PairCache`]). The margin used is returned:
/// it is the wanted one, limited to [`MAX_MARGIN`] times the largest half extent.
pub(crate) fn candidate_pairs_in<const D: usize>(
    jobs: &JobSystem,
    colliders: &[Collider<D>],
    kind: Broadphase,
    scratch: &mut BroadphaseScratch<D>,
    (wanted_margin, max_margin): (Real, Real),
) -> (Vec<(u32, u32)>, Real) {
    if colliders.len() < 2 {
        return (Vec::new(), 0.0);
    }
    atlas_profile::zone!("collision.broadphase");
    if colliders.iter().any(|c| c.fixed) {
        return split_pairs(jobs, colliders, kind, scratch, (wanted_margin, max_margin));
    }
    let sorted = colliders.windows(2).all(|w| w[0].id < w[1].id);
    let (max_half, margin) = {
        atlas_profile::zone!("collision.prepare");
        prepare(
            jobs,
            colliders,
            &mut scratch.boxes,
            wanted_margin,
            max_margin,
        )
    };
    let mut pairs = pairs_of(jobs, colliders, kind, scratch, max_half + margin, sorted);
    if !sorted {
        atlas_profile::zone!("collision.pair_sort");
        pairs.sort_unstable_by_key(|&(a, b)| (colliders[a as usize].id, colliders[b as usize].id));
    }
    (pairs, margin)
}

/// Pairs of the colliders whose boxes (in `scratch.boxes`) overlap, by the chosen strategy.
/// `max_half` is the largest half extent plus the margin; `sorted` says the colliders are stored
/// by id, which lets the pairs come out in order.
fn pairs_of<const D: usize>(
    jobs: &JobSystem,
    colliders: &[Collider<D>],
    kind: Broadphase,
    scratch: &mut BroadphaseScratch<D>,
    max_half: Real,
    sorted: bool,
) -> Vec<(u32, u32)> {
    match kind {
        Broadphase::Grid { cell_size } => {
            let cell = cell_size.unwrap_or_else(|| (2.0 * max_half).max(Real::MIN_POSITIVE.sqrt()));
            grid_pairs(jobs, colliders, max_half, cell, sorted, scratch)
                .unwrap_or_else(|| bvh_pairs(jobs, colliders, &scratch.boxes, sorted))
        }
        Broadphase::Bvh => bvh_pairs(jobs, colliders, &scratch.boxes, sorted),
    }
}

/// The broad phase of a world with fixed colliders: the moving ones are paired among
/// themselves by the chosen strategy, and each moving one asks the tree of the fixed ones,
/// which is built once and kept while the fixed colliders do not change. Fixed colliders never
/// pair with each other, so nothing is spent on them. The result is the same list the single
/// pass would give (sorted by ids), with positions in `colliders`.
fn split_pairs<const D: usize>(
    jobs: &JobSystem,
    colliders: &[Collider<D>],
    kind: Broadphase,
    scratch: &mut BroadphaseScratch<D>,
    (wanted_margin, max_margin): (Real, Real),
) -> (Vec<(u32, u32)>, Real) {
    atlas_profile::zone!("collision.broadphase.split");
    let moving_at: Vec<u32> = (0..colliders.len())
        .filter(|&i| !colliders[i].fixed)
        .map(|i| u32::try_from(i).unwrap_or(u32::MAX))
        .collect();
    if moving_at.is_empty() {
        return (Vec::new(), 0.0);
    }
    let moving: Vec<Collider<D>> = moving_at.iter().map(|&i| colliders[i as usize]).collect();
    let (max_half, margin) = prepare(jobs, &moving, &mut scratch.boxes, wanted_margin, max_margin);
    let mut pairs = pairs_of(jobs, &moving, kind, scratch, max_half + margin, false);
    for pair in &mut pairs {
        *pair = (moving_at[pair.0 as usize], moving_at[pair.1 as usize]);
    }
    {
        atlas_profile::zone!("collision.fixed_tree");
        let fingerprint = fixed_fingerprint(colliders);
        if scratch.fixed_tree.as_ref().map(|(f, _)| *f) != Some(fingerprint) {
            let items: Vec<(BoxN<D>, u32)> = colliders
                .iter()
                .enumerate()
                .filter(|(_, c)| c.fixed)
                .map(|(i, c)| (c.aabb(), u32::try_from(i).unwrap_or(u32::MAX)))
                .collect();
            scratch.fixed_tree = Some((fingerprint, Bvh::build_parallel(jobs, &items)));
        }
    }
    if let Some((_, tree)) = scratch.fixed_tree.as_ref() {
        let boxes = &scratch.boxes;
        let against_fixed = jobs.parallel_reduce(
            moving.len(),
            GRAIN,
            Vec::new(),
            |range| {
                let mut found = Vec::new();
                let mut hits = Vec::new();
                for k in range {
                    hits.clear();
                    // The tree holds the boxes as they are, and a fixed collider may be moved up
                    // to the margin too before the list is made again: two margins apart.
                    tree.query_box(&boxes[k].expanded(margin), &mut hits);
                    let i = moving_at[k] as usize;
                    for &j in &hits {
                        // `push_pair` keeps the lower id first; one of the two orders passes.
                        push_pair(colliders, i, j as usize, &mut found);
                        push_pair(colliders, j as usize, i, &mut found);
                    }
                }
                found
            },
            concat,
        );
        pairs.extend(against_fixed);
    }
    pairs.sort_unstable_by_key(|&(a, b)| (colliders[a as usize].id, colliders[b as usize].id));
    (pairs, margin)
}

/// A hash of everything the tree of the fixed colliders is built from: which they are, where
/// and how big. When it is unchanged the tree is reused.
fn fixed_fingerprint<const D: usize>(colliders: &[Collider<D>]) -> u64 {
    let mut hash = Fnv1a64::new();
    for (i, c) in colliders.iter().enumerate().filter(|(_, c)| c.fixed) {
        hash.write(&(i as u64).to_le_bytes());
        hash.write(&c.id.to_le_bytes());
        let aabb = c.aabb();
        for axis in 0..D {
            hash.write(&aabb.min[axis].to_bits().to_le_bytes());
            hash.write(&aabb.max[axis].to_bits().to_le_bytes());
        }
    }
    hash.finish()
}

/// Returns the largest half extent of any collider and the margin to use (the wanted one,
/// limited to [`MAX_MARGIN`] times that extent), and fills `boxes` with the box of every
/// collider enlarged by the margin. Everything is computed in parallel and does not depend on
/// the number of threads.
fn prepare<const D: usize>(
    jobs: &JobSystem,
    colliders: &[Collider<D>],
    boxes: &mut Vec<BoxN<D>>,
    wanted_margin: Real,
    max_margin: Real,
) -> (Real, Real) {
    let max_half = jobs.parallel_reduce(
        colliders.len(),
        PREPARE_GRAIN,
        0.0,
        |range| {
            colliders[range]
                .iter()
                .map(Collider::max_half_extent)
                .fold(0.0, Real::max)
        },
        Real::max,
    );
    let margin = wanted_margin.clamp(0.0, max_margin * max_half);
    boxes.clear();
    boxes.resize(colliders.len(), BoxN::from_point([0.0; D]));
    jobs.parallel_map_into(colliders, boxes, PREPARE_GRAIN, |_, c| {
        c.aabb().expanded(margin)
    });
    (max_half, margin)
}

/// Pushes the pair `(i, j)` to `out` if `j` has a higher id than `i`, they see each other by
/// layers and they are not both fixed.
fn push_pair<const D: usize>(
    colliders: &[Collider<D>],
    i: usize,
    j: usize,
    out: &mut Vec<(u32, u32)>,
) {
    if colliders[i].id < colliders[j].id
        && !(colliders[i].fixed && colliders[j].fixed)
        && colliders[i].interacts_with(&colliders[j])
    {
        out.push((
            u32::try_from(i).unwrap_or(u32::MAX),
            u32::try_from(j).unwrap_or(u32::MAX),
        ));
    }
}

/// After the neighbours of collider `i` were pushed from `start`, puts them in ascending order
/// of their second element, which is what makes the whole list sorted when colliders are stored
/// sorted by id.
fn order_neighbours(pairs: &mut [(u32, u32)], start: usize, sorted: bool) {
    if sorted {
        pairs[start..].sort_unstable_by_key(|pair| pair.1);
    }
}

fn concat(mut a: Vec<(u32, u32)>, b: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    a.extend(b);
    a
}

fn bvh_pairs<const D: usize>(
    jobs: &JobSystem,
    colliders: &[Collider<D>],
    boxes: &[BoxN<D>],
    sorted: bool,
) -> Vec<(u32, u32)> {
    let items: Vec<(BoxN<D>, u32)> = boxes
        .iter()
        .enumerate()
        .map(|(i, b)| (*b, u32::try_from(i).unwrap_or(u32::MAX)))
        .collect();
    let bvh = Bvh::build_parallel(jobs, &items);
    jobs.parallel_reduce(
        colliders.len(),
        GRAIN,
        Vec::new(),
        |range| {
            let mut pairs = Vec::new();
            let mut hits = Vec::new();
            for i in range {
                hits.clear();
                bvh.query_box(&boxes[i], &mut hits);
                let start = pairs.len();
                for &j in &hits {
                    push_pair(colliders, i, j as usize, &mut pairs);
                }
                order_neighbours(&mut pairs, start, sorted);
            }
            pairs
        },
        concat,
    )
}

/// Smallest box holding every position, or `None` for no colliders (computed in parallel;
/// `min` and `max` are exact, so the result does not depend on the threads).
fn domain_of<const D: usize>(jobs: &JobSystem, colliders: &[Collider<D>]) -> Option<BoxN<D>> {
    jobs.parallel_reduce(
        colliders.len(),
        PREPARE_GRAIN,
        None,
        |range| {
            colliders[range]
                .iter()
                .fold(None, |acc: Option<BoxN<D>>, c| {
                    let point = BoxN::from_point(c.position);
                    Some(acc.map_or(point, |b| b.union(&point)))
                })
        },
        |a, b| match (a, b) {
            (Some(a), Some(b)) => Some(a.union(&b)),
            (a, b) => a.or(b),
        },
    )
}

fn grid_pairs<const D: usize>(
    jobs: &JobSystem,
    colliders: &[Collider<D>],
    max_half: Real,
    cell: Real,
    sorted: bool,
    scratch: &mut BroadphaseScratch<D>,
) -> Option<Vec<(u32, u32)>> {
    let domain = domain_of(jobs, colliders)?.expanded(cell);
    scratch.centers.clear();
    scratch.centers.resize(colliders.len(), (0, [0.0; D]));
    jobs.parallel_map_into(colliders, &mut scratch.centers, PREPARE_GRAIN, |i, c| {
        (u32::try_from(i).unwrap_or(u32::MAX), c.position)
    });
    {
        atlas_profile::zone!("collision.grid_build");
        match scratch.grid.as_mut() {
            Some(grid) => grid
                .rebuild_parallel(jobs, domain, cell, &scratch.centers)
                .ok()?,
            None => {
                scratch.grid =
                    Some(UniformGrid::build_parallel(jobs, domain, cell, &scratch.centers).ok()?);
            }
        }
    }
    let grid = scratch.grid.as_ref()?;
    let boxes = &scratch.boxes;
    atlas_profile::zone!("collision.grid_query");
    Some(jobs.parallel_reduce(
        colliders.len(),
        GRAIN,
        Vec::new(),
        |range| {
            let mut pairs = Vec::new();
            let mut hits = Vec::new();
            for i in range {
                hits.clear();
                // A collider `j` overlaps `i` only if its center is inside the box of `i`
                // expanded by the largest half extent of any collider.
                grid.query_box(&boxes[i].expanded(max_half), &mut hits);
                let start = pairs.len();
                for &j in &hits {
                    if boxes[i].intersects(&boxes[j as usize]) {
                        push_pair(colliders, i, j as usize, &mut pairs);
                    }
                }
                order_neighbours(&mut pairs, start, sorted);
            }
            pairs
        },
        concat,
    ))
}

/// Slow reference for tests: all against all.
#[cfg(test)]
pub(crate) fn brute_force_pairs<const D: usize>(colliders: &[Collider<D>]) -> Vec<(u32, u32)> {
    let boxes: Vec<BoxN<D>> = colliders.iter().map(Collider::aabb).collect();
    let mut pairs = Vec::new();
    for i in 0..colliders.len() {
        for j in 0..colliders.len() {
            if boxes[i].intersects(&boxes[j]) {
                push_pair(colliders, i, j, &mut pairs);
            }
        }
    }
    pairs.sort_unstable_by_key(|&(a, b)| (colliders[a as usize].id, colliders[b as usize].id));
    pairs
}

#[cfg(test)]
#[path = "broadphase_tests.rs"]
mod tests;
