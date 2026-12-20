//! The files the viewport's scene is made from: loaded on threads of their own in the window (the
//! path of a run, `atlas_scene_render::Loads`) and in place by a script, so its pictures wait for
//! everything; what a change of one makes again (the materials by [`crate::shaders`]); and what
//! is forgotten when nothing draws it.

use std::collections::BTreeSet;

use atlas_core::AtlasError;
use atlas_project::SceneDoc;
use atlas_render::Surface;
use atlas_rhi::Gpu;
use atlas_scene_render::{
    Budget, FrameModels, Given, Hook, Loads, MaterialRead, Step, FRAME_UPLOADS,
};

use super::super::bridge::SyncReport;
use super::super::camera::ViewportCamera;
use super::super::loader::ModelLoader;
use super::super::meshes::MeshLibrary;
use super::ViewState;
use crate::viewport::render::{FORMAT, SAMPLES};
use crate::wake::Wake;

/// The threads that load: a very large model leaves one for the small ones.
const THREADS: usize = 2; // fixed: the interface and a run keep theirs

/// The loads of a scene and how far the view is with them.
#[derive(Clone, Debug, Default)]
pub struct SceneFiles {
    pub(super) loads: Loads,
    /// What the renderer was given.
    given: Given,
    wake: Option<Wake>,
    /// A file arrived, or the uploads of the last frame did not fit: the waiting entities are
    /// looked at again.
    look: bool,
    /// The models dropped into the view whose file is loading.
    pub(crate) drops: Vec<crate::viewport::place::Dropped>,
    /// The camera the first view was given while files were missing.
    pub(super) first_view: Option<ViewportCamera>,
    #[cfg(test)]
    watch: Watch,
}

/// What a test sees of the loads, on the threads they run on.
#[cfg(test)]
#[derive(Clone, Default)]
struct Watch(Option<Hook>);

#[cfg(test)]
impl std::fmt::Debug for Watch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Watch")
    }
}

impl SceneFiles {
    /// What a frame may upload: everything where nothing else waits for the frame.
    pub(super) fn budget(&self) -> Budget {
        match self.wake {
            Some(_) => Budget::new(FRAME_UPLOADS),
            None => Budget::unlimited(),
        }
    }

    /// The models of the scene for the entities built now.
    pub(super) fn models<'a>(
        &'a mut self,
        loader: &'a mut ModelLoader,
        library: &'a mut MeshLibrary,
        budget: Budget,
    ) -> FrameModels<'a> {
        FrameModels::new(&mut self.loads, loader, library, &mut self.given, budget)
    }

    /// The scene is left: its files still to load are not.
    pub(super) fn leave_scene(&mut self, loader: &mut ModelLoader) {
        self.loads.cancel(loader);
        self.look = false;
        self.drops.clear();
        self.first_view = None;
        self.given.settle();
    }
}

/// Whether the `Mesh` of `e` names `file`.
fn uses(e: &atlas_project::EntityRow, file: &str) -> bool {
    let mesh = atlas_scene_render::field(&e.fields, atlas_scene_render::MESH);
    let files = mesh.map(atlas_scene_render::mesh_files);
    files.unwrap_or_default().iter().any(|(p, _)| *p == file)
}

impl ViewState {
    /// Loads on threads from now on, which call `wake` when a file is there, and make the
    /// pipelines of the materials on the device of `gpu`.
    pub fn load_behind(&mut self, wake: Option<&Wake>, gpu: Option<&Gpu>) {
        let files = &mut self.files;
        files.wake = wake.cloned();
        files.loads.set_background(wake.is_some());
        files.loads.set_threads(THREADS);
        let gpu = gpu.map(Gpu::for_worker);
        let wake = files.wake.clone();
        #[cfg(test)]
        let watch = files.watch.0.clone();
        let hook = move |step: Step<'_>| {
            #[cfg(test)]
            if let Some(watch) = &watch {
                watch(step);
            }
            match (step, &gpu, &wake) {
                // The renderer makes one that is refused again, and reports it.
                (Step::Surface(surface), Some(gpu), _) => {
                    let _ = Surface::prepare(surface, gpu, FORMAT, SAMPLES);
                }
                (Step::Done, _, Some(wake)) => wake.wake(),
                _ => {}
            }
        };
        let hook: Hook = std::sync::Arc::new(hook);
        files.loads.set_hook(Some(hook));
    }

    /// Tells `hook` each step of the loads, on the thread that takes it (asked before the wake).
    #[cfg(test)]
    pub(crate) fn watch_loads(&mut self, hook: Hook) {
        self.files.watch = Watch(Some(hook));
    }

    /// Whether files of the scene are still to arrive: the picture is not the final one.
    #[must_use]
    pub fn is_loading(&self) -> bool {
        self.files.loads.busy() || !self.draw.waiting().is_empty()
    }

    /// Whether `path` is loading for the first time.
    #[must_use]
    pub fn waits_for(&self, path: &str) -> bool {
        self.files.loads.is_waiting(path)
    }

    /// The models of the scene, for a file that is not in it yet.
    pub(crate) fn models(&mut self) -> FrameModels<'_> {
        self.files
            .models(&mut self.loader, &mut self.meshes, Budget::unlimited())
    }

    /// The models dropped into the view whose file is loading.
    pub(crate) fn drops(&mut self) -> &mut Vec<crate::viewport::place::Dropped> {
        &mut self.files.drops
    }

    /// The pictures the renderer uploads for what is not drawn yet.
    #[must_use]
    pub fn ahead(&self) -> &BTreeSet<String> {
        self.files.given.ahead()
    }

    /// Opens the project folder `dir`: nothing of another one stays.
    pub fn set_folder(&mut self, dir: &std::path::Path) {
        self.forget_files();
        self.loader.set_root(dir);
    }

    /// Forgets every file read.
    pub fn forget_files(&mut self) {
        if self.files.loads.is_empty() {
            return;
        }
        self.files.loads.clear();
        self.files.given = Given::default();
        self.loader.clear();
        self.meshes.clear();
        self.released = false;
        self.touch();
    }

    /// Takes in the files that arrived: what is drawn from a new version of one is built again.
    /// Returns why a changed file cannot be used (its last version stays).
    pub(super) fn take_files(&mut self, scene: &SceneDoc) -> Vec<(String, AtlasError)> {
        let (files, loader) = (&mut self.files, &mut self.loader);
        let join = |m: &mut MeshLibrary| files.loads.join(loader, m, &mut || true);
        let arrived = self.meshes.change_if(join, |a| !a.is_empty());
        self.files.look |= !arrived.is_empty();
        let (mut changed, mut errors) = (Vec::new(), Vec::new());
        let mut told = BTreeSet::new();
        for file in arrived {
            match (file.cause, file.error) {
                (Some(_), None) => changed.push(file.path),
                (Some(cause), Some(e)) if told.insert(cause.clone()) => {
                    errors.push((String::new(), atlas_assets::kept_old(&cause, None, &e)));
                }
                _ => {}
            }
        }
        if !changed.is_empty() {
            self.redraw(scene, &changed);
        }
        errors
    }

    /// Builds what changed in `scene` and the waiting entities whose files arrived.
    pub(super) fn draw_files(&mut self, scene: &SceneDoc) -> SyncReport {
        let budget = self.files.budget();
        let look = std::mem::take(&mut self.files.look);
        let (draw, files, loader) = (&mut self.draw, &mut self.files, &mut self.loader);
        let mut full = false;
        let read = |m: &mut MeshLibrary| {
            let mut models = files.models(loader, m, budget);
            let mut report = draw.sync_with(scene, &mut models);
            if look {
                let arrived = draw.arrived(scene, &mut models);
                report.updated += arrived.updated;
                report.problems.extend(arrived.problems);
            }
            full = models.is_full();
            report
        };
        // Every frame looks; only an entity drawn again reads a model.
        let report = self
            .meshes
            .change_if(read, |r| r.full || r.updated > 0);
        if full {
            self.files.look = true;
            // What was given is uploaded by a pass, and the next frame gives more.
            self.touch();
            if let Some(wake) = &self.files.wake {
                wake.wake();
            }
        }
        report
    }

    /// After a sync: lets go of what nothing waits for or draws any more.
    pub(super) fn settle_files(&mut self, scene: &SceneDoc, changed: bool) {
        if changed {
            self.forget_unused(scene);
        }
        if self.draw.waiting().is_empty() {
            self.files.first_view = None;
            self.files.given.settle();
        }
    }

    /// Forgets the versions a newer one replaced and the files that nothing draws, past the
    /// bytes that stay.
    fn forget_unused(&mut self, scene: &SceneDoc) {
        let mut used = self.draw.names();
        // What arrived for an entity that waits for more.
        for id in self.draw.waiting() {
            let fields = scene.entity(id).map(|e| e.fields.as_slice());
            let mesh = atlas_scene_render::field(fields.unwrap_or_default(), atlas_scene_render::MESH);
            for (path, _) in mesh.map(atlas_scene_render::mesh_files).unwrap_or_default() {
                used.extend(self.files.loads.name(path).map(str::to_owned));
            }
        }
        let drawn = |name: &str| used.contains(name);
        let (files, loader) = (&mut self.files, &mut self.loader);
        let forget = |m: &mut MeshLibrary| {
            let before = m.removals();
            loader.forget_replaced(m, &drawn);
            files.loads.forget_unused(loader, m, &drawn);
            let went = m.removals() != before;
            if went {
                files.given.forget_missing(m);
            }
            went
        };
        if self.meshes.change_if(forget, |went| *went) {
            self.touch();
        }
    }

    /// Reads the files of the `Mesh` components of `scene` again, so the textures whose pixels
    /// were released have them back for a new renderer (a lost device); the problems by
    /// entity. Nothing is read when no pixels were released.
    pub fn restore_pixels(&mut self, scene: &SceneDoc) -> Vec<(String, AtlasError)> {
        let mut problems = Vec::new();
        if !std::mem::take(&mut self.released) {
            return problems;
        }
        // What nothing draws is read again when something does.
        let kept = self.files.loads.set_unused_bytes(0);
        self.forget_unused(scene);
        self.files.loads.set_unused_bytes(kept);
        let mut paths: std::collections::BTreeMap<&str, &str> = std::collections::BTreeMap::new();
        for e in scene.entities() {
            let Some(mesh) = atlas_scene_render::field(&e.fields, atlas_scene_render::MESH) else {
                continue;
            };
            for (path, _) in atlas_scene_render::mesh_files(mesh) {
                if self.files.loads.name(path).is_some() {
                    paths.entry(path).or_insert(e.id.as_str());
                }
            }
        }
        for (path, entity) in paths {
            if let Err(e) = self.loader.restore(&mut self.meshes, path) {
                problems.push((
                    entity.to_owned(),
                    super::super::loader::model_load(entity, path, &e),
                ));
            }
        }
        problems
    }

    /// The models, materials and pictures of `scene` that are made from the file at `path`.
    #[must_use]
    pub fn made_from(&self, scene: &SceneDoc, path: &str) -> Vec<String> {
        let mut made = self.loader.dependents(path);
        if !made.iter().any(|m| m == path) && scene.entities().iter().any(|e| uses(e, path)) {
            made.push(path.to_owned());
        }
        made
    }

    /// Live reload of the file at `path`: what `scene` draws that is made from it is read again,
    /// and drawn when it is there ([`ViewState::sync`]; here and now without threads). A file
    /// that does not import keeps the old picture and gives `ATL-ASSET-0010`; a file the scene
    /// does not read gives nothing. The materials that read it are made again by
    /// [`crate::shaders`].
    pub fn reload_file(&mut self, scene: &SceneDoc, path: &str) -> Option<AtlasError> {
        let used = |file: &str| scene.entities().iter().any(|e| uses(e, file));
        let (files, loader) = (&mut self.files, &mut self.loader);
        let change = |m: &mut MeshLibrary| files.loads.changed(loader, m, path, &used);
        // What changed in the library is told when it is taken in.
        self.meshes.change_if(change, |()| false);
        if self.files.wake.is_some() {
            return None;
        }
        self.take_files(scene).pop().map(|(_, error)| error)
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
                Ok(name) => {
                    self.files.loads.put_material(&path, &name);
                    made.push(path);
                }
                Err(error) => errors.push((path, error)),
            }
        }
        if let Some(scene) = scene.filter(|_| !made.is_empty()) {
            self.redraw(scene, &made);
        }
        errors
    }

    /// Draws the entities of `scene` that use one of the files `changed` again, and forgets the
    /// versions nothing draws any more (L-scene-render-09).
    fn redraw(&mut self, scene: &SceneDoc, changed: &[String]) {
        let using = |e: &&atlas_project::EntityRow| changed.iter().any(|c| uses(e, c));
        let ids = scene.entities().iter().filter(using);
        let ids: Vec<String> = ids.map(|e| e.id.clone()).collect();
        let budget = self.files.budget();
        let mut models = self
            .files
            .models(&mut self.loader, &mut self.meshes, budget);
        self.draw.renew(scene, &ids, &mut models);
        self.files.look |= !self.draw.waiting().is_empty();
        self.forget_unused(scene);
        self.touch();
    }
}
