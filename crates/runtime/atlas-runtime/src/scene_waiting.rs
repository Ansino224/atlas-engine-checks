//! The entities whose models are still loading, or whose uploads are being staged (BL-1, BL-2).

use std::collections::BTreeMap;

use atlas_ecs::{Entity, World};
use atlas_reflect::Value;
use atlas_scene_render::Part;

use crate::project::SceneId;
use crate::scene_draw::made_name;
use crate::scene_kept::draws_the_scenes;
use crate::Drawable;

/// An entity whose model is loading, or whose uploads are being staged.
#[derive(Clone, Debug)]
pub(crate) struct Waiting {
    /// `None`: an entity of the entry scene that is gone; a load may bring it back.
    pub(crate) entity: Option<Entity>,
    /// The `Look` and `Mesh` fields it is drawn from.
    pub(crate) fields: Vec<(String, Value)>,
    /// The scene id of an entity of the entry scene: tick 0 waits for it (BL-2).
    pub(crate) entry: Option<String>,
    /// It has parts and waits for a changed file: no tick waits for it (live reload).
    pub(crate) again: bool,
    /// The pictures staged for it so far (held by the table until its parts come).
    pub(crate) staged: Vec<String>,
}

impl Waiting {
    /// The name the entity goes by in its items and warnings.
    pub(crate) fn name(&self, world: &World) -> String {
        let made = || self.entity.map(|e| made_name(world, e));
        self.entry.clone().or_else(made).unwrap_or_default()
    }

    /// Gives the entity `parts`; one of the entry scene that is gone, or has a look of its own
    /// by now, is left as it is.
    pub(crate) fn show(&self, world: &mut World, parts: Vec<Part>) {
        let Some(entity) = self.entity else {
            return;
        };
        let entry = self.entry.as_deref();
        if entry.is_none_or(|id| draws_the_scenes(world, entity, id)) {
            world.insert(entity, Drawable(parts));
        }
    }
}

/// Finds the entities of the entry scene among `waiting` in `world`, which a load put in place
/// (SV-6).
pub(crate) fn find_again(waiting: &mut [Waiting], world: &World) {
    let mut entries = BTreeMap::new();
    for one in waiting {
        if let Some(id) = one.entry.clone() {
            entries.insert(id, &mut one.entity);
        }
    }
    if entries.is_empty() {
        return;
    }
    for entity in world.iter_entities() {
        let Some(SceneId(id)) = world.get::<SceneId>(entity) else {
            continue;
        };
        if let Some(waits) = entries.get_mut(id) {
            **waits = Some(entity);
        }
    }
}
