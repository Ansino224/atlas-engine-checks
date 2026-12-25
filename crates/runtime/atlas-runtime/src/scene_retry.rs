//! Live reload through the loads of a run. A model or picture that failed is tried again when
//! its file changes (L-runtime-71): live reload of a file a failed load named (or a file beside a
//! model that failed) loads it again, and the entities drawn with the marker in its place wait
//! for their parts again. In a run that loads in the background a changed file is read again on
//! the worker as well (L-studio-123): the entities that draw it keep their version until the new
//! one is there, and the version it replaced leaves the run once nothing draws it.

use atlas_core::Result;
use atlas_ecs::World;
use atlas_reflect::Value;
use atlas_scene_render::{mesh_files, Kind, MESH};

use super::{find_again, Made, SceneMeshes, Waiting};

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
        self.wait_again(&failed, world)
    }

    /// Live reload of `path` in a run that loads in the background: the models and pictures made
    /// from it (and those that failed which it may mend) are read again on the worker, and the
    /// entities that draw one wait for the new version with the parts they have. A material made
    /// from it is made again here, as in a run that loads in place.
    ///
    /// # Errors
    /// The loader's error for a material, or a failed query of the entities.
    pub(super) fn reload_on_worker(&mut self, path: &str, world: &mut World) -> Result<()> {
        let mut files = self.loader.dependents(path);
        files.push(path.to_owned());
        files.extend(self.loads.failed_by(path));
        let (loader, library) = (&mut self.loader, &mut self.library);
        self.loads.changed(loader, library, path, &|_| true);
        let materials: Vec<String> = (self.loader.dependents(path).into_iter())
            .filter(|file| self.loads.kind(file) == Some(Kind::Material))
            .collect();
        for material in &materials {
            self.loader.reload(&mut self.library, material)?;
        }
        self.wait_again(&files, world)
    }

    /// Has the entities whose `Mesh` names one of `files` (made in the run, or of the scene) wait
    /// for their parts again; each keeps the parts it has until then.
    fn wait_again(&mut self, files: &[String], world: &mut World) -> Result<()> {
        let uses = |fields: &[(String, Value)]| {
            atlas_scene_render::field(fields, MESH).is_some_and(|mesh| {
                mesh_files(mesh)
                    .into_iter()
                    .any(|(p, _)| files.iter().any(|f| f == p))
            })
        };
        let mut again = Vec::new();
        world.for_each::<(&Made,)>(|entity, (made,)| {
            let fields = made.fields();
            if uses(&fields) {
                again.push((Some(entity), fields, None));
            }
        })?;
        let scene = self.meshed.iter().filter(|(_, fields)| uses(fields));
        again.extend(scene.map(|(id, fields)| (None, fields.clone(), Some(id.clone()))));
        for (entity, fields, entry) in again {
            let waits = |w: &Waiting| w.entry == entry && (entry.is_some() || w.entity == entity);
            if !self.waiting.iter().any(waits) {
                self.waiting.push(Waiting {
                    entity,
                    fields,
                    entry,
                    again: true,
                    staged: Vec::new(),
                });
            }
        }
        find_again(&mut self.waiting, world);
        Ok(())
    }

    /// Takes out of the run the versions a reload on the worker replaced that nothing draws any
    /// more; one still drawn is asked about again at the next pass.
    pub(super) fn forget_reloaded(&mut self, world: &mut World) {
        if !self.replacing {
            return;
        }
        let Ok(drawn) = self.drawn_names(world) else {
            return;
        };
        self.loader
            .forget_replaced(&mut self.library, &|name| drawn.contains(name));
        self.table.forget_missing(&self.library);
        self.replacing = self.loader.replacing();
    }
}
