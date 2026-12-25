//! The transform pass by chunks, in parallel, for the ticks in which much of the scene moves.
//!
//! The pass of [`crate::incremental`] finds the changed entities one by one and walks down from
//! each, which is right when few move. When many do, this one goes over the storage instead:
//!
//! 1. The changed chunks are compared with the table of parent links, in parallel; what does not
//!    agree (arrivals, new links) is brought in line by the same code as in the other pass.
//! 2. **Roots.** The world matrix of an entity without a parent is a function of its own row, so
//!    a chunk is one plain loop and chunks do not depend on each other.
//! 3. **Children**, only when something above one or one itself may have changed: level by level
//!    into a list that is kept from one tick to the next, each level split between the threads
//!    and reading only the levels above, then one loop over their chunks that stores the results.
//!
//! Every matrix is the same expression over the same inputs as in the other pass and depends on
//! no other entity of its level, so the bits do not depend on the pass nor on the threads. A
//! chunk is marked as changed only when one of its matrices changed a bit, as there. What may
//! differ is the report: this pass can look at more entities, so `depth` can be deeper and
//! `non_finite` can name refused entities that did not change.

use std::any::TypeId;
use std::sync::atomic::{AtomicBool, Ordering};

use atlas_core::Result;
use atlas_ecs::{ChunkView, Entity, World};
use atlas_jobs::JobSystem;
use atlas_math::Mat4;

use crate::hierarchy::{LocalTransform, Parent, WorldMatrix};
use crate::incremental::{relink, report, same_bits, sync_slots, Outcome, Table, Walked, NONE};

/// Children one job places; a narrower level is done where it is, without waking the threads.
const CHILDREN_PER_JOB: usize = 256; // fixed: some 15 microseconds of work, to be measured

/// From what share of the scene on [`propagate_if_changed_on`](crate::propagate_if_changed_on)
/// goes by chunks instead of walking the changed subtrees. The matrices are the same either way;
/// only the time differs. The defaults come from the bench `hierarchy` (12 threads, 2026-12-22): from a
/// tenth on the pass by chunks is as fast or faster in a tree of 2 048, 16 384 and 262 144; without
/// parents it already is at a hundredth, but with them it also looks at the children that rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BulkLimits {
    /// A scene with fewer placed entities always walks.
    pub min_entities: usize,
    /// The pass goes by chunks when at least one entity in this many sits in a chunk that was
    /// written since the last pass; 0 turns it off.
    pub one_in: usize,
}

impl Default for BulkLimits {
    fn default() -> Self {
        Self {
            min_entities: 2_048,
            one_in: 10,
        }
    }
}

/// What the change marks say before a pass.
pub(crate) enum Look {
    /// Nothing changed.
    Still,
    /// Walk the changed subtrees.
    Few,
    /// Go by chunks.
    Many,
}

/// Looks at the change marks since tick `since`; `counts` is the number of placed entities at the
/// last pass and now. A disabled transform, parent or matrix is left to the walk, which reads
/// them entity by entity.
pub(crate) fn look(
    world: &mut World,
    limits: BulkLimits,
    since: u64,
    counts: (usize, usize),
) -> Result<Look> {
    let (before, count) = counts;
    if count < limits.min_entities {
        return Ok(Look::Few);
    }
    let (mut moved, mut linked) = (0_usize, 0_usize);
    world.for_each_chunk_changed::<(&LocalTransform,), LocalTransform>(since, |entities, _| {
        moved += entities.len();
    })?;
    world.for_each_chunk_changed::<(&LocalTransform,), Parent>(since, |entities, _| {
        linked += entities.len();
    })?;
    let marked = moved.max(linked);
    if marked == 0 {
        return Ok(if count == before {
            Look::Still
        } else {
            Look::Few
        });
    }
    let many = marked.saturating_mul(limits.one_in) >= count
        && !world.has_disabled::<LocalTransform>()
        && !world.has_disabled::<Parent>()
        && !world.has_disabled::<WorldMatrix>();
    Ok(if many { Look::Many } else { Look::Few })
}

/// An entity with a parent, in the order of the levels.
#[derive(Clone, Copy, Debug)]
struct Child {
    entity: Entity,
    parent: Entity,
    /// The place of the parent in the order; [`NONE`] when it is a root, whose matrix is read
    /// from the world.
    above: u32,
}

/// The world matrix a child gets, and whether its local transform was refused.
#[derive(Clone, Copy, Debug)]
struct Placed {
    matrix: Mat4,
    refused: bool,
}

/// The children of the scene by level, kept while no parent link changes, and room for their
/// matrices. A scene that never goes by chunks, or has no children, holds nothing here.
#[derive(Clone, Debug, Default)]
pub(crate) struct Order {
    /// Whether it follows the links of the table (the table clears it).
    pub(crate) fresh: bool,
    children: Vec<Child>,
    /// Where each level starts in `children`, and the end of the last.
    starts: Vec<usize>,
    /// The place in `children` of the entity in each slot, or [`NONE`].
    places: Vec<u32>,
    placed: Vec<Placed>,
}

impl Order {
    /// The result for `entity` when it is a child.
    fn placed_of(&self, entity: Entity) -> Option<&Placed> {
        let place = *self.places.get(entity.index() as usize)?;
        self.placed.get(place as usize)
    }

    /// Lists the children of the root or child in slot `i` of `table`, itself at place `above`.
    fn add_children(&mut self, table: &Table, i: usize, above: u32) {
        let Some(parent) = table.nodes[i].placed else {
            return;
        };
        let mut c = table.nodes[i].first;
        while c != NONE {
            let node = &table.nodes[c as usize];
            if let (Some(entity), true) = (node.placed, node.link == Some(parent)) {
                self.places[c as usize] = u32::try_from(self.children.len()).unwrap_or(NONE);
                self.children.push(Child {
                    entity,
                    parent,
                    above,
                });
            }
            c = node.next;
        }
    }

    /// Lists the children of `table` again, level by level. `false` when some are not reached
    /// from a root, that is when the links close a cycle.
    fn follow(&mut self, table: &Table) -> bool {
        self.children.clear();
        self.starts.clear();
        self.places.clear();
        self.places.resize(table.nodes.len(), NONE);
        self.starts.push(0);
        let mut linked = 0;
        for i in 0..table.nodes.len() {
            if table.resolved(i).is_some() {
                linked += 1;
            } else {
                self.add_children(table, i, NONE);
            }
        }
        let mut from = 0;
        while from < self.children.len() {
            let to = self.children.len();
            self.starts.push(to);
            for k in from..to {
                let slot = self.children[k].entity.index() as usize;
                self.add_children(table, slot, u32::try_from(k).unwrap_or(NONE));
            }
            from = to;
        }
        self.fresh = self.children.len() == linked;
        self.fresh
    }

    /// Computes the matrix of every child, parents first; the roots are done. `false` when the
    /// world does not have what the order says.
    fn place(&mut self, world: &World, jobs: &JobSystem) -> bool {
        let nothing = Placed {
            matrix: Mat4::IDENTITY,
            refused: true,
        };
        self.placed.resize(self.children.len(), nothing);
        let lost = AtomicBool::new(false);
        for level in self.starts.windows(2) {
            let (from, to) = (level[0], level[1]);
            let (above, rest) = self.placed.split_at_mut(from);
            let place = |child: &Child| {
                place_child(world, above, child).unwrap_or_else(|| {
                    lost.store(true, Ordering::Relaxed);
                    nothing
                })
            };
            let (children, results) = (&self.children[from..to], &mut rest[..to - from]);
            if children.len() <= CHILDREN_PER_JOB {
                for (result, child) in results.iter_mut().zip(children) {
                    *result = place(child);
                }
            } else {
                jobs.parallel_map_into(children, results, CHILDREN_PER_JOB, |_, child| {
                    place(child)
                });
            }
        }
        !lost.load(Ordering::Relaxed)
    }

    /// Where the kept lists are and what they hold, to see that a warm pass allocates none.
    #[cfg(test)]
    pub(crate) fn room(&self) -> [usize; 5] {
        [
            self.placed.as_ptr() as usize,
            self.placed.capacity(),
            self.children.capacity(),
            self.places.capacity(),
            self.starts.capacity(),
        ]
    }
}

/// The matrix of `child`, whose parent is done: in `above`, or in the world when it is a root.
fn place_child(world: &World, above: &[Placed], child: &Child) -> Option<Placed> {
    let parent = if child.above == NONE {
        world.get::<WorldMatrix>(child.parent)?.0
    } else {
        above.get(child.above as usize)?.matrix
    };
    let local = world.get::<LocalTransform>(child.entity)?;
    if local.is_finite() {
        return Some(Placed {
            matrix: parent * local.0.matrix(),
            refused: false,
        });
    }
    let kept = world.get::<WorldMatrix>(child.entity).map(|m| m.0);
    Some(Placed {
        matrix: kept.unwrap_or_else(|| parent * Mat4::IDENTITY),
        refused: true,
    })
}

/// What the look at the changed chunks found.
struct Seen {
    /// The entities that are new to their slot or have another parent link than the table.
    strangers: Vec<Entity>,
    /// The placed entities without a world matrix.
    bare: Vec<Entity>,
    /// Whether a changed chunk holds entities with a parent.
    linked: bool,
}

/// The tick at which the column of `T` in the chunk was last written, when it has one.
fn written<T: 'static>(chunk: &ChunkView<'_>) -> Option<u64> {
    let column = chunk.type_ids().binary_search(&TypeId::of::<T>()).ok()?;
    chunk.change_ticks().get(column).copied()
}

/// Compares the chunks changed since tick `since` with the table.
fn scan(world: &World, table: &Table, jobs: &JobSystem, since: u64) -> Seen {
    let placed = |chunk: &ChunkView<'_>| written::<LocalTransform>(chunk).is_some();
    let chunks: Vec<ChunkView<'_>> = world.chunk_views().filter(placed).collect();
    let is_new = |tick: Option<u64>| tick.is_some_and(|t| t >= since);
    let changed = |chunk: &ChunkView<'_>| {
        is_new(written::<LocalTransform>(chunk)) || is_new(written::<Parent>(chunk))
    };
    let strangers = jobs.parallel_map(&chunks, 1, |_, chunk| {
        if changed(chunk) {
            strangers_in(chunk, table)
        } else {
            Vec::new()
        }
    });
    let bare = chunks
        .iter()
        .filter(|c| written::<WorldMatrix>(c).is_none());
    Seen {
        strangers: strangers.into_iter().flatten().collect(),
        bare: bare.flat_map(ChunkView::entities).copied().collect(),
        linked: chunks
            .iter()
            .any(|c| written::<Parent>(c).is_some() && changed(c)),
    }
}

/// The entities of the chunk the table does not know as they are.
fn strangers_in(chunk: &ChunkView<'_>, table: &Table) -> Vec<Entity> {
    let parents = chunk
        .column(TypeId::of::<Parent>())
        .and_then(|column| column.downcast_ref::<Vec<Parent>>());
    let rows = chunk.entities().iter().enumerate();
    rows.filter(|(row, entity)| {
        let link = parents.and_then(|p| p.get(*row)).map(|p| p.0);
        let node = table.nodes.get(entity.index() as usize);
        let known = node.is_some_and(|n| n.placed == Some(**entity) && n.link == link);
        !known
    })
    .map(|(_, entity)| *entity)
    .collect()
}

/// What the loop over one chunk did.
#[derive(Default)]
struct Part {
    updated: usize,
    non_finite: Vec<Entity>,
    /// Whether a matrix changed that others are placed from.
    leads: bool,
}

/// Adds up the parts; whether any of them leads.
fn gather(parts: Vec<Part>, walked: &mut Walked) -> bool {
    let mut leads = false;
    for part in parts {
        walked.updated += part.updated;
        walked.non_finite.extend(part.non_finite);
        leads |= part.leads;
    }
    leads
}

/// Places the entities of a chunk without parents, reading little but the chunk. The table agrees
/// with the chunk, so when its first entity has a link all of them do: those are children, placed
/// after the roots, or orphans, placed one by one.
fn place_roots(
    table: &Table,
    entities: &[Entity],
    locals: &[LocalTransform],
    worlds: &mut [WorldMatrix],
) -> (bool, Part) {
    let slot = |entity: &Entity| entity.index() as usize;
    let linked = entities
        .first()
        .is_some_and(|e| table.nodes[slot(e)].link.is_some());
    if linked {
        return (false, Part::default());
    }
    let has_children = !table.order.children.is_empty();
    let mut part = Part::default();
    for ((entity, local), world) in entities.iter().zip(locals).zip(worlds) {
        if !local.is_finite() {
            part.non_finite.push(*entity);
            continue;
        }
        let new = local.0.matrix();
        if !same_bits(world.0, new) {
            world.0 = new;
            part.updated += 1;
            part.leads |= has_children && table.nodes[slot(entity)].first != NONE;
        }
    }
    (part.updated > 0, part)
}

/// Stores the matrices of the children in a chunk.
fn store_children(order: &Order, entities: &[Entity], worlds: &mut [WorldMatrix]) -> (bool, Part) {
    let mut part = Part::default();
    for (entity, world) in entities.iter().zip(worlds) {
        let Some(placed) = order.placed_of(*entity) else {
            continue;
        };
        if placed.refused {
            part.non_finite.push(*entity);
        }
        if !same_bits(world.0, placed.matrix) {
            world.0 = placed.matrix;
            part.updated += 1;
        }
    }
    (part.updated > 0, part)
}

/// Places one root by itself: one without a world matrix yet, or an orphan. `None` when the world
/// does not have it.
fn place_root(world: &mut World, entity: Entity, walked: &mut Walked) -> Option<()> {
    let local = world.get::<LocalTransform>(entity)?;
    let finite = local.is_finite();
    let new = if finite {
        local.0.matrix()
    } else {
        walked.non_finite.push(entity);
        Mat4::IDENTITY
    };
    match world.get::<WorldMatrix>(entity) {
        Some(old) if !finite || same_bits(old.0, new) => return Some(()),
        Some(_) => world.get_mut::<WorldMatrix>(entity)?.0 = new,
        None => {
            world.insert(entity, WorldMatrix(new));
        }
    }
    walked.updated += 1;
    Some(())
}

/// Updates the table and the world matrices after the changes made since tick `since`, by chunks.
/// `counts` is the number of placed entities at the last pass and now. No component of the
/// hierarchy is disabled ([`look`]).
pub(crate) fn update(
    world: &mut World,
    table: &mut Table,
    jobs: &JobSystem,
    since: u64,
    counts: (usize, usize),
) -> Result<Outcome> {
    atlas_profile::zone!("scene.propagate_chunks");
    let seen = scan(world, table, jobs, since);
    let mut changed: Vec<usize> = Vec::new();
    if !sync_slots(world, table, &seen.strangers, counts, &mut changed)? {
        return Ok(Outcome::Rebuild);
    }
    relink(world, table, &seen.strangers);
    let mut near: Vec<usize> = seen.strangers.iter().map(|e| e.index() as usize).collect();
    for &i in &changed {
        table.children_of(i, &mut near);
    }
    for &i in &near {
        table.refresh_orphan(i);
    }
    if !table.order.fresh {
        let mut order = std::mem::take(&mut table.order);
        let whole = order.follow(table);
        table.order = order;
        if !whole {
            return Ok(Outcome::Rebuild);
        }
    }

    let mut walked = Walked::default();
    let known = &*table;
    let parts = world
        .par_update_chunks_changed::<(&LocalTransform, &mut WorldMatrix), LocalTransform, _>(
            jobs,
            since,
            |entities, (locals, worlds)| place_roots(known, entities, locals, worlds),
        )?;
    let leads = gather(parts, &mut walked);
    // The roots the loop did not reach: those without a matrix, and orphans, which may have lost
    // their parent while their own chunk stayed as it was.
    let is_root = |e: &&Entity| table.resolved(e.index() as usize).is_none();
    let bare_roots = seen.bare.iter().filter(is_root);
    for &entity in bare_roots.chain(&table.orphans) {
        if place_root(world, entity, &mut walked).is_none() {
            return Ok(Outcome::Rebuild);
        }
    }
    let below = leads || seen.linked || !near.is_empty() || !seen.bare.is_empty();
    if below
        && !table.order.children.is_empty()
        && !place_children(world, table, jobs, &seen.bare, &mut walked)?
    {
        return Ok(Outcome::Rebuild);
    }
    Ok(Outcome::Done(report(table, walked)))
}

/// Computes and stores the matrices of every child; `bare` are the entities without one. `false`
/// when the world and the table disagree.
fn place_children(
    world: &mut World,
    table: &mut Table,
    jobs: &JobSystem,
    bare: &[Entity],
    walked: &mut Walked,
) -> Result<bool> {
    let order = &mut table.order;
    if !order.place(world, jobs) {
        return Ok(false);
    }
    walked.depth = order.starts.len() - 1;
    let order = &*order;
    // Tick 0: every chunk with parents, since a parent moves its children wherever they are.
    let parts = world.par_update_chunks_changed::<(&Parent, &mut WorldMatrix), Parent, _>(
        jobs,
        0,
        |entities, (_, worlds)| store_children(order, entities, worlds),
    )?;
    gather(parts, walked);
    for &entity in bare {
        if let Some(placed) = order.placed_of(entity) {
            if placed.refused {
                walked.non_finite.push(entity);
            }
            world.insert(entity, WorldMatrix(placed.matrix));
            walked.updated += 1;
        }
    }
    Ok(true)
}
