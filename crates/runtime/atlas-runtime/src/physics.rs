//! Physics in a project run (quality plan P4, the ECS bridge; audit 2026-11-16 AS-26, AS-27):
//! the scene components [`RigidBody`], [`Collider`], [`Colliders`], [`CollisionLayers`],
//! [`Joint`] and [`CharacterController`], registered by every run, and, when the scene has a
//! body or a character at load, the [`Physics`] resource (the Rapier backend through the
//! `PhysicsBackend` trait, its layers the project's `collision.layer_names` and
//! `collision.response`) and two systems that end each tick before transform propagation:
//!
//! 1. [`PHYSICS_SYSTEM`] adds a body for every entity that got a `RigidBody` with a `Collider`
//!    and/or `Colliders` (or a `CharacterController`: a kinematic capsule) and removes the bodies
//!    of entities that lost them or were despawned, makes and removes the joints of the `Joint`
//!    components (PH-12), carries out the teleports the tick's scripts asked for (`teleport`,
//!    L-runtime-42), moves kinematic bodies to their `LocalTransform`, steps the world once (the
//!    run's fixed step), keeps the step's contact and sensor events by entity
//!    ([`Physics::contact_events`], PH-4) and the joints it broke ([`Physics::joints_broken`],
//!    PH-13) and writes the pose of every dynamic body back to its `LocalTransform`; a dynamic
//!    body whose state is not finite after the step is taken out of the world and named once
//!    (`ATL-PHYS-0007`), and a body entity's non-finite `LocalTransform` is put back on its body
//!    and named once (`ATL-SCENE-0018`; EP-5);
//! 2. [`CHARACTER_SYSTEM`] moves every character with the controller of `atlas-physics` from
//!    the tick's `move` and `jump` actions (`TickInput`): `move` x along the entity's right,
//!    y along its forward (-z), at `speed`; `jump` pressed jumps at `jump_speed`; `drop` held goes down
//!    through one-way colliders (PH-14); its queries
//!    see the layers of its mask that its own layers collide with ([`query_mask`]); the
//!    dynamic bodies its walk runs into get the controller's pushes at once, in entity order
//!    (PH-8: a light box moves in the next step, a heavy one is held by its friction). A
//!    character with a [`RootMotion`](crate::RootMotion) walks and turns as its clip does
//!    instead, by the share of its pose that moves it (AN-7). One with a
//!    [`PathFollower`](atlas_scene::PathFollower) walks its path instead (NAV-3).
//!
//! When the project sets `physics.kill_height` or `physics.bounds` (EP-6), the first system
//! starts by removing the dynamic bodies that left the world in the last step, named once
//! (`ATL-PROJECT-0036`), and the second ends by listing the characters out of it in
//! [`OutOfBounds`] for the project's systems (`physics_bounds`).
//!
//! The project's own systems run first (they set kinematic poses, velocities through
//! [`Physics::backend_mut`], or spawn bodies). A body entity under a parent takes part at its
//! world place, its `LocalTransform` composed with its parents' (`physics_frame`), and its
//! colliders have the size its scale and its parents' give them (`physics_scale`; what a shape
//! cannot follow is named once with `ATL-PHYS-0018`). A body's components or scales changed after
//! it was made are read again and the body is made again where it is (`physics_desc`); a static
//! body goes where its entity or a parent of it is moved, and what rests on it wakes. While a body exists the backend's
//! queries are the one source of truth for it ([`Physics::backend`]).
//!
//! ```text
//! { id: "ent_box1", transform: { position: [0.0, 2.0, 0.0] },
//!   RigidBody: { kind: "dynamic", ccd: false },
//!   Collider: { shape: "box", half_extents: { x: 0.5, y: 0.5, z: 0.5 }, radius: 0.0,
//!               half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 } }
//! ```

use std::collections::{BTreeMap, BTreeSet};

use atlas_assets::{bad_physics_material, physics_material_of};
use atlas_core::{err, AtlasError, Diagnostic, Diagnostics, Result};
use atlas_ecs::{Entity, World};
use atlas_input::TickInput;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::errors::{NON_FINITE_BODY, SCALE_IN_PART, UNKNOWN_NAME};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BoxPart, CharacterController as Mover, CharacterMove, CharacterSettings, ColliderDesc,
    Material, OneWay, PhysicsSettings, QueryFilter, Response, ResponseMatrix, Shape,
    SolverSettings,
};
use atlas_scene::{report_non_finite, LocalTransform, PROPAGATE_SYSTEM};
use atlas_sim::{SimContext, System};

use crate::content::{read_text_or_missing, ContentSource};
pub use crate::physics_bounds::OutOfBounds;
use crate::physics_bounds::{characters_out, remove_fallen, Limits};
pub use crate::physics_desc::lock_axes;
use crate::physics_desc::{active, enabled};
pub(crate) use crate::physics_desc::{asks_for_body, wanted, Wanted};

#[cfg(test)]
#[path = "physics_pool_tests.rs"]
mod pool_tests;
#[cfg(feature = "anim")]
use crate::physics_frame::world_vector;
use crate::physics_frame::{local_pose, world_pose};
use crate::physics_world::repair;
pub use crate::physics_world::{Physics, PhysicsSave};
use crate::project::ProjectRun;
pub use crate::script_contacts::{EntityContact, ScriptContact, ScriptPhase};

/// The name of the system that steps the bodies.
pub const PHYSICS_SYSTEM: &str = "physics.step"; // fixed: a system name diagnostics and orders use
/// The name of the system that moves the characters.
pub const CHARACTER_SYSTEM: &str = "physics.characters"; // fixed: a system name diagnostics and orders use

pub use crate::physics_joints::JointBroken;
pub use atlas_scene::{
    CharacterController, Collider, ColliderBox, ColliderPart, Colliders, CollisionLayers, Joint,
    RigidBody,
};

/// The bit mask of the collision layers `list` names (separated by commas): each a name of
/// `names` (the project's `collision.layer_names`; name `k` is layer `k`) or a number from 0 to
/// 31; `empty` for an empty list.
///
/// # Errors
/// `ATL-PHYS-0006` for a layer that is neither, naming it and the known names.
pub fn layer_mask(list: &str, names: &[String], empty: u32) -> Result<u32> {
    let mut listed = list
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .peekable();
    if listed.peek().is_none() {
        return Ok(empty);
    }
    let mut mask = 0_u32;
    for name in listed {
        let layer = names
            .iter()
            .position(|n| n == name)
            .and_then(|k| u32::try_from(k).ok())
            .or_else(|| name.parse::<u32>().ok())
            .filter(|k| *k < u32::BITS)
            .ok_or_else(|| {
                let mut known = names.join(", ");
                known.push_str(if names.is_empty() { "" } else { ", or " });
                known.push_str("a number from 0 to 31 (collision.layer_names)");
                err!(
                    UNKNOWN_NAME,
                    name = name,
                    what = "collision layer",
                    known = known
                )
            })?;
        mask |= 1 << layer;
    }
    Ok(mask)
}

/// The colliders of `parts`, their layers named by `names` (the project's
/// `collision.layer_names`), the surface of each the document its `material` names in
/// `materials`, else its own values.
///
/// # Errors
/// `ATL-PHYS-0006` for a shape that is not `box`, `sphere` or `capsule` or an unknown layer;
/// `ATL-PHYS-0015` for a material that cannot be used ([`PhysicsMaterials::surface`]).
pub fn collider_parts(
    parts: &Colliders,
    names: &[String],
    materials: &PhysicsMaterials,
) -> Result<Vec<ColliderDesc>> {
    parts
        .parts
        .iter()
        .map(|part| {
            let shape = part_shape(part)?;
            let own = Material {
                friction: part.friction,
                restitution: part.restitution,
                density: part.density,
                ..Material::default()
            };
            Ok(ColliderDesc {
                position: part.position,
                rotation: part.rotation,
                material: materials.surface(&part.material, own)?,
                sensor: part.sensor,
                layers: layer_mask(&part.layers, names, 1)?,
                mask: layer_mask(&part.mask, names, u32::MAX)?,
                one_way: one_way_of(part.one_way, part.one_way_direction, part.one_way_angle),
                surface_velocity: part.surface_velocity,
                ..ColliderDesc::new(shape)
            })
        })
        .collect()
}

/// The one-way side of a collider from its three fields (the angle in degrees); `None` when
/// `one_way` is off, whatever the others say.
pub(crate) fn one_way_of(one_way: bool, direction: Vec3, angle: Real) -> Option<OneWay> {
    one_way.then(|| OneWay {
        direction,
        angle: angle.to_radians(),
    })
}

/// The shape of a collider part.
pub(crate) fn part_shape(part: &ColliderPart) -> Result<Shape> {
    Ok(match part.shape.as_str() {
        "box" => Shape::Box {
            half_extents: part.half_extents,
        },
        "sphere" => Shape::Sphere {
            radius: part.radius,
        },
        "capsule" => Shape::Capsule {
            half_height: part.half_height,
            radius: part.radius,
        },
        other => {
            return Err(err!(
                UNKNOWN_NAME,
                name = other,
                what = "collider part shape",
                known = "box, sphere, capsule"
            ))
        }
    })
}

/// The layers and mask of an entity's `CollisionLayers` (layer 0 and every layer without one).
pub(crate) fn layers_of(layers: Option<&CollisionLayers>, names: &[String]) -> Result<(u32, u32)> {
    let Some(layers) = layers else {
        return Ok((1, u32::MAX));
    };
    Ok((
        layer_mask(&layers.layers, names, 1)?,
        layer_mask(&layers.mask, names, u32::MAX)?,
    ))
}

/// The layers a body on `layers` with `mask` sees in a query: those of `mask` that `layers`
/// collide with in `response` (a layer pair that only senses or ignores is left out).
#[must_use]
pub fn query_mask(layers: u32, mask: u32, response: &ResponseMatrix) -> u32 {
    (0..u32::BITS)
        .map(|k| 1_u32 << k)
        .filter(|bit| mask & bit != 0 && response.response(layers, *bit) == Response::Collide)
        .fold(0, |out, bit| out | bit)
}

/// The layers the queries of the character `entity` see: what its walk and its path go round.
///
/// # Errors
/// `ATL-PHYS-0006` for an unknown layer of its `CollisionLayers`.
pub(crate) fn character_mask(world: &World, entity: Entity, physics: &Physics) -> Result<u32> {
    let own = active::<CollisionLayers>(world, entity);
    let (on, mask) = layers_of(own, physics.layer_names())?;
    Ok(query_mask(on, mask, &physics.backend().settings().response))
}

/// The collision shape of a collider.
///
/// # Errors
/// `ATL-PHYS-0006` for a shape name that is not one of the four.
pub fn collider_shape(collider: &Collider) -> Result<Shape> {
    Ok(match collider.shape.as_str() {
        "box" => Shape::Box {
            half_extents: collider.half_extents,
        },
        "sphere" => Shape::Sphere {
            radius: collider.radius,
        },
        "capsule" => Shape::Capsule {
            half_height: collider.half_height,
            radius: collider.radius,
        },
        "boxes" => Shape::Boxes(
            collider
                .boxes
                .iter()
                .map(|b| BoxPart {
                    center: b.center,
                    half_extents: b.half_extents,
                })
                .collect(),
        ),
        other => {
            return Err(err!(
                UNKNOWN_NAME,
                name = other,
                what = "collider shape",
                known = "box, sphere, capsule, boxes"
            ))
        }
    })
}

/// The surface and density of a collider from its own values (its `material` is
/// [`PhysicsMaterials::surface`]'s).
#[must_use]
pub fn collider_material(collider: &Collider) -> Material {
    Material {
        friction: collider.friction,
        restitution: collider.restitution,
        density: collider.density,
        ..Material::default()
    }
}

/// The `physics_material` documents a run's colliders name (PX-2), read once at load, by
/// project path: each one's material, or why it cannot be used (`ATL-PHYS-0015`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhysicsMaterials(BTreeMap<String, std::result::Result<Material, Diagnostic>>);

impl PhysicsMaterials {
    /// The same set, with the document `path` read as `material` (or refused with its error).
    #[must_use]
    pub fn with(mut self, path: &str, material: Result<Material>) -> Self {
        self.0
            .insert(path.to_owned(), material.map_err(|e| e.to_diagnostic()));
        self
    }

    /// How many documents were read (each once, however many colliders name it).
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether no collider named a document.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The material of the document `path`, when it was read and is valid.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<Material> {
        self.0.get(path).and_then(|m| m.as_ref().ok()).copied()
    }

    /// The surface of a collider whose `material` is `path`: `own` (its own values) when
    /// `path` is empty, else the material of the document.
    ///
    /// # Errors
    /// `ATL-PHYS-0015` for a document that is not there, does not read or is out of range, and
    /// for one no collider of the scene named at load (the run reads them then, not later).
    pub fn surface(&self, path: &str, own: Material) -> Result<Material> {
        if path.is_empty() {
            return Ok(own);
        }
        match self.0.get(path) {
            Some(Ok(material)) => Ok(*material),
            Some(Err(refused)) => Err(AtlasError::coded(refused.clone())),
            None => Err(bad_physics_material(
                path,
                "the file",
                "no collider of the scene named it at load, when a run reads its materials",
            )),
        }
    }

    /// Reads every `physics_material` document a collider or a collider part of the `worlds`
    /// names (the run's, and one copy of each prefab: SPN-3),
    /// once each, from `source`.
    ///
    /// # Errors
    /// A failed query of the world (a document that cannot be used is kept as its error).
    pub(crate) fn load(worlds: [&mut World; 2], source: &dyn ContentSource) -> Result<Self> {
        let mut paths = BTreeSet::new();
        for world in worlds {
            world.for_each::<(&Collider,)>(|_, (collider,)| {
                paths.insert(collider.material.clone());
            })?;
            world.for_each::<(&Colliders,)>(|_, (parts,)| {
                paths.extend(parts.parts.iter().map(|part| part.material.clone()));
            })?;
        }
        paths.remove("");
        Ok(paths.into_iter().fold(Self::default(), |set, path| {
            let read = read_material(source, &path);
            set.with(&path, read)
        }))
    }
}

/// The material of the document `path` of `source`.
fn read_material(source: &dyn ContentSource, path: &str) -> Result<Material> {
    match read_text_or_missing(source, path) {
        Ok(Some(text)) => physics_material_of(path, &text),
        Ok(None) => Err(bad_physics_material(
            path,
            "the file",
            "there is no such file in the project",
        )),
        Err(error) => Err(bad_physics_material(path, "the file", &error.to_string())),
    }
}

/// The controller settings of a character (the slope in radians).
#[must_use]
pub fn character_settings(character: &CharacterController) -> CharacterSettings {
    CharacterSettings {
        radius: character.radius,
        half_height: character.half_height,
        skin: character.skin,
        max_step: character.max_step,
        max_slope: character.max_slope.to_radians(),
        snap: character.snap,
        gravity: character.gravity,
        fall_multiplier: character.fall_multiplier,
        up: character.up,
        mass: character.mass,
        push_strength: character.push_strength,
        depenetration_speed: character.depenetration_speed,
    }
}

/// The settings of the world a run builds from the project's physics settings at the step
/// `dt`: the gravity, the layer responses and the solver (`physics.substeps`,
/// `physics.contact_hertz`, `physics.depenetration_speed`, `physics.deep_contact`, where a
/// deep contact of 0 pushes at every point).
///
/// # Errors
/// `ATL-COLL-0003` or `0004` for a layer response that does not read.
pub(crate) fn world_settings(
    project: &atlas_project::ProjectPhysics,
    dt: Real,
) -> Result<PhysicsSettings> {
    let [x, y, z] = project.gravity;
    let solver = &project.solver;
    Ok(PhysicsSettings {
        dt,
        gravity: Vec3::new(x as Real, y as Real, z as Real),
        response: ResponseMatrix::parse(&project.layer_names, &project.response)?,
        solver: SolverSettings {
            substeps: solver.substeps,
            contact_hertz: solver.contact_hertz as Real,
            depenetration_speed: solver.depenetration_speed as Real,
            deep_contact: (solver.deep_contact > 0.0).then_some(solver.deep_contact as Real),
        },
        ..PhysicsSettings::default()
    })
}
/// An error about one entity, naming it so the run's line gives its scene id.
pub(crate) fn about(entity: Entity, error: &AtlasError) -> AtlasError {
    AtlasError::InvalidArgument(format!("the body of {entity:?}: {error}"))
}

/// The slot spelling of an entity (`3v1`), which a project run shows as its scene id.
pub(crate) fn slot(entity: Entity) -> String {
    format!("{}v{}", entity.index(), entity.generation())
}

/// Names each body entity whose local transform was refused (`ATL-SCENE-0018`), once.
fn name_refused(
    diagnostics: &Diagnostics,
    tick: u64,
    physics: &mut Physics,
    refused: &[(Entity, &str)],
) {
    for (entity, what) in refused {
        if physics.first_refusal(*entity) {
            report_non_finite(diagnostics, *entity, what, tick);
        }
    }
}

/// Names each body taken out of the physics world (`ATL-PHYS-0007`).
fn name_quarantined(diagnostics: &Diagnostics, tick: u64, quarantined: &[(Entity, &str)]) {
    for (entity, what) in quarantined {
        let at = slot(*entity);
        diagnostics.report(
            Diagnostic::new(
                &NON_FINITE_BODY,
                &[
                    ("entity", at.clone()),
                    ("tick", tick.to_string()),
                    ("what", (*what).to_owned()),
                ],
            )
            .with_context("tick", tick.to_string())
            .with_subject(format!("entity:{at}")),
        );
    }
}

/// Names each entity whose colliders follow its scale only in part (`ATL-PHYS-0018`),
/// each entity refused a body after the first one, which is the error of the system, and each
/// entity refused a joint.
fn name_made(diagnostics: &Diagnostics, tick: u64, physics: &mut Physics) {
    let refused = physics.take_refusals();
    for (entity, error) in refused.into_iter().chain(physics.take_joint_refusals()) {
        diagnostics.report(
            error
                .to_diagnostic()
                .with_context("tick", tick.to_string())
                .with_subject(format!("entity:{}", slot(entity))),
        );
    }
    for (entity, loss) in physics.take_losses() {
        let at = slot(entity);
        let values = [("entity", at.clone()), ("reason", loss.text().to_owned())];
        diagnostics.report(
            Diagnostic::new(&SCALE_IN_PART, &values)
                .with_context("tick", tick.to_string())
                .with_subject(format!("entity:{at}")),
        );
    }
}

fn step_bodies(ctx: &mut SimContext<'_>) -> Result<()> {
    let (diagnostics, tick) = (ctx.diagnostics, ctx.tick);
    let limits = ctx.resources.get::<Limits>().copied();
    let world = &mut *ctx.world;
    let physics = ctx
        .resources
        .get_mut::<Physics>()
        .ok_or_else(|| AtlasError::NotFound("the physics world of the run".to_owned()))?;
    if let Some(Limits(bounds)) = limits {
        remove_fallen(world, physics, &bounds, diagnostics, tick)?;
    }
    physics.follow_entities(world)?;
    let wanted = wanted(world, physics)?;
    let jointed = physics.joint_scan(world)?;
    let made = physics.sync(world, wanted)?;
    physics.sync_joints(world, jointed)?;
    name_made(diagnostics, tick, physics);
    physics.apply_queued(world)?;
    let (mut refused, mut quarantined) = (Vec::new(), Vec::new());
    physics.push_targets(world, &mut refused)?;
    physics.backend_mut().step()?;
    physics.forward_events();
    physics.break_joints(world)?;
    physics.write_back(world, &mut refused, &mut quarantined)?;
    name_quarantined(diagnostics, tick, &quarantined);
    name_refused(diagnostics, tick, physics, &refused);
    made.map_or(Ok(()), Err)
}

fn move_characters(ctx: &mut SimContext<'_>) -> Result<()> {
    let (walk, jump, drop) =
        ctx.resources
            .get::<TickInput>()
            .map_or(([0.0; 2], false, false), |input| {
                let (jump, drop) = (input.pressed("jump"), input.down("drop"));
                (input.vector("move"), jump, drop)
            });
    let (dt, diagnostics, tick) = (ctx.dt, ctx.diagnostics, ctx.tick);
    // How the animation moves each character that follows its clip (AN-7).
    #[cfg(feature = "anim")]
    let roots = crate::anim_root::motions(ctx.resources);
    #[cfg(feature = "nav")]
    let paths = crate::nav_follow::velocities(ctx.resources);
    let limits = ctx.resources.get::<Limits>().copied();
    let world = &mut *ctx.world;
    let physics = ctx
        .resources
        .get_mut::<Physics>()
        .ok_or_else(|| AtlasError::NotFound("the physics world of the run".to_owned()))?;
    let characters = physics.character_entities();
    let mut placed: Vec<(Entity, Vec3)> = Vec::with_capacity(characters.len());
    let mut refused = Vec::new();
    for entity in characters {
        let on = enabled::<CharacterController>(world, entity)
            && enabled::<LocalTransform>(world, entity);
        // A local transform a system made non-finite is refused: back on the character's
        // place, facing as before (or along the axes when its rotation was the bad part).
        let at = physics
            .character(entity)
            .map(|state| local_pose(world, entity, state.position, Quat::IDENTITY).0);
        if let (true, Some(local), Some(at)) = (on, world.get_mut::<LocalTransform>(entity), at) {
            if let Some(what) = local.non_finite_part() {
                let rotation = local.0.rotation;
                let rotation = if rotation.is_finite() {
                    rotation
                } else {
                    Quat::IDENTITY
                };
                repair(local, at, rotation);
                refused.push((entity, what));
            }
        }
        let (true, Some(character), Some(local)) = (
            on,
            world.get::<CharacterController>(entity),
            world.get::<LocalTransform>(entity),
        ) else {
            continue;
        };
        let Some((body, mut state)) = physics.character_of(entity) else {
            continue;
        };
        let rotation = world_pose(world, entity, &local.0).1;
        let mover = Mover::new(character_settings(character)).map_err(|e| about(entity, &e))?;
        let along = rotation * Vec3::X * walk[0] as Real + rotation * Vec3::NEG_Z * walk[1] as Real;
        let velocity = along * character.speed;
        #[cfg(feature = "anim")]
        let velocity = roots.get(&entity).map_or(velocity, |root| {
            let way = world_vector(world, entity, &local.0, root.dt_pos);
            velocity * (1.0 - root.weight) + way / dt as Real
        });
        // A follower walks its path (NAV-3) and does not hear the input.
        #[cfg(feature = "nav")]
        let (velocity, jump, drop) = paths
            .get(&entity)
            .map_or((velocity, jump, drop), |path| (*path, false, false));
        let wanted = CharacterMove {
            velocity,
            jump_speed: if jump { character.jump_speed } else { 0.0 },
            drop,
        };
        let filter = QueryFilter {
            exclude: Some(body),
            mask: character_mask(world, entity, physics).map_err(|e| about(entity, &e))?,
            ..QueryFilter::default()
        };
        let pushes = mover
            .step(physics.backend(), &mut state, wanted, dt as Real, filter)
            .map_err(|e| about(entity, &e))?;
        // Between steps: the bodies it walked into move in the next step.
        for push in pushes {
            push.apply(physics.backend_mut())?;
        }
        physics
            .backend_mut()
            .set_kinematic_target(body, state.position, mover.rotation())?;
        physics.set_character(entity, state);
        placed.push((entity, state.position));
    }
    name_refused(diagnostics, tick, physics, &refused);
    if let Some(Limits(bounds)) = limits {
        let out = characters_out(&bounds, &placed);
        if let Some(list) = ctx.resources.get_mut::<OutOfBounds>() {
            list.set(out);
        }
    }
    #[cfg(feature = "anim")]
    crate::anim_root::turn(world, &placed, &roots);
    for (entity, position) in placed {
        let position = local_pose(world, entity, position, Quat::IDENTITY).0;
        if let Some(local) = world.get_mut::<LocalTransform>(entity) {
            local.0.translation = position;
        }
    }
    Ok(())
}

/// The workers of the pool the run's physics world steps in (its backend's own pool).
pub(crate) struct PhysicsThreads(usize);

/// Adds the [`Physics`] resource and the two physics systems to `sim` when its world holds a
/// [`RigidBody`] or a [`CharacterController`], or one of the prefabs a run may spawn does
/// (`prefabs`, one copy of each); a run without either runs no physics system.
/// The world is made with the project's physics settings (`atlas_project::physics_settings`:
/// the backend, Rapier today, the gravity and the solver, [`world_settings`]) at the run's step,
/// and steps in a pool of its own with as many workers as the run ([`ProjectRun::physics_threads`]).
/// Its world bounds (`physics.kill_height`, `physics.bounds`), when set, are kept with an empty
/// [`OutOfBounds`]. The `physics_material` documents the colliders of both name are read from
/// `source` once each ([`PhysicsMaterials`]).
///
/// # Errors
/// A failed query of the world; `ATL-PHYS-0002` for a gravity that is not finite.
pub(crate) fn add_physics(
    sim: &mut atlas_sim::Simulation,
    project: &atlas_project::ProjectPhysics,
    source: &dyn ContentSource,
    prefabs: &mut World,
) -> Result<()> {
    let mut any = false;
    for world in [&mut sim.world, &mut *prefabs] {
        world.for_each::<(&RigidBody,)>(|_, _| any = true)?;
        world.for_each::<(&CharacterController,)>(|_, _| any = true)?;
    }
    if !any {
        return Ok(());
    }
    let settings = world_settings(project, sim.step_seconds() as Real)?;
    // The world steps in a pool of its own as large as the run's (`boot.threads`), never in
    // the run's pool or rayon's global one (PH-9b, L-physics-33).
    let (backend, threads) = match project.backend {
        atlas_project::PhysicsEngine::Rapier => {
            let rapier = RapierBackend::with_threads(settings, sim.jobs().threads())?;
            let threads = rapier.step_threads();
            (Box::new(rapier), threads)
        }
    };
    sim.resources.insert(PhysicsThreads(threads));
    let names = project
        .layer_names
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .collect();
    let materials = PhysicsMaterials::load([&mut sim.world, prefabs], source)?;
    sim.resources.insert(
        Physics::new(backend)
            .with_layer_names(names)
            .with_materials(materials),
    );
    if project.bounds.is_set() {
        sim.resources.insert(Limits(project.bounds));
        sim.resources.insert(OutOfBounds::default());
    }
    sim.add(
        System::new(PHYSICS_SYSTEM, step_bodies)
            .in_group(crate::project::WORLD_GROUP)
            .before(PROPAGATE_SYSTEM)
            .priority(i32::MIN + 2),
    );
    sim.add(
        System::new(CHARACTER_SYSTEM, move_characters)
            .in_group(crate::project::WORLD_GROUP)
            .after(PHYSICS_SYSTEM)
            .before(PROPAGATE_SYSTEM),
    );
    Ok(())
}

impl ProjectRun {
    /// The physics world of the run (`None` when the scene had no body or character at load).
    #[must_use]
    pub fn physics(&self) -> Option<&Physics> {
        self.host.sim().resources.get::<Physics>()
    }

    /// The workers of the pool the run's physics world steps in: the run's threads with
    /// Rapier's `parallel` (`atlas_physics::rapier::PARALLEL`), 1 without it; `None` without a
    /// physics world. The pool is the world's own, so runs stepped at once never share it.
    #[must_use]
    pub fn physics_threads(&self) -> Option<usize> {
        let sim = self.host.sim();
        sim.resources.get::<Physics>()?;
        sim.resources.get::<PhysicsThreads>().map(|t| t.0)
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
