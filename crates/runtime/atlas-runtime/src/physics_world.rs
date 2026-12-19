//! The physics world of a run: the backend, which body belongs to which entity, the state of
//! every character, and the save and restore of all of it with the poses of the body entities.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{AtlasError, Result};
use atlas_ecs::{Entity, Timeline, World};
use atlas_math::{Quat, StateHasher, Vec3};
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, BodyState, CharacterState, PhysicsBackend, PhysicsState,
    TeleportVelocity,
};
use atlas_scene::LocalTransform;

use crate::physics::{about, asks_for_body, PhysicsMaterials, Wanted};
use crate::physics_desc::{asked_text, made_of, made_text};
use crate::physics_frame::{depth, local_pose, world_pose};
use crate::physics_joints::{Joints, Kept};
use crate::physics_requests::Queued;
use crate::script_contacts::{entity_events, index, ByEntity, EntityContact, ScriptContact};
use crate::InterpolationCut;

#[cfg(feature = "saves")]
mod saved;
mod watch;

/// A `Real` for the state hash: the value itself in an f64 build, widened (exactly) in an f32
/// one. Generic so the same line builds in both precisions.
fn widen<T: Into<f64>>(value: T) -> f64 {
    value.into()
}

/// The body of one entity, and the description its components made it from (without its place
/// and motion: [`made_of`]), so a changed component that describes another body rebuilds it.
#[derive(Clone, Debug, PartialEq)]
struct Tracked {
    body: BodyId,
    kind: BodyKind,
    made: BodyDesc,
}

/// Puts a body entity's local transform back on its body: `position` and `rotation`, and a
/// scale of one on each axis that is not finite (as the colliders take it).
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

/// Puts a body that is made again (a component changed) where the old one was: its place, its
/// rotation (a character's capsule keeps the controller's), and the velocities of a dynamic body
/// that stays dynamic. A static body has no place but its entity's.
fn carry(desc: &mut BodyDesc, old: &BodyState, character: bool) {
    if desc.kind == BodyKind::Static && desc.position.is_finite() && desc.rotation.is_finite() {
        return;
    }
    desc.position = old.position;
    if !character {
        desc.rotation = old.rotation;
    }
    if desc.kind == BodyKind::Dynamic && old.kind == BodyKind::Dynamic {
        desc.linear_velocity = old.linear_velocity;
        desc.angular_velocity = old.angular_velocity;
    }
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

/// The physics world of a run, a resource of its simulation (`ctx.resources.get::<Physics>()`).
pub struct Physics {
    backend: Box<dyn PhysicsBackend>,
    /// The project's collision layer names (`collision.layer_names`; name `k` is layer `k`).
    layer_names: Vec<String>,
    /// The `physics_material` documents the scene's colliders named at load (PX-2).
    materials: PhysicsMaterials,
    /// The contact events of the last step, by entity.
    events: Vec<EntityContact>,
    /// Every contact of the last step from each entity's side, for the scripts (GS-3b).
    script: ByEntity,
    /// Bodies removed since the last step, with their entities, so the events of that step
    /// that name them (a pair that stopped because one left) still find their entity.
    departed: BTreeMap<BodyId, Entity>,
    bodies: BTreeMap<Entity, Tracked>,
    characters: BTreeMap<Entity, CharacterState>,
    /// Entities refused a body, with what they asked for ([`asked_text`]): only a different
    /// ask (a changed component) tries again.
    refused: BTreeMap<Entity, String>,
    /// Body entities already named for a refused (non-finite) local transform.
    named: BTreeSet<Entity>,
    /// The timeline and tick of the world at the last sync (`None`: the next sync reads every
    /// chunk).
    synced: Option<(Timeline, u64)>,
    /// How often a static body came, went or moved: what is baked from them follows it.
    statics: u64,
    /// The disabled components of the world at the last sync.
    disabled: usize,
    /// What the scripts asked of the bodies since the last step, applied before the next one.
    /// Empty between two ticks of a game that is not paused, so it is in no save.
    pub(crate) queued: Vec<(Entity, Queued)>,
    /// The transforms the bodies took their places and sizes from.
    watch: watch::Watch,
    /// The joints of the entities' `Joint` components (PH-12).
    pub(crate) joints: Joints,
}

impl std::fmt::Debug for Physics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Physics")
            .field("backend", &self.backend.name())
            .field("bodies", &self.bodies.len())
            .field("characters", &self.characters.len())
            .field("joints", &self.joints())
            .field("static_changes", &self.statics)
            .finish_non_exhaustive()
    }
}

/// Everything [`Physics::restore`] puts back: the backend's state, the bodies of the entities,
/// the characters, the joints, and the pose of every body entity.
#[derive(Debug)]
pub struct PhysicsSave {
    state: PhysicsState,
    bodies: BTreeMap<Entity, Tracked>,
    characters: BTreeMap<Entity, CharacterState>,
    refused: BTreeMap<Entity, String>,
    poses: BTreeMap<Entity, (Vec3, Quat)>,
    joints: Kept,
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
            materials: PhysicsMaterials::default(),
            events: Vec::new(),
            script: ByEntity::new(),
            departed: BTreeMap::new(),
            bodies: BTreeMap::new(),
            characters: BTreeMap::new(),
            refused: BTreeMap::new(),
            named: BTreeSet::new(),
            synced: None,
            statics: 0,
            disabled: 0,
            queued: Vec::new(),
            watch: watch::Watch::default(),
            joints: Joints::default(),
        }
    }

    /// The same world, its collision layers named by `names` (the project's
    /// `collision.layer_names`, in order: name `k` is layer `k`).
    #[must_use]
    pub fn with_layer_names(mut self, names: Vec<String>) -> Self {
        self.layer_names = names;
        self
    }

    /// The same world, its colliders' `material` paths read from `materials`.
    #[must_use]
    pub fn with_materials(mut self, materials: PhysicsMaterials) -> Self {
        self.materials = materials;
        self
    }

    /// The `physics_material` documents the colliders of the scene named at load.
    #[must_use]
    pub fn materials(&self) -> &PhysicsMaterials {
        &self.materials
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

    /// The contacts of `entity` after the last step, from its side ([`ScriptContact`]): began,
    /// stays or ended, sorted by the other entity, then phase; replaced by every step and
    /// emptied by a restore. The `contact_*` calls of the scripts read it.
    #[must_use]
    pub fn script_contacts(&self, entity: Entity) -> &[ScriptContact] {
        self.script.get(&entity).map_or(&[], Vec::as_slice)
    }

    /// Replaces the contact events and the scripts' index with the backend's events and samples
    /// of the step just taken, by entity. Call once right after each step.
    pub(crate) fn forward_events(&mut self) {
        let (events, samples) = (
            self.backend.contact_events(),
            self.backend.contact_samples(),
        );
        if events.is_empty() && samples.is_empty() {
            self.events.clear();
            self.script.clear();
        } else {
            let owners: BTreeMap<BodyId, Entity> = self
                .bodies
                .iter()
                .map(|(entity, tracked)| (tracked.body, *entity))
                .chain(self.departed.iter().map(|(body, entity)| (*body, *entity)))
                .collect();
            self.events = entity_events(events, &owners);
            self.script = index(events, samples, &owners);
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
        self.statics += u64::from(tracked.kind == BodyKind::Static);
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
        let (at, turn) = local_pose(world, entity, position, rotation);
        if let Some(local) = world.get_mut::<LocalTransform>(entity) {
            local.0.translation = at;
            local.0.rotation = turn;
        }
        let shown = world.tick() + 1;
        world.insert(entity, InterpolationCut(shown));
        Ok(())
    }

    /// Whether `entity` has a body or was refused one (no description is built for it).
    pub(crate) fn knows(&self, entity: Entity) -> bool {
        self.bodies.contains_key(&entity) || self.refused.contains_key(&entity)
    }

    /// The tick from which the chunks of `world` may hold an entity new to the sync, or `None`
    /// when every chunk must be read: before the first sync, after a restore, when the world
    /// was swapped or its tick went back (another timeline), or when a component is (or
    /// was at the last sync) disabled, since enabling one touches no chunk.
    pub(crate) fn scan_since(&self, world: &World) -> Option<u64> {
        let (timeline, since) = self.synced.as_ref()?;
        let steady =
            world.timeline() == *timeline && self.disabled == 0 && world.disabled_count() == 0;
        steady.then_some(*since)
    }

    /// The tick from which the chunks of `world` may hold a component changed since the last
    /// sync, or `None` when every chunk must be read (no sync yet, a restore, a swapped world or
    /// a tick gone back (another timeline), or a different number of disabled components, since enabling or
    /// disabling one touches no chunk).
    pub(crate) fn changed_since(&self, world: &World) -> Option<u64> {
        let (timeline, since) = self.synced.as_ref()?;
        let steady = world.timeline() == *timeline && world.disabled_count() == self.disabled;
        steady.then_some(*since)
    }

    /// What the components of `entity` made its body from ([`made_of`]).
    pub(crate) fn made(&self, entity: Entity) -> Option<&BodyDesc> {
        self.bodies.get(&entity).map(|t| &t.made)
    }

    /// The body of each entity and what it was made from, in entity order.
    #[cfg(feature = "nav")]
    pub(crate) fn made_bodies(&self) -> impl Iterator<Item = (Entity, BodyId, &BodyDesc)> {
        self.bodies.iter().map(|(e, t)| (*e, t.body, &t.made))
    }

    /// A number that changes when a static body came, went, was made again or was teleported
    /// (one moved through [`Self::backend_mut`] is not noticed).
    #[cfg(feature = "nav")]
    pub(crate) fn static_changes(&self) -> u64 {
        self.statics
    }

    /// What `entity` asked for when it was refused a body ([`asked_text`]).
    pub(crate) fn refused_as(&self, entity: Entity) -> Option<&str> {
        self.refused.get(&entity).map(String::as_str)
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
                self.statics += u64::from(tracked.kind == BodyKind::Static);
                self.backend.remove_body(tracked.body)?;
                self.departed.insert(tracked.body, entity);
            }
            self.characters.remove(&entity);
            self.named.remove(&entity);
            self.watch.forget(entity);
        }
        self.refused.retain(|e, _| {
            let asks = asks_for_body(world, *e);
            if !asks {
                self.watch.forget(*e);
            }
            asks
        });
        self.synced = Some((world.timeline(), world.tick()));
        self.disabled = world.disabled_count();
        let mut first = None;
        for (entity, asked) in new {
            // An entity with a body asks again when a component changed: the body is made again
            // where it is, a dynamic one keeping its velocities, a character its state.
            let old = match self.bodies.remove(&entity) {
                Some(tracked) => {
                    self.statics += u64::from(tracked.kind == BodyKind::Static);
                    let state = self.backend.body(tracked.body)?;
                    self.backend.remove_body(tracked.body)?;
                    self.departed.insert(tracked.body, entity);
                    Some(state)
                }
                None => None,
            };
            self.refused.remove(&entity);
            let text = asked_text(&asked);
            let made = asked.and_then(|w| {
                let (mut desc, character) = match w {
                    Wanted::Body(desc) => (desc, false),
                    Wanted::Character(desc) => (desc, true),
                };
                let shape = made_of(&desc);
                if let Some(state) = old {
                    carry(&mut desc, &state, character);
                }
                let body = self.backend.add_body(&desc)?;
                Ok((body, desc, shape, character))
            });
            match made {
                Ok((body, desc, made, character)) => {
                    let kind = desc.kind;
                    self.statics += u64::from(kind == BodyKind::Static);
                    self.bodies.insert(entity, Tracked { body, kind, made });
                    self.watch.made(world, entity, !character);
                    if character {
                        self.characters
                            .entry(entity)
                            .or_insert_with(|| CharacterState::new(desc.position));
                    } else {
                        self.characters.remove(&entity);
                    }
                }
                Err(error) => {
                    self.characters.remove(&entity);
                    self.refused.insert(entity, text);
                    let error = about(entity, &error);
                    match first {
                        None => first = Some(error),
                        Some(_) => self.watch.refusals.push((entity, error)),
                    }
                    self.watch.made(world, entity, false);
                }
            }
        }
        Ok(first)
    }

    /// Moves every kinematic body that is not a character to its entity's place in the world
    /// (its `LocalTransform` in its parents' frame). A local transform that is not finite is
    /// refused: the body stays where it is, the entity is put back on it ([`repair`]) and listed
    /// in `refused` with the part that was not finite; a place that is not finite because of a
    /// parent keeps the body where it is.
    pub(crate) fn push_targets(
        &mut self,
        world: &mut World,
        refused: &mut Vec<(Entity, &'static str)>,
    ) -> Result<()> {
        for (entity, tracked) in &self.bodies {
            if tracked.kind != BodyKind::Kinematic || self.characters.contains_key(entity) {
                continue;
            }
            let Some(local) = world.get::<LocalTransform>(*entity).copied() else {
                continue;
            };
            if let Some(what) = local.non_finite_part() {
                let pose = self.backend.body(tracked.body)?;
                let (at, turn) = local_pose(world, *entity, pose.position, pose.rotation);
                if let Some(local) = world.get_mut::<LocalTransform>(*entity) {
                    repair(local, at, turn);
                }
                refused.push((*entity, what));
                continue;
            }
            let (position, rotation) = world_pose(world, *entity, &local.0);
            if !position.is_finite() || !rotation.is_finite() {
                continue;
            }
            self.backend
                .set_kinematic_target(tracked.body, position, rotation)?;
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
        // Parents first, so a child body is written in the frame its parent body just took.
        let mut order: Vec<(usize, Entity, BodyId)> = self
            .bodies
            .iter()
            .filter(|(_, tracked)| tracked.kind == BodyKind::Dynamic)
            .map(|(entity, tracked)| (depth(world, *entity), *entity, tracked.body))
            .collect();
        order.sort_unstable();
        for (_, entity, body) in order {
            let pose = self.backend.body(body)?;
            if let Some(what) = non_finite_state(&pose) {
                quarantined.push((entity, what));
                continue;
            }
            let Some(local) = world.get::<LocalTransform>(entity) else {
                continue;
            };
            let what = local.non_finite_part();
            let (at, turn) = local_pose(world, entity, pose.position, pose.rotation);
            if !at.is_finite() || !turn.is_finite() {
                // A parent that is not finite (refused by propagation): nothing to write into.
                continue;
            }
            let same = (local.0.translation, local.0.rotation) == (at, turn);
            if same && what.is_none() {
                continue;
            }
            if let Some(local) = world.get_mut::<LocalTransform>(entity) {
                repair(local, at, turn);
            }
            if let Some(what) = what {
                refused.push((entity, what));
            }
        }
        for (entity, _) in quarantined.iter() {
            let mut text = String::new();
            if let Some(tracked) = self.bodies.remove(entity) {
                self.backend.remove_body(tracked.body)?;
                self.departed.insert(tracked.body, *entity);
                text = made_text(false, &tracked.made);
            }
            self.characters.remove(entity);
            self.refused.insert(*entity, text);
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
                hasher.write_f64(widen(v));
            }
            hasher.write_f64(widen(state.vertical_speed));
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
            joints: self.joints.kept.clone(),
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
        self.joints_back(&save.joints, world);
        self.events.clear();
        self.script.clear();
        self.departed.clear();
        self.queued.clear();
        self.synced = None;
        self.statics += 1;
        for (entity, (position, rotation)) in &save.poses {
            if let Some(local) = world.get_mut::<LocalTransform>(*entity) {
                local.0.translation = *position;
                local.0.rotation = *rotation;
            }
        }
        Ok(())
    }
}
