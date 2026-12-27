//! The joints of a run's entities (PH-12): a [`Joint`] component holds the body of its entity to
//! the body of the entity it names, as a joint of the backend. The joint is made once both have a
//! body, made again when the component or either body changed, and leaves with any of them. An
//! entity whose joint cannot be made is named once (`ATL-PHYS-0020`) and tried again every step.
//! Its motor is the component's too, and a joint that carried more than `break_force` in a step
//! is told in [`Physics::joints_broken`] (PH-13).

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{err, AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_math::{Real, Vec3};
use atlas_physics::errors::{JOINT, UNKNOWN_NAME};
use atlas_physics::{BodyId, JointDesc, JointId, JointKind, Motor};
use atlas_scene::{Joint, LocalTransform, JOINT_KINDS, JOINT_MOTORS};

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
    /// It broke in the last step; the next sync takes it out.
    broke: bool,
}

/// An entity with a [`Joint`] that has none in the backend.
#[derive(Clone, Debug, Default, PartialEq)]
struct Waiting {
    /// The component it was refused for, so each is named once.
    told: Option<Joint>,
    /// The entity the component named, when it was found.
    other: Option<Entity>,
}

/// Which entities have a joint and which wait for one: what a save of the run holds.
#[derive(Clone, Debug, Default)]
pub(crate) struct Kept {
    held: BTreeMap<Entity, Held>,
    waiting: BTreeMap<Entity, Waiting>,
}

/// The joints of the entities of a run.
#[derive(Debug, Default)]
pub(crate) struct Joints {
    pub(crate) kept: Kept,
    /// The joints refused since the last [`Physics::take_joint_refusals`].
    refusals: Vec<(Entity, AtlasError)>,
    /// The joints the last step broke, in entity order.
    broken: Vec<JointBroken>,
}

/// A joint that broke in the last step: it carried more than the `break_force` of its
/// [`Joint`], whose `broken` is on from then on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointBroken {
    /// The entity with the [`Joint`].
    pub entity: Entity,
    /// The entity it held to.
    pub other: Entity,
    /// The force it carried (N).
    pub force: Real,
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

/// Whether two components ask for joints that differ in their motor and their break force at
/// most, which a joint in place takes.
fn same_but_motor(a: &Joint, b: &Joint) -> bool {
    let still = |joint: &Joint| Joint {
        motor: String::new(),
        motor_target: 0.0,
        motor_speed: 0.0,
        motor_force: 0.0,
        break_force: 0.0,
        ..joint.clone()
    };
    same(&still(a), &still(b))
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

/// The motor of `joint`, an `off` one without any force, with its angles and ways given by
/// `unit`.
///
/// # Errors
/// `ATL-PHYS-0006` for a motor that is not one of [`JOINT_MOTORS`].
fn motor_of(joint: &Joint, unit: fn(Real) -> Real) -> Result<Motor> {
    let (position, velocity, stiffness, max_force) = match joint.motor.as_str() {
        "off" => (0.0, 0.0, 0.0, 0.0),
        "target" => (joint.motor_target, 0.0, joint.stiffness, joint.motor_force),
        "speed" => (0.0, joint.motor_speed, 0.0, joint.motor_force),
        other => {
            return Err(err!(
                UNKNOWN_NAME,
                name = other,
                what = "joint motor",
                known = JOINT_MOTORS.join(", ")
            ))
        }
    };
    Ok(Motor {
        target_position: unit(position),
        target_velocity: unit(velocity),
        stiffness,
        damping: joint.damping,
        max_force,
    })
}

/// The kind of `joint`, its angles in radians.
///
/// # Errors
/// `ATL-PHYS-0006` for a kind that is not one of [`JOINT_KINDS`], or a bad motor.
fn kind_of(joint: &Joint) -> Result<JointKind> {
    let limits = joint.limited.then_some([joint.min, joint.max]);
    Ok(match joint.kind.as_str() {
        "fixed" => JointKind::Fixed,
        "ball" => JointKind::Spherical,
        "hinge" => JointKind::Revolute {
            axis: joint.axis,
            limits: limits.map(|range| range.map(Real::to_radians)),
            motor: Some(motor_of(joint, Real::to_radians)?),
        },
        "slider" => JointKind::Prismatic {
            axis: joint.axis,
            limits,
            motor: Some(motor_of(joint, |way| way)?),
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
        self.joints.kept.held.len()
    }

    /// The joint of the `Joint` component of `entity`.
    #[must_use]
    pub fn joint_of(&self, entity: Entity) -> Option<JointId> {
        self.joints.kept.held.get(&entity).map(|held| held.joint)
    }

    /// The joints the last step broke, in entity order.
    #[must_use]
    pub fn joints_broken(&self) -> &[JointBroken] {
        &self.joints.broken
    }

    /// Finds the joints that carried more than their `break_force` in the step just made, turns
    /// `broken` on in their components and keeps them for
    /// [`joints_broken`](Self::joints_broken). The next sync takes them out, before the next
    /// step: Rapier's bytes do not hold the links of its islands that a removal leaves to cut,
    /// so a save between two steps must find every joint where the step left it.
    ///
    /// # Errors
    /// A joint the backend does not know.
    pub(crate) fn break_joints(&mut self, world: &mut World) -> Result<()> {
        self.joints.broken.clear();
        let held = self.joints.kept.held.iter();
        let breakable = held.filter(|(_, held)| held.made.break_force > 0.0);
        let (owners, limits): (BTreeMap<_, _>, BTreeMap<_, _>) = breakable
            .map(|(entity, held)| {
                let joint = held.joint;
                (
                    (joint, (*entity, held.other)),
                    (joint, held.made.break_force),
                )
            })
            .unzip();
        let dt = self.backend().settings().dt;
        for one in atlas_physics::broken_joints(self.backend(), &limits, dt)? {
            let Some((entity, other)) = owners.get(&one.joint).copied() else {
                continue;
            };
            if let Some(joint) = world.get_mut::<Joint>(entity) {
                joint.broken = true;
            }
            if let Some(held) = self.joints.kept.held.get_mut(&entity) {
                held.broke = true;
            }
            self.joints.broken.push(JointBroken {
                entity,
                other,
                force: one.force,
            });
        }
        self.joints.broken.sort_by_key(|one| one.entity);
        Ok(())
    }

    /// Puts the joints of a save of this run back, whose bodies are in place again; `world` says
    /// `broken` of each as it did then.
    pub(crate) fn joints_back(&mut self, saved: &Kept, world: &mut World) {
        self.joints.kept.clone_from(saved);
        self.joints.broken.clear();
        for (entity, held) in &self.joints.kept.held {
            let joint = world.get::<Joint>(*entity);
            if joint.is_some_and(|joint| joint.broken != held.broke) {
                if let Some(joint) = world.get_mut::<Joint>(*entity) {
                    joint.broken = held.broke;
                }
            }
        }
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
        asks.extend(self.joints.kept.waiting.keys());
        asks.retain(|entity| !self.joints.kept.held.contains_key(entity));
        let mut open = Vec::with_capacity(asks.len());
        for entity in asks {
            let waiting = self.joints.kept.waiting.remove(&entity).unwrap_or_default();
            let joint = active::<Joint>(world, entity).filter(|joint| !joint.broken);
            if let Some(joint) = joint.cloned() {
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
                Ok(held) => drop(self.joints.kept.held.insert(entity, held)),
                Err(error) => {
                    if !told {
                        self.joints.refusals.push((entity, error));
                    }
                    let told = Some(joint);
                    self.joints
                        .kept
                        .waiting
                        .insert(entity, Waiting { told, other });
                }
            }
        }
        Ok(())
    }

    /// Takes out the joints whose component or one of whose bodies left or changed, except that
    /// a joint takes a new motor and break force in place. They wait from then on: without its
    /// other body the same component is no mistake of the scene, so it is not named for it.
    fn drop_changed(&mut self, world: &World) -> Result<()> {
        let held = self.joints.kept.held.iter();
        let changed = held.filter(|(entity, held)| {
            !self.there(**entity, held) || active::<Joint>(world, **entity) != Some(&held.made)
        });
        let changed: Vec<Entity> = changed.map(|(entity, _)| *entity).collect();
        for entity in changed {
            let Some(mut held) = self.joints.kept.held.remove(&entity) else {
                continue;
            };
            // With one of its bodies the joint left already.
            if self.there(entity, &held) {
                let now = active::<Joint>(world, entity);
                if let Some(now) = now.filter(|now| same_but_motor(now, &held.made)) {
                    if self.turn(held.joint, now).is_ok() {
                        held.made.clone_from(now);
                        self.joints.kept.held.insert(entity, held);
                        continue;
                    }
                }
                self.backend_mut().remove_joint(held.joint)?;
            }
            let waiting = Waiting {
                told: Some(held.made),
                other: Some(held.other),
            };
            self.joints.kept.waiting.insert(entity, waiting);
        }
        Ok(())
    }

    /// Gives the joint in place the motor of `joint`; only a hinge and a slider have one.
    ///
    /// # Errors
    /// Those of [`motor_of`], and of the backend for a bad value.
    fn turn(&mut self, id: JointId, joint: &Joint) -> Result<()> {
        match kind_of(joint)? {
            JointKind::Revolute {
                motor: Some(motor), ..
            }
            | JointKind::Prismatic {
                motor: Some(motor), ..
            } => self.backend_mut().set_joint_motor(id, motor),
            _ => Ok(()),
        }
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
            broke: false,
        })
    }

    /// The backend's raw joint of every entity with a [`Joint`], `None` for one that waits: what
    /// a save keeps.
    #[cfg(feature = "saves")]
    pub(crate) fn saved_joints(&self) -> BTreeMap<(u32, u32), Option<u64>> {
        let key = |entity: &Entity| (entity.index(), entity.generation());
        let held = self.joints.kept.held.iter();
        let waiting = self.joints.kept.waiting.keys();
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
                self.joints
                    .kept
                    .waiting
                    .insert(entity, Waiting { told, other });
                continue;
            };
            let (Some(other), Ok(bodies)) = (other, self.backend().joint_bodies(joint)) else {
                continue;
            };
            // One that broke in the last step of that run is taken out by the next sync here too.
            let broke = made.broken;
            let held = Held {
                joint,
                made: Joint {
                    broken: false,
                    ..made
                },
                other,
                bodies,
                broke,
            };
            if self.there(entity, &held) && claimed.insert(joint) {
                self.joints.kept.held.insert(entity, held);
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
