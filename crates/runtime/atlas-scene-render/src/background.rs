//! Models and pictures loaded on a worker (BL-1, content-delivery design 19): the table of the
//! files a run asked for, by path, each waiting, ready or failed ([`Loads`]); the read, the
//! import or decode and the mips of every picture run on one thread of an
//! [`atlas_jobs::Background`] lane, started at the first file to load. The frame only joins
//! finished results ([`Loads::join`], within the time the host gives) and stages their uploads
//! within a byte budget ([`stage`]): the pictures of a model reach the table one by one and its
//! parts come when the last one has, so a model appears whole in one frame.
//!
//! A run that must not depend on timing (a capture, a test, a headless run) loads in place
//! ([`Loads::default`]): the same work, on the calling thread, with no budget. Only what is seen
//! is loaded here: nothing the simulation reads, so when a load ends never changes a tick.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use atlas_assets::{EntryKind, Project as Files, ProjectPath};
use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_history::Hash;
use atlas_import::ImporterSet;
use atlas_jobs::{Background, Priority, Ticket};
use atlas_math::Mat4;
use atlas_reflect::Value;
use atlas_render::Mips;

use crate::items::{ModelSource, Shape, ViewItem};
use crate::loader::{
    dress, import_model, import_picture, model_load, named, read_product, LoadCodes, Loaded,
    ModelLoader, Origin,
};
use crate::material::{read_material, Broken, ReadMaterial, Surfaces};
use crate::meshes::{MeshLibrary, TextureData};
use crate::model::{self, Converted};
use crate::product;
use crate::table::{mesh_bytes, DrawTable, Part};

/// What a file is loaded as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A model, with the pictures it names.
    Model,
    /// A picture.
    Picture,
    /// A `material` document, with its type, its shaders and its pictures.
    Material,
}

/// The fields of a `Mesh` value that name a file, and what it is loaded as.
const MESH_FILES: [(&str, Kind); 3] = [
    ("path", Kind::Model),
    ("material", Kind::Material),
    ("texture", Kind::Picture),
]; // fixed: the fields of the component

/// What a load made on the worker, ready to join.
enum Product {
    Model {
        loaded: Loaded,
        converted: Converted,
        mips: BTreeMap<String, Arc<Mips>>,
    },
    Picture {
        name: String,
        data: TextureData,
        mips: Arc<Mips>,
    },
    /// The material, or why it is none with the files it read.
    Material(std::result::Result<ReadMaterial, Broken>),
}

/// The state of one file.
enum State {
    /// On the worker.
    Waiting(Ticket<Result<Product>>),
    /// In the library, under this name.
    Ready(String),
    /// The load failed; `warned` once the error was given to a host.
    Failed {
        error: Box<Diagnostic>,
        warned: bool,
    },
}

/// What a host learns of a file it asked for.
#[derive(Debug)]
pub enum Status {
    /// Not loaded yet.
    Waiting,
    /// In the library, under this name.
    Ready(String),
    /// The load failed: the error the first time it is asked for, then `None` (a failure is
    /// reported once per file).
    Failed(Option<AtlasError>),
}

/// The files a run loads, by path; see the module documentation.
pub struct Loads {
    /// The worker, made at the first file loaded in the background.
    lane: Option<Background>,
    /// Loads go to the worker (else they run in place).
    background: bool,
    states: BTreeMap<String, State>,
    /// The paths on the worker, in request order.
    order: VecDeque<String>,
    /// Set when the loads are dropped: what the worker has not started is not done.
    cancel: Arc<AtomicBool>,
}

impl Default for Loads {
    fn default() -> Self {
        Self {
            lane: None,
            background: false,
            states: BTreeMap::new(),
            order: VecDeque::new(),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl Clone for Loads {
    /// The files ready or failed; the loads still on the worker are asked for again.
    fn clone(&self) -> Self {
        let states = self.states.iter().filter_map(|(path, state)| {
            let state = match state {
                State::Waiting(_) => return None,
                State::Ready(name) => State::Ready(name.clone()),
                State::Failed { error, warned } => State::Failed {
                    error: error.clone(),
                    warned: *warned,
                },
            };
            Some((path.clone(), state))
        });
        let mut copy = Self::default();
        copy.background = self.background;
        copy.states = states.collect();
        copy
    }
}

impl std::fmt::Debug for Loads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Loads")
            .field("background", &self.background)
            .field("files", &self.states.len())
            .field("waiting", &self.order.len())
            .finish_non_exhaustive()
    }
}

impl Drop for Loads {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// The bytes a picture uploads with its mips (a third more when they are made on the frame).
fn picture_bytes(library: &MeshLibrary, name: &str) -> usize {
    let Some(t) = library.texture(name) else {
        return 0;
    };
    let mips = library.mips(name).map_or(t.rgba.len() / 3, |m| m.bytes());
    t.rgba.len() + mips
}

/// The mips of a picture, made here.
pub(crate) fn mips_of(data: &TextureData) -> Result<Arc<Mips>> {
    Ok(Arc::new(Mips::of(
        data.width,
        data.height,
        &data.rgba,
        data.srgb,
    )?))
}

/// The mips of every picture of `converted`.
fn model_mips(converted: &Converted) -> Result<BTreeMap<String, Arc<Mips>>> {
    let made = converted.textures.iter().map(|(name, data)| {
        let mips = mips_of(data)?;
        Ok((name.clone(), mips))
    });
    made.collect()
}

/// Loads the file `path` as `kind` from `from`: what the worker runs.
fn load(
    from: &Origin,
    path: &str,
    kind: Kind,
    (codes, surfaces): (&LoadCodes, &Surfaces),
) -> Result<Product> {
    let source = ProjectPath::new(path)?;
    match (from, kind) {
        (_, Kind::Material) => {
            let read = read_material(from, &source, codes, surfaces);
            Ok(Product::Material(read.and_then(ReadMaterial::with_mips)))
        }
        (Origin::Folder(root), Kind::Model) => {
            let files = Files::open(root)?;
            let bytes = Hash::of(&files.read_bytes(&source)?);
            let name = format!("model/{bytes}");
            let set = ImporterSet::standard();
            let (converted, reads) = import_model(&files, &set, &source, &name, codes)?;
            let mips = model_mips(&converted)?;
            let loaded = Loaded { bytes, name, reads };
            Ok(Product::Model {
                loaded,
                converted,
                mips,
            })
        }
        (Origin::Products(read), Kind::Model) => {
            let (entry, data) = read_product(read, &source, EntryKind::Model)?;
            let bytes = Hash::of(&data);
            let name = format!("model/{bytes}");
            let converted = product::decode_model(&entry, &name, &data)?;
            let mips = model_mips(&converted)?;
            let reads = std::collections::BTreeSet::new();
            let loaded = Loaded { bytes, name, reads };
            Ok(Product::Model {
                loaded,
                converted,
                mips,
            })
        }
        (Origin::Folder(root), Kind::Picture) => {
            let files = Files::open(root)?;
            let set = ImporterSet::standard();
            let asset = import_picture(&files, &set, &source, codes)?;
            let data = model::texture_data(&asset);
            let mips = mips_of(&data)?;
            let name = format!("texture/{}", asset.content_hash);
            Ok(Product::Picture { name, data, mips })
        }
        (Origin::Products(read), Kind::Picture) => {
            let (entry, bytes) = read_product(read, &source, EntryKind::Picture)?;
            let data = product::decode_picture(&entry, &bytes)?;
            let mips = mips_of(&data)?;
            let name = format!("texture/{}", Hash::of(&bytes));
            Ok(Product::Picture { name, data, mips })
        }
    }
}

/// Puts a finished load into `library` (one already there under its name is kept) and records
/// it in `loader`; returns its name.
///
/// # Errors
/// The error of a material that could not be made.
fn accept(
    loader: &mut ModelLoader,
    library: &mut MeshLibrary,
    path: &str,
    done: Product,
) -> Result<String> {
    match done {
        Product::Model {
            loaded,
            converted,
            mut mips,
        } => {
            let name = loaded.name.clone();
            if !library.has_model(&name) {
                loader.imports += 1;
                for (texture, data) in converted.textures {
                    match mips.remove(&texture) {
                        Some(m) => library.add_texture_with_mips(&texture, data, m),
                        None => library.add_texture(&texture, data),
                    }
                }
                for (material, data) in converted.materials {
                    library.add_material(&material, data);
                }
                library.add_model(&name, converted.parts);
            }
            loader.keep_model(path, loaded);
            Ok(name)
        }
        Product::Picture { name, data, mips } => {
            if library.texture(&name).is_none() {
                library.add_texture_with_mips(&name, data, mips);
            }
            loader.keep_picture(path, &name);
            Ok(name)
        }
        Product::Material(read) => {
            let material = loader.accept_material(path, read)?;
            Ok(material.add(library, false))
        }
    }
}

impl Loads {
    /// Loads go to a worker from now on (`true`), or run in place (`false`, the default).
    pub fn set_background(&mut self, on: bool) {
        self.background = on;
    }

    /// Whether loads go to a worker.
    #[must_use]
    pub fn background(&self) -> bool {
        self.background
    }

    /// The worker threads started (0 until a file is loaded in the background).
    #[must_use]
    pub fn threads(&self) -> usize {
        usize::from(self.lane.is_some())
    }

    /// How many files are still on the worker.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.order.len()
    }

    /// Asks for the file `path` as `kind` if it was not: a file `loader` has in `library` is
    /// ready at once; another starts loading, on the worker or in place. Returns whether it is
    /// settled (ready or failed; see [`Loads::status`]).
    pub fn request(
        &mut self,
        loader: &mut ModelLoader,
        library: &mut MeshLibrary,
        path: &str,
        kind: Kind,
    ) -> bool {
        let stale = matches!(self.states.get(path), Some(State::Ready(name))
            if !library.holds(name));
        if stale {
            self.states.remove(path);
        }
        if !self.states.contains_key(path) {
            let first = self.start(loader, library, path, kind);
            self.states.insert(path.to_owned(), first);
        }
        !matches!(self.states.get(path), Some(State::Waiting(_)))
    }

    /// The state of `path` (waiting when it was not asked for). A failure gives its error once.
    pub fn status(&mut self, path: &str) -> Status {
        match self.states.get_mut(path) {
            None | Some(State::Waiting(_)) => Status::Waiting,
            Some(State::Ready(name)) => Status::Ready(name.clone()),
            Some(State::Failed { error, warned }) => {
                let first = !std::mem::replace(warned, true);
                Status::Failed(first.then(|| AtlasError::coded((**error).clone())))
            }
        }
    }

    /// The first state of a file asked for.
    fn start(
        &mut self,
        loader: &mut ModelLoader,
        library: &mut MeshLibrary,
        path: &str,
        kind: Kind,
    ) -> State {
        let in_place = |loader: &mut ModelLoader, library: &mut MeshLibrary| {
            let done = match kind {
                Kind::Model => loader.load(library, path),
                Kind::Picture => loader.texture(library, path),
                Kind::Material => loader.material(library, path),
            };
            Self::settled(done)
        };
        if let Some(name) = loader.known(library, path) {
            return State::Ready(name);
        }
        // A view texture is a black texel the renderer draws into: nothing to read.
        if kind == Kind::Picture && atlas_scene::view_name(path).is_some() {
            return in_place(loader, library);
        }
        let Ok(from) = loader.origin() else {
            return in_place(loader, library);
        };
        let (codes, surfaces) = (loader.codes, loader.surfaces.clone());
        if !self.background {
            let done = load(&from, path, kind, (&codes, &surfaces))
                .and_then(|p| accept(loader, library, path, p));
            return Self::settled(done);
        }
        let lane = match self.lane.take() {
            Some(lane) => lane,
            None => match Background::new(1) {
                Ok(lane) => lane,
                Err(error) => return Self::settled(Err(error)),
            },
        };
        let (cancel, owned) = (Arc::clone(&self.cancel), path.to_owned());
        let ticket = lane.submit_with_priority(Priority::Normal, move || {
            if cancel.load(Ordering::Relaxed) {
                return Err(AtlasError::Internal("the run ended".to_owned()));
            }
            load(&from, &owned, kind, (&codes, &surfaces))
        });
        self.lane = Some(lane);
        self.order.push_back(path.to_owned());
        State::Waiting(ticket)
    }

    /// A load that ended in place.
    fn settled(done: Result<String>) -> State {
        match done {
            Ok(name) => State::Ready(name),
            Err(error) => State::Failed {
                error: Box::new(error.to_diagnostic()),
                warned: false,
            },
        }
    }

    /// Joins the loads the worker finished, in request order, into `library`: at least one, then
    /// while `more` says there is time. Returns how many were joined.
    pub fn join(
        &mut self,
        loader: &mut ModelLoader,
        library: &mut MeshLibrary,
        more: &mut dyn FnMut() -> bool,
    ) -> usize {
        let mut joined = 0;
        let mut index = 0;
        while index < self.order.len() {
            if joined > 0 && !more() {
                break;
            }
            let path = self.order[index].clone();
            let done = matches!(self.states.get(&path), Some(State::Waiting(t)) if t.is_done());
            if !done {
                index += 1;
                continue;
            }
            self.order.remove(index);
            if let Some(State::Waiting(ticket)) = self.states.remove(&path) {
                let done = ticket
                    .wait()
                    .and_then(|r| r)
                    .and_then(|p| accept(loader, library, &path, p));
                self.states.insert(path, Self::settled(done));
                joined += 1;
            }
        }
        joined
    }

    /// Waits for every load on the worker and joins it: what a capture does before it draws.
    pub fn finish(&mut self, loader: &mut ModelLoader, library: &mut MeshLibrary) {
        while let Some(path) = self.order.pop_front() {
            if let Some(State::Waiting(ticket)) = self.states.remove(&path) {
                let done = ticket
                    .wait()
                    .and_then(|r| r)
                    .and_then(|p| accept(loader, library, &path, p));
                self.states.insert(path, Self::settled(done));
            }
        }
    }
}

/// The files a `Mesh` value names: its model, its material, then its picture (empty fields name
/// none).
#[must_use]
pub fn mesh_files(mesh: &Value) -> Vec<(&str, Kind)> {
    MESH_FILES
        .into_iter()
        .filter_map(|(field, kind)| Some((named(mesh, field)?, kind)))
        .collect()
}

/// The models of [`Loads`] that are ready, as the source of [`crate::entity_items`]: nothing
/// is read here. A file still waiting draws nothing; a failed one is the loader's error the
/// first time and a marker after.
pub struct ReadyModels<'a> {
    loads: &'a mut Loads,
    library: &'a MeshLibrary,
    codes: LoadCodes,
}

impl<'a> ReadyModels<'a> {
    /// The ready files of `loads` in `library`, reported with `codes`.
    pub fn new(loads: &'a mut Loads, library: &'a MeshLibrary, codes: LoadCodes) -> Self {
        Self {
            loads,
            library,
            codes,
        }
    }

    fn name(&mut self, entity: &str, path: &str) -> Result<Option<String>> {
        match self.loads.status(path) {
            Status::Ready(name) => Ok(Some(name)),
            Status::Waiting | Status::Failed(None) => Ok(None),
            Status::Failed(Some(error)) => Err(model_load(&self.codes, entity, path, &error)),
        }
    }
}

impl ModelSource for ReadyModels<'_> {
    fn items(&mut self, entity: &str, mesh: &Value, world: Mat4) -> Result<Vec<ViewItem>> {
        let path = named(mesh, "path").unwrap_or_default();
        let Some(name) = self.name(entity, path)? else {
            return Ok(Vec::new());
        };
        let mut items = model::items(self.library, entity, &name, world);
        let mut own = |field: &str| match named(mesh, field) {
            Some(file) => self.name(entity, file),
            None => Ok(None),
        };
        let (material, texture) = (own("material")?, own("texture")?);
        dress(&mut items, mesh, material.as_deref(), texture.as_deref());
        Ok(items)
    }
}

/// The bytes the uploads of a frame may take, spent as the table is given new objects. The
/// first object of a frame always fits, so a large one still arrives.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    bytes: usize,
    spent: usize,
    /// An object did not fit: nothing more is staged this frame.
    full: bool,
}

impl Budget {
    /// A budget of `bytes`.
    #[must_use]
    pub fn new(bytes: usize) -> Self {
        Self {
            bytes,
            spent: 0,
            full: false,
        }
    }

    /// No limit: what a run that waits for its loads stages.
    #[must_use]
    pub fn unlimited() -> Self {
        Self::new(usize::MAX)
    }

    /// The bytes spent.
    #[must_use]
    pub fn spent(&self) -> usize {
        self.spent
    }

    /// Whether an object did not fit.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Spends `bytes` if they fit (always for the first object); else the budget is full.
    fn take(&mut self, bytes: usize) -> bool {
        if bytes == 0 {
            return true;
        }
        let fits =
            !self.full && (self.spent == 0 || self.bytes - self.spent.min(self.bytes) >= bytes);
        if fits {
            self.spent = self.spent.saturating_add(bytes);
        } else {
            self.full = true;
        }
        fits
    }
}

/// The pictures `items` use (their own and their materials'), in first-use order.
fn pictures_of<'a>(library: &'a MeshLibrary, items: &'a [ViewItem]) -> Vec<&'a str> {
    let mut names: Vec<&str> = Vec::new();
    for item in items {
        let material = item.material.as_deref();
        let textures = material.and_then(|m| library.material_textures(m));
        let textures = textures.into_iter().flatten();
        for name in item.texture.as_deref().into_iter().chain(textures) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// Stages the uploads of `items` in `table` within `budget`: each picture the table does not
/// hold is given an id on its own, then the meshes; `staged` collects the pictures staged for
/// them. Returns the parts once everything is in the table, so they are drawn whole in one
/// frame; `None` while the budget runs out first (call again next frame).
pub fn stage(
    table: &mut DrawTable,
    library: &MeshLibrary,
    items: &[ViewItem],
    budget: &mut Budget,
    staged: &mut Vec<String>,
) -> Option<Vec<Part>> {
    for name in pictures_of(library, items) {
        if table.texture_id_of(name).is_some() || library.texture(name).is_none() {
            continue;
        }
        if !budget.take(picture_bytes(library, name)) {
            return None;
        }
        table.stage_texture(library, name);
        staged.push(name.to_owned());
    }
    let mut new_meshes = Vec::new();
    for item in items {
        let fresh = !table.has_shape(library, &item.shape, &item.entity);
        if fresh && !new_meshes.contains(&&item.shape) {
            new_meshes.push(&item.shape);
        }
    }
    let bytes = new_meshes
        .iter()
        .filter(|s| matches!(s, Shape::Model { .. }))
        .filter_map(|s| library.mesh(s))
        .map(mesh_bytes)
        .sum();
    if !budget.take(bytes) {
        return None;
    }
    let parts = table.resolve(library, items);
    table.unhold(staged.iter().map(String::as_str));
    staged.clear();
    Some(parts)
}
