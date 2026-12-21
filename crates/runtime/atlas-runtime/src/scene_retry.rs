//! A model or picture that failed is tried again when its file changes (L-runtime-71): live
//! reload of a file a failed load named (or a file beside a model that failed) loads it again,
//! and the entities drawn with the marker in its place wait for their parts again.

use atlas_core::Result;
use atlas_ecs::World;
use atlas_reflect::Value;
use atlas_scene_render::{mesh_files, MESH};

use super::{Made, SceneMeshes, Waiting};

impl SceneMeshes {
    /// Loads again the files that failed which a change of `path` may mend, and has the entities
    /// that use one of them wait for their parts again.
    ///
    /// # Errors
    /// A failed query of the entities made in the run.
    pub(super) fn retry_failed(&mut self, path: &str, world: &mut World) -> Result<()> {
        let failed = self.loads.failed_by(path);
        if failed.is_empty() {
            return Ok(());
        }
        let (loader, library) = (&mut self.loader, &mut self.library);
        self.loads.changed(loader, library, path, &|_| true);
        let uses = |fields: &[(String, Value)]| {
            atlas_scene_render::field(fields, MESH).is_some_and(|mesh| {
                mesh_files(mesh)
                    .into_iter()
                    .any(|(p, _)| failed.iter().any(|f| f == p))
            })
        };
        let mut again = Vec::new();
        world.for_each::<(&Made,)>(|entity, (made,)| {
            let fields = made.fields();
            if uses(&fields) {
                again.push((entity, fields));
            }
        })?;
        for (entity, fields) in self.meshed.values() {
            if uses(fields) {
                again.push((*entity, fields.clone()));
            }
        }
        for (entity, fields) in again {
            if !self.waiting.iter().any(|w| w.entity == entity) {
                self.waiting.push(Waiting {
                    entity,
                    fields,
                    entry: false,
                    staged: Vec::new(),
                });
            }
        }
        Ok(())
    }
}
