//! Physics in a project run (quality plan P4, the ECS bridge; audit 2026-11-16 AS-26, AS-27):
//! the scene components [`RigidBody`], [`Collider`], [`Colliders`], [`CollisionLayers`] and
//! [`CharacterController`], registered by every run, and, when the scene has a body or a
//! character at load, the [`Physics`] resource (the Rapier backend through the
//! `PhysicsBackend` trait, its layers the project's `collision.layer_names` and
//! `collision.response`) and two systems that end each tick before transform propagation:
//!
//! 1. [`PHYSICS_SYSTEM`] adds a body for every entity that got a `RigidBody` with a `Collider`
//!    and/or `Colliders` (or a `CharacterController`: a kinematic capsule) and removes the
//!    bodies of entities that lost them or were despawned, moves kinematic bodies to their
//!    `LocalTransform`, steps the world once (the run's fixed step), keeps the step's contact
//!    and sensor events by entity ([`Physics::contact_events`], PH-4) and writes the pose of
//!    every dynamic body back to its `LocalTransform`; a dynamic body whose state is not
//!    finite after the step is taken out of the world and named once (`ATL-PHYS-0007`), and a
//!    body entity's non-finite `LocalTransform` is put back on its body and named once
//!    (`ATL-SCENE-0018`; EP-5);
//! 2. [`CHARACTER_SYSTEM`] moves every character with the controller of `atlas-physics` from
//!    the tick's `move` and `jump` actions (`TickInput`): `move` x along the entity's right,
//!    y along its forward (-z), at `speed`; `jump` pressed jumps at `jump_speed`; its queries
//!    see the layers of its mask that its own layers collide with ([`query_mask`]); the
//!    dynamic bodies its walk runs into get the controller's pushes at once, in entity order
//!    (PH-8: a light box moves in the next step, a heavy one is held by its friction).
//!
//! The project's own systems run first (they set kinematic poses, velocities through
//! [`Physics::backend_mut`], or spawn bodies). A body entity is a root: its `LocalTransform` is
//! its world pose, and the scale is not applied to the collider. While a body exists the
//! backend's queries are the one source of truth for it ([`Physics::backend`]).
//!
//! ```text
//! { id: "ent_box1", transform: { position: [0.0, 2.0, 0.0] },
//!   RigidBody: { kind: "dynamic", ccd: false },
//!   Collider: { shape: "box", half_extents: { x: 0.5, y: 0.5, z: 0.5 }, radius: 0.0,
//!               half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 } }
//! ```

use std::collections::BTreeMap;

use atlas_core::{err, AtlasError, Diagnostic, Diagnostics, Result};
use atlas_ecs::{Component, Entity, Query, World};
use atlas_input::TickInput;
use atlas_math::{Quat, Real, Transform, Vec3};
use atlas_physics::errors::{NON_FINITE_BODY, UNKNOWN_NAME};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyKind, BoxPart, CharacterController as Mover, CharacterMove, CharacterSettings,
    ColliderDesc, Material, PhysicsSettings, QueryFilter, Response, ResponseMatrix, Shape,
    SolverSettings,
};
use atlas_scene::{report_non_finite, LocalTransform, PROPAGATE_SYSTEM};
use atlas_sim::{SimContext, System};

use crate::physics_world::repair;
pub use crate::physics_world::{EntityContact, Physics, PhysicsSave};

/// The name of the system that steps the bodies.
pub const PHYSICS_SYSTEM: &str = "physics.step"; // fixed: a system name diagnostics and orders use
/// The name of the system that moves the characters.
pub const CHARACTER_SYSTEM: &str = "physics.characters"; // fixed: a system name diagnostics and orders use

pub use atlas_scene::{
    CharacterController, Collider, ColliderBox, ColliderPart, Colliders, CollisionLayers, RigidBody,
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
/// `collision.layer_names`).
///
/// # Errors
/// `ATL-PHYS-0006` for a shape that is not `box`, `sphere` or `capsule` or an unknown layer.
pub fn collider_parts(parts: &Colliders, names: &[String]) -> Result<Vec<ColliderDesc>> {
    parts
        .parts
        .iter()
        .map(|part| {
            let shape = match part.shape.as_str() {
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
            };
            Ok(ColliderDesc {
                position: part.position,
                rotation: part.rotation,
                material: Material {
                    friction: part.friction,
                    restitution: part.restitution,
                    density: part.density,
                },
                sensor: part.sensor,
                layers: layer_mask(&part.layers, names, 1)?,
                mask: layer_mask(&part.mask, names, u32::MAX)?,
                ..ColliderDesc::new(shape)
            })
        })
        .collect()
}

/// The layers and mask of an entity's `CollisionLayers` (layer 0 and every layer without one).
fn layers_of(layers: Option<&CollisionLayers>, names: &[String]) -> Result<(u32, u32)> {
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

/// The surface and density of a collider.
#[must_use]
pub fn collider_material(collider: &Collider) -> Material {
    Material {
        friction: collider.friction,
        restitution: collider.restitution,
        density: collider.density,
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
/// What an entity asks the physics world for.
pub(crate) enum Wanted {
    /// A body of a `RigidBody` and a `Collider`.
    Body(BodyDesc),
    /// The kinematic capsule of a character.
    Character(BodyDesc),
}

fn kind_of(name: &str) -> Result<BodyKind> {
    Ok(match name {
        "static" => BodyKind::Static,
        "dynamic" => BodyKind::Dynamic,
        "kinematic" => BodyKind::Kinematic,
        other => {
            return Err(err!(
                UNKNOWN_NAME,
                name = other,
                what = "body kind",
                known = "static, dynamic, kinematic"
            ))
        }
    })
}

/// Component `T` of `entity` when it is there and enabled.
fn active<T: Component>(world: &World, entity: Entity) -> Option<&T> {
    world
        .get::<T>(entity)
        .filter(|_| enabled::<T>(world, entity))
}

/// The body of a `RigidBody` entity: its `Collider` (on the layers of its `CollisionLayers`)
/// and then the parts of its `Colliders`.
fn body_desc(world: &World, entity: Entity, names: &[String]) -> Result<Option<BodyDesc>> {
    let (Some(body), Some(local)) = (
        active::<RigidBody>(world, entity),
        active::<LocalTransform>(world, entity),
    ) else {
        return Ok(None);
    };
    let layers = active::<CollisionLayers>(world, entity);
    let (on, mask) = layers_of(layers, names)?;
    let mut colliders = Vec::new();
    if let Some(collider) = active::<Collider>(world, entity) {
        colliders.push(ColliderDesc {
            material: collider_material(collider),
            layers: on,
            mask,
            ..ColliderDesc::new(collider_shape(collider)?)
        });
    }
    if let Some(parts) = active::<Colliders>(world, entity) {
        colliders.extend(collider_parts(parts, names)?);
    }
    let pose = &local.0;
    let mut desc = BodyDesc::with_colliders(kind_of(&body.kind)?, colliders, pose.translation);
    desc.rotation = pose.rotation;
    desc.ccd = body.ccd;
    desc.contact_events = layers.is_some_and(|l| l.contact_events);
    Ok(Some(desc))
}

fn character_desc(
    character: &CharacterController,
    pose: &Transform,
    layers: Option<&CollisionLayers>,
    names: &[String],
) -> Result<BodyDesc> {
    let mover = Mover::new(character_settings(character))?;
    let (on, mask) = layers_of(layers, names)?;
    let capsule = ColliderDesc {
        layers: on,
        mask,
        ..ColliderDesc::new(mover.shape())
    };
    let mut desc = BodyDesc::with_colliders(BodyKind::Kinematic, vec![capsule], pose.translation);
    desc.rotation = mover.rotation();
    desc.contact_events = layers.is_some_and(|l| l.contact_events);
    Ok(desc)
}

/// Visits the chunks of `Q`: all of them, or with `since` only those whose `C` column changed
/// at that tick or later.
fn visit<Q: Query, C: Component>(
    world: &mut World,
    since: Option<u64>,
    f: impl FnMut(&[Entity], Q::Slices<'_>),
) -> Result<()> {
    match since {
        Some(since) => world.for_each_chunk_changed::<Q, C>(since, f),
        None => world.for_each_chunk::<Q>(f),
    }
}

/// What the body entities `physics` does not know yet ask for, by entity; a character wins
/// over a body. Only the chunks changed since the last sync are read (every chunk on the first
/// sync, after a restore, a rewound tick, or while a component is disabled somewhere, since
/// enabling one touches no chunk), and a description is built only for an entity that has no
/// body and was not refused: the work grows with the new entities, not with all of them.
pub(crate) fn wanted(
    world: &mut World,
    physics: &Physics,
) -> Result<BTreeMap<Entity, Result<Wanted>>> {
    let since = physics.scan_since(world);
    let names = physics.layer_names();
    let mut fresh = Vec::new();
    visit::<(&RigidBody, &LocalTransform), RigidBody>(world, since, |entities, _| {
        fresh.extend(entities.iter().filter(|e| !physics.knows(**e)));
    })?;
    let mut out = BTreeMap::new();
    for entity in fresh {
        if asks_for_body(world, entity) {
            if let Some(desc) = body_desc(world, entity, names).transpose() {
                out.insert(entity, desc.map(Wanted::Body));
            }
        }
    }
    let mut characters = Vec::new();
    visit::<(&CharacterController, &LocalTransform), CharacterController>(
        world,
        since,
        |entities, (controllers, locals)| {
            for (entity, (character, local)) in entities.iter().zip(controllers.iter().zip(locals))
            {
                if !physics.knows(*entity) {
                    characters.push((*entity, character.clone(), local.0));
                }
            }
        },
    )?;
    for (entity, character, pose) in characters {
        let layers = active::<CollisionLayers>(world, entity);
        let desc = character_desc(&character, &pose, layers, names).map(Wanted::Character);
        out.insert(entity, desc);
    }
    Ok(out)
}

/// Whether component `T` of `entity` is there and enabled.
fn enabled<T: Component>(world: &World, entity: Entity) -> bool {
    world.is_enabled::<T>(entity) == Some(true)
}

/// Whether `entity` asks for a body: a `RigidBody` and a `Collider`, or a
/// `CharacterController`, with a `LocalTransform`, all enabled.
pub(crate) fn asks_for_body(world: &World, entity: Entity) -> bool {
    enabled::<LocalTransform>(world, entity)
        && (enabled::<CharacterController>(world, entity)
            || (enabled::<RigidBody>(world, entity)
                && (enabled::<Collider>(world, entity) || enabled::<Colliders>(world, entity))))
}

/// An error about one entity, naming it so the run's line gives its scene id.
pub(crate) fn about(entity: Entity, error: &AtlasError) -> AtlasError {
    AtlasError::InvalidArgument(format!("the body of {entity:?}: {error}"))
}

/// The slot spelling of an entity (`3v1`), which a project run shows as its scene id.
fn slot(entity: Entity) -> String {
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

fn step_bodies(ctx: &mut SimContext<'_>) -> Result<()> {
    let (diagnostics, tick) = (ctx.diagnostics, ctx.tick);
    let world = &mut *ctx.world;
    let physics = ctx
        .resources
        .get_mut::<Physics>()
        .ok_or_else(|| AtlasError::NotFound("the physics world of the run".to_owned()))?;
    let wanted = wanted(world, physics)?;
    let made = physics.sync(world, wanted)?;
    let (mut refused, mut quarantined) = (Vec::new(), Vec::new());
    physics.push_targets(world, &mut refused)?;
    physics.backend_mut().step()?;
    physics.forward_events();
    physics.write_back(world, &mut refused, &mut quarantined)?;
    name_quarantined(diagnostics, tick, &quarantined);
    name_refused(diagnostics, tick, physics, &refused);
    made.map_or(Ok(()), Err)
}

fn move_characters(ctx: &mut SimContext<'_>) -> Result<()> {
    let (walk, jump) = ctx
        .resources
        .get::<TickInput>()
        .map_or(([0.0; 2], false), |input| {
            (input.vector("move"), input.pressed("jump"))
        });
    let (dt, diagnostics, tick) = (ctx.dt, ctx.diagnostics, ctx.tick);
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
        if let (true, Some(local), Some(state)) = (
            on,
            world.get_mut::<LocalTransform>(entity),
            physics.character(entity),
        ) {
            if let Some(what) = local.non_finite_part() {
                let rotation = local.0.rotation;
                let rotation = if rotation.is_finite() {
                    rotation
                } else {
                    Quat::IDENTITY
                };
                repair(local, state.position, rotation);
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
        let rotation = local.0.rotation;
        let mover = Mover::new(character_settings(character)).map_err(|e| about(entity, &e))?;
        let along = rotation * Vec3::X * walk[0] + rotation * Vec3::NEG_Z * walk[1];
        let wanted = CharacterMove {
            velocity: along * character.speed,
            jump_speed: if jump { character.jump_speed } else { 0.0 },
        };
        let (on, mask) = layers_of(
            active::<CollisionLayers>(world, entity),
            physics.layer_names(),
        )
        .map_err(|e| about(entity, &e))?;
        let filter = QueryFilter {
            exclude: Some(body),
            mask: query_mask(on, mask, &physics.backend().settings().response),
            ..QueryFilter::default()
        };
        let pushes = mover
            .step(physics.backend(), &mut state, wanted, dt, filter)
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
    for (entity, position) in placed {
        if let Some(local) = world.get_mut::<LocalTransform>(entity) {
            local.0.translation = position;
        }
    }
    Ok(())
}

/// Adds the [`Physics`] resource and the two physics systems to `sim` when its world holds a
/// [`RigidBody`] or a [`CharacterController`]; a scene without either runs no physics system.
/// The world is made with the project's physics settings (`atlas_project::physics_settings`:
/// the backend, Rapier today, the gravity and the solver, [`world_settings`]) at the run's step.
///
/// # Errors
/// A failed query of the world; `ATL-PHYS-0002` for a gravity that is not finite.
pub(crate) fn add_physics(
    sim: &mut atlas_sim::Simulation,
    project: &atlas_project::ProjectPhysics,
) -> Result<()> {
    let mut any = false;
    sim.world.for_each::<(&RigidBody,)>(|_, _| any = true)?;
    sim.world
        .for_each::<(&CharacterController,)>(|_, _| any = true)?;
    if !any {
        return Ok(());
    }
    let settings = world_settings(project, sim.step_seconds())?;
    let backend = match project.backend {
        atlas_project::PhysicsEngine::Rapier => Box::new(RapierBackend::new(settings)?),
    };
    let names = project
        .layer_names
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .collect();
    sim.resources
        .insert(Physics::new(backend).with_layer_names(names));
    sim.add(
        System::new(PHYSICS_SYSTEM, step_bodies)
            .before(PROPAGATE_SYSTEM)
            .priority(i32::MIN + 2),
    );
    sim.add(
        System::new(CHARACTER_SYSTEM, move_characters)
            .after(PHYSICS_SYSTEM)
            .before(PROPAGATE_SYSTEM),
    );
    Ok(())
}
