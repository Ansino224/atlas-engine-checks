//! Recomputing only the changed subtrees of the transform hierarchy.
//!
//! The full pass ([`crate::propagate`]) is a pure function of the tree. This module keeps, between
//! calls, a table with the parent link of every placed entity and the lists of children (indexed by
//! the slot of the parent), and uses the change marks of the world to find the entities that may
//! have changed. From those it walks down the child lists, recomputing `parent_world * local`
//! and stopping at an entity whose new matrix equals, bit for bit, the stored one: a descendant of
//! it cannot differ. The values written are therefore exactly those of the full pass, whatever the
//! order of the entities, the storage layout or the number of threads; only the amount of work
//! changes. Anything this module cannot prove (a cycle, an inconsistent count, a missing matrix)
//! is answered by the full pass, which also reports the cycle error. When much of a scene moves,
//! [`crate::bulk`] goes over its chunks in parallel instead, with the same table and results.
// fixed-constants: sentinel values of the algorithm, not settings

use std::collections::BTreeSet;

use atlas_core::Result;
use atlas_ecs::{Entity, World};
use atlas_math::Mat4;

use crate::bulk::Order;
use crate::hierarchy::{HierarchyReport, LocalTransform, Parent, WorldMatrix};
use crate::links::Links;

/// Marks the end of a child list.
pub(crate) const NONE: u32 = u32::MAX;

/// What is known about one entity slot: who is placed there, the parent link it has, and its place
/// in the (doubly linked) list of children of the slot its link points at. `first` is the head of
/// the list of the entities whose link points at this slot.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Node {
    pub(crate) placed: Option<Entity>,
    pub(crate) link: Option<Entity>,
    pub(crate) first: u32,
    pub(crate) next: u32,
    prev: u32,
}

impl Default for Node {
    fn default() -> Self {
        Self {
            placed: None,
            link: None,
            first: NONE,
            next: NONE,
            prev: NONE,
        }
    }
}

/// The table kept between calls of `propagate_if_changed`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Table {
    pub(crate) nodes: Vec<Node>,
    /// Placed entities whose parent link does not resolve, sorted (the order of the report).
    pub(crate) orphans: BTreeSet<Entity>,
    /// The children by level, for the pass by chunks; not fresh after any change of a link.
    pub(crate) order: Order,
}

/// What an incremental update decided.
pub(crate) enum Outcome {
    /// Nothing changed.
    Skipped,
    /// The matrices were updated.
    Done(HierarchyReport),
    /// The table could not be trusted; the caller runs the full pass and rebuilds it.
    Rebuild,
}

impl Table {
    fn ensure(&mut self, index: usize) {
        if self.nodes.len() <= index {
            self.nodes.resize(index + 1, Node::default());
        }
    }

    /// The parent entity of slot `i` when its link names a placed entity of that generation.
    pub(crate) fn resolved(&self, i: usize) -> Option<Entity> {
        let link = self.nodes[i].link?;
        let target = self.nodes.get(link.index() as usize)?;
        (target.placed == Some(link)).then_some(link)
    }

    fn attach(&mut self, child: u32, parent: u32) {
        self.order.fresh = false;
        self.ensure(parent as usize);
        let head = self.nodes[parent as usize].first;
        self.nodes[child as usize].next = head;
        self.nodes[child as usize].prev = NONE;
        if head != NONE {
            self.nodes[head as usize].prev = child;
        }
        self.nodes[parent as usize].first = child;
    }

    fn detach(&mut self, child: u32, parent: u32) {
        self.order.fresh = false;
        let Node { next, prev, .. } = self.nodes[child as usize];
        if prev == NONE {
            self.nodes[parent as usize].first = next;
        } else {
            self.nodes[prev as usize].next = next;
        }
        if next != NONE {
            self.nodes[next as usize].prev = prev;
        }
        self.nodes[child as usize].next = NONE;
        self.nodes[child as usize].prev = NONE;
    }

    /// Brings the orphan set in line with the link of slot `i`.
    pub(crate) fn refresh_orphan(&mut self, i: usize) {
        let Some(entity) = self.nodes[i].placed else {
            return;
        };
        if self.nodes[i].link.is_some() && self.resolved(i).is_none() {
            self.orphans.insert(entity);
        } else {
            self.orphans.remove(&entity);
        }
    }

    /// Takes the entity out of slot `i` (it was despawned, lost its transform, or its slot was
    /// reused). The children keep their place in the list: they point at the slot, not at it.
    fn depart(&mut self, i: usize, changed: &mut Vec<usize>) {
        let Some(old) = self.nodes[i].placed else {
            return;
        };
        if let Some(link) = self.nodes[i].link.take() {
            self.detach(u32_of(i), link.index());
        }
        self.orphans.remove(&old);
        self.occupy(i, None);
        changed.push(i);
    }

    /// Puts `entity` in slot `i`, or nobody. Links that point at the slot may resolve now, or no
    /// longer.
    fn occupy(&mut self, i: usize, entity: Option<Entity>) {
        self.nodes[i].placed = entity;
        self.order.fresh &= self.nodes[i].first == NONE;
    }

    /// The number of ancestors of slot `i`, or `None` if the walk does not end (a cycle).
    fn level(&self, i: usize) -> Option<usize> {
        let (mut at, mut steps) = (i, 0);
        while let Some(parent) = self.resolved(at) {
            steps += 1;
            if steps > self.nodes.len() {
                return None;
            }
            at = parent.index() as usize;
        }
        Some(steps)
    }

    /// How many of the slots `placed` a walk down the links from the roots among them reaches: all,
    /// unless some are on a cycle or under one.
    fn reached(&self, placed: &[usize]) -> usize {
        let roots = placed.iter().filter(|&&i| self.resolved(i).is_none());
        let mut slots: Vec<usize> = roots.copied().collect();
        let mut below = Vec::new();
        let mut at = 0;
        while let Some(&parent) = slots.get(at) {
            self.children_of(parent, &mut below);
            let here = self.nodes[parent].placed;
            slots.extend(below.drain(..).filter(|&c| self.nodes[c].link == here));
            at += 1;
        }
        at
    }

    /// Pushes the slots of the entities whose link points at slot `i`.
    pub(crate) fn children_of(&self, i: usize, out: &mut Vec<usize>) {
        let mut c = self.nodes[i].first;
        while c != NONE {
            out.push(c as usize);
            c = self.nodes[c as usize].next;
        }
    }
}

fn u32_of(i: usize) -> u32 {
    u32::try_from(i).unwrap_or(NONE)
}

/// Whether two matrices are the same bit for bit (`==` would equate `0.0` and `-0.0`).
pub(crate) fn same_bits(a: Mat4, b: Mat4) -> bool {
    a.to_cols_array()
        .iter()
        .zip(b.to_cols_array())
        .all(|(x, y)| x.to_bits() == y.to_bits())
}

/// Builds the table from the current state of the world (after a full pass).
pub(crate) fn rebuild(world: &mut World) -> Result<Table> {
    let mut table = Table::default();
    world.for_each::<(&LocalTransform,)>(|entity, _| {
        let i = entity.index() as usize;
        table.ensure(i);
        table.nodes[i].placed = Some(entity);
    })?;
    let mut links: Vec<(Entity, Entity)> = Vec::new();
    world.for_each::<(&LocalTransform, &Parent)>(|entity, (_, parent)| {
        links.push((entity, parent.0));
    })?;
    for &(child, parent) in &links {
        table.ensure(parent.index() as usize);
        table.nodes[child.index() as usize].link = Some(parent);
        table.attach(child.index(), parent.index());
    }
    for &(child, _) in &links {
        table.refresh_orphan(child.index() as usize);
    }
    Ok(table)
}

/// The report of the orphans kept in the table and of the refused entities looked at.
pub(crate) fn report(table: &Table, walked: Walked) -> HierarchyReport {
    let mut non_finite = walked.non_finite;
    non_finite.sort_unstable();
    non_finite.dedup();
    HierarchyReport {
        updated: walked.updated,
        depth: walked.depth,
        orphans: table.orphans.iter().copied().collect(),
        non_finite,
    }
}

/// What a walk did: the matrices written, the deepest level looked at, and the entities whose
/// local transform was refused.
#[derive(Default)]
pub(crate) struct Walked {
    pub(crate) updated: usize,
    pub(crate) depth: usize,
    pub(crate) non_finite: Vec<Entity>,
}

/// Updates the table and the world matrices after the changes made since tick `since`.
/// `before` and `count` are the numbers of placed entities at the last pass and now.
pub(crate) fn update(
    world: &mut World,
    table: &mut Table,
    since: u64,
    before: usize,
    count: usize,
) -> Result<Outcome> {
    let mut touched: Vec<Entity> = Vec::new();
    world.for_each_chunk_changed::<(&LocalTransform,), LocalTransform>(since, |entities, _| {
        touched.extend_from_slice(entities);
    })?;
    // Not asking for the `Parent` also gives those whose parent was turned off.
    world.for_each_chunk_changed::<(&LocalTransform,), Parent>(since, |entities, _| {
        touched.extend_from_slice(entities);
    })?;
    if touched.is_empty() && count == before {
        return Ok(Outcome::Skipped);
    }
    touched.sort_unstable();
    touched.dedup();

    // Which slots changed occupant (arrivals and departures): their children must be re-resolved.
    let mut changed: Vec<usize> = Vec::new();
    if !sync_slots(world, table, &touched, (before, count), &mut changed)? {
        return Ok(Outcome::Rebuild);
    }
    let relinked = relink(world, table, &touched);
    let mut seeds: Vec<usize> = touched.iter().map(|e| e.index() as usize).collect();
    for &i in &changed {
        table.children_of(i, &mut seeds);
    }
    for &i in &seeds {
        table.refresh_orphan(i);
    }
    // A mark is a chunk's, so most of the seeds did not change: one whose matrix is already the
    // product it should be needs no walk. One with another parent is kept, since only a new link
    // can close a cycle.
    seeds.retain(|&i| relinked.contains(&i) || is_stale(world, table, i));
    Ok(recompute(world, table, &seeds))
}

/// The first pass over a world whose placed entities all have a world matrix (a cooked scene):
/// builds the table and recomputes only the matrices that are not the product they should be.
/// [`Outcome::Rebuild`] for a cycle of parents, which the full pass reports.
pub(crate) fn check(world: &mut World) -> Result<(Table, Outcome)> {
    let table = rebuild(world)?;
    let placed: Vec<usize> = (0..table.nodes.len())
        .filter(|&i| table.nodes[i].placed.is_some())
        .collect();
    if table.reached(&placed) != placed.len() {
        return Ok((table, Outcome::Rebuild));
    }
    let stale: Vec<usize> = placed
        .into_iter()
        .filter(|&i| is_stale(world, &table, i))
        .collect();
    let outcome = recompute(world, &table, &stale);
    Ok((table, outcome))
}

/// Whether the stored world matrix of slot `i` is not, bit for bit, the product of its parent's and
/// its local transform, or the local transform is one the pass refuses.
fn is_stale(world: &World, table: &Table, i: usize) -> bool {
    let matrix = |entity| world.get::<WorldMatrix>(entity).map(|m| m.0);
    let fits = || {
        let entity = table.nodes[i].placed?;
        let local = world.get::<LocalTransform>(entity)?;
        let local = local.is_finite().then(|| local.0.matrix())?;
        let new = match table.resolved(i) {
            Some(parent) => matrix(parent)? * local,
            None => local,
        };
        Some(same_bits(matrix(entity)?, new))
    };
    fits() != Some(true)
}

/// Recomputes the matrices of the slots `seeds` and of everything below those that change.
fn recompute(world: &mut World, table: &Table, seeds: &[usize]) -> Outcome {
    // Parents first: a seed below another seed is then computed from a final parent.
    let mut ordered: Vec<(usize, usize)> = Vec::with_capacity(seeds.len());
    for &i in seeds {
        let Some(level) = table.level(i) else {
            return Outcome::Rebuild;
        };
        ordered.push((level, i));
    }
    ordered.sort_unstable();
    ordered.dedup();
    match walk(world, table, &ordered) {
        Some(walked) => Outcome::Done(report(table, walked)),
        None => Outcome::Rebuild,
    }
}

/// Brings the occupants of the slots in line with the world: the touched entities that are new to
/// their slot arrive (the occupant they replace leaves), and the departures that left nothing to
/// find (a despawn, a removed transform) are found by comparing the count of placed entities with
/// the count of arrivals, then looking at who is still placed. `counts` is (before, now).
/// Returns `false` if the books do not balance (the caller rebuilds).
pub(crate) fn sync_slots(
    world: &mut World,
    table: &mut Table,
    touched: &[Entity],
    counts: (usize, usize),
    changed: &mut Vec<usize>,
) -> Result<bool> {
    let (before, count) = counts;
    let (mut arrived, mut gone) = (0_usize, 0_usize);
    for &entity in touched {
        let i = entity.index() as usize;
        table.ensure(i);
        match table.nodes[i].placed {
            Some(known) if known == entity => {}
            Some(_) => {
                table.depart(i, changed);
                gone += 1;
                arrived += 1;
            }
            None => arrived += 1,
        }
    }
    for &entity in touched {
        let i = entity.index() as usize;
        if table.nodes[i].placed != Some(entity) {
            table.occupy(i, Some(entity));
            changed.push(i);
        }
    }
    let Some(missing) = (before + arrived).checked_sub(count) else {
        return Ok(false);
    };
    if missing > gone {
        let mut present = vec![false; table.nodes.len()];
        world.for_each_chunk::<(&LocalTransform,)>(|entities, _| {
            for entity in entities {
                if let Some(slot) = present.get_mut(entity.index() as usize) {
                    *slot = true;
                }
            }
        })?;
        for (i, &here) in present.iter().enumerate() {
            if table.nodes[i].placed.is_some() && !here {
                table.depart(i, changed);
                gone += 1;
            }
        }
    }
    Ok(missing == gone)
}

/// Links: what the touched entities say now against what the table knew. Gives the slots whose link
/// is another one. A parent that is turned off is none.
pub(crate) fn relink(world: &World, table: &mut Table, touched: &[Entity]) -> BTreeSet<usize> {
    let mut relinked = BTreeSet::new();
    let links = Links::new(world);
    for &entity in touched {
        let i = entity.index() as usize;
        let now = links.parent(entity);
        if now != table.nodes[i].link {
            relinked.insert(i);
            if let Some(old) = table.nodes[i].link {
                table.detach(entity.index(), old.index());
            }
            table.nodes[i].link = now;
            if let Some(new) = now {
                table.attach(entity.index(), new.index());
            }
        }
    }
    relinked
}

/// Recomputes the seeds (`(level, slot)`, parents first) and walks down from each one that
/// changed. A refused (non-finite) local transform keeps the stored matrix, as in the full
/// pass. Returns what the walk did, or `None` if the table and the world disagree (the caller
/// rebuilds).
fn walk(world: &mut World, table: &Table, ordered: &[(usize, usize)]) -> Option<Walked> {
    let mut walked = Walked::default();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for &(level, i) in ordered {
        stack.push((i, level));
        while let Some((i, level)) = stack.pop() {
            let entity = table.nodes[i].placed?;
            let local = world.get::<LocalTransform>(entity)?;
            walked.depth = walked.depth.max(level);
            let local = if local.is_finite() {
                local.0.matrix()
            } else {
                walked.non_finite.push(entity);
                if world.contains::<WorldMatrix>(entity) {
                    continue;
                }
                Mat4::IDENTITY
            };
            let new = match table.resolved(i) {
                Some(parent) => world.get::<WorldMatrix>(parent)?.0 * local,
                None => local,
            };
            if world
                .get::<WorldMatrix>(entity)
                .is_some_and(|w| same_bits(w.0, new))
            {
                continue;
            }
            match world.get_mut::<WorldMatrix>(entity) {
                Some(w) => w.0 = new,
                None => {
                    world.insert(entity, WorldMatrix(new));
                }
            }
            walked.updated += 1;
            let mut c = table.nodes[i].first;
            while c != NONE {
                if table.nodes[c as usize].link == Some(entity) {
                    stack.push((c as usize, level + 1));
                }
                c = table.nodes[c as usize].next;
            }
        }
    }
    Some(walked)
}
