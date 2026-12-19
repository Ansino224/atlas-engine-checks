//! The files a `Mesh` component names: the path is checked as a project path (relative, no
//! `..`), the file is read through the project's confined door, imported by `atlas-import` and
//! converted into mesh parts. Models are cached by the content hash of the file, so two
//! entities (or two paths with the same bytes) share one import, and an edited file is a new
//! entry. A run of a pack has no folder: its loader reads imported products instead
//! ([`ModelLoader::set_products`], [`product`]) and imports nothing. Nothing here reads the clock
//! or the environment.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use atlas_assets::errors::PACK_NOT_IMPORTED;
use atlas_assets::{product_path, refusal_in, EntryKind, Project as Files, ProjectPath};
use atlas_core::{err, AtlasError, ErrorInfo, Result};
use atlas_history::Hash;
use atlas_import::errors::MISSING_DEPENDENCY;
use atlas_import::{import_file, Imported, ImporterSet, TextureAsset};
use atlas_math::Mat4;
use atlas_reflect::Value;

use crate::errors::{MODEL_LOAD, WRONG_FILE_KIND};
use crate::items::{ModelSource, ViewItem};
use crate::meshes::{MeshLibrary, TextureData};
use crate::model::{self, Converted};
use crate::product;

/// The codes a loader reports with: `model_load` takes `entity`, `path` and `reason`;
/// `wrong_kind` takes `path`, `found` and `wanted`. A host with its own wording (the editor)
/// passes its own codes with the same arguments.
#[derive(Clone, Copy, Debug)]
pub struct LoadCodes {
    /// The entity cannot show its model.
    pub model_load: ErrorInfo,
    /// The file is of another kind than the component asked for.
    pub wrong_kind: ErrorInfo,
}

impl Default for LoadCodes {
    fn default() -> Self {
        Self {
            model_load: MODEL_LOAD,
            wrong_kind: WRONG_FILE_KIND,
        }
    }
}

/// A model file as last imported: the hash of its bytes, its name in the library and the
/// project paths of the files it read (its pictures), for live reload.
#[derive(Clone, Debug)]
pub(crate) struct Loaded {
    pub(crate) bytes: Hash,
    pub(crate) name: String,
    pub(crate) reads: BTreeSet<String>,
}

/// Reads the bytes of a pack's entry by its path.
pub type ReadProduct = Arc<dyn Fn(&str) -> std::io::Result<Vec<u8>> + Send + Sync>;

/// Reads and caches the model and texture files of one project.
pub struct ModelLoader {
    pub(crate) root: Option<PathBuf>,
    set: ImporterSet,
    pub(crate) imports: usize,
    pub(crate) codes: LoadCodes,
    /// The models imported, by path.
    models: BTreeMap<String, Loaded>,
    /// The library name of each picture read, by path.
    pictures: BTreeMap<String, String>,
    /// The library names a path no longer has, until [`ModelLoader::forget_replaced`].
    replaced: BTreeSet<String>,
    /// Where products are read from; the folder is then not used.
    pub(crate) products: Option<ReadProduct>,
}

impl Default for ModelLoader {
    fn default() -> Self {
        Self::with_codes(LoadCodes::default())
    }
}

impl std::fmt::Debug for ModelLoader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelLoader")
            .field("root", &self.root)
            .field("imports", &self.imports)
            .finish_non_exhaustive()
    }
}

impl Clone for ModelLoader {
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
            set: ImporterSet::standard(),
            imports: self.imports,
            codes: self.codes,
            models: self.models.clone(),
            pictures: self.pictures.clone(),
            replaced: self.replaced.clone(),
            products: self.products.clone(),
        }
    }
}

pub(crate) fn kind_of(imported: &Imported) -> &'static str {
    match imported {
        Imported::Texture(_) => "a picture",
        Imported::Model(_) => "a model",
        _ => "another kind of asset",
    }
}

/// `codes.model_load`: `entity` cannot show the model at `path` because of `reason`. When the
/// model file was found and the cause is in it or in a file it names (an `ATL-IMPORT-*` error),
/// the first hint is about that cause, not the `path`: a missing file the model names
/// (`ATL-IMPORT-0014`) is named, any other cause gives its own hint.
#[must_use]
pub fn model_load(codes: &LoadCodes, entity: &str, path: &str, reason: &AtlasError) -> AtlasError {
    let cause = reason.to_diagnostic();
    let hint = if cause.code == MISSING_DEPENDENCY.code {
        let file = cause
            .args
            .iter()
            .find(|(k, _)| k == "file")
            .map_or("", |(_, v)| v.as_str());
        Some(format!(
            "The model `{path}` is found, but the file `{file}` it names is not next to it: copy `{file}` into the folder of the model, or export the model with its files embedded (a .glb)."
        ))
    } else if cause.code.to_string().starts_with("ATL-IMPORT-") {
        cause.hints.first().cloned()
    } else {
        None
    };
    let error = err!(
        codes.model_load,
        entity = entity,
        path = path,
        reason = reason
    );
    match hint {
        Some(hint) => {
            let mut d = error.to_diagnostic();
            d.hints.insert(0, hint);
            AtlasError::coded(d)
        }
        None => error,
    }
}

/// `codes.wrong_kind`: the file at `path` is `found`, the component asked for `wanted`.
#[must_use]
pub fn wrong_kind(codes: &LoadCodes, path: &str, found: &str, wanted: &str) -> AtlasError {
    err!(
        codes.wrong_kind,
        path = path,
        found = found,
        wanted = wanted
    )
}

impl ModelLoader {
    /// A loader that reports with `codes`.
    #[must_use]
    pub fn with_codes(codes: LoadCodes) -> Self {
        Self {
            root: None,
            set: ImporterSet::standard(),
            imports: 0,
            codes,
            models: BTreeMap::new(),
            pictures: BTreeMap::new(),
            replaced: BTreeSet::new(),
            products: None,
        }
    }

    /// The codes it reports with.
    #[must_use]
    pub fn codes(&self) -> &LoadCodes {
        &self.codes
    }

    /// The project folder the paths are relative to.
    pub fn set_root(&mut self, root: &Path) {
        self.root = Some(root.to_path_buf());
    }

    /// Models and pictures come from the imported products `read` gives, not from a folder.
    pub fn set_products(&mut self, read: ReadProduct) {
        self.products = Some(read);
    }

    /// Whether models and pictures come from the products of a pack, not from a folder.
    #[must_use]
    pub fn reads_products(&self) -> bool {
        self.products.is_some()
    }

    /// Models imported so far (a cache hit does not count).
    #[must_use]
    pub fn imports(&self) -> usize {
        self.imports
    }

    fn files(&self) -> Result<Files> {
        let root = self
            .root
            .as_deref()
            .ok_or_else(|| AtlasError::Internal("the loader has no project folder".to_owned()))?;
        Files::open(root)
    }

    /// Brings the model file at `path` into `library` and returns its name there (it names the
    /// content hash of the file, so equal bytes share one entry).
    ///
    /// # Errors
    /// `ATL-ASSET-0003` for a path that is not inside the project, `ATL-ASSET-0004`, `0005` or
    /// `0007` when the file cannot be read, the `wrong_kind` code for a file that is not a model,
    /// and the importer's error for a file that is not a valid model. Over products
    /// `ATL-PACK-0012` when there is none of the file and `ATL-PACK-0013` for a damaged one.
    pub fn load(&mut self, library: &mut MeshLibrary, path: &str) -> Result<String> {
        let source = ProjectPath::new(path)?;
        if let Some(read) = self.products.clone() {
            return self.load_product(library, &source, &read);
        }
        let files = self.files()?;
        let bytes = Hash::of(&files.read_bytes(&source)?);
        if let Some(seen) = self.models.get(path) {
            if seen.bytes == bytes && library.has_model(&seen.name) {
                return Ok(seen.name.clone());
            }
        }
        let name = format!("model/{bytes}");
        if library.has_model(&name) {
            // The same bytes under another path: one entry, which read the same files.
            let reads = self
                .models
                .values()
                .find(|m| m.name == name)
                .map(|m| m.reads.clone())
                .unwrap_or_default();
            let loaded = Loaded {
                bytes,
                name: name.clone(),
                reads,
            };
            self.keep_model(path, loaded);
            return Ok(name);
        }
        self.import(library, &files, &source, name, bytes)
    }

    /// The name in `library` of the model or picture at `path`, when it was loaded and is still
    /// there: what an entity made later uses without reading the file again (BL-1).
    #[must_use]
    pub fn known(&self, library: &MeshLibrary, path: &str) -> Option<String> {
        if let Some(seen) = self.models.get(path) {
            return library.has_model(&seen.name).then(|| seen.name.clone());
        }
        let name = self.pictures.get(path)?;
        library.texture(name).is_some().then(|| name.clone())
    }

    /// Records `loaded` as the version of `path`; the one before it is replaced.
    pub(crate) fn keep_model(&mut self, path: &str, loaded: Loaded) {
        let name = loaded.name.clone();
        let old = self.models.insert(path.to_owned(), loaded);
        self.replaced
            .extend(old.map(|o| o.name).filter(|o| *o != name));
    }

    /// Records `name` as the picture at `path`; the one before it is replaced.
    pub(crate) fn keep_picture(&mut self, path: &str, name: &str) {
        let old = self.pictures.insert(path.to_owned(), name.to_owned());
        self.replaced.extend(old.filter(|o| o != name));
    }

    /// Takes out of `library` the versions of models and pictures that a newer one replaced
    /// (L-scene-render-09). One that another path still has, or that is `drawn` (asked with its
    /// library name), stays, and the next call asks again.
    pub fn forget_replaced(&mut self, library: &mut MeshLibrary, drawn: &dyn Fn(&str) -> bool) {
        let models = self.models.values().map(|m| m.name.as_str());
        let pictures = self.pictures.values().map(String::as_str);
        let current: BTreeSet<&str> = models.chain(pictures).collect();
        self.replaced.retain(|name| {
            if current.contains(name.as_str()) {
                return false;
            }
            if drawn(name) {
                return true;
            }
            if library.has_model(name) {
                library.remove_model(name);
            } else {
                library.remove_texture(name);
            }
            false
        });
    }

    /// Imports the model at `source` into `library` as `name` and records what it read.
    fn import(
        &mut self,
        library: &mut MeshLibrary,
        files: &Files,
        source: &ProjectPath,
        name: String,
        bytes: Hash,
    ) -> Result<String> {
        let (converted, reads) = import_model(files, &self.set, source, &name, &self.codes)?;
        self.imports += 1;
        model::add(library, &name, converted);
        let loaded = Loaded {
            bytes,
            name: name.clone(),
            reads,
        };
        self.keep_model(source.as_str(), loaded);
        Ok(name)
    }

    /// Brings the product of the model at `source` into `library`.
    fn load_product(
        &mut self,
        library: &mut MeshLibrary,
        source: &ProjectPath,
        read: &ReadProduct,
    ) -> Result<String> {
        if let Some(seen) = self.models.get(source.as_str()) {
            if library.has_model(&seen.name) {
                return Ok(seen.name.clone());
            }
        }
        let (entry, data) = read_product(read, source, EntryKind::Model)?;
        let bytes = Hash::of(&data);
        let name = format!("model/{bytes}");
        if !library.has_model(&name) {
            let converted = product::decode_model(&entry, &name, &data)?;
            self.imports += 1;
            model::add(library, &name, converted);
        }
        let loaded = Loaded {
            bytes,
            name: name.clone(),
            reads: BTreeSet::new(),
        };
        self.keep_model(source.as_str(), loaded);
        Ok(name)
    }

    /// The model files that read `path` (a model itself, or a picture a model names), sorted:
    /// what a reload of `path` must import again.
    #[must_use]
    pub fn dependents(&self, path: &str) -> Vec<String> {
        self.models
            .iter()
            .filter(|(model, seen)| *model == path || seen.reads.contains(path))
            .map(|(model, _)| model.clone())
            .collect()
    }

    /// Live reload of the file at `path`: a model is imported again (with the files it names)
    /// under a new name, a picture is read again; returns the new name. On an error the
    /// library is not changed, so the old version stays in use. The old version stays in the
    /// library until [`ModelLoader::forget_replaced`].
    ///
    /// # Errors
    /// As [`ModelLoader::load`] and [`ModelLoader::texture`].
    pub fn reload(&mut self, library: &mut MeshLibrary, path: &str) -> Result<String> {
        let Some(seen) = self.models.get(path) else {
            return self.picture(library, path, false);
        };
        let files = self.files()?;
        let source = ProjectPath::new(path)?;
        let bytes = Hash::of(&files.read_bytes(&source)?);
        // The name covers the bytes of every file the last import read, so a changed picture
        // gives the model a new name, and its parts, textures and materials new entries.
        let mut key = bytes.to_string();
        for read in &seen.reads {
            let content = ProjectPath::new(read)
                .and_then(|p| files.read_bytes(&p))
                .map_or_else(|_| "absent".to_owned(), |b| Hash::of(&b).to_string());
            let _ = write!(key, "\n{read}\n{content}");
        }
        let name = format!("model/{}", Hash::of(key.as_bytes()));
        if library.has_model(&name) {
            let loaded = Loaded {
                bytes,
                name: name.clone(),
                reads: seen.reads.clone(),
            };
            self.keep_model(path, loaded);
            return Ok(name);
        }
        self.import(library, &files, &source, name, bytes)
    }

    /// Brings the picture file at `path` into `library` and returns its name there (the content
    /// hash of the decoded pixels and flags). A view texture (`view:<name>`) keeps its own
    /// name: a black texel holds its place until a renderer draws the camera into it.
    ///
    /// # Errors
    /// As [`ModelLoader::load`], for a picture.
    pub fn texture(&mut self, library: &mut MeshLibrary, path: &str) -> Result<String> {
        self.picture(library, path, false)
    }

    /// Reads the file at `path` (a model or a picture) again and puts its decoded pixels back
    /// into `library` under the same names (they are content hashes), after a host dropped
    /// them with [`MeshLibrary::release_pixels`]: a lost device uploads them again. Returns the
    /// name of the model or the picture.
    ///
    /// # Errors
    /// As [`ModelLoader::load`] and [`ModelLoader::texture`].
    pub fn restore(&mut self, library: &mut MeshLibrary, path: &str) -> Result<String> {
        if atlas_scene::view_name(path).is_some() {
            return self.picture(library, path, true);
        }
        let files = self.files()?;
        let source = ProjectPath::new(path)?;
        let bytes = Hash::of(&files.read_bytes(&source)?);
        let known = self.models.get(path).map(|m| m.name.clone());
        let name = known.unwrap_or_else(|| format!("model/{bytes}"));
        if library.has_model(&name) {
            return self.import(library, &files, &source, name, bytes);
        }
        self.picture(library, path, true)
    }

    fn picture(&mut self, library: &mut MeshLibrary, path: &str, again: bool) -> Result<String> {
        if atlas_scene::view_name(path).is_some() {
            if again || library.texture(path).is_none() {
                let black = TextureData {
                    width: 1,
                    height: 1,
                    rgba: vec![0, 0, 0, u8::MAX],
                    srgb: true,
                    sampler: atlas_render::SamplerDesc::default(),
                };
                library.add_texture(path, black);
            }
            return Ok(path.to_owned());
        }
        let source = ProjectPath::new(path)?;
        if let Some(read) = &self.products {
            let (entry, data) = read_product(read, &source, EntryKind::Picture)?;
            let name = format!("texture/{}", Hash::of(&data));
            if again || library.texture(&name).is_none() {
                library.add_texture(&name, product::decode_picture(&entry, &data)?);
            }
            self.keep_picture(path, &name);
            return Ok(name);
        }
        let files = self.files()?;
        let asset = import_picture(&files, &self.set, &source, &self.codes)?;
        let name = format!("texture/{}", asset.content_hash);
        if again || library.texture(&name).is_none() {
            library.add_texture(&name, model::texture_data(&asset));
        }
        self.keep_picture(path, &name);
        Ok(name)
    }
}

/// Imports the model at `source` and converts it under `name`; also the project paths of the
/// files it read (its pictures).
pub(crate) fn import_model(
    files: &Files,
    set: &ImporterSet,
    source: &ProjectPath,
    name: &str,
    codes: &LoadCodes,
) -> Result<(Converted, BTreeSet<String>)> {
    let path = source.as_str();
    let asset = match import_file(files, set, source)? {
        Imported::Model(asset) => asset,
        other => return Err(wrong_kind(codes, path, kind_of(&other), "a model")),
    };
    let folder = path
        .rsplit_once('/')
        .map_or(String::new(), |(f, _)| format!("{f}/"));
    let mut reads = BTreeSet::new();
    let mut file = |relative: &str| {
        let at = ProjectPath::new(&format!("{folder}{relative}")).ok()?;
        reads.insert(at.as_str().to_owned());
        match import_file(files, set, &at).ok()? {
            Imported::Texture(t) => Some(t),
            _ => None,
        }
    };
    let converted = model::convert(&asset, name, &mut file);
    Ok((converted, reads))
}

/// Imports the picture at `source`.
pub(crate) fn import_picture(
    files: &Files,
    set: &ImporterSet,
    source: &ProjectPath,
    codes: &LoadCodes,
) -> Result<TextureAsset> {
    match import_file(files, set, source)? {
        Imported::Texture(asset) => Ok(asset),
        other => {
            let found = kind_of(&other);
            Err(wrong_kind(codes, source.as_str(), found, "a picture"))
        }
    }
}

/// The path and the bytes of the product of kind `kind` of `source`.
pub(crate) fn read_product(
    read: &ReadProduct,
    source: &ProjectPath,
    kind: EntryKind,
) -> Result<(String, Vec<u8>)> {
    let missing = || err!(PACK_NOT_IMPORTED, path = source);
    let entry = product_path(source.as_str(), kind).ok_or_else(missing)?;
    // A damaged entry keeps its own code (`ATL-PACK-0003`).
    let data = read(&entry).map_err(|e| refusal_in(&e).unwrap_or_else(missing))?;
    Ok((entry, data))
}

/// A loader and the library it fills, as the source of models of [`crate::entity_items`].
pub struct Models<'a> {
    loader: &'a mut ModelLoader,
    library: &'a mut MeshLibrary,
}

impl<'a> Models<'a> {
    /// Models read by `loader` into `library`.
    pub fn new(loader: &'a mut ModelLoader, library: &'a mut MeshLibrary) -> Self {
        Self { loader, library }
    }
}

/// The override colour of a `Mesh` value: `r g b` or `r g b a`, each clamped to 0..1; empty or
/// any other length means no override.
#[expect(
    clippy::cast_possible_truncation,
    reason = "colours are stored as f32 for the GPU"
)]
pub(crate) fn color(mesh: &Value) -> Option<[f32; 4]> {
    let Some(Value::List(list)) = mesh.field("color") else {
        return None;
    };
    if list.len() != 3 && list.len() != 4 {
        return None;
    }
    let mut out = [1.0_f32; 4];
    for (slot, v) in out.iter_mut().zip(list) {
        *slot = match v {
            Value::Float(f) if f.is_finite() => f.clamp(0.0, 1.0) as f32,
            _ => return None,
        };
    }
    Some(out)
}

impl ModelSource for Models<'_> {
    fn items(&mut self, entity: &str, mesh: &Value, world: Mat4) -> Result<Vec<ViewItem>> {
        let path = match mesh.field("path") {
            Some(Value::Str(p)) => p.as_str(),
            _ => "",
        };
        let codes = self.loader.codes;
        let name = self
            .loader
            .load(self.library, path)
            .map_err(|reason| model_load(&codes, entity, path, &reason))?;
        let mut items = model::items(self.library, entity, &name, world);
        if let Some(rgba) = color(mesh) {
            for item in &mut items {
                item.color = rgba;
            }
        }
        if let Some(Value::Str(texture)) = mesh
            .field("texture")
            .filter(|t| *t != &Value::Str(String::new()))
        {
            let texture = self
                .loader
                .texture(self.library, texture)
                .map_err(|reason| model_load(&codes, entity, texture, &reason))?;
            for item in &mut items {
                item.texture = Some(texture.clone());
            }
        }
        Ok(items)
    }
}
