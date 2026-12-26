//! The limits of a run's world (EP-6 of `engine-pitfalls.md`, L-runtime-36): the project's
//! `physics.kill_height` and `physics.bounds` ([`atlas_project::WorldBounds`]). While one is set
//! the run keeps them as a resource and
//!
//! - at the start of each physics step, before the sync, every dynamic body entity whose place
//!   is out of the world is despawned with its descendants and named once (`ATL-PROJECT-0036`,
//!   with its scene id); the sync of the same step then takes its body out of the world;
//! - after the characters move, [`OutOfBounds`] lists the characters that are out of the world.
//!   A character is never removed: the project's systems read the list in the next tick (they
//!   run before the physics) and decide (a respawn, a teleport, a defeat).
//!
//! Static and kinematic bodies are never removed (the project places them). A project that sets
//! neither key has no resource and no check: its run is exactly the run without this file.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{Diagnostic, Diagnostics, Result};
use atlas_ecs::{Entity, World};
use atlas_math::Vec3;
use atlas_project::errors::OUT_OF_WORLD;
use atlas_project::WorldBounds;
use atlas_scene::{LocalTransform, Parent};

use crate::physics::RigidBody;
use crate::physics_world::Physics;
use crate::project::SceneId;

/// The characters that were out of the world (below the project's `physics.kill_height` or
/// outside its `physics.bounds`) after the last tick's move, in entity order; replaced every
/// tick, listed again every tick while they stay out. Only a run whose project sets one of the
/// limits has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutOfBounds {
    characters: Vec<Entity>,
}

impl OutOfBounds {
    /// The characters out of the world, in entity order.
    #[must_use]
    pub fn characters(&self) -> &[Entity] {
        &self.characters
    }

    /// Replaces the list.
    pub(crate) fn set(&mut self, characters: Vec<Entity>) {
        self.characters = characters;
    }
}

/// The limits of the run's world, a resource only while the project sets one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits(pub(crate) WorldBounds);

/// A place in the numbers of the settings.
pub(crate) fn place(at: Vec3) -> [f64; 3] {
    at.to_array().map(f64::from)
}

/// Despawns every dynamic body entity of `physics` (not a character) whose `LocalTransform` is
/// out of the world of `bounds`, with its descendants, and names each once (`ATL-PROJECT-0036`)
/// at `tick`, in entity order.
///
/// # Errors
/// A failed query of the world.
pub(crate) fn remove_fallen(
    world: &mut World,
    physics: &Physics,
    bounds: &WorldBounds,
    diagnostics: &Diagnostics,
    tick: u64,
) -> Result<()> {
    let mut dynamic = Vec::new();
    world.for_each::<(&RigidBody, &LocalTransform)>(|entity, (body, local)| {
        if body.kind == "dynamic"
            && physics.body_of(entity).is_some()
            && physics.character(entity).is_none()
        {
            dynamic.push((entity, local.0));
        }
    })?;
    let mut out = Vec::new();
    for (entity, local) in dynamic {
        // A body under a parent is out by its place in the world.
        let at = crate::physics_frame::world_pose(world, entity, &local).0;
        if let Some(exit) = bounds.outside(place(at)) {
            out.push((entity, exit, at));
        }
    }
    if out.is_empty() {
        return Ok(());
    }
    out.sort_by_key(|(entity, ..)| *entity);
    let doomed = with_descendants(world, out.iter().map(|(entity, ..)| *entity))?;
    for (entity, exit, at) in &out {
        let name = world
            .get::<SceneId>(*entity)
            .map_or_else(|| slot(*entity), |id| id.0.clone());
        diagnostics.report(
            Diagnostic::new(
                &OUT_OF_WORLD,
                &[
                    ("entity", name.clone()),
                    ("what", exit.name().to_owned()),
                    ("tick", tick.to_string()),
                    ("at", format!("[{:?}, {:?}, {:?}]", at.x, at.y, at.z)),
                ],
            )
            .with_context("tick", tick.to_string())
            .with_context("entity", name.clone())
            .with_subject(format!("entity:{name}")),
        );
    }
    for entity in doomed {
        world.despawn(entity);
    }
    Ok(())
}

/// The slot spelling of an entity (`3v1`), for one without a scene id.
fn slot(entity: Entity) -> String {
    format!("{}v{}", entity.index(), entity.generation())
}

/// `roots` and every entity below them through `Parent`, in entity order.
fn with_descendants(
    world: &mut World,
    roots: impl Iterator<Item = Entity>,
) -> Result<BTreeSet<Entity>> {
    let mut children: BTreeMap<Entity, Vec<Entity>> = BTreeMap::new();
    world.for_each::<(&Parent,)>(|entity, (parent,)| {
        children.entry(parent.0).or_default().push(entity);
    })?;
    let mut all = BTreeSet::new();
    let mut open: Vec<Entity> = roots.collect();
    while let Some(entity) = open.pop() {
        if all.insert(entity) {
            if let Some(below) = children.get(&entity) {
                open.extend(below);
            }
        }
    }
    Ok(all)
}

/// The characters among `placed` (entity and place after its move) that are out of the world
/// of `bounds`, in the order given.
pub(crate) fn characters_out(bounds: &WorldBounds, placed: &[(Entity, Vec3)]) -> Vec<Entity> {
    placed
        .iter()
        .filter(|(_, at)| bounds.outside(place(*at)).is_some())
        .map(|(entity, _)| *entity)
        .collect()
}
