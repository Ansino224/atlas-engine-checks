//! The transform hierarchy: a local transform and an optional parent per entity, and one
//! deterministic pass that derives the world matrix of every entity.
//!
//! The local transform is the only authoritative component ([`LocalTransform`]); the world matrix
//! ([`WorldMatrix`]) is derived by [`propagate`], parents before children. The world matrix is
//! a function of the tree alone: it does not depend on the order entities were created in, the
//! storage layout or the number of threads. A world matrix is the product
//! `parent_world * local`, so non-uniform scale under rotation (a shear) is represented exactly,
//! which a translation-rotation-scale triple could not do.
// fixed-constants: sentinel values of the algorithm, not settings

use atlas_core::{err, Result};
use atlas_ecs::{Entity, Timeline, World};
use atlas_jobs::JobSystem;
use atlas_math::{Mat4, Transform};

use crate::bulk::{self, BulkLimits, Look};
use crate::errors::PARENT_CYCLE;
use crate::incremental::{self, Outcome, Table};

/// The place of an entity relative to its parent (or to the world, without a parent).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalTransform(pub Transform);

impl LocalTransform {
    /// The first part of the transform that holds a NaN or an infinity (`"translation"`,
    /// `"rotation"` or `"scale"`), or `None` when it is finite.
    #[must_use]
    pub fn non_finite_part(&self) -> Option<&'static str> {
        let t = &self.0;
        if !t.translation.is_finite() {
            Some("translation")
        } else if !t.rotation.is_finite() {
            Some("rotation")
        } else if !t.scale.is_finite() {
            Some("scale")
        } else {
            None
        }
    }

    /// Whether every number of the transform is finite.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.non_finite_part().is_none()
    }
}

/// The parent of an entity. An entity without this component is a root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parent(pub Entity);

/// The place of an entity in the world, written by [`propagate`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldMatrix(pub Mat4);

/// What one pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HierarchyReport {
    /// Entities whose world matrix was written.
    pub updated: usize,
    /// The deepest level reached (roots are level 0).
    pub depth: usize,
    /// Entities whose parent is gone, is another entity that reused its slot, or has no
    /// [`LocalTransform`]. They were treated as roots; the caller decides what to do.
    pub orphans: Vec<Entity>,
    /// Entities looked at whose [`LocalTransform`] holds a NaN or an infinity, sorted. Their
    /// local transform was refused: each kept the world matrix it had (or, without one, took its
    /// parent's, the identity for a root), and its children were placed from that matrix.
    pub non_finite: Vec<Entity>,
}

/// An entity being placed: the slot of its parent, and whether its matrix is already its world
/// matrix (a refused local transform keeps the stored one).
struct Node {
    entity: Entity,
    parent: Option<usize>,
    fixed: bool,
}

/// Marks an entity index that has no slot.
const NONE: u32 = u32::MAX;

/// Computes the world matrix of every entity that has a [`LocalTransform`], parents before
/// children, and stores it in [`WorldMatrix`] (added to the entities that lack it). A local
/// transform with a NaN or an infinity is refused (EP-5): the entity keeps its stored world
/// matrix, its children are placed from it, and it is listed in
/// [`HierarchyReport::non_finite`].
///
/// # Errors
/// `ATL-SCENE-0001` if the parent links form a cycle; nothing is written then.
pub fn propagate(world: &mut World) -> Result<HierarchyReport> {
    atlas_profile::zone!("scene.propagate");
    // Slots follow storage order; the result is a function of the tree, so that order cannot
    // show in it (the orphan list is sorted at the end for the same reason).
    let mut nodes: Vec<Node> = Vec::new();
    let mut matrices: Vec<Mat4> = Vec::new();
    let mut slot_of: Vec<u32> = Vec::new();
    let mut refused: Vec<usize> = Vec::new();
    world.for_each::<(&LocalTransform,)>(|entity, (local,)| {
        let index = entity.index() as usize;
        if slot_of.len() <= index {
            slot_of.resize(index + 1, NONE);
        }
        slot_of[index] = u32::try_from(nodes.len()).unwrap_or(NONE);
        if !local.is_finite() {
            refused.push(nodes.len());
        }
        nodes.push(Node {
            entity,
            parent: None,
            fixed: false,
        });
        matrices.push(local.0.matrix());
    })?;
    // A refused local transform keeps the stored world matrix; without one it counts as the
    // identity (the entity sits at its parent's place).
    let mut non_finite = Vec::with_capacity(refused.len());
    for &slot in &refused {
        let node = &mut nodes[slot];
        non_finite.push(node.entity);
        match world.get::<WorldMatrix>(node.entity) {
            Some(kept) => {
                matrices[slot] = kept.0;
                node.fixed = true;
            }
            None => matrices[slot] = Mat4::IDENTITY,
        }
    }
    non_finite.sort_unstable();
    let mut orphans = Vec::new();
    world.for_each::<(&LocalTransform, &Parent)>(|entity, (_, parent)| {
        let child_slot = slot_of[entity.index() as usize] as usize;
        let parent_slot = slot_of
            .get(parent.0.index() as usize)
            .copied()
            .filter(|&s| s != NONE && nodes[s as usize].entity == parent.0);
        match parent_slot {
            Some(s) => nodes[child_slot].parent = Some(s as usize),
            None => orphans.push(entity),
        }
    })?;
    orphans.sort_unstable();

    let (levels, depth) = levels_of(&nodes)?;
    world_matrices(&nodes, &levels, depth, &mut matrices);

    // Write in storage order, one pass; entities that never had a WorldMatrix get one after.
    let mut written = vec![false; nodes.len()];
    world.for_each::<(&LocalTransform, &mut WorldMatrix)>(|entity, (_, matrix)| {
        let slot = slot_of[entity.index() as usize] as usize;
        matrix.0 = matrices[slot];
        written[slot] = true;
    })?;
    for (slot, node) in nodes.iter().enumerate() {
        if !written[slot] {
            world.insert(node.entity, WorldMatrix(matrices[slot]));
        }
    }
    Ok(HierarchyReport {
        updated: nodes.len(),
        depth,
        orphans,
        non_finite,
    })
}

/// What [`propagate_if_changed`] remembers between calls: the tick, the number of placed
/// entities and the timeline of the world at the last pass, and the table of parent links and child
/// lists that lets the next pass recompute only the changed subtrees.
#[derive(Clone, Debug, Default)]
pub struct HierarchyCache {
    last: Option<(u64, usize, Timeline)>,
    pub(crate) table: Table,
    limits: BulkLimits,
}

impl HierarchyCache {
    /// An empty cache whose passes of [`propagate_if_changed_on`] go by chunks from `limits` on.
    #[must_use]
    pub fn with_limits(limits: BulkLimits) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    /// From when on its passes go by chunks.
    #[must_use]
    pub fn limits(&self) -> BulkLimits {
        self.limits
    }
}

/// Like [`propagate`], but only recomputes what changed since the last call that did a pass, and
/// does nothing (`Ok(None)`) when no local transform and no parent link changed, so a static scene
/// costs one look at the change marks of its chunks. A change is any write to the `LocalTransform`
/// or `Parent` column of a chunk, a spawn, a despawn or an entity moving between archetypes (the
/// world marks every column of the chunks involved). The marks have the granularity of a chunk and
/// of a tick, so the entities of a marked chunk are looked at again; the walk goes down the
/// children of an entity only when its new world matrix differs bit for bit from the stored one.
/// The matrices written equal those of [`propagate`] exactly.
///
/// The first call (and a call after which the table could not be trusted, which also covers a
/// cycle, or on a world swapped since the last pass, such as a loaded save) runs the full pass,
/// unless every placed entity has a world matrix already (a cooked scene, [`crate::CookedScene`]):
/// then each is compared with the product it should be and only those that differ are written. The
/// report of such a pass and of a later one counts `updated` as the matrices that changed and
/// `depth` as the deepest level looked at; `orphans` is always the whole scene.
///
/// # Errors
/// As [`propagate`].
pub fn propagate_if_changed(
    world: &mut World,
    cache: &mut HierarchyCache,
) -> Result<Option<HierarchyReport>> {
    pass(world, cache, None)
}

/// [`propagate_if_changed`] with threads: when much of the scene changed ([`BulkLimits`]) the
/// world matrices are computed chunk by chunk, and the children level by level, on the threads of
/// `jobs`; otherwise it is the same pass. The matrices, the chunks marked as changed, `updated` and
/// `orphans` are the same whichever way a pass goes and at any thread count. By chunks, `depth` and
/// `non_finite` are of all it looked at, which may be more than what changed.
///
/// # Errors
/// As [`propagate`].
pub fn propagate_if_changed_on(
    world: &mut World,
    cache: &mut HierarchyCache,
    jobs: &JobSystem,
) -> Result<Option<HierarchyReport>> {
    pass(world, cache, Some(jobs))
}

/// The pass of both: with `jobs` it may go by chunks.
fn pass(
    world: &mut World,
    cache: &mut HierarchyCache,
    jobs: Option<&JobSystem>,
) -> Result<Option<HierarchyReport>> {
    atlas_profile::zone!("scene.propagate_if_changed");
    let tick = world.tick();
    // A chunk that lost its last entity is empty and is not visited, so a despawn leaves no
    // change mark to find: the count of placed entities covers it.
    let mut count = 0;
    world.for_each_chunk::<(&LocalTransform,)>(|entities, _| count += entities.len())?;
    let timeline = world.timeline();
    // Another world, or a tick set back on the same one (a restore in place, L-scene-12), has
    // changes stamped below the tick of the last pass, where the change marks are not looked
    // at: another timeline, so a full pass.
    if let Some((since, before, _)) = cache.last.clone().filter(|last| last.2 == timeline) {
        match changed(world, cache, jobs, since, (before, count)) {
            Ok(Outcome::Skipped) => return Ok(None),
            Ok(Outcome::Done(report)) => {
                cache.last = Some((tick, count, timeline));
                return Ok(Some(report));
            }
            Ok(Outcome::Rebuild) => {}
            Err(error) => {
                *cache = HierarchyCache::with_limits(cache.limits);
                return Err(error);
            }
        }
    }
    // The first call, or the table cannot be trusted: nothing is kept if the pass fails.
    *cache = HierarchyCache::with_limits(cache.limits);
    if has_every_matrix(world, count)? {
        if let (table, Outcome::Done(report)) = incremental::check(world)? {
            cache.table = table;
            cache.last = Some((tick, count, timeline));
            return Ok(Some(report));
        }
    }
    let report = propagate(world)?;
    cache.table = incremental::rebuild(world)?;
    cache.last = Some((tick, count, timeline));
    Ok(Some(report))
}

/// The pass after the changes since tick `since`, by chunks or down the changed subtrees; `counts`
/// is the number of placed entities at the last pass and now.
fn changed(
    world: &mut World,
    cache: &mut HierarchyCache,
    jobs: Option<&JobSystem>,
    since: u64,
    counts: (usize, usize),
) -> Result<Outcome> {
    if let Some(jobs) = jobs {
        match bulk::look(world, cache.limits, since, counts)? {
            Look::Still => return Ok(Outcome::Skipped),
            Look::Many => return bulk::update(world, &mut cache.table, jobs, since, counts),
            Look::Few => {}
        }
    }
    incremental::update(world, &mut cache.table, since, counts.0, counts.1)
}

/// Whether the `count` placed entities of `world`, if any, all have a world matrix.
fn has_every_matrix(world: &mut World, count: usize) -> Result<bool> {
    let mut with = 0;
    world
        .for_each_chunk::<(&LocalTransform, &WorldMatrix)>(|entities, _| with += entities.len())?;
    Ok(count > 0 && with == count)
}

/// Turns the local matrices in `matrices` into world matrices: `parent * local`, level by level
/// (a counting sort on the level keeps this linear), in place.
fn world_matrices(nodes: &[Node], levels: &[usize], depth: usize, matrices: &mut [Mat4]) {
    let mut starts = vec![0_usize; depth + 2];
    for &level in levels {
        starts[level + 1] += 1;
    }
    for i in 1..starts.len() {
        starts[i] += starts[i - 1];
    }
    let mut by_level = vec![0_usize; nodes.len()];
    let mut next = starts.clone();
    for (slot, &level) in levels.iter().enumerate() {
        by_level[next[level]] = slot;
        next[level] += 1;
    }
    for &slot in &by_level {
        if nodes[slot].fixed {
            continue;
        }
        if let Some(parent) = nodes[slot].parent {
            matrices[slot] = matrices[parent] * matrices[slot];
        }
    }
}

/// The level of every node (a root is 0, a child is its parent's level plus one) and the
/// deepest level, or the cycle error.
fn levels_of(nodes: &[Node]) -> Result<(Vec<usize>, usize)> {
    const UNSEEN: usize = usize::MAX;
    const ACTIVE: usize = usize::MAX - 1;
    let mut levels = vec![UNSEEN; nodes.len()];
    let mut path: Vec<usize> = Vec::new();
    for start in 0..nodes.len() {
        path.clear();
        let mut at = start;
        let base = loop {
            match levels[at] {
                ACTIVE => {
                    let e = nodes[at].entity;
                    return Err(err!(
                        PARENT_CYCLE,
                        entity = format!("{}v{}", e.index(), e.generation())
                    ));
                }
                UNSEEN => {
                    levels[at] = ACTIVE;
                    path.push(at);
                    match nodes[at].parent {
                        Some(p) => at = p,
                        None => break 0,
                    }
                }
                done => break done + 1,
            }
        };
        // `path` runs from the start up to the first known ancestor; fill from the top down.
        for (offset, &slot) in path.iter().rev().enumerate() {
            levels[slot] = base + offset;
        }
    }
    let depth = levels.iter().copied().max().unwrap_or(0);
    Ok((levels, depth))
}
