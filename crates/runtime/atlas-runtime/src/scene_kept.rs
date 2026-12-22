//! What the entities of the entry scene draw, by scene id, kept for the whole run (SV-6).
//!
//! The scene's own entities do not carry their `Look` and `Mesh`: their parts are resolved once,
//! from the document, and a save does not hold them. So a load takes them from here, never from
//! the world of the run in progress, where the entity may be gone or changed: a load inside a
//! running game draws what the same load draws in a new process (save-games design 19.2, rule 1).
//! The meshes and pictures of these parts stay in the run's table and library for the same reason.

use std::any::TypeId;
use std::collections::BTreeMap;

use atlas_ecs::{Entity, World};
use atlas_scene::{Look, Mesh};
use atlas_scene_render::Part;

use crate::project::SceneId;
use crate::scene_draw::column;
use crate::Drawable;

/// The parts of the entry scene and the world they were given to.
#[derive(Clone, Debug, Default)]
pub(crate) struct SceneParts {
    parts: BTreeMap<String, Vec<Part>>,
    /// The generation of that world: a load puts another one in its place.
    generation: u64,
}

impl SceneParts {
    /// None yet, for the entities of `world`.
    pub(crate) fn of(world: &World) -> Self {
        Self {
            parts: BTreeMap::new(),
            generation: world.generation(),
        }
    }

    /// Keeps `parts` as what the scene entity `id` draws.
    pub(crate) fn keep(&mut self, id: &str, parts: &[Part]) {
        self.parts.insert(id.to_owned(), parts.to_vec());
    }

    /// Every part kept.
    pub(crate) fn all(&self) -> impl Iterator<Item = &Part> {
        self.parts.values().flatten()
    }

    /// Whether `world` is another one than at the last call.
    pub(crate) fn world_changed(&mut self, world: &World) -> bool {
        std::mem::replace(&mut self.generation, world.generation()) != world.generation()
    }

    /// What the scene says `entity` draws, if it is an entity of the scene that draws something.
    pub(crate) fn drawn_by(&self, world: &World, entity: Entity) -> Option<&[Part]> {
        let id = world.get::<SceneId>(entity)?;
        self.parts.get(&id.0).map(Vec::as_slice)
    }

    /// Gives the entities of `world` the parts of their scene ids that `which` names; an entity
    /// that carries a look of its own is left to it.
    pub(crate) fn give(&self, world: &mut World, which: impl Fn(&str) -> bool) {
        let mut given = Vec::new();
        world.for_each_chunk_view(|chunk| {
            let own = [TypeId::of::<Look>(), TypeId::of::<Mesh>()];
            if own.into_iter().any(|id| chunk.column(id).is_some()) {
                return;
            }
            let ids = column::<SceneId>(&chunk).unwrap_or_default();
            for (entity, id) in chunk.entities().iter().zip(ids) {
                if let Some(parts) = self.parts.get(&id.0).filter(|_| which(&id.0)) {
                    given.push((*entity, parts.clone()));
                }
            }
        });
        for (entity, parts) in given {
            world.insert(entity, Drawable(parts));
        }
    }
}

/// Whether `entity` is the scene entity `id` and carries no look of its own.
pub(crate) fn draws_the_scenes(world: &World, entity: Entity, id: &str) -> bool {
    let own = world.contains::<Look>(entity) || world.contains::<Mesh>(entity);
    !own && world.get::<SceneId>(entity).is_some_and(|s| s.0 == id)
}
