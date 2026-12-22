//! What a project's scene draws, resolved once at load: the `Look` and `Mesh` fields of every
//! entity become items through `atlas-scene-render` (the path the Studio viewport uses), the
//! items get the mesh, texture and material ids of a `DrawTable`, and each entity that draws
//! something gets a [`Drawable`] with its parts. An entity made in a run says what it looks like
//! with the `Look` and `Mesh` components and gets its parts after the tick that made it
//! ([`SceneMeshes::resolve_made`], SPN-2); the scene's own entities do not carry them, so the
//! hash of a scene stays, and a load takes their parts from what the run keeps (`scene_kept`).
//! With live reload, the versions a reload replaced leave the run when nothing draws them, and
//! each presenter that follows the run ([`SceneMeshes::follow`]) gets what to upload and free
//! (RO-1, L-scene-render-09). A model that cannot be shown is a grey marker and one warning
//! line with its code; the load does not fail. A skinned mesh is one copy per entity, and with
//! the feature `anim` each picture carries the palette of every copy an animator poses
//! ([`skin_palettes`], AN-5).

use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use atlas_core::Result;
use atlas_ecs::{Entity, World};
use atlas_math::Mat4;
use atlas_reflect::{Reflect as _, Value};
use atlas_render::MeshData;
/// The components that say what an entity made in a run looks like: a box or a sphere, a model,
/// a point or spot light.
pub use atlas_scene::{Light, Look, Mesh};
use atlas_scene_render::{
    entity_items, marker, mesh_files, stage, Budget, DrawTable, Kind, Loads, MaterialUpload,
    MeshLibrary, ModelLoader, Models, Part, ReadyModels, TextureData, Uploads, VariantLog, LOOK,
    MESH,
};

use crate::content::ContentSource;
use crate::pipelines::ScenePipelines;
use crate::project::SceneId;
use crate::scene_kept::SceneParts;
use crate::scene_waiting::{find_again, Waiting};
use crate::view_textures::ViewIds;
use crate::Drawable;

/// The meshes and textures of a loaded scene, and the ids its parts use.
#[derive(Clone, Debug, Default)]
pub struct SceneMeshes {
    library: MeshLibrary,
    table: DrawTable,
    /// The loader, kept for the entities made in a run and for live reload (it knows which
    /// models read which pictures).
    loader: ModelLoader,
    /// The scene fields of the entities with a `Mesh`, by scene id.
    #[cfg(feature = "live-reload")]
    meshed: BTreeMap<String, Vec<(String, Value)>>,
    /// What the entities of the entry scene draw, for the world a load puts in place.
    scene: SceneParts,
    /// The presenters that follow the changes.
    followers: Followers,
    /// How many entities made in the run had their parts resolved at the last pass.
    made: usize,
    /// The files the entities made in the run load (BL-1).
    loads: Loads,
    /// The entities whose parts have not come yet: those of the entry scene of a run that loads
    /// in the background (BL-2), then those made in the run, in the order they were made.
    waiting: Vec<Waiting>,
    /// The files each prefab of the library draws, by name: what [`SceneMeshes::preload`] loads.
    prefabs: PrefabFiles,
    /// The files preloaded that have not settled: one that fails is told then (L-runtime-72).
    preloaded: BTreeSet<String>,
    /// What is left of the upload budget of the frame the passes run in, once a presenter said
    /// a frame began ([`SceneMeshes::begin_frame`]); without one each pass has its own.
    frame: Option<Budget>,
    /// A reload on the worker replaced versions some entity may still draw (L-studio-123).
    replacing: bool,
    /// The pipelines of the materials (SH-6).
    pub(crate) pipelines: ScenePipelines,
}

/// The files the `Mesh` fields of each prefab name, by prefab name (BL-2).
pub(crate) type PrefabFiles = BTreeMap<String, Vec<(String, Kind)>>;

/// The prefabs the systems of a tick ask to preload (BL-2): the pass after the tick starts
/// loading their models and pictures, as [`ProjectRun::preload`](crate::ProjectRun::preload)
/// does between ticks. It answers nothing, so no timing of a load reaches the simulation.
#[derive(Clone, Debug, Default)]
pub struct Preloads(Vec<String>);

impl Preloads {
    /// Asks for the models and pictures of the prefab `prefab` before its first spawn.
    pub fn preload(&mut self, prefab: &str) {
        self.0.push(prefab.to_owned());
    }

    /// The prefabs asked for since the last call.
    pub(crate) fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.0)
    }
}

/// The upload bytes a frame stages when the run loads in the background (design 19.1, 8 MiB
/// at 60 Hz).
const UPLOAD_BYTES: usize = 8 << 20; // fixed: content-delivery design 19.1
/// The time a frame joins finished loads (design 19.1, 1.5 ms).
const JOIN_TIME: std::time::Duration = std::time::Duration::from_micros(1500); // fixed: content-delivery design 19.1

/// What changed in the meshes of a run since a presenter took it last ([`Changes::take`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct Changes(Arc<std::sync::Mutex<Uploads>>);

impl Changes {
    /// The changes since the last call.
    #[cfg_attr(
        not(any(test, feature = "window", feature = "capture")),
        expect(dead_code, reason = "the presenters take them")
    )]
    pub(crate) fn take(&self) -> Uploads {
        let mut waiting = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut *waiting)
    }
}

/// The [`Changes`] of every presenter alive that follows a run.
#[derive(Clone, Debug, Default)]
struct Followers(Arc<std::sync::Mutex<Vec<std::sync::Weak<std::sync::Mutex<Uploads>>>>>);

impl Followers {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<std::sync::Weak<std::sync::Mutex<Uploads>>>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether a presenter may follow (one that is gone is forgotten at the next send).
    fn any(&self) -> bool {
        !self.list().is_empty()
    }

    /// Hands `changes` to every presenter alive and forgets the others.
    fn send(&self, changes: &Uploads) {
        self.list().retain(|follower| {
            let Some(follower) = follower.upgrade() else {
                return false;
            };
            let mut waiting = follower
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            waiting.add(changes.clone());
            true
        });
    }
}

impl SceneMeshes {
    /// The ids the [`Drawable`] parts use.
    #[must_use]
    pub fn table(&self) -> &DrawTable {
        &self.table
    }

    /// The meshes and textures to upload, in id order (uploaded in this order to a fresh
    /// renderer, the ids match while no reload removed anything; [`SceneMeshes::all`] always).
    #[must_use]
    pub fn uploads(&self) -> (Vec<MeshData>, Vec<TextureData>) {
        (
            self.table.meshes(&self.library),
            self.table.textures(&self.library),
        )
    }

    /// The texture ids of the view textures the parts show, by the name of the view.
    pub(crate) fn view_ids(&self) -> ViewIds {
        let named = |(id, name)| Some((atlas_scene::view_name(name)?.to_owned(), id));
        let all = self.table.texture_ids().map(|(name, id)| (id, name));
        ViewIds(all.filter_map(named).collect())
    }

    /// Everything the parts use, by their ids: what a renderer that has nothing uploads.
    #[must_use]
    pub fn all(&self) -> Uploads {
        // What was made ahead was for the renderer before, whose device may be lost.
        self.library.forget_pipelines();
        self.table.uploads(&self.library)
    }

    /// The changes a presenter that uploaded [`SceneMeshes::all`] now gets: what a tick that
    /// made, changed or removed a look ([`SceneMeshes::resolve_made`]) or a live reload added
    /// and freed.
    #[cfg_attr(
        not(any(test, feature = "window", feature = "capture")),
        expect(dead_code, reason = "the presenters follow")
    )]
    pub(crate) fn follow(&self) -> Changes {
        let changes = Changes::default();
        self.followers.list().push(Arc::downgrade(&changes.0));
        changes
    }

    /// The models, textures and materials the run holds.
    #[cfg(all(test, feature = "live-reload", feature = "window", feature = "game-ui"))]
    pub(crate) fn held(&self) -> [usize; 3] {
        [
            self.library.model_names().count(),
            self.library.texture_names().count(),
            self.library.material_names().count(),
        ]
    }

    /// The materials to upload after the textures, in id order (their texture ids are those of
    /// [`SceneMeshes::uploads`]).
    #[must_use]
    pub fn materials(&self) -> Vec<MaterialUpload> {
        self.table.materials(&self.library)
    }
}

/// The palette of every skinned part of `world` whose entity has an animator that plays, by
/// mesh id, in id order: the pose of the last tick ([`crate::Animations::palette`]) of the
/// entity's skeleton. A skinned part without one is left out and keeps its last shape.
#[cfg(feature = "anim")]
pub(crate) fn skin_palettes(
    world: &World,
    meshes: &SceneMeshes,
    animations: &crate::Animations,
) -> Vec<(usize, Vec<[f32; 16]>)> {
    let (mut model, mut palette) = (Vec::new(), Vec::new());
    let mut out = Vec::new();
    world.for_each_chunk_view(|chunk| {
        let Some(drawables) = chunk
            .column(std::any::TypeId::of::<Drawable>())
            .and_then(|c| c.downcast_ref::<Vec<Drawable>>())
        else {
            return;
        };
        for (entity, drawable) in chunk.entities().iter().zip(drawables) {
            let skinned = drawable
                .0
                .iter()
                .filter(|p| meshes.table.is_skinned(p.mesh));
            let mut posed = None;
            for part in skinned {
                // A pose that does not fit its skeleton leaves the part as it was.
                let ready = *posed.get_or_insert_with(|| {
                    animations
                        .palette(*entity, &mut model, &mut palette)
                        .unwrap_or(false)
                });
                if ready {
                    out.push((part.mesh, palette.clone()));
                }
            }
        }
    });
    out.sort_by_key(|(mesh, _)| *mesh);
    out
}

/// The look components an entity made in a run carried when its parts were resolved (SPN-2):
/// kept on the entity, beside its [`Drawable`], so the pass after a tick compares row by row.
/// Neither saved nor hashed: a loaded world is resolved again.
#[derive(Clone, Debug, Default, PartialEq)]
struct Made {
    look: Option<Look>,
    mesh: Option<Mesh>,
}

impl Made {
    /// The fields a scene entity with these components has.
    fn fields(&self) -> Vec<(String, Value)> {
        let look = self.look.as_ref().map(|l| (LOOK.to_owned(), l.to_value()));
        let mesh = self.mesh.as_ref().map(|m| (MESH.to_owned(), m.to_value()));
        look.into_iter().chain(mesh).collect()
    }
}

/// The name an entity made in a run goes by in its items and warnings: its scene id when it has
/// one, else its key.
pub(crate) fn made_name(world: &World, entity: Entity) -> String {
    world.get::<SceneId>(entity).map_or_else(
        || format!("made{}", crate::entity_key(entity)),
        |id| id.0.clone(),
    )
}

/// The column of `T` in `chunk`, if it has one.
pub(crate) fn column<'w, T: 'static>(chunk: &atlas_ecs::ChunkView<'w>) -> Option<&'w [T]> {
    let column = chunk.column(TypeId::of::<T>())?;
    column.downcast_ref::<Vec<T>>().map(Vec::as_slice)
}

/// What the pass after a tick found: the entities to resolve (with whether they were resolved
/// before), those that lost their look, and how many were resolved before and still are.
#[derive(Default)]
struct Found {
    new: Vec<(Entity, Made, bool)>,
    lost: Vec<Entity>,
    kept: usize,
}

impl Found {
    /// Reads the chunks of `world`.
    fn of(world: &World) -> Self {
        let mut found = Self::default();
        world.for_each_chunk_view(|chunk| {
            let (looks, meshes) = (column::<Look>(&chunk), column::<Mesh>(&chunk));
            let known = column::<Made>(&chunk);
            if looks.is_none() && meshes.is_none() {
                if known.is_some() {
                    found.lost.extend_from_slice(chunk.entities());
                }
                return;
            }
            let drawn = column::<Drawable>(&chunk).is_some();
            for (row, entity) in chunk.entities().iter().enumerate() {
                // A component switched off (CE-1) draws nothing, as if it were not there.
                let on = |id| !chunk.is_disabled(id, row);
                let look = looks.and_then(|l| l.get(row));
                let look = look.filter(|_| on(TypeId::of::<Look>()));
                let mesh = meshes.and_then(|m| m.get(row));
                let mesh = mesh.filter(|_| on(TypeId::of::<Mesh>()));
                let before = known.and_then(|k| k.get(row));
                found.kept += usize::from(before.is_some());
                let same =
                    before.is_some_and(|k| k.look.as_ref() == look && k.mesh.as_ref() == mesh);
                if !(drawn && same) {
                    let now = Made {
                        look: look.cloned(),
                        mesh: mesh.cloned(),
                    };
                    found.new.push((*entity, now, before.is_some()));
                }
            }
        });
        found
    }
}

impl SceneMeshes {
    /// The models and pictures of the entities made from now on load on a worker (BL-1).
    pub(crate) fn load_in_background(&mut self) {
        self.loads.set_background(true);
        self.pipelines.follow(&mut self.loads);
    }

    /// Writes down the variants of the materials the run has and loads from now on.
    pub(crate) fn record_variants(&mut self) -> VariantLog {
        self.library.record_variants()
    }

    /// The files on the worker and the entities whose parts have not come.
    pub(crate) fn loading(&self) -> (usize, usize) {
        (self.loads.waiting(), self.waiting.len())
    }

    /// A frame begins: the passes until the next one share one upload budget, however many
    /// ticks it runs (L-runtime-71).
    pub(crate) fn begin_frame(&mut self) {
        self.frame = Some(Budget::new(UPLOAD_BYTES));
    }

    /// Whether an entity of the entry scene still waits for its parts: tick 0 waits (BL-2).
    pub(crate) fn scene_loading(&self) -> bool {
        self.waiting.iter().any(|w| w.entry.is_some() && !w.again)
    }

    /// How many bytes of models and pictures nothing draws stay.
    #[cfg(test)]
    pub(crate) fn keep_unused(&mut self, bytes: usize) {
        self.loads.set_unused_bytes(bytes);
    }

    /// The names of the models in the library.
    #[cfg(test)]
    pub(crate) fn model_names(&self) -> Vec<String> {
        self.library.model_names().map(str::to_owned).collect()
    }

    /// The worker threads the loads started.
    #[cfg(test)]
    pub(crate) fn load_threads(&self) -> usize {
        self.loads.threads()
    }

    /// The pass after each tick (and after a load) that gives the entities made in the run their
    /// parts (design 11.3): every entity with a `Look` or a `Mesh` component and no
    /// [`Drawable`], or whose component changed, is resolved by the function that resolves a
    /// scene entity; one that lost both stops being drawn, or draws what the entry scene says it
    /// does. When something was changed or removed, what no part uses any more leaves the table,
    /// and the presenters get what was added and freed. With no such entity the pass reads the
    /// chunk list and does nothing else.
    ///
    /// The first pass over a world a load put in place gives the entities of the entry scene
    /// their parts again (SV-6).
    ///
    /// With [`SceneMeshes::load_in_background`] (BL-1) a model or picture not loaded yet goes to
    /// the worker, and the entity gets the marker (nothing, over a pack) until the pass that
    /// joins it and stages its uploads within the budget of a frame; its parts come whole, in
    /// one pass. Either way the entity gets its components in the pass after the tick that made
    /// it, so when a file ends loading changes nothing a tick reads.
    /// Returns one warning line per model that cannot be shown (once per file).
    pub(crate) fn resolve_made(&mut self, world: &mut World) -> Vec<String> {
        let loaded = self.scene.world_changed(world);
        if loaded {
            self.scene.give(world, |_| true);
            find_again(&mut self.waiting, world);
        }
        if !self.scene_loading() {
            self.pipelines.warm_up(&mut self.loads, &self.loader);
        }
        let found = Found::of(world);
        // A despawned entity takes its `Made` with it: fewer are kept than were resolved.
        let gone = found.kept + found.lost.len() < self.made;
        let known = |(_, _, known): &(Entity, Made, bool)| *known;
        let mut changed = loaded || !found.lost.is_empty() || found.new.iter().any(known);
        let idle = self.waiting.is_empty() && self.loads.waiting() == 0 && !self.replacing;
        if found.new.is_empty() && !gone && !changed && idle {
            return Vec::new();
        }
        let before = self.table.ids();
        for entity in &found.lost {
            match self.scene.drawn_by(world, *entity).map(<[Part]>::to_vec) {
                Some(parts) => world.insert(*entity, Drawable(parts)),
                None => world.remove::<Drawable>(*entity),
            };
            world.remove::<Made>(*entity);
        }
        self.made = found.kept;
        // A waiting entity removed, or made again with another look, lets go of its pictures; so
        // does one of the world before a load. One of the entry scene gets its parts all the
        // same: a load may bring it back.
        let table = &mut self.table;
        self.waiting.retain(|w| {
            if w.entry.is_some() {
                return true;
            }
            let again = found.new.iter().any(|(e, _, _)| Some(*e) == w.entity);
            let here = |e: Entity| world.is_alive(e) && !found.lost.contains(&e);
            let keep = !loaded && !again && w.entity.is_some_and(here);
            if !keep {
                changed |= !w.staged.is_empty();
                table.unhold(w.staged.iter().map(String::as_str));
            }
            keep
        });
        // A loaded world has the marker of no waiting entity yet.
        let first_new = if loaded { 0 } else { self.waiting.len() };
        for (entity, now, known) in found.new {
            let fields = now.fields();
            world.insert(entity, now);
            self.made += usize::from(!known);
            self.waiting.push(Waiting {
                entity: Some(entity),
                fields,
                entry: None,
                again: false,
                staged: Vec::new(),
            });
        }
        let problems = self.give_parts(world, first_new);
        if changed || gone {
            let mut parts: Vec<Part> = self.scene.all().copied().collect();
            world.for_each_chunk_view(|chunk| {
                let drawables = column::<Drawable>(&chunk).unwrap_or_default();
                parts.extend(drawables.iter().flat_map(|d| d.0.iter().copied()));
            });
            self.table.keep_used(&self.library, &parts);
            self.forget_unused();
        }
        #[cfg(feature = "live-reload")]
        self.forget_reloaded(world);
        if self.followers.any() && self.table.ids() != before {
            self.followers
                .send(&self.table.changes(&before, &self.library));
        }
        problems
            .into_iter()
            .map(|(_, error)| format!("atlas run: warning: {error}"))
            .collect()
    }

    /// Lets go of the models and pictures nothing draws or waits for, past the bytes
    /// [`Loads`] keeps; a preloaded one stays.
    fn forget_unused(&mut self) {
        let meshes = self.waiting.iter();
        let meshes = meshes.filter_map(|w| atlas_scene_render::field(&w.fields, MESH));
        let files = meshes.flat_map(mesh_files);
        let awaited: BTreeSet<String> = files
            .filter_map(|(path, _)| self.loads.name(path).map(str::to_owned))
            .collect();
        let used = |name: &str| awaited.contains(name) || self.table.holds(name);
        self.loads
            .forget_unused(&mut self.loader, &mut self.library, &used);
    }

    /// Joins the loads the worker finished and gives the waiting entities their parts, in the
    /// order they were made, within the upload budget of a frame; those from `first_new` on
    /// that must still wait get the marker now (nothing over a pack).
    fn give_parts(
        &mut self,
        world: &mut World,
        first_new: usize,
    ) -> Vec<(String, atlas_core::AtlasError)> {
        let mut budget = Budget::unlimited();
        let mut problems = Vec::new();
        if self.loads.background() {
            budget = self.frame.unwrap_or(Budget::new(UPLOAD_BYTES));
            let start = std::time::Instant::now();
            let more = &mut || start.elapsed() < JOIN_TIME;
            let arrived = self.loads.join(&mut self.loader, &mut self.library, more);
            // A version read again replaced one an entity may draw: forgotten when none does.
            self.replacing |= arrived.iter().any(|a| a.cause.is_some());
            // A file read again that failed keeps its last version: told once, as a warning.
            for again in arrived.into_iter().filter(|a| a.cause.is_some()) {
                problems.extend(again.error.map(|error| (again.path, error)));
            }
        }
        for (index, mut waiting) in std::mem::take(&mut self.waiting).into_iter().enumerate() {
            let parts = if budget.is_full() {
                None
            } else {
                self.parts_of(world, &mut waiting, &mut budget, &mut problems)
            };
            if let Some(parts) = parts {
                if let Some(id) = &waiting.entry {
                    self.scene.keep(id, &parts);
                }
                waiting.show(world, parts);
                continue;
            }
            if index >= first_new {
                let held = self.placeholder(&waiting.name(world));
                waiting.show(world, held);
            }
            self.waiting.push(waiting);
        }
        if self.loads.background() && self.frame.is_some() {
            self.frame = Some(budget);
        }
        problems
    }

    /// The parts of `waiting` when its files are loaded and its uploads fit in `budget`.
    fn parts_of(
        &mut self,
        world: &World,
        waiting: &mut Waiting,
        budget: &mut Budget,
        problems: &mut Vec<(String, atlas_core::AtlasError)>,
    ) -> Option<Vec<Part>> {
        if let Some(mesh) = atlas_scene_render::field(&waiting.fields, MESH) {
            let mut settled = true;
            for (path, kind) in mesh_files(mesh) {
                let (loader, library) = (&mut self.loader, &mut self.library);
                let ready = self.loads.request(loader, library, path, kind);
                // A version read again on the worker is waited for: the entity keeps its parts.
                settled &= ready && !self.loads.reloading(path);
            }
            if !settled {
                return None;
            }
        }
        let name = waiting.name(world);
        let codes = *self.loader.codes();
        let items = entity_items(
            &name,
            &waiting.fields,
            Mat4::IDENTITY,
            &mut ReadyModels::new(&mut self.loads, &self.library, codes),
            problems,
        );
        let staged = &mut waiting.staged;
        stage(&mut self.table, &self.library, &items, budget, staged)
    }

    /// The entity `entity` of the entry scene (its scene id `id`), drawn from `fields`, waits for
    /// the files of its `mesh` (asked for on the worker now) with its placeholder (BL-2).
    fn wait_for(
        &mut self,
        world: &mut World,
        (entity, id): (Entity, &str),
        fields: &[(String, Value)],
        mesh: &Value,
    ) {
        for (path, kind) in mesh_files(mesh) {
            self.loads
                .request(&mut self.loader, &mut self.library, path, kind);
        }
        let held = self.placeholder(id);
        world.insert(entity, Drawable(held));
        let fields = fields
            .iter()
            .filter(|(name, _)| name == LOOK || name == MESH)
            .cloned()
            .collect();
        self.waiting.push(Waiting {
            entity: Some(entity),
            fields,
            entry: Some(id.to_owned()),
            again: false,
            staged: Vec::new(),
        });
    }

    /// The files each prefab of the library draws, for [`SceneMeshes::preload`].
    pub(crate) fn set_prefabs(&mut self, prefabs: PrefabFiles) {
        self.prefabs = prefabs;
    }

    /// What the entity called `name` shows until its parts come: the marker of a missing model,
    /// or nothing in a run of a pack (an exported game).
    fn placeholder(&mut self, name: &str) -> Vec<Part> {
        if self.loader.reads_products() {
            return Vec::new();
        }
        let items = marker(name, Mat4::IDENTITY);
        self.table.resolve(&self.library, &items)
    }
}

/// The fields of every entity of the scene document, by id.
pub(crate) fn fields_by_id(scene: &Value) -> BTreeMap<&str, &[(String, Value)]> {
    let Some(Value::List(entities)) = scene.field("entities") else {
        return BTreeMap::new();
    };
    entities
        .iter()
        .filter_map(|e| match (e, e.field("id")) {
            (Value::Struct(fields), Some(Value::Str(id))) => Some((id.as_str(), fields.as_slice())),
            _ => None,
        })
        .collect()
}

/// Gives every entity of `world` whose scene entity (in `scene`, the document as read) has a
/// `Look` or a `Mesh` its [`Drawable`]; models and pictures are read from `source`: imported from
/// its project folder, or the imported products of a pack, which has none.
/// Returns the meshes and one warning line per entity whose model cannot be shown, in id order.
///
/// With `background.0` (BL-2) the files of the entities with a `Mesh` go to the worker instead: each
/// gets the marker (nothing, over a pack) and waits ([`SceneMeshes::scene_loading`]) for the pass
/// that gives it its parts, and its warning comes with that pass. `background.1` is called at
/// each step of a load (a test holds a read with it). `rules` are the features and
/// budgets of the materials' shaders.
///
/// # Errors
/// A failed query of the scene ids.
pub fn load(
    source: &Arc<dyn ContentSource>,
    scene: &Value,
    world: &mut World,
    background: (bool, Option<atlas_scene_render::Hook>),
    rules: atlas_render::ShaderRules,
) -> Result<(SceneMeshes, Vec<String>)> {
    let mut entities: BTreeMap<String, Entity> = BTreeMap::new();
    world.for_each::<(&SceneId,)>(|entity, (id,)| {
        entities.insert(id.0.clone(), entity);
    })?;
    let mut loader = ModelLoader::default();
    loader.set_shader_rules(rules);
    if let Some(cache) = source.shaders() {
        loader.set_shader_cache(cache);
    }
    if let Some(imports) = source.imports() {
        loader.set_folder(imports.files);
    } else {
        let source = Arc::clone(source);
        loader.set_products(Arc::new(move |entry: &str| source.read(entry)));
    }
    let mut meshes = SceneMeshes {
        loader,
        scene: SceneParts::of(world),
        ..SceneMeshes::default()
    };
    let (background, hook) = background;
    let mut lines = Vec::new();
    if background {
        meshes.load_in_background();
        if let Err(error) = meshes.pipelines.read_list(source.as_ref()) {
            lines.push(format!("atlas run: warning: {error}"));
        }
    }
    if let Some(hook) = hook {
        meshes.loads.set_hook(Some(hook));
    }
    let mut problems = Vec::new();
    for (id, fields) in fields_by_id(scene) {
        let Some(entity) = entities.get(id) else {
            continue;
        };
        #[cfg(feature = "live-reload")]
        if atlas_scene_render::field(fields, atlas_scene_render::MESH).is_some() {
            meshes.meshed.insert(id.to_owned(), fields.to_vec());
        }
        let mesh = atlas_scene_render::field(fields, MESH);
        if let Some(mesh) = mesh.filter(|_| background) {
            meshes.wait_for(world, (*entity, id), fields, mesh);
            continue;
        }
        let items = entity_items(
            id,
            fields,
            Mat4::IDENTITY,
            &mut Models::new(&mut meshes.loader, &mut meshes.library),
            &mut problems,
        );
        if !items.is_empty() {
            let parts = meshes.table.resolve(&meshes.library, &items);
            meshes.scene.keep(id, &parts);
            world.insert(*entity, Drawable(parts));
        }
    }
    let problems = problems.into_iter();
    lines.extend(problems.map(|(_, error)| format!("atlas run: warning: {error}")));
    Ok((meshes, lines))
}

#[path = "scene_preload.rs"]
mod preload;

#[cfg(feature = "live-reload")]
#[path = "scene_retry.rs"]
mod retry;

#[cfg(feature = "live-reload")]
impl SceneMeshes {
    /// The files the `Mesh` of an entity's fields names.
    fn files(fields: &[(String, Value)]) -> Vec<(&str, Kind)> {
        let mesh = atlas_scene_render::field(fields, atlas_scene_render::MESH);
        mesh.map(mesh_files).unwrap_or_default()
    }

    /// The library names of the models, textures and materials the entities of `world` draw, and
    /// those of the entry scene that are gone would after a load.
    fn drawn_names(&self, world: &mut World) -> Result<BTreeSet<String>> {
        let mut names = BTreeSet::new();
        let mut add = |parts: &mut dyn Iterator<Item = &Part>| {
            for part in parts {
                if let Some(atlas_scene_render::Shape::Model { model, .. }) =
                    self.table.shape(part.mesh)
                {
                    names.insert(model.clone());
                }
                let texture = part.texture.and_then(|t| self.table.texture(t));
                let material = part.material.and_then(|m| self.table.material(m));
                names.extend(texture.into_iter().chain(material).map(str::to_owned));
            }
        };
        add(&mut self.scene.all());
        world.for_each::<(&Drawable,)>(|_, (drawable,)| add(&mut drawable.0.iter()))?;
        Ok(names)
    }

    /// Whether a `Mesh` of the scene reads the file at `path` (its model, its material, its
    /// texture, or a file one of them names).
    pub(crate) fn uses(&self, path: &str) -> bool {
        !self.loader.dependents(path).is_empty()
            || !self.loads.failed_by(path).is_empty()
            || self
                .meshed
                .values()
                .any(|fields| Self::files(fields).iter().any(|(p, _)| *p == path))
    }

    /// Live reload of the file at `path`: the models and materials that read it are read again and the
    /// picture is read again, then every entity whose `Mesh` uses one of them gets its new
    /// [`Drawable`], the versions nothing draws any more leave the run, and the presenters get
    /// the changes. On an error nothing changes (the old version stays drawn). A run that loads
    /// in the background reads the models and pictures again on its worker
    /// ([`SceneMeshes::reload_on_worker`]).
    ///
    /// # Errors
    /// The loader's error for the file (it does not read, import or decode).
    pub(crate) fn reload(&mut self, path: &str, world: &mut World) -> Result<()> {
        if self.loads.background() {
            return self.reload_on_worker(path, world);
        }
        self.retry_failed(path, world)?;
        let mut changed = self.loader.dependents(path);
        let textured = self
            .meshed
            .values()
            .any(|fields| Self::files(fields).contains(&(path, Kind::Picture)));
        if textured {
            changed.push(path.to_owned());
        }
        // Import everything first: a failure leaves every entity as it was.
        for file in &changed {
            self.loader.reload(&mut self.library, file)?;
        }
        let before = self.table.ids();
        let mut problems = Vec::new();
        let mut again = BTreeSet::new();
        for (id, fields) in &self.meshed {
            if !Self::files(fields)
                .iter()
                .any(|(p, _)| changed.iter().any(|c| c == p))
            {
                continue;
            }
            let items = entity_items(
                id,
                fields,
                Mat4::IDENTITY,
                &mut Models::new(&mut self.loader, &mut self.library),
                &mut problems,
            );
            let parts = self.table.resolve(&self.library, &items);
            self.scene.keep(id, &parts);
            again.insert(id.as_str());
        }
        self.scene.give(world, |id| again.contains(id));
        let drawn = self.drawn_names(world)?;
        self.loader
            .forget_replaced(&mut self.library, &|name| drawn.contains(name));
        self.table.forget_missing(&self.library);
        self.followers
            .send(&self.table.changes(&before, &self.library));
        match problems.into_iter().next() {
            Some((_, error)) => Err(error),
            None => Ok(()),
        }
    }
}
