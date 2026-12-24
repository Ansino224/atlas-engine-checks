//! What the body entities of a run ask the physics world for (the ECS bridge of
//! [`physics`](crate::physics)): the description of each entity's body from its components, at
//! its world place ([`world_pose`]), found through the change ticks of the chunks.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{err, Result};
use atlas_ecs::{Component, Entity, Query, World};
use atlas_math::Vec3;
use atlas_physics::errors::UNKNOWN_NAME;
use atlas_physics::{Axes, BodyDesc, BodyKind, CharacterController as Mover, ColliderDesc, Mass};
use atlas_scene::LocalTransform;

use crate::physics::{
    character_settings, collider_material, collider_parts, collider_shape, layers_of, one_way_of,
    part_shape, CharacterController, Collider, Colliders, CollisionLayers, Physics, RigidBody,
};
use crate::physics_frame::world_pose;
use crate::physics_scale::{scales, uneven_parent, Loss, Stretch};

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
pub(crate) fn active<T: Component>(world: &World, entity: Entity) -> Option<&T> {
    world
        .get::<T>(entity)
        .filter(|_| enabled::<T>(world, entity))
}

/// The body of a `RigidBody` entity: its `Collider` (on the layers of its `CollisionLayers`)
/// and then the parts of its `Colliders`, on the layers and with the materials of `physics`,
/// each with the size the entity's scales give it.
fn body_desc(world: &World, entity: Entity, physics: &Physics) -> Result<Option<BodyDesc>> {
    let (Some(body), Some(local)) = (
        active::<RigidBody>(world, entity),
        active::<LocalTransform>(world, entity),
    ) else {
        return Ok(None);
    };
    let layers = active::<CollisionLayers>(world, entity);
    let (on, mask) = layers_of(layers, physics.layer_names())?;
    let mut colliders = Vec::new();
    let materials = physics.materials();
    if let Some(collider) = active::<Collider>(world, entity) {
        colliders.push(ColliderDesc {
            material: materials.surface(&collider.material, collider_material(collider))?,
            layers: on,
            mask,
            one_way: one_way_of(
                collider.one_way,
                collider.one_way_direction,
                collider.one_way_angle,
            ),
            surface_velocity: collider.surface_velocity,
            ..ColliderDesc::new(collider_shape(collider)?)
        });
    }
    if let Some(parts) = active::<Colliders>(world, entity) {
        colliders.extend(collider_parts(parts, physics.layer_names(), materials)?);
    }
    if let Some(stretch) = Stretch::of(world, entity, &local.0) {
        for collider in &mut colliders {
            stretch.apply(collider)?;
        }
    }
    let (position, rotation) = world_pose(world, entity, &local.0);
    let mut desc = BodyDesc::with_colliders(kind_of(&body.kind)?, colliders, position);
    desc.rotation = rotation;
    desc.ccd = body.ccd;
    if body.mass > 0.0 {
        desc.mass = Mass::Total(body.mass);
    }
    desc.gravity_scale = body.gravity_scale;
    desc.linear_damping = body.linear_damping;
    desc.angular_damping = body.angular_damping;
    desc.can_sleep = body.can_sleep;
    desc.lock_position = lock_axes(&body.lock_position)?;
    desc.lock_rotation = lock_axes(&body.lock_rotation)?;
    desc.contact_events = layers.is_some_and(|l| l.contact_events);
    Ok(Some(desc))
}

/// Why the colliders of the body of `entity` follow its scales only in part, if they do.
pub(crate) fn loss_of(world: &World, entity: Entity) -> Option<Loss> {
    let body = active::<RigidBody>(world, entity)?;
    let local = active::<LocalTransform>(world, entity)?.0;
    let stretch = Stretch::of(world, entity, &local)?;
    let own = active::<Collider>(world, entity)
        .and_then(|collider| collider_shape(collider).ok())
        .map(ColliderDesc::new);
    let parts = active::<Colliders>(world, entity).map_or(&[][..], |c| &c.parts);
    let parts = parts.iter().filter_map(|part| {
        let mut desc = ColliderDesc::new(part_shape(part).ok()?);
        desc.rotation = part.rotation;
        Some(desc)
    });
    let lost = own
        .into_iter()
        .chain(parts)
        .filter_map(|mut collider| stretch.apply(&mut collider).ok()?)
        .max();
    let turns = body.kind != "static"
        && scales(world, entity, local.scale).is_some_and(|scales| uneven_parent(&scales));
    lost.max(turns.then_some(Loss::Turning))
}

/// The world axes `list` names (`x`, `y`, `z`, separated by commas; empty: none), for a
/// `RigidBody`'s `lock_position` and `lock_rotation`.
///
/// # Errors
/// `ATL-PHYS-0006` for anything else, naming it.
pub fn lock_axes(list: &str) -> Result<Axes> {
    let mut axes = Axes::default();
    for name in list.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        match name {
            "x" => axes.x = true,
            "y" => axes.y = true,
            "z" => axes.z = true,
            other => {
                return Err(err!(
                    UNKNOWN_NAME,
                    name = other,
                    what = "locked axis",
                    known = "x, y, z"
                ))
            }
        }
    }
    Ok(axes)
}

fn character_desc(
    character: &CharacterController,
    position: Vec3,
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
    let mut desc = BodyDesc::with_colliders(BodyKind::Kinematic, vec![capsule], position);
    desc.rotation = mover.rotation();
    desc.contact_events = layers.is_some_and(|l| l.contact_events);
    Ok(desc)
}

/// The description of a body without its place and motion: what its components made it, so a
/// change of a component that gives the same body rebuilds nothing.
pub(crate) fn made_of(desc: &BodyDesc) -> BodyDesc {
    BodyDesc {
        position: Vec3::ZERO,
        rotation: atlas_math::Quat::IDENTITY,
        linear_velocity: Vec3::ZERO,
        angular_velocity: Vec3::ZERO,
        sleeping: false,
        ..desc.clone()
    }
}

/// What `made` (a description from [`made_of`]) asks for, as text.
pub(crate) fn made_text(character: bool, made: &BodyDesc) -> String {
    let what = if character { "character" } else { "body" };
    format!("{what} {made:?}")
}

/// What an entity asks for, as text: the description without place and motion, or the reason it
/// cannot have a body. Equal texts are the same ask.
pub(crate) fn asked_text(asked: &Result<Wanted>) -> String {
    match asked {
        Ok(Wanted::Body(desc)) => made_text(false, &made_of(desc)),
        Ok(Wanted::Character(desc)) => made_text(true, &made_of(desc)),
        Err(error) => error.to_string(),
    }
}

/// Visits the chunks of `Q`: all of them, or with `since` only those whose `C` column changed
/// at that tick or later.
pub(crate) fn visit<Q: Query, C: Component>(
    world: &mut World,
    since: Option<u64>,
    f: impl FnMut(&[Entity], Q::Slices<'_>),
) -> Result<()> {
    match since {
        Some(since) => world.for_each_chunk_changed::<Q, C>(since, f),
        None => world.for_each_chunk::<Q>(f),
    }
}

/// The entities with a body or refused one in the chunks whose `C` column changed since
/// `since`, those with their `C` turned off too (with `None`, every one with a `C`); a refused
/// one tries again only when its ask changed.
fn touched<C: Component>(
    world: &mut World,
    physics: &Physics,
    since: Option<u64>,
    out: &mut BTreeSet<Entity>,
) -> Result<()> {
    let mut take = |entities: &[Entity]| out.extend(entities.iter().filter(|e| physics.knows(**e)));
    match since {
        // Every body has a transform; asking for `C` would leave out those with it turned off.
        Some(since) => world
            .for_each_chunk_changed::<(&LocalTransform,), C>(since, |entities, _| take(entities)),
        None => world.for_each_chunk::<(&C,)>(|entities, _| take(entities)),
    }
}

/// What `entity` asks for now: the capsule of its character (a character wins over a body) or
/// the body of its components, at its world place.
fn asked_now(world: &World, entity: Entity, physics: &Physics) -> Result<Option<Wanted>> {
    if let (Some(character), Some(local)) = (
        active::<CharacterController>(world, entity),
        active::<LocalTransform>(world, entity),
    ) {
        let position = world_pose(world, entity, &local.0).0;
        let layers = active::<CollisionLayers>(world, entity);
        return character_desc(character, position, layers, physics.layer_names())
            .map(|desc| Some(Wanted::Character(desc)));
    }
    Ok(body_desc(world, entity, physics)?.map(Wanted::Body))
}

/// What the body entities ask for, by entity; a character wins over a body. An entity
/// `physics` does not know yet gets its first description; an entity with a body gets a new
/// one when a component that makes its body changed (`RigidBody`, `Collider`, `Colliders`,
/// `CollisionLayers` or `CharacterController`, written by a system, a script or the Studio) or a
/// scale of it or of a parent changed ([`Physics::follow_entities`](crate::physics::Physics)) and
/// the body it describes is not the one it has, so the sync rebuilds it where it is. Only the
/// chunks changed since the last sync are read (every chunk on the first sync, after a restore,
/// a rewound tick, or while a component is disabled somewhere), and a description is built only
/// for an entity that is new or was changed: the work grows with the new and changed entities,
/// not with all of them.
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
            if let Some(desc) = body_desc(world, entity, physics).transpose() {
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
        let position = world_pose(world, entity, &pose).0;
        let desc = character_desc(&character, position, layers, names).map(Wanted::Character);
        out.insert(entity, desc);
    }
    let changed = physics.changed_since(world);
    let mut edited = BTreeSet::new();
    touched::<RigidBody>(world, physics, changed, &mut edited)?;
    touched::<Collider>(world, physics, changed, &mut edited)?;
    touched::<Colliders>(world, physics, changed, &mut edited)?;
    touched::<CollisionLayers>(world, physics, changed, &mut edited)?;
    touched::<CharacterController>(world, physics, changed, &mut edited)?;
    edited.extend(physics.rescaled());
    for entity in edited {
        if out.contains_key(&entity) || !asks_for_body(world, entity) {
            continue;
        }
        let Some(asked) = asked_now(world, entity, physics).transpose() else {
            continue;
        };
        let same = match (&asked, physics.made(entity)) {
            (Ok(Wanted::Body(desc) | Wanted::Character(desc)), Some(made)) => {
                *made == made_of(desc)
            }
            _ => physics.refused_as(entity) == Some(asked_text(&asked).as_str()),
        };
        if !same {
            out.insert(entity, asked);
        }
    }
    Ok(out)
}

/// Whether component `T` of `entity` is there and enabled.
pub(crate) fn enabled<T: Component>(world: &World, entity: Entity) -> bool {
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
