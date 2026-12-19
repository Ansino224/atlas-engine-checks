//! The joints of a run's entities (PH-12): a [`Joint`] component holds the body of its entity to
//! the body of the entity it names, as a joint of the backend. The joint is made once both have a
//! body, made again when the component or either body changed, and leaves with any of them. An
//! entity whose joint cannot be made is named once (`ATL-PHYS-0020`) and tried again every step.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{err, AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_math::{Real, Vec3};
use atlas_physics::errors::{JOINT, UNKNOWN_NAME};
use atlas_physics::{BodyId, JointDesc, JointId, JointKind};
use atlas_scene::{Joint, LocalTransform, JOINT_KINDS};

use crate::physics::slot;
use crate::physics_desc::{active, visit};
use crate::physics_scale::Stretch;
use crate::physics_world::Physics;
use crate::project::SceneId;

/// The joint made for an entity.
#[derive(Clone, Debug, PartialEq)]
struct Held {
    joint: JointId,
    /// The component it was made from.
    made: Joint,
    /// The entity the component names.
    other: Entity,
    /// The other body, then the entity's own.
    bodies: (BodyId, BodyId),
}

/// An entity with a [`Joint`] that has none in the backend.
#[derive(Clone, Debug, Default, PartialEq)]
struct Waiting {
    /// The component it was refused for, so each is named once.
    told: Option<Joint>,
    /// The entity the component named, when it was found.
    other: Option<Entity>,
}

/// The joints of the entities of a run.
#[derive(Clone, Debug, Default)]
pub(crate) struct Joints {
    held: BTreeMap<Entity, Held>,
    waiting: BTreeMap<Entity, Waiting>,
    /// The joints refused since the last [`Physics::take_joint_refusals`].
    refusals: Vec<(Entity, AtlasError)>,
}

/// What a step looks at for new joints, read before the bodies are synced.
pub(crate) struct Scan {
    /// The tick from which chunks may hold something new (`None`: all of them).
    since: Option<u64>,
    /// The entities with a [`Joint`] in those chunks.
    entities: BTreeSet<Entity>,
}

/// Whether two components ask for the same joint; a value that is not a number is like itself.
fn same(a: &Joint, b: &Joint) -> bool {
    a == b || format!("{a:?}") == format!("{b:?}")
}

/// The entities with a [`Joint`] in the chunks changed since `since`.
fn jointed(world: &mut World, since: Option<u64>) -> Result<BTreeSet<Entity>> {
    let mut entities = BTreeSet::new();
    visit::<(&Joint,), Joint>(world, since, |found, _| entities.extend(found))?;
    Ok(entities)
}

/// The entity of each scene id in the chunks changed since `since` (the last one wins for an id
/// given twice).
fn scene_ids(world: &mut World, since: Option<u64>) -> Result<BTreeMap<String, Entity>> {
    let mut ids = BTreeMap::new();
    visit::<(&SceneId,), SceneId>(world, since, |entities, (names,)| {
        let names = names.iter().map(|id| id.0.clone());
        ids.extend(names.zip(entities.iter().copied()));
    })?;
    Ok(ids)
}

/// A point of the frame of `entity`, where its drawn size has it, in the frame of its body.
fn anchor(world: &World, entity: Entity, point: Vec3) -> Vec3 {
    active::<LocalTransform>(world, entity)
        .and_then(|local| Stretch::of(world, entity, &local.0))
        .map_or(point, |stretch| stretch.point(point))
}

/// The kind of `joint`, its angles in radians.
///
/// # Errors
/// `ATL-PHYS-0006` for a kind that is not one of [`JOINT_KINDS`].
fn kind_of(joint: &Joint) -> Result<JointKind> {
    let limits = joint.limited.then_some([joint.min, joint.max]);
    Ok(match joint.kind.as_str() {
        "fixed" => JointKind::Fixed,
        "ball" => JointKind::Spherical,
        "hinge" => JointKind::Revolute {
            axis: joint.axis,
            limits: limits.map(|range| range.map(Real::to_radians)),
            motor: None,
        },
        "slider" => JointKind::Prismatic {
            axis: joint.axis,
            limits,
            motor: None,
        },
        "distance" => JointKind::Distance {
            length: joint.length,
        },
        "spring" => JointKind::Spring {
            length: joint.length,
            stiffness: joint.stiffness,
            damping: joint.damping,
        },
        other => {
            return Err(err!(
                UNKNOWN_NAME,
                name = other,
                what = "joint kind",
                known = JOINT_KINDS.join(", ")
            ))
        }
    })
}

impl Physics {
    /// Joints that belong to entities (those made by code through
    /// [`backend_mut`](Self::backend_mut) are not counted).
    #[must_use]
    pub fn joints(&self) -> usize {
        self.joints.held.len()
    }

    /// The joint of the `Joint` component of `entity`.
    #[must_use]
    pub fn joint_of(&self, entity: Entity) -> Option<JointId> {
        self.joints.held.get(&entity).map(|held| held.joint)
    }

    /// The entities refused a joint since the last call, each once for a component.
    pub(crate) fn take_joint_refusals(&mut self) -> Vec<(Entity, AtlasError)> {
        std::mem::take(&mut self.joints.refusals)
    }

    /// The entities whose [`Joint`] may be new to [`sync_joints`](Self::sync_joints). Read it
    /// before the bodies are synced, which moves the tick the scan starts from.
    ///
    /// # Errors
    /// A failed query of the world.
    pub(crate) fn joint_scan(&self, world: &mut World) -> Result<Scan> {
        let since = self.scan_since(world);
        let entities = jointed(world, since)?;
        Ok(Scan { since, entities })
    }

    /// Takes out the joints whose component, body or other body left or changed, and makes the
    /// joint of each entity that wants one and can have it, in entity order. Call it once the
    /// bodies are synced.
    ///
    /// # Errors
    /// A failed query of the world, or a joint the backend cannot remove.
    pub(crate) fn sync_joints(&mut self, world: &mut World, scan: Scan) -> Result<()> {
        self.drop_changed(world)?;
        let mut asks = scan.entities;
        asks.extend(self.joints.waiting.keys());
        asks.retain(|entity| !self.joints.held.contains_key(entity));
        let mut open = Vec::with_capacity(asks.len());
        for entity in asks {
            let waiting = self.joints.waiting.remove(&entity).unwrap_or_default();
            if let Some(joint) = active::<Joint>(world, entity).cloned() {
                let told = waiting.told.is_some_and(|told| same(&told, &joint));
                let other = waiting.other.filter(|other| {
                    let id = world.get::<SceneId>(*other);
                    id.is_some_and(|id| id.0 == joint.other)
                });
                open.push((entity, joint, told, other));
            }
        }
        // A component seen for the first time may name any entity; one that waits, a new one.
        let mut ids = BTreeMap::new();
        if open.iter().any(|(_, _, _, other)| other.is_none()) {
            let first =
                |(_, _, told, other): &(_, _, bool, Option<Entity>)| !told && other.is_none();
            ids = scene_ids(world, scan.since.filter(|_| !open.iter().any(first)))?;
        }
        for (entity, joint, told, other) in open {
            let other = other.or_else(|| ids.get(&joint.other).copied());
            match self.make_joint(world, entity, &joint, other) {
                Ok(held) => drop(self.joints.held.insert(entity, held)),
                Err(error) => {
                    if !told {
                        self.joints.refusals.push((entity, error));
                    }
                    let told = Some(joint);
                    self.joints.waiting.insert(entity, Waiting { told, other });
                }
            }
        }
        Ok(())
    }

    /// Takes out the joints whose component or one of whose bodies left or changed. They wait
    /// from then on: without its other body the same component is no mistake of the scene, so
    /// it is not named for it.
    fn drop_changed(&mut self, world: &World) -> Result<()> {
        let stays = |(entity, held): &(&Entity, &Held)| {
            self.there(**entity, held)
                && active::<Joint>(world, **entity).is_some_and(|now| same(now, &held.made))
        };
        let changed = self.joints.held.iter().filter(|one| !stays(one));
        let changed: Vec<Entity> = changed.map(|(entity, _)| *entity).collect();
        for entity in changed {
            let Some(held) = self.joints.held.remove(&entity) else {
                continue;
            };
            // With one of its bodies the joint left already.
            if self.there(entity, &held) {
                self.backend_mut().remove_joint(held.joint)?;
            }
            let waiting = Waiting {
                told: Some(held.made),
                other: Some(held.other),
            };
            self.joints.waiting.insert(entity, waiting);
        }
        Ok(())
    }

    /// Whether the two bodies a joint was made between are still those of their entities.
    fn there(&self, entity: Entity, held: &Held) -> bool {
        let bodies = (self.body_of(held.other), self.body_of(entity));
        bodies == (Some(held.bodies.0), Some(held.bodies.1))
    }

    /// Makes the joint `joint` of `entity` with the entity it names, `other` when there is one.
    ///
    /// # Errors
    /// `ATL-PHYS-0020` without two entities that have a body; those of the kind and the backend
    /// for a bad value.
    fn make_joint(
        &mut self,
        world: &World,
        entity: Entity,
        joint: &Joint,
        other: Option<Entity>,
    ) -> Result<Held> {
        let refuse = |reason: String| err!(JOINT, entity = slot(entity), reason = reason);
        if joint.other.is_empty() {
            return Err(refuse("its `other` names no entity".to_owned()));
        }
        let Some(other) = other else {
            return Err(refuse(format!("there is no entity `{}`", joint.other)));
        };
        if other == entity {
            return Err(refuse("its `other` is the entity itself".to_owned()));
        }
        let Some(body_a) = self.body_of(other) else {
            return Err(refuse(format!("`{}` has no body", joint.other)));
        };
        let Some(body_b) = self.body_of(entity) else {
            return Err(refuse("the entity has no body".to_owned()));
        };
        let desc = JointDesc {
            anchor_a: anchor(world, other, joint.other_anchor),
            anchor_b: anchor(world, entity, joint.anchor),
            rotation: joint.rest_rotation,
            contacts: joint.collide,
            ..JointDesc::new(body_a, body_b, kind_of(joint)?)
        };
        Ok(Held {
            joint: self.backend_mut().add_joint(&desc)?,
            made: joint.clone(),
            other,
            bodies: (body_a, body_b),
        })
    }

    /// The backend's raw joint of every entity with a [`Joint`], `None` for one that waits: what
    /// a save keeps.
    #[cfg(feature = "saves")]
    pub(crate) fn saved_joints(&self) -> BTreeMap<(u32, u32), Option<u64>> {
        let key = |entity: &Entity| (entity.index(), entity.generation());
        let held = self.joints.held.iter();
        let waiting = self.joints.waiting.keys();
        held.map(|(entity, held)| (key(entity), Some(held.joint.raw())))
            .chain(waiting.map(|entity| (key(entity), None)))
            .collect()
    }

    /// Gives each entity of `world` with a [`Joint`] the joint `saved` names for it, when the
    /// backend's state in place holds it between the same two bodies; the next sync makes the
    /// others. A saved joint no entity claims is removed.
    ///
    /// # Errors
    /// A failed query of the world, or a joint the backend cannot remove.
    #[cfg(feature = "saves")]
    pub(crate) fn joints_from(
        &mut self,
        world: &mut World,
        saved: &BTreeMap<(u32, u32), Option<u64>>,
    ) -> Result<()> {
        if saved.is_empty() {
            return Ok(());
        }
        let ids = scene_ids(world, None)?;
        let mut claimed = BTreeSet::new();
        for entity in jointed(world, None)? {
            let key = (entity.index(), entity.generation());
            let (Some(joint), Some(made)) = (saved.get(&key), active::<Joint>(world, entity))
            else {
                continue;
            };
            let (made, other) = (made.clone(), ids.get(&made.other).copied());
            let Some(joint) = joint.map(JointId::from_raw) else {
                let told = Some(made);
                self.joints.waiting.insert(entity, Waiting { told, other });
                continue;
            };
            let (Some(other), Ok(bodies)) = (other, self.backend().joint_bodies(joint)) else {
                continue;
            };
            let held = Held {
                joint,
                made,
                other,
                bodies,
            };
            if self.there(entity, &held) && claimed.insert(joint) {
                self.joints.held.insert(entity, held);
            }
        }
        for joint in saved.values().flatten().map(|raw| JointId::from_raw(*raw)) {
            if !claimed.contains(&joint) && self.backend().joint_bodies(joint).is_ok() {
                self.backend_mut().remove_joint(joint)?;
            }
        }
        Ok(())
    }
}
