//! The entities made in a run whose look or model changed since their parts were resolved: what the
//! pass after a tick has to do ([`SceneMeshes::resolve_made`]). A chunk that nothing wrote since a
//! pass found nothing in it is not compared again.
//!
//! [`SceneMeshes::resolve_made`]: crate::scene_draw::SceneMeshes::resolve_made

use std::any::TypeId;

use atlas_ecs::{ChunkKey, ChunkView, Entity, Timeline, World};
use atlas_reflect::{Reflect as _, Value};
use atlas_scene::{Look, Mesh};
use atlas_scene_render::{LOOK, MESH};

use crate::extract::{column, written_since};
use crate::Drawable;

/// The look components an entity made in a run carried when its parts were resolved (SPN-2):
/// kept on the entity, beside its [`Drawable`], so the pass after a tick compares row by row.
/// Neither saved nor hashed: a loaded world is resolved again.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Made {
    look: Option<Look>,
    mesh: Option<Mesh>,
}

impl Made {
    /// The fields a scene entity with these components has.
    pub(crate) fn fields(&self) -> Vec<(String, Value)> {
        let look = self.look.as_ref().map(|l| (LOOK.to_owned(), l.to_value()));
        let mesh = self.mesh.as_ref().map(|m| (MESH.to_owned(), m.to_value()));
        look.into_iter().chain(mesh).collect()
    }
}

/// What the pass after a tick found: the entities to resolve (with whether they were resolved
/// before), those that lost their look, and how many were resolved before and still are.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Found {
    pub(crate) new: Vec<(Entity, Made, bool)>,
    pub(crate) lost: Vec<Entity>,
    pub(crate) kept: usize,
}

/// The chunks in which the last pass found nothing to do, each with how many of its entities were
/// resolved before.
#[derive(Clone, Debug, Default)]
pub(crate) struct Looks {
    timeline: Option<Timeline>,
    /// The tick of the world at the last pass.
    at: u64,
    /// By the place of the chunk in the world.
    settled: Vec<(ChunkKey, usize)>,
    /// How many chunks the last pass compared.
    #[cfg(test)]
    compared: usize,
}

impl Looks {
    /// Reads the chunks of `world` with a look that were written since the last call, and those
    /// where the last call found something.
    pub(crate) fn find(&mut self, world: &World) -> Found {
        let ids = [
            TypeId::of::<Look>(),
            TypeId::of::<Mesh>(),
            TypeId::of::<Made>(),
        ];
        let timeline = world.timeline();
        let known = std::mem::take(&mut self.settled);
        let known = if self.timeline.as_ref() == Some(&timeline) {
            known
        } else {
            Vec::new()
        };
        let mut known = known.into_iter().peekable();
        let mut found = Found::default();
        #[cfg(test)]
        {
            self.compared = 0;
        }
        for chunk in world.chunk_views() {
            if !chunk.type_ids().iter().any(|id| ids.contains(id)) {
                continue;
            }
            // The chunks come by their place: one that is passed over is gone.
            let key = chunk.key();
            while known.next_if(|(k, _)| *k < key).is_some() {}
            let settled = known.next_if(|(k, _)| *k == key);
            let settled = settled.filter(|_| !written_since(&chunk, &ids, self.at));
            if let Some((_, kept)) = settled {
                found.kept += kept;
                self.settled.push((key, kept));
                continue;
            }
            #[cfg(test)]
            {
                self.compared += 1;
            }
            let before = (found.new.len(), found.lost.len(), found.kept);
            found.compare(&chunk);
            if (found.new.len(), found.lost.len()) == (before.0, before.1) {
                self.settled.push((key, found.kept - before.2));
            }
        }
        self.at = world.tick();
        self.timeline = Some(timeline);
        found
    }

    /// How many chunks the last pass compared.
    #[cfg(test)]
    pub(crate) fn compared(&self) -> usize {
        self.compared
    }
}

impl Found {
    /// Compares the rows of `chunk`.
    fn compare(&mut self, chunk: &ChunkView<'_>) {
        let (looks, meshes) = (column::<Look>(chunk), column::<Mesh>(chunk));
        let known = column::<Made>(chunk);
        if looks.is_none() && meshes.is_none() {
            if known.is_some() {
                self.lost.extend_from_slice(chunk.entities());
            }
            return;
        }
        let drawn = column::<Drawable>(chunk).is_some();
        for (row, entity) in chunk.entities().iter().enumerate() {
            // A component switched off (CE-1) draws nothing, as if it were not there.
            let on = |id| !chunk.is_disabled(id, row);
            let look = looks.and_then(|l| l.get(row));
            let look = look.filter(|_| on(TypeId::of::<Look>()));
            let mesh = meshes.and_then(|m| m.get(row));
            let mesh = mesh.filter(|_| on(TypeId::of::<Mesh>()));
            let before = known.and_then(|k| k.get(row));
            self.kept += usize::from(before.is_some());
            let same = before.is_some_and(|k| k.look.as_ref() == look && k.mesh.as_ref() == mesh);
            if !(drawn && same) {
                let now = Made {
                    look: look.cloned(),
                    mesh: mesh.cloned(),
                };
                self.new.push((*entity, now, before.is_some()));
            }
        }
    }
}

#[cfg(test)]
#[path = "scene_found_tests.rs"]
mod tests;
