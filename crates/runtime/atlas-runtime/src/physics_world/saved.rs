//! The physics world in a save (the section `physics`, `physics_state`; L-save-06, SV-4): what
//! a save writes of it, and the two ways a load puts it back. A version 2 section carries the
//! backend's whole state, which [`Physics::restore_exact`] puts in place and reattaches to the
//! entities by their saved bodies, so contacts, warm starts and sleep go on as in the run that
//! saved. A version 1 section, or bytes this build's backend cannot read, rebuilds every body
//! from its components with the saved motion ([`Physics::rebuild`]).

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_physics::{BodyId, BodyKind, CharacterState, PhysicsState};

use super::{Physics, Tracked};
use crate::physics::Wanted;
use crate::physics_desc::{asked_text, made_of};
use crate::physics_state::{BodyMotion, CharacterAt, GroundAt, Key, PhysicsMotion};

fn key(entity: Entity) -> Key {
    (entity.index(), entity.generation())
}

impl Physics {
    /// What a save keeps of the physics world beside the components (the text of the section
    /// `physics`): the velocities and sleep of every dynamic body, the state of every character
    /// with the body it stands on named by its entity, the body of every entity, the
    /// entities refused one, and the joint of every `Joint` component.
    ///
    /// # Errors
    /// A body the backend does not know (`ATL-PHYS-0001`).
    pub(crate) fn motion(&self) -> Result<PhysicsMotion> {
        let mut motion = PhysicsMotion::default();
        for (entity, tracked) in &self.bodies {
            motion.handles.insert(key(*entity), tracked.body.raw());
            if tracked.kind != BodyKind::Dynamic || self.characters.contains_key(entity) {
                continue;
            }
            let state = self.backend.body(tracked.body)?;
            let body = BodyMotion {
                linear: state.linear_velocity,
                angular: state.angular_velocity,
                sleeping: state.sleeping,
            };
            motion.bodies.insert(key(*entity), body);
        }
        motion.joints = self.saved_joints();
        motion.refused = self.refused.keys().copied().map(key).collect();
        for (entity, state) in &self.characters {
            let ground = state.ground.and_then(|g| {
                Some(GroundAt {
                    entity: key(self.entity_of(g.body)?),
                    normal: g.normal,
                    position: g.position,
                    rotation: g.rotation,
                })
            });
            let character = CharacterAt {
                position: state.position,
                vertical_speed: state.vertical_speed,
                ground,
            };
            motion.characters.insert(key(*entity), character);
        }
        Ok(motion)
    }

    /// The bytes of the section `physics`: [`Self::motion`], then the backend's whole state.
    ///
    /// # Errors
    /// Those of [`Self::motion`]; a backend that cannot save or write its state.
    pub(crate) fn section(&self) -> Result<Vec<u8>> {
        let exact = self.backend.encode_state(&self.backend.save_state()?)?;
        crate::physics_state::physics_state_bytes(&self.motion()?, &exact)
    }

    /// The state `bytes` hold, read by this world's backend; nothing changes.
    ///
    /// # Errors
    /// `ATL-PHYS-0004` for bytes this backend cannot read; `ATL-PHYS-0019` for damaged ones.
    pub(crate) fn decode(&self, bytes: &[u8]) -> Result<PhysicsState> {
        self.backend.decode_state(bytes)
    }

    /// Forgets the bodies and characters of the run in progress and what the last step said.
    fn forget(&mut self) {
        self.characters.clear();
        self.refused.clear();
        self.events.clear();
        self.script.clear();
        self.owners.clear();
        self.departed.clear();
        self.queued.clear();
        self.joints = crate::physics_joints::Joints::default();
        self.synced = None;
        self.statics += 1;
    }

    /// Puts the characters `motion` saved on the characters of the run, with the body each
    /// stands on found by its entity.
    fn characters_from(&mut self, motion: &PhysicsMotion) {
        let by_key: BTreeMap<Key, BodyId> = self
            .bodies
            .iter()
            .map(|(e, tracked)| (key(*e), tracked.body))
            .collect();
        for (entity, state) in &mut self.characters {
            let Some(saved) = motion.characters.get(&key(*entity)) else {
                continue;
            };
            let ground = saved.ground.and_then(|g| {
                Some(atlas_physics::Ground {
                    body: *by_key.get(&g.entity)?,
                    normal: g.normal,
                    position: g.position,
                    rotation: g.rotation,
                })
            });
            *state = CharacterState {
                position: saved.position,
                vertical_speed: saved.vertical_speed,
                ground,
            };
        }
    }

    /// Puts the backend's saved `state` in place (a loaded save: the world was swapped) and
    /// gives each entity that asks for a body the body `motion` saved for it, so contacts, warm
    /// starts, islands and sleep go on as in the run that saved; the characters take their
    /// saved state. What each body was made from is read again from the components, as the
    /// sync of the run that saved had it. An entity with no saved body (made after the last
    /// sync of that run) gets one at the next sync, as it would have there; a saved body that
    /// no entity claims, or that the state does not hold, is dropped. The `Joint` components get
    /// their joints back the same way.
    ///
    /// # Errors
    /// A failed query of the world; a state of another backend (`ATL-PHYS-0004`).
    pub(crate) fn restore_exact(
        &mut self,
        world: &mut World,
        motion: &PhysicsMotion,
        state: &PhysicsState,
    ) -> Result<()> {
        self.bodies.clear();
        self.forget();
        // Every entity is new to an empty map, so each gets its first description.
        let wanted = crate::physics::wanted(world, self)?;
        self.backend.restore_state(state)?;
        let mut claimed = BTreeSet::new();
        for (entity, asked) in wanted {
            let saved = motion
                .handles
                .get(&key(entity))
                .map(|raw| BodyId::from_raw(*raw));
            match (asked, saved) {
                (Ok(want), Some(body)) if self.backend.body(body).is_ok() => {
                    let (desc, character) = match want {
                        Wanted::Body(desc) => (desc, false),
                        Wanted::Character(desc) => (desc, true),
                    };
                    claimed.insert(body);
                    let made = made_of(&desc);
                    let kind = desc.kind;
                    self.bodies.insert(entity, Tracked { body, kind, made });
                    self.owners.insert(body, entity);
                    self.watch.made(world, entity, !character);
                    if character {
                        self.characters
                            .insert(entity, CharacterState::new(desc.position));
                    }
                }
                (asked, _) if motion.refused.contains(&key(entity)) => {
                    self.refused.insert(entity, asked_text(&asked));
                    self.watch.made(world, entity, false);
                }
                _ => {}
            }
        }
        for raw in motion.handles.values() {
            let body = BodyId::from_raw(*raw);
            if !claimed.contains(&body) && self.backend.body(body).is_ok() {
                self.backend.remove_body(body)?;
            }
        }
        self.joints_from(world, &motion.joints)?;
        self.characters_from(motion);
        self.backend.refresh_queries();
        Ok(())
    }

    /// Builds every entity body again from the components of `world` (a loaded save without
    /// the backend's state: the world was swapped, its bodies are derived data): the bodies of
    /// the old world leave the backend and each entity that asks for one gets a new body at its
    /// world place, with the velocities and sleep `motion` saved for it (at rest without), and
    /// each character the state `motion` saved (in the air at its place without). The queries
    /// see the new bodies at once, so the next tick's casts answer as those of the run that
    /// saved. Gives the first body that could not be made, as the sync does.
    ///
    /// # Errors
    /// A failed query of the world, or a body the backend cannot remove.
    pub(crate) fn rebuild(
        &mut self,
        world: &mut World,
        motion: &PhysicsMotion,
    ) -> Result<Option<AtlasError>> {
        for tracked in std::mem::take(&mut self.bodies).into_values() {
            self.backend.remove_body(tracked.body)?;
        }
        self.forget();
        let mut wanted = crate::physics::wanted(world, self)?;
        for (entity, asked) in &mut wanted {
            let (Ok(Wanted::Body(desc)), Some(saved)) = (asked, motion.bodies.get(&key(*entity)))
            else {
                continue;
            };
            if desc.kind == BodyKind::Dynamic {
                desc.linear_velocity = saved.linear;
                desc.angular_velocity = saved.angular;
                desc.sleeping = saved.sleeping;
            }
        }
        let jointed = self.joint_scan(world)?;
        let refused = self.sync(world, wanted)?;
        self.sync_joints(world, jointed)?;
        self.characters_from(motion);
        self.backend.refresh_queries();
        Ok(refused)
    }
}
