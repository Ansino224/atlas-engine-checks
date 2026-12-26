//! Which bodies a tick looks at (MV-5, L-runtime-81): those the backend moved or was told to
//! change ([`take_moved`](atlas_physics::PhysicsBackend::take_moved)) and those whose entity, or
//! a parent of it, was written since the last tick. A body at rest whose entity nobody touched is
//! not looked at: what it would write is what its entity holds already.
//!
//! The entities are found through the change ticks of the chunks, as a picture finds what to read
//! (`extract::written_since`). A chunk is marked whole, and the bodies that move mark theirs every
//! tick, so what each row held is kept and only the rows that differ are looked at. Any doubt
//! looks at more, never at less: another timeline, a restore or most of the bodies moving look at
//! every one.

use std::any::TypeId;

use atlas_ecs::{ChunkKey, ChunkView, Entity, World};
use atlas_math::Transform;
use atlas_physics::{BodyId, BodyKind};
use atlas_scene::{CharacterController, Collider, Colliders, LocalTransform, Parent, RigidBody};

use super::Physics;
use crate::extract::{column, written_since};

/// The body entities of a chunk as the last look found them.
struct Rows {
    key: ChunkKey,
    entities: Vec<Entity>,
    /// Their transforms; empty when they were not compared.
    locals: Vec<Transform>,
}

/// What is kept from one look at the world to the next.
#[derive(Default)]
pub(super) struct Rest {
    /// The chunks that may hold a body entity, by key.
    chunks: Vec<Rows>,
    /// [`World::structure`] at the last look.
    structure: u64,
    /// The entities to look at until the bodies are written back; one may be there twice.
    look: Vec<Entity>,
    /// The entities this module wrote since: what their row held before is not what it holds now,
    /// and a game that writes it again must not pass for one that wrote nothing.
    wrote: Vec<Entity>,
    /// Every body is looked at until then.
    all: bool,
    /// Most bodies moved in the last step: looking at every one costs less than finding which.
    many: bool,
    /// The memory of [`Physics::hear`].
    told: Vec<BodyId>,
    /// The bodies looked at (tests set it back to 0).
    #[cfg(test)]
    pub(super) visited: usize,
}

/// The components that make a body, but for its place.
fn body_ids() -> [TypeId; 4] {
    [
        TypeId::of::<RigidBody>(),
        TypeId::of::<Collider>(),
        TypeId::of::<Colliders>(),
        TypeId::of::<CharacterController>(),
    ]
}

/// The components that place an entity.
fn place_ids() -> [TypeId; 2] {
    [TypeId::of::<LocalTransform>(), TypeId::of::<Parent>()]
}

/// Whether the chunk may hold a body entity.
fn holds_bodies(chunk: &ChunkView<'_>) -> bool {
    column::<RigidBody>(chunk).is_some() || column::<CharacterController>(chunk).is_some()
}

impl Rest {
    /// Whether no entity came, left or was placed anew since the world was at `since`.
    pub(super) fn still(&self, world: &World, since: u64) -> bool {
        self.structure == world.structure()
            && !world
                .chunk_views()
                .any(|chunk| written_since(&chunk, &place_ids(), since))
    }

    /// Reads the chunks of body entities written since `since` (all with `None`), adds the
    /// entities whose row is another to those to look at, and gives those that may have lost
    /// what makes them a body.
    fn read(&mut self, world: &World, since: Option<u64>) -> Vec<Entity> {
        let mut left = Vec::new();
        let old = std::mem::take(&mut self.chunks);
        let mut old = old.into_iter().filter(|_| since.is_some()).peekable();
        let since = since.unwrap_or_default();
        // A component turned off takes the body and leaves the row as it was.
        let off = world.disabled_count() > 0;
        let transforms_off = off && world.has_disabled::<LocalTransform>();
        for chunk in world.chunk_views().filter(holds_bodies) {
            let Some(locals) = column::<LocalTransform>(&chunk) else {
                continue;
            };
            let key = chunk.key();
            while let Some(gone) = old.next_if(|o| o.key < key) {
                left.extend(gone.entities);
            }
            let known = old.next_if(|o| o.key == key);
            let bodies = written_since(&chunk, &body_ids(), since);
            if !bodies && !written_since(&chunk, &place_ids(), since) {
                if let Some(rows) = known {
                    self.chunks.push(rows);
                    continue;
                }
            }
            let mut rows = known.unwrap_or_else(|| Rows {
                key,
                entities: Vec::new(),
                locals: Vec::new(),
            });
            let entities = chunk.entities();
            if off && (bodies || transforms_off) {
                left.extend(entities);
            }
            if self.all {
                rows.locals.clear();
            } else {
                // A new parent changes what the row of its child means.
                let parents = written_since(&chunk, &[TypeId::of::<Parent>()], since);
                for (row, (entity, local)) in entities.iter().zip(locals).enumerate() {
                    let same = !parents
                        && rows.entities.get(row) == Some(entity)
                        && rows.locals.get(row) == Some(&local.0);
                    if !same {
                        self.look.push(*entity);
                    }
                }
                rows.locals.clear();
                rows.locals.extend(locals.iter().map(|local| local.0));
            }
            if rows.entities != entities {
                let now = entities.iter().map(Some).chain(std::iter::repeat(None));
                let moved = rows
                    .entities
                    .iter()
                    .zip(now)
                    .filter(|(was, now)| Some(*was) != *now);
                left.extend(moved.map(|(was, _)| *was));
                rows.entities.clear();
                rows.entities.extend_from_slice(entities);
            }
            self.chunks.push(rows);
        }
        left.extend(old.flat_map(|gone| gone.entities));
        left
    }
}

impl Physics {
    /// Finds the entities this tick looks at, and gives, in order, those with a body or refused
    /// one that may not ask for it any more. Called by the sync, before it takes the tick of the
    /// world.
    pub(super) fn look(&mut self, world: &World) -> Vec<Entity> {
        let synced = self.synced.as_ref();
        let since = synced.filter(|(timeline, _)| *timeline == world.timeline());
        let since = since.map(|(_, tick)| *tick);
        self.rest.all |= self.rest.many || since.is_none();
        let mut left = self.rest.read(world, since);
        match since {
            None => {
                left.clear();
                left.extend(self.bodies.keys().chain(self.refused.keys()));
            }
            Some(since) if !self.rest.all => {
                let came_or_left = self.rest.structure != world.structure();
                if self.watch.has_parents() && !self.rest.still(world, since) {
                    let below = self.watch.moved_above(world, since, came_or_left);
                    self.rest.look.extend(below);
                }
            }
            Some(_) => {}
        }
        self.rest.structure = world.structure();
        left.retain(|entity| self.knows(*entity));
        left.sort_unstable();
        left.dedup();
        left
    }

    /// Takes the bodies the backend tells into those to look at.
    pub(super) fn hear(&mut self) {
        let mut told = std::mem::take(&mut self.rest.told);
        self.backend.take_moved(&mut told);
        if self.rest.all {
            // Every one is looked at: finding whose they are would be for nothing.
            self.rest.wrote.clear();
        } else {
            let entities = told.iter().filter_map(|body| self.owners.get(body));
            self.rest.look.extend(entities);
            self.rest.look.append(&mut self.rest.wrote);
        }
        told.clear();
        self.rest.told = told;
    }

    /// The transform of `entity` was written from its body: the next tick looks at it.
    pub(super) fn wrote(&mut self, entity: Entity) {
        self.rest.wrote.push(entity);
    }

    /// The bodies of `kind` to look at, in entity order.
    pub(super) fn looked(&mut self, kind: BodyKind) -> Vec<(Entity, BodyId)> {
        let bodies = &self.bodies;
        let found: Vec<(Entity, BodyId)> = if self.rest.all {
            let all = bodies.iter().filter(|(_, tracked)| tracked.kind == kind);
            all.map(|(entity, tracked)| (*entity, tracked.body))
                .collect()
        } else {
            self.rest.look.sort_unstable();
            self.rest.look.dedup();
            let look = self.rest.look.iter().filter_map(|entity| {
                let tracked = bodies.get(entity)?;
                (tracked.kind == kind).then_some((*entity, tracked.body))
            });
            look.collect()
        };
        #[cfg(test)]
        {
            self.rest.visited += found.len();
        }
        found
    }

    /// The dynamic bodies to write back after a step, in entity order: with those under one that
    /// is looked at, whose frame may change. Keeps for the next tick the kinematic bodies that
    /// are awake, whose target is given again. Call [`written`](Self::written) once it is done.
    pub(super) fn take_moving(&mut self) -> Vec<(Entity, BodyId)> {
        let mut told = std::mem::take(&mut self.rest.told);
        self.backend.take_moved(&mut told);
        self.rest.many = told.len().saturating_mul(2) >= self.bodies.len();
        let mut awake = Vec::new();
        if !(self.rest.all && self.rest.many) {
            let entities = told.iter().filter_map(|body| self.owners.get(body));
            awake.extend(entities);
        }
        told.clear();
        self.rest.told = told;
        if !self.rest.all {
            self.rest.look.extend(&awake);
            let below = self.rest.look.iter();
            let below: Vec<Entity> = below
                .flat_map(|entity| self.watch.below(*entity))
                .copied()
                .collect();
            self.rest.look.extend(below);
        }
        let found = self.looked(BodyKind::Dynamic);
        awake.retain(|entity| {
            let tracked = self.bodies.get(entity);
            tracked.is_some_and(|t| t.kind == BodyKind::Kinematic)
        });
        self.rest.look = awake;
        // Until they are written: a step that fails half way looks at every body again.
        self.rest.all = true;
        found
    }

    /// The bodies of [`take_moving`](Self::take_moving) are written.
    pub(super) fn written(&mut self) {
        self.rest.all = false;
    }
}
