//! The physics world of a run: the backend, which body belongs to which entity, the state of
//! every character, and the save and restore of all of it with the poses of the body entities.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_math::{Quat, StateHasher, Vec3};
use atlas_physics::{
    BodyId, BodyKind, BodyState, CharacterState, ContactPhase, PhysicsBackend, PhysicsState,
    TeleportVelocity,
};
use atlas_scene::LocalTransform;

use crate::physics::{about, asks_for_body, Wanted};
use crate::project::ProjectRun;
use crate::InterpolationCut;

/// The body of one entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tracked {
    body: BodyId,
    kind: BodyKind,
}

/// Puts a body entity's local transform back on its body: `position` and `rotation`, and a
/// scale of one on each axis that is not finite (a body does not use the scale).
pub(crate) fn repair(local: &mut LocalTransform, position: Vec3, rotation: Quat) {
    local.0.translation = position;
    local.0.rotation = rotation;
    let scale = local
        .0
        .scale
        .to_array()
        .map(|s| if s.is_finite() { s } else { 1.0 });
    local.0.scale = Vec3::from_array(scale);
}

/// The first part of a body's state that is not finite, or `None`.
pub(crate) fn non_finite_state(state: &BodyState) -> Option<&'static str> {
    if !state.position.is_finite() {
        Some("position")
    } else if !state.rotation.is_finite() {
        Some("rotation")
    } else if !state.linear_velocity.is_finite() {
        Some("linear velocity")
    } else if !state.angular_velocity.is_finite() {
        Some("angular velocity")
    } else {
        None
    }
}

/// Two body entities that began or stopped touching or overlapping in the last step (the
/// backend's [`ContactEvent`](atlas_physics::ContactEvent) with entities for bodies).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityContact {
    /// The lower entity of the pair.
    pub a: Entity,
    /// The higher entity of the pair.
    pub b: Entity,
    /// Began or ended, solid or sensed.
    pub phase: ContactPhase,
}

/// The physics world of a run, a resource of its simulation (`ctx.resources.get::<Physics>()`).
pub struct Physics {
    backend: Box<dyn PhysicsBackend>,
    /// The project's collision layer names (`collision.layer_names`; name `k` is layer `k`).
    layer_names: Vec<String>,
    /// The contact events of the last step, by entity.
    events: Vec<EntityContact>,
    /// Bodies removed since the last step, with their entities, so the events of that step
    /// that name them (a pair that stopped because one left) still find their entity.
    departed: BTreeMap<BodyId, Entity>,
    bodies: BTreeMap<Entity, Tracked>,
    characters: BTreeMap<Entity, CharacterState>,
    refused: BTreeSet<Entity>,
    /// Body entities already named for a refused (non-finite) local transform.
    named: BTreeSet<Entity>,
    /// The world generation and tick of the last sync (`None`: the next sync reads every
    /// chunk).
    synced: Option<(u64, u64)>,
    /// The disabled components of the world at the last sync.
    disabled: usize,
}

impl std::fmt::Debug for Physics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Physics")
            .field("backend", &self.backend.name())
            .field("bodies", &self.bodies.len())
            .field("characters", &self.characters.len())
            .finish_non_exhaustive()
    }
}

/// Everything [`Physics::restore`] puts back: the backend's state, the bodies of the entities,
/// the characters, and the pose of every body entity.
#[derive(Debug)]
pub struct PhysicsSave {
    state: PhysicsState,
    bodies: BTreeMap<Entity, Tracked>,
    characters: BTreeMap<Entity, CharacterState>,
    refused: BTreeSet<Entity>,
    poses: BTreeMap<Entity, (Vec3, Quat)>,
}

impl PhysicsSave {
    /// The tick of the backend when it was saved.
    #[must_use]
    pub fn tick(&self) -> u64 {
        self.state.tick()
    }
}

impl Physics {
    /// A physics world on `backend`, with no entity bodies yet.
    #[must_use]
    pub fn new(backend: Box<dyn PhysicsBackend>) -> Self {
        Self {
            backend,
            layer_names: Vec::new(),
            events: Vec::new(),
            departed: BTreeMap::new(),
            bodies: BTreeMap::new(),
            characters: BTreeMap::new(),
            refused: BTreeSet::new(),
            named: BTreeSet::new(),
            synced: None,
            disabled: 0,
        }
    }

    /// The same world, its collision layers named by `names` (the project's
    /// `collision.layer_names`, in order: name `k` is layer `k`).
    #[must_use]
    pub fn with_layer_names(mut self, names: Vec<String>) -> Self {
        self.layer_names = names;
        self
    }

    /// The names of the collision layers.
    #[must_use]
    pub fn layer_names(&self) -> &[String] {
        &self.layer_names
    }

    /// The pairs of body entities that began or stopped touching (bodies that asked for
    /// contact events with `CollisionLayers`) or overlapping (sensors, always) in the last
    /// step, in entity order (lower entity first in a pair, pairs sorted, then by phase);
    /// replaced by every step and emptied by a restore. A project system reads them in the
    /// next tick, before that tick's step.
    #[must_use]
    pub fn contact_events(&self) -> &[EntityContact] {
        &self.events
    }

    /// Replaces the contact events with the backend's of the step just taken, by entity. Call
    /// once right after each step.
    pub(crate) fn forward_events(&mut self) {
        self.events.clear();
        let events = self.backend.contact_events();
        if !events.is_empty() {
            let owners: BTreeMap<BodyId, Entity> = self
                .bodies
                .iter()
                .map(|(entity, tracked)| (tracked.body, *entity))
                .chain(self.departed.iter().map(|(body, entity)| (*body, *entity)))
                .collect();
            for event in events {
                let (Some(&a), Some(&b)) = (owners.get(&event.body_a), owners.get(&event.body_b))
                else {
                    continue;
                };
                self.events.push(EntityContact {
                    a: a.min(b),
                    b: a.max(b),
                    phase: event.phase,
                });
            }
            self.events.sort_unstable();
        }
        self.departed.clear();
    }

    /// The backend: its queries are the one source of truth for the bodies.
    #[must_use]
    pub fn backend(&self) -> &dyn PhysicsBackend {
        self.backend.as_ref()
    }

    /// The backend, to set velocities, apply forces or add joints.
    pub fn backend_mut(&mut self) -> &mut dyn PhysicsBackend {
        self.backend.as_mut()
    }

    /// Bodies that belong to entities (characters included).
    #[must_use]
    pub fn bodies(&self) -> usize {
        self.bodies.len()
    }

    /// The body of `entity`.
    #[must_use]
    pub fn body_of(&self, entity: Entity) -> Option<BodyId> {
        self.bodies.get(&entity).map(|t| t.body)
    }

    /// The entity a body belongs to.
    #[must_use]
    pub fn entity_of(&self, body: BodyId) -> Option<Entity> {
        self.bodies
            .iter()
            .find(|(_, t)| t.body == body)
            .map(|(e, _)| *e)
    }

    /// The state of the character `entity`.
    #[must_use]
    pub fn character(&self, entity: Entity) -> Option<&CharacterState> {
        self.characters.get(&entity)
    }

    /// The entities of the characters, in order.
    pub(crate) fn character_entities(&self) -> Vec<Entity> {
        self.characters.keys().copied().collect()
    }

    /// Teleports the body of `entity` to `position` and `rotation` at once (a respawn, a
    /// portal): the backend's [`set_pose`](PhysicsBackend::set_pose) (its old contacts end, its
    /// neighbours wake, its velocities are cleared unless `velocity` keeps them), the entity's
    /// `LocalTransform` (a kinematic body is not pulled back to its old place), the state of a
    /// character (in the air at the new place; its vertical speed kept only with
    /// [`TeleportVelocity::Keep`]), and an [`InterpolationCut`] for the picture of this tick,
    /// so it is not blended across the screen. Call it from a project system, between steps.
    ///
    /// # Errors
    /// `NotFound` when `entity` has no body; the backend's errors for a bad pose (nothing
    /// moves).
    pub fn teleport(
        &mut self,
        world: &mut World,
        entity: Entity,
        position: Vec3,
        rotation: Quat,
        velocity: TeleportVelocity,
    ) -> Result<()> {
        let tracked = self
            .bodies
            .get(&entity)
            .ok_or_else(|| AtlasError::NotFound(format!("the body of {entity:?}")))?;
        self.backend
            .set_pose(tracked.body, position, rotation, velocity)?;
        if let Some(state) = self.characters.get_mut(&entity) {
            let vertical_speed = match velocity {
                TeleportVelocity::Keep => state.vertical_speed,
                TeleportVelocity::Clear => 0.0,
            };
            *state = CharacterState {
                vertical_speed,
                ..CharacterState::new(position)
            };
        }
        if let Some(local) = world.get_mut::<LocalTransform>(entity) {
            local.0.translation = position;
            local.0.rotation = rotation;
        }
        let shown = world.tick() + 1;
        world.insert(entity, InterpolationCut(shown));
        Ok(())
    }

    /// Whether `entity` has a body or was refused one (no description is built for it).
    pub(crate) fn knows(&self, entity: Entity) -> bool {
        self.bodies.contains_key(&entity) || self.refused.contains(&entity)
    }

    /// The tick from which the chunks of `world` may hold an entity new to the sync, or `None`
    /// when every chunk must be read: before the first sync, after a restore, when the world
    /// was swapped (its generation changed) or its tick went back, or when a component is (or
    /// was at the last sync) disabled, since enabling one touches no chunk.
    pub(crate) fn scan_since(&self, world: &World) -> Option<u64> {
        let (generation, since) = self.synced?;
        let steady = world.generation() == generation
            && world.tick() >= since
            && self.disabled == 0
            && world.disabled_count() == 0;
        steady.then_some(since)
    }

    pub(crate) fn character_of(&self, entity: Entity) -> Option<(BodyId, CharacterState)> {
        Some((self.body_of(entity)?, *self.characters.get(&entity)?))
    }

    pub(crate) fn set_character(&mut self, entity: Entity, state: CharacterState) {
        self.characters.insert(entity, state);
    }

    /// Removes the bodies of entities that no longer ask for one (looked up in `world`) and
    /// adds a body for each entity of `new` (what [`wanted`](crate::physics::wanted) found)
    /// that asks for one the first time; an entity whose body cannot be made is left out from
    /// then on, and the first such error of the call is returned.
    pub(crate) fn sync(
        &mut self,
        world: &World,
        new: BTreeMap<Entity, Result<Wanted>>,
    ) -> Result<Option<AtlasError>> {
        let gone: Vec<Entity> = self
            .bodies
            .keys()
            .filter(|e| !asks_for_body(world, **e))
            .copied()
            .collect();
        for entity in gone {
            if let Some(tracked) = self.bodies.remove(&entity) {
                self.backend.remove_body(tracked.body)?;
                self.departed.insert(tracked.body, entity);
            }
            self.characters.remove(&entity);
            self.named.remove(&entity);
        }
        self.refused.retain(|e| asks_for_body(world, *e));
        self.synced = Some((world.generation(), world.tick()));
        self.disabled = world.disabled_count();
        let mut first = None;
        for (entity, asked) in new {
            if self.bodies.contains_key(&entity) || self.refused.contains(&entity) {
                continue;
            }
            let made = asked.and_then(|w| {
                let (desc, character) = match w {
                    Wanted::Body(desc) => (desc, false),
                    Wanted::Character(desc) => (desc, true),
                };
                let body = self.backend.add_body(&desc)?;
                Ok((body, desc, character))
            });
            match made {
                Ok((body, desc, character)) => {
                    self.bodies.insert(
                        entity,
                        Tracked {
                            body,
                            kind: desc.kind,
                        },
                    );
                    if character {
                        self.characters
                            .insert(entity, CharacterState::new(desc.position));
                    }
                }
                Err(error) => {
                    self.refused.insert(entity);
                    first.get_or_insert_with(|| about(entity, &error));
                }
            }
        }
        Ok(first)
    }

    /// Moves every kinematic body that is not a character to its entity's `LocalTransform`. A
    /// local transform that is not finite is refused: the body stays where it is, the entity is
    /// put back on it ([`repair`]) and listed in `refused` with the part that was not finite.
    pub(crate) fn push_targets(
        &mut self,
        world: &mut World,
        refused: &mut Vec<(Entity, &'static str)>,
    ) -> Result<()> {
        for (entity, tracked) in &self.bodies {
            if tracked.kind != BodyKind::Kinematic || self.characters.contains_key(entity) {
                continue;
            }
            let Some(local) = world.get_mut::<LocalTransform>(*entity) else {
                continue;
            };
            if let Some(what) = local.non_finite_part() {
                let pose = self.backend.body(tracked.body)?;
                repair(local, pose.position, pose.rotation);
                refused.push((*entity, what));
                continue;
            }
            self.backend.set_kinematic_target(
                tracked.body,
                local.0.translation,
                local.0.rotation,
            )?;
        }
        Ok(())
    }

    /// Writes the pose of every dynamic body to its entity's `LocalTransform` (only when it
    /// changed, so a body at rest does not mark its entity changed). A local transform that a
    /// system made non-finite is overwritten and listed in `refused`. A body whose state is no
    /// longer finite after the step is taken out of the physics world (EP-5): its entity keeps
    /// its last finite pose, it is never given a body again while it asks for the same one, and
    /// it is listed in `quarantined` with the part that was not finite.
    pub(crate) fn write_back(
        &mut self,
        world: &mut World,
        refused: &mut Vec<(Entity, &'static str)>,
        quarantined: &mut Vec<(Entity, &'static str)>,
    ) -> Result<()> {
        for (entity, tracked) in &self.bodies {
            if tracked.kind != BodyKind::Dynamic {
                continue;
            }
            let pose = self.backend.body(tracked.body)?;
            if let Some(what) = non_finite_state(&pose) {
                quarantined.push((*entity, what));
                continue;
            }
            let Some(local) = world.get::<LocalTransform>(*entity) else {
                continue;
            };
            let what = local.non_finite_part();
            let same = (local.0.translation, local.0.rotation) == (pose.position, pose.rotation);
            if same && what.is_none() {
                continue;
            }
            if let Some(local) = world.get_mut::<LocalTransform>(*entity) {
                repair(local, pose.position, pose.rotation);
            }
            if let Some(what) = what {
                refused.push((*entity, what));
            }
        }
        for (entity, _) in quarantined.iter() {
            if let Some(tracked) = self.bodies.remove(entity) {
                self.backend.remove_body(tracked.body)?;
                self.departed.insert(tracked.body, *entity);
            }
            self.characters.remove(entity);
            self.refused.insert(*entity);
        }
        Ok(())
    }

    /// Whether `entity` was not yet named for a refused local transform (it is from now on, so
    /// a system that writes the same bad value every tick is named once).
    pub(crate) fn first_refusal(&mut self, entity: Entity) -> bool {
        self.named.insert(entity)
    }

    /// A hash of the backend's state and of every character (position, vertical speed and the
    /// body it stands on): equal hashes mean the same physics.
    #[must_use]
    pub fn state_hash(&self) -> u64 {
        let mut hasher = StateHasher::new();
        hasher.write_u64(self.backend.state_hash());
        hasher.write_u64(self.characters.len() as u64);
        for (entity, state) in &self.characters {
            hasher.write_u32(entity.index());
            hasher.write_u32(entity.generation());
            for v in state.position.to_array() {
                hasher.write_f64(v);
            }
            hasher.write_f64(state.vertical_speed);
            hasher.write_u64(state.ground.map_or(u64::MAX, |g| g.body.raw()));
        }
        hasher.finish()
    }

    /// Saves the physics world and the pose of every body entity of `world`.
    ///
    /// # Errors
    /// The backend cannot save its state (`ATL-PHYS-0003`).
    pub fn save(&self, world: &World) -> Result<PhysicsSave> {
        let poses = self
            .bodies
            .keys()
            .filter_map(|e| {
                let local = world.get::<LocalTransform>(*e)?;
                Some((*e, (local.0.translation, local.0.rotation)))
            })
            .collect();
        Ok(PhysicsSave {
            state: self.backend.save_state()?,
            bodies: self.bodies.clone(),
            characters: self.characters.clone(),
            refused: self.refused.clone(),
            poses,
        })
    }

    /// Puts the physics world back as `save` saved it, and the saved pose on every body entity
    /// of `world` that is still alive. The next sync reads every chunk of the world.
    ///
    /// # Errors
    /// A state saved by another backend (`ATL-PHYS-0004`).
    pub fn restore(&mut self, save: &PhysicsSave, world: &mut World) -> Result<()> {
        self.backend.restore_state(&save.state)?;
        self.bodies.clone_from(&save.bodies);
        self.characters.clone_from(&save.characters);
        self.refused.clone_from(&save.refused);
        self.events.clear();
        self.departed.clear();
        self.synced = None;
        for (entity, (position, rotation)) in &save.poses {
            if let Some(local) = world.get_mut::<LocalTransform>(*entity) {
                local.0.translation = *position;
                local.0.rotation = *rotation;
            }
        }
        Ok(())
    }
}

#[cfg(feature = "saves")]
impl Physics {
    /// Builds every entity body again from the components of `world` (a loaded save: the world
    /// was swapped, its bodies are derived data): the bodies of the old world leave the backend
    /// and each entity that asks for one gets a new body at its `LocalTransform`, at rest. Gives
    /// the first body that could not be made, as the sync does.
    ///
    /// # Errors
    /// A failed query of the world, or a body the backend cannot remove.
    pub(crate) fn rebuild(&mut self, world: &mut World) -> Result<Option<AtlasError>> {
        for tracked in std::mem::take(&mut self.bodies).into_values() {
            self.backend.remove_body(tracked.body)?;
        }
        self.characters.clear();
        self.refused.clear();
        self.events.clear();
        self.departed.clear();
        self.synced = None;
        let wanted = crate::physics::wanted(world, self)?;
        self.sync(world, wanted)
    }
}

impl ProjectRun {
    /// The physics world of the run (`None` when the scene had no body or character at load).
    #[must_use]
    pub fn physics(&self) -> Option<&Physics> {
        self.host.sim().resources.get::<Physics>()
    }

    /// [`Physics::state_hash`] of the run's physics world.
    #[must_use]
    pub fn physics_hash(&self) -> Option<u64> {
        self.physics().map(Physics::state_hash)
    }

    /// Saves the run's physics world with the poses of its body entities (`None` without one).
    ///
    /// # Errors
    /// The errors of [`Physics::save`].
    pub fn save_physics(&self) -> Result<Option<PhysicsSave>> {
        let sim = self.host.sim();
        sim.resources
            .get::<Physics>()
            .map(|physics| physics.save(&sim.world))
            .transpose()
    }

    /// Restores a saved physics world into the run (the same scene, at the same tick, for the
    /// next ticks to replay the saved run).
    ///
    /// # Errors
    /// `NotFound` when the run has no physics world; the errors of [`Physics::restore`].
    pub fn restore_physics(&mut self, save: &PhysicsSave) -> Result<()> {
        let sim = self.host.sim_mut();
        let physics = sim
            .resources
            .get_mut::<Physics>()
            .ok_or_else(|| AtlasError::NotFound("the physics world of the run".to_owned()))?;
        physics.restore(save, &mut sim.world)
    }
}
