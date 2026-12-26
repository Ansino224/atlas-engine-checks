//! What a moved or scaled entity changes in the physics world (L-runtime-19): which bodies take
//! their place or their size from which transforms, found through the change ticks of the chunks,
//! so a tick in which nothing was moved or scaled reads no body.

use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_math::{Quat, Real, Transform, Vec3};
use atlas_physics::{BodyKind, BodyState, TeleportVelocity};
use atlas_scene::{Links, LocalTransform, Parent, RigidBody};

use super::Physics;
use crate::physics_desc::loss_of;
use crate::physics_frame::{parents, world_pose};
use crate::physics_scale::{scales, uneven_parent, Loss};

/// The relative distance under which a static body is where its entity is: the rounding of a
/// place written and read back through its parents.
const ROUNDING: Real = 32.0 * Real::EPSILON; // fixed: a few operations on each coordinate

/// A parent of body entities.
#[derive(Debug, Default)]
struct Above {
    /// Its local transform when it was last looked at.
    last: Option<Transform>,
    /// The entity its place depended on then.
    up: Option<Entity>,
    /// The body entities under it, at any depth.
    bodies: BTreeSet<Entity>,
}

/// The transforms the bodies of a run were placed and sized with.
#[derive(Debug, Default)]
pub(super) struct Watch {
    /// The scales of each body entity with one that is not 1: its own, then its parents'.
    scaled: BTreeMap<Entity, Vec<Vec3>>,
    /// The parents of each body entity under one.
    chains: BTreeMap<Entity, Vec<Entity>>,
    above: BTreeMap<Entity, Above>,
    /// The body entities whose scales changed since the last sync.
    rescaled: BTreeSet<Entity>,
    /// The bodies made with a collider that follows its scale only in part, since the last
    /// [`Physics::take_losses`].
    losses: Vec<(Entity, Loss)>,
    /// The body entities already named for it.
    named: BTreeSet<Entity>,
    /// The refusals of the last sync after the first one, which the sync returns.
    pub(super) refusals: Vec<(Entity, AtlasError)>,
}

/// The local transform of `entity`, unless it is turned off.
fn local(world: &World, entity: Entity) -> Option<Transform> {
    Links::new(world).transform(entity).map(|l| l.0)
}

impl Watch {
    /// Forgets `entity`, which has no body any more.
    pub(super) fn forget(&mut self, entity: Entity) {
        self.scaled.remove(&entity);
        self.unlink(entity);
        self.named.remove(&entity);
    }

    fn unlink(&mut self, entity: Entity) {
        for parent in self.chains.remove(&entity).unwrap_or_default() {
            if let Some(above) = self.above.get_mut(&parent) {
                above.bodies.remove(&entity);
                if above.bodies.is_empty() {
                    self.above.remove(&parent);
                }
            }
        }
    }

    /// Whether any body entity is under a parent.
    pub(super) fn has_parents(&self) -> bool {
        !self.above.is_empty()
    }

    /// The body entities under `entity`, at any depth.
    pub(super) fn below(&self, entity: Entity) -> impl Iterator<Item = &Entity> {
        let above = self.above.get(&entity);
        above.into_iter().flat_map(|above| &above.bodies)
    }

    /// The body entities under a parent that may have been written since `since`, or that is
    /// gone or without a transform when an entity `came_or_left`.
    pub(super) fn moved_above<'a>(
        &'a self,
        world: &'a World,
        since: u64,
        came_or_left: bool,
    ) -> impl Iterator<Item = Entity> + 'a {
        let written = move |parent: Entity| {
            let place = world.changed_tick_id(parent, TypeId::of::<LocalTransform>());
            let up = world.changed_tick_id(parent, TypeId::of::<Parent>());
            place.map_or(came_or_left, |tick| tick >= since) || up.is_some_and(|t| t >= since)
        };
        let above = self
            .above
            .iter()
            .filter(move |(parent, _)| written(**parent));
        above.flat_map(|(_, above)| above.bodies.iter().copied())
    }

    /// Takes the scales and the parents `entity` has now; whether its scales are others.
    fn track(&mut self, world: &World, entity: Entity) -> bool {
        let own = local(world, entity).map_or(Vec3::ONE, |t| t.scale);
        let now = scales(world, entity, own);
        let changed = self.scaled.get(&entity) != now.as_ref();
        match now {
            Some(now) => {
                self.scaled.insert(entity, now);
            }
            None => {
                self.scaled.remove(&entity);
            }
        }
        let chain = parents(world, entity);
        if self.chains.get(&entity).map_or(&[][..], Vec::as_slice) != chain {
            self.unlink(entity);
            for parent in &chain {
                let above = self.above.entry(*parent).or_insert_with(|| Above {
                    last: local(world, *parent),
                    up: Links::new(world).parent(*parent),
                    bodies: BTreeSet::new(),
                });
                above.bodies.insert(entity);
            }
            self.chains.insert(entity, chain);
        }
        changed
    }

    /// Takes the scales and the parents of `entity`, whose body was just made or refused, and
    /// what its colliders lost under them.
    pub(super) fn made(&mut self, world: &World, entity: Entity, loses: bool) {
        self.track(world, entity);
        if loses && self.scaled.contains_key(&entity) && !self.named.contains(&entity) {
            if let Some(loss) = loss_of(world, entity) {
                self.named.insert(entity);
                self.losses.push((entity, loss));
            }
        }
    }

    /// The body entities of `physics` to look at again: those whose transform, or one of whose
    /// parents, was written since `since` (all of them with `None`).
    fn written(
        &mut self,
        world: &mut World,
        physics: &Physics,
        since: Option<u64>,
    ) -> Result<BTreeSet<Entity>> {
        let mut out = BTreeSet::new();
        let Some(since) = since else {
            *self = Self {
                losses: std::mem::take(&mut self.losses),
                refusals: std::mem::take(&mut self.refusals),
                named: std::mem::take(&mut self.named),
                ..Self::default()
            };
            out.extend(physics.bodies.keys().chain(physics.refused.keys()));
            return Ok(out);
        };
        // A body's own transform: a moving body's is written every tick by the step itself, which
        // changes no scale, so only the kind and the scale are read of it.
        let scaled = &self.scaled;
        world.for_each_chunk_changed::<(&RigidBody, &LocalTransform), LocalTransform>(
            since,
            |entities, (bodies, locals)| {
                for (entity, (body, local)) in entities.iter().zip(bodies.iter().zip(locals)) {
                    if local.0.scale != Vec3::ONE
                        || body.kind == "static"
                        || (!scaled.is_empty() && scaled.contains_key(entity))
                    {
                        out.insert(*entity);
                    }
                }
            },
        )?;
        // An entity given another parent, or its parent turned on or off (asking for the `Parent`
        // would leave that one out): itself and the bodies under it.
        let above = &self.above;
        world.for_each_chunk_changed::<(&LocalTransform,), Parent>(since, |entities, _| {
            for entity in entities {
                out.insert(*entity);
                out.extend(above.get(entity).into_iter().flat_map(|a| &a.bodies));
            }
        })?;
        for (parent, above) in &mut self.above {
            let tick = world.changed_tick_id(*parent, TypeId::of::<LocalTransform>());
            if tick.is_some_and(|tick| tick < since) {
                continue;
            }
            // One whose `Parent` was removed is in no chunk with that column.
            let now = (local(world, *parent), Links::new(world).parent(*parent));
            if now != (above.last, above.up) {
                (above.last, above.up) = now;
                out.extend(&above.bodies);
            }
        }
        out.retain(|entity| physics.knows(*entity));
        Ok(out)
    }
}

/// Whether the body at `at` is not at `position` and `rotation`, past rounding.
fn away(at: &BodyState, position: Vec3, rotation: Quat) -> bool {
    let reach = ROUNDING * (1.0 + at.position.abs().max_element());
    (at.position - position).abs().max_element() > reach
        || 1.0 - at.rotation.normalize().dot(rotation).abs() > ROUNDING
}

impl Physics {
    /// Looks at the body entities whose transform or whose parents were written since the last
    /// sync: a static body goes to its entity's place at once (what rests on it or is in its way
    /// wakes), and the entities whose scales changed are kept for [`wanted`](super::wanted),
    /// which makes their bodies again. Called before it, every tick.
    ///
    /// # Errors
    /// A failed query of the world; the backend's errors for a bad pose.
    pub(crate) fn follow_entities(&mut self, world: &mut World) -> Result<()> {
        let since = self.changed_since(world);
        if since.is_some_and(|since| self.rest.still(world, since)) {
            self.watch.rescaled.clear();
            return Ok(());
        }
        let mut watch = std::mem::take(&mut self.watch);
        let written = watch.written(world, self, since);
        watch.rescaled.clear();
        for entity in written? {
            if watch.track(world, entity) {
                watch.rescaled.insert(entity);
            }
            let Some(tracked) = self.bodies.get(&entity) else {
                continue;
            };
            let Some(local) = world.get::<LocalTransform>(entity) else {
                continue;
            };
            if tracked.kind != BodyKind::Static || local.non_finite_part().is_some() {
                continue;
            }
            let (position, rotation) = world_pose(world, entity, &local.0);
            let (body, rotation) = (tracked.body, rotation.normalize());
            if position.is_finite()
                && rotation.is_finite()
                && away(&self.backend.body(body)?, position, rotation)
            {
                // Turned under an uneven scale, its colliders are others too.
                if watch.scaled.get(&entity).is_some_and(|s| uneven_parent(s)) {
                    watch.rescaled.insert(entity);
                }
                self.backend
                    .set_pose(body, position, rotation, TeleportVelocity::Clear)?;
                self.statics += 1;
            }
        }
        self.watch = watch;
        Ok(())
    }

    /// The body entities whose scales changed since the last sync.
    pub(crate) fn rescaled(&self) -> impl Iterator<Item = Entity> + '_ {
        self.watch.rescaled.iter().copied()
    }

    /// The bodies refused since the last call but for the first of each sync, which the sync
    /// returns as its error.
    pub(crate) fn take_refusals(&mut self) -> Vec<(Entity, AtlasError)> {
        std::mem::take(&mut self.watch.refusals)
    }

    /// Whether anything is kept of any body entity.
    #[cfg(test)]
    pub(crate) fn watches_any(&self) -> bool {
        let watch = &self.watch;
        !(watch.scaled.is_empty()
            && watch.chains.is_empty()
            && watch.above.is_empty()
            && watch.named.is_empty())
    }

    /// The bodies made since the last call with a collider that follows its scale only in part,
    /// each entity once, with the reason.
    pub(crate) fn take_losses(&mut self) -> Vec<(Entity, Loss)> {
        std::mem::take(&mut self.watch.losses)
    }
}
