//! The files the viewport's scene is made from and what a change of one makes again (live
//! reload): the models and the pictures on the frame, the materials off it ([`crate::shaders`]).

use atlas_core::AtlasError;
use atlas_project::SceneDoc;
use atlas_scene_render::MaterialRead;

use super::{Models, ViewState};

/// Whether the `Mesh` of `e` names `file`.
fn uses(e: &atlas_project::EntityRow, file: &str) -> bool {
    let mesh = atlas_scene_render::field(&e.fields, atlas_scene_render::MESH);
    let files = mesh.map(atlas_scene_render::mesh_files);
    files.unwrap_or_default().iter().any(|(p, _)| *p == file)
}

impl ViewState {
    /// The models, materials and pictures of `scene` that are made from the file at `path`.
    #[must_use]
    pub fn made_from(&self, scene: &SceneDoc, path: &str) -> Vec<String> {
        let mut made = self.loader.dependents(path);
        if !made.iter().any(|m| m == path) && scene.entities().iter().any(|e| uses(e, path)) {
            made.push(path.to_owned());
        }
        made
    }

    /// Live reload of the file at `path` (one a `Mesh` of `scene` reads): the models that read
    /// it are read again and the picture too, then the entities that use them are drawn again. A
    /// file that does not import keeps the old picture and gives `ATL-ASSET-0010`; a file the scene does not read gives nothing. The materials that
    /// read it are made again off the frame ([`crate::shaders`]).
    pub fn reload_file(&mut self, scene: &SceneDoc, path: &str) -> Option<AtlasError> {
        let mut changed = self.made_from(scene, path);
        changed.retain(|file| !atlas_scene_render::is_document(file));
        if changed.is_empty() {
            return None;
        }
        for file in &changed {
            if let Err(e) = self.loader.reload(&mut self.meshes, file) {
                return Some(atlas_assets::kept_old(path, None, &e));
            }
        }
        self.redraw(scene, &changed);
        None
    }

    /// Takes in the materials read on another thread (`ModelLoader::material_job`):
    /// the entities of `scene` that use them are drawn again. The error of each that
    /// could not be made comes back with its path, and its old version stays.
    pub fn take_materials(
        &mut self,
        scene: Option<&SceneDoc>,
        reads: Vec<MaterialRead>,
    ) -> Vec<(String, AtlasError)> {
        let (mut made, mut errors) = (Vec::new(), Vec::new());
        for read in reads {
            let path = read.path().to_owned();
            match self.loader.take_material(&mut self.meshes, read) {
                Ok(_) => made.push(path),
                Err(error) => errors.push((path, error)),
            }
        }
        if let Some(scene) = scene.filter(|_| !made.is_empty()) {
            self.redraw(scene, &made);
        }
        errors
    }

    /// Draws the entities of `scene` that use one of the files `changed` again, and forgets the
    /// versions nothing draws any more.
    fn redraw(&mut self, scene: &SceneDoc, changed: &[String]) {
        let ids: Vec<String> = scene
            .entities()
            .iter()
            .filter(|e| changed.iter().any(|c| uses(e, c)))
            .map(|e| e.id.clone())
            .collect();
        let mut models = Models::new(&mut self.loader, &mut self.meshes);
        for id in &ids {
            self.draw.restore(scene, id, &mut models);
        }
        // The versions this reload replaced go when no item draws them (L-scene-render-09).
        let mut drawn = std::collections::BTreeSet::new();
        for item in self.draw.items() {
            if let atlas_scene_render::Shape::Model { model, .. } = &item.shape {
                drawn.insert(model.clone());
            }
            drawn.extend(item.texture.clone());
            drawn.extend(item.material.clone());
        }
        let drawn = |name: &str| drawn.contains(name);
        self.loader.forget_replaced(&mut self.meshes, &drawn);
        self.touch();
    }
}
