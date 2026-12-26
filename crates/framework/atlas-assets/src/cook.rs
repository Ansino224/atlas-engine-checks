//! The cook step of an export (build-system design, section 6.2, EX-2): what a project reaches
//! from its roots, taken from the build cache and written into one pack.
//!
//! ```text
//! roots (project.atl) ──reach──> Reached { files, unused, problems }
//!                                   │ no problem
//!   build cache (outside the project): manifest.txt + objects ──cook──> Cooked { pack, entries }
//! ```
//!
//! - [`reach`] follows every reference from the roots: the `{ ref: .. }` references of the format
//!   (an asset id through the project index, a file by its path) and what the [`CookRules`] of
//!   each kind of file add (the fields of a document type, the files an import reads). Documents
//!   are resolved first (`extends`, `use`), so a parent is read but not packed: the built product
//!   holds it. Every reference that does not resolve is a problem; nothing stops at the first.
//! - [`cook`] refuses a reach with problems (`ATL-PACK-0007`) before it asks for any product, then
//!   takes every reached file from the [`Products`] and writes the pack. It writes no file: the
//!   caller writes the bytes it returns, so a refusal leaves nothing behind.
//! - [`reach_products`] packs an imported product in place of a source ([`Packed`]), and
//!   [`cook_on`] makes the products on several threads (EXP-C1). What makes them is the caller's
//!   [`Products::imported`]: this crate has no importer.
//! - [`BuildProducts`] are the products of `atlas build`: a reached document is its built text in
//!   the build cache (`ATL-PACK-0008` when the build has none), any other file is its bytes in the
//!   project (scripts as their text, sources as they are).
//!
//! The order of everything is the order of paths, so the same project gives the same pack bytes
//! wherever it is.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use atlas_core::{err, AtlasError, Diagnostic, Result};
use atlas_format::{index_ids, references, ComposeLimits, Document, Limits, Target};
use atlas_history::{Hash, Store};
use atlas_jobs::JobSystem;

use crate::errors::{
    BUILD_MANIFEST_INVALID, COOK_UNRESOLVED, MISSING_FILE_REF, NOT_BUILT, UNRESOLVED_ASSET_REF,
};
use crate::{
    product_path, read_documents, AssetIndex, EntryKind, LayerCache, PackManifest, PackWriter,
    Project, ProjectPath,
};

/// The first line of a built document's object in the store (`atlas build` writes `ok`, a line
/// break, then the resolved text).
pub const BUILT_PREFIX: &str = "ok\n"; // fixed: the status line of a stored build result
/// The first line of the build manifest.
const MANIFEST_HEADER: &str = "atlas-manifest 1\n"; // fixed: the version of the manifest format
/// The extension of a document.
const DOCUMENT: &str = ".atl"; // fixed: the extension of the text format
/// The document type of a scene, packed as [`EntryKind::Scene`].
const SCENE: &str = "scene"; // fixed: the header type of a scene document
/// The kind of a file that is not a document, by its extension (lower case).
const KINDS: [(&str, EntryKind); 13] = [
    ("as", EntryKind::Script),
    ("ats", EntryKind::Script),
    ("lua", EntryKind::Script),
    ("png", EntryKind::Texture),
    ("jpg", EntryKind::Texture),
    ("jpeg", EntryKind::Texture),
    ("gltf", EntryKind::Mesh),
    ("glb", EntryKind::Mesh),
    ("wav", EntryKind::Sound),
    ("ogg", EntryKind::Sound),
    ("qoa", EntryKind::Sound),
    ("ttf", EntryKind::Font),
    ("otf", EntryKind::Font),
]; // fixed: the sources the engine's importers and runtimes read

/// A file a document or a source names, and where it names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// Where the name is (`entities[0].Mesh.path`), for the message of a missing file.
    pub place: String,
    /// The project path it names.
    pub target: String,
}

/// The references a kind of file holds besides the `{ ref: .. }` references of the format: the
/// fields of a document type (`atlas-project`), the files an import reads (`atlas-import`).
pub trait CookRules {
    /// The files the resolved document `path` names through the fields of its type.
    ///
    /// # Errors
    /// A coded error when the document is not valid for its type; [`reach`] lists it as a
    /// problem.
    fn document_files(
        &self,
        project: &Project,
        path: &ProjectPath,
        document: &Document,
    ) -> Result<Vec<Named>>;

    /// The files the source `path` (a file that is not a document) needs.
    ///
    /// # Errors
    /// A coded error when the source cannot be read or is not valid; [`reach`] lists it as a
    /// problem.
    fn source_files(&self, project: &Project, path: &ProjectPath) -> Result<Vec<Named>>;

    /// Whether `path` is content an export could ship. A file that is not (a test, a native
    /// crate's sources) is never listed as unused.
    fn is_content(&self, path: &ProjectPath) -> bool;
}

/// How an export packs a file a document names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packed {
    /// The file itself.
    AsIs,
    /// The product of this kind an importer makes of it, at its [`product_path`]: neither the file
    /// nor what its import reads is packed for this.
    Product(EntryKind),
    /// Nothing: the file must be there and import, and no entry is made of it yet.
    LeftOut,
}

/// An imported product of a reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Product {
    /// The file it is made of.
    pub source: ProjectPath,
    /// What it is.
    pub kind: EntryKind,
    /// The first place that asks for it (`scenes/main.atl entities[0].Mesh.path`).
    pub reason: String,
}

/// What the roots of a project reach.
#[derive(Debug, Default)]
pub struct Reached {
    /// Every reached file and the kind of its pack entry, by path.
    pub files: BTreeMap<ProjectPath, EntryKind>,
    /// Every reached product, by the path of its entry.
    pub products: BTreeMap<ProjectPath, Product>,
    /// Content files nothing reaches (no reached document extends them and no product is made of
    /// them), sorted: the report of what the export leaves out.
    pub unused: Vec<ProjectPath>,
    /// Every reference that does not resolve and every file that cannot be read, in the order
    /// they were found.
    pub problems: Vec<AtlasError>,
}

/// The kind of the pack entry of a file that is not a document.
fn kind_of(path: &ProjectPath) -> EntryKind {
    let name = path.as_str().rsplit('/').next().unwrap_or_default();
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    KINDS
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(extension))
        .map_or(EntryKind::Other, |(_, kind)| *kind)
}

fn is_document(path: &ProjectPath) -> bool {
    path.as_str().ends_with(DOCUMENT)
}

/// The walk of [`reach`]: what is waiting, what was seen and what was found.
struct Walk<'a> {
    project: &'a Project,
    pending: BTreeSet<ProjectPath>,
    seen: BTreeSet<ProjectPath>,
    /// Files read to make products, waiting and seen; not packed for it.
    reading: BTreeSet<ProjectPath>,
    read: BTreeSet<ProjectPath>,
    products: BTreeMap<ProjectPath, Product>,
    problems: Vec<AtlasError>,
}

impl Walk<'_> {
    /// The file `target`, named by `file` at `place`, or a problem when it is not one of the
    /// project.
    fn target(&mut self, file: &ProjectPath, place: &str, target: &str) -> Option<ProjectPath> {
        let path = match ProjectPath::new(target) {
            Ok(path) => path,
            Err(error) => {
                self.problems.push(error);
                return None;
            }
        };
        if !self.project.exists(&path) {
            self.problems.push(AtlasError::coded(Diagnostic::new(
                &MISSING_FILE_REF,
                &[
                    ("file", file.to_string()),
                    ("target", path.to_string()),
                    ("path", place.to_owned()),
                ],
            )));
            return None;
        }
        Some(path)
    }

    /// Follows `target`, named by `file` at `place`: the file is packed.
    fn name(&mut self, file: &ProjectPath, place: &str, target: &str) {
        if let Some(path) = self.target(file, place, target) {
            if self.seen.insert(path.clone()) {
                self.pending.insert(path);
            }
        }
    }

    /// Follows `target`, named by `file` at `place`: the file is read for a product.
    fn consume(&mut self, file: &ProjectPath, place: &str, target: &str) -> Option<ProjectPath> {
        let path = self.target(file, place, target)?;
        if self.read.insert(path.clone()) {
            self.reading.insert(path.clone());
        }
        Some(path)
    }

    /// Asks for the product of kind `kind` of the file `named` by `file`.
    fn product(&mut self, file: &ProjectPath, named: &Named, kind: EntryKind) {
        let Some(source) = self.consume(file, &named.place, &named.target) else {
            return;
        };
        let Some(entry) = product_path(source.as_str(), kind) else {
            return self.problems.push(AtlasError::Internal(format!(
                "{kind:?} is not the kind of an imported product"
            )));
        };
        match ProjectPath::new(&entry) {
            Ok(entry) => {
                self.products.entry(entry).or_insert_with(|| Product {
                    source,
                    kind,
                    reason: format!("{file} {}", named.place),
                });
            }
            Err(error) => self.problems.push(error),
        }
    }

    /// Reads the files products are made of, and those their imports read.
    fn read_sources(&mut self, rules: &[&dyn CookRules]) {
        while let Some(path) = self.reading.pop_first() {
            if is_document(&path) {
                continue;
            }
            if let Err(error) = self.project.read_bytes(&path) {
                self.problems.push(error);
                continue;
            }
            for rule in rules {
                match rule.source_files(self.project, &path) {
                    Ok(list) => {
                        for named in list {
                            let _ = self.consume(&path, &named.place, &named.target);
                        }
                    }
                    Err(error) => self.problems.push(error),
                }
            }
        }
    }

    /// Follows the file `named` by `file`, which a rule did not find: a sound is packed as
    /// `packed` says, any other file as it is.
    fn follow_sound(
        &mut self,
        file: &ProjectPath,
        named: &Named,
        packed: &dyn Fn(&Named) -> Packed,
    ) {
        match packed(named) {
            sound @ Packed::Product(EntryKind::CookedSound) => {
                self.follow(file, named, &|_| sound);
            }
            _ => self.name(file, &named.place, &named.target),
        }
    }

    /// Follows the file `named` by `file`, packed as `packed` says.
    fn follow(&mut self, file: &ProjectPath, named: &Named, packed: &dyn Fn(&Named) -> Packed) {
        match packed(named) {
            Packed::AsIs => self.name(file, &named.place, &named.target),
            Packed::Product(kind) => self.product(file, named, kind),
            Packed::LeftOut => {
                let _ = self.consume(file, &named.place, &named.target);
            }
        }
    }

    /// Follows the `{ ref: .. }` references of the document `file`.
    fn references(
        &mut self,
        file: &ProjectPath,
        document: &Document,
        index: Option<&AssetIndex>,
        packed: &dyn Fn(&Named) -> Packed,
    ) {
        let found = index_ids(file.as_str(), &document.value)
            .and_then(|local| references(&document.value).map(|found| (local, found)));
        let (local, found) = match found {
            Ok(found) => found,
            Err(error) => return self.problems.push(error),
        };
        for reference in found {
            match &reference.target {
                Target::Id(id) => {
                    let Some(index) = index.filter(|_| !local.0.contains_key(id)) else {
                        continue;
                    };
                    match index.get(id) {
                        Some(entry) => {
                            let target = entry.path.as_str().to_owned();
                            self.name(file, &reference.path, &target);
                        }
                        None => self.problems.push(AtlasError::coded(Diagnostic::new(
                            &UNRESOLVED_ASSET_REF,
                            &[
                                ("file", file.to_string()),
                                ("id", id.as_str().to_owned()),
                                ("path", reference.path.clone()),
                            ],
                        ))),
                    }
                }
                Target::File(text) => {
                    let (place, target) = (reference.path.clone(), text.clone());
                    self.follow_sound(file, &Named { place, target }, packed);
                }
            }
        }
    }

    /// Follows what the rules name, each file packed as `packed` says, or lists their refusal.
    fn named(
        &mut self,
        file: &ProjectPath,
        found: Result<Vec<Named>>,
        packed: &dyn Fn(&Named) -> Packed,
    ) {
        match found {
            Ok(list) => {
                for named in list {
                    self.follow(file, &named, packed);
                }
            }
            Err(error) => self.problems.push(error),
        }
    }
}

/// Follows every reference from `roots` (project paths, usually the manifest `project.atl`),
/// reading documents with `limits`.
///
/// # Errors
/// The errors of listing the project (`ATL-ASSET-0005`, `0006`); a file or a reference that
/// fails is a [`Reached::problems`] entry instead, so every problem is reported at once.
pub fn reach(
    project: &Project,
    roots: &[&str],
    rules: &[&dyn CookRules],
    limits: &Limits,
) -> Result<Reached> {
    reach_products(project, roots, rules, limits, &|_| Packed::AsIs)
}

/// [`reach`] where `packed` says how each file a document names through its type or a packed
/// source names (the literals of a script, L-assets-16) is packed, and each sound a reference or a
/// root names. A file that is only read for a product (the source, its settings document, the
/// files its import reads) is neither packed nor unused; one that is also named as a file is
/// packed too.
///
/// # Errors
/// As [`reach`].
pub fn reach_products(
    project: &Project,
    roots: &[&str],
    rules: &[&dyn CookRules],
    limits: &Limits,
    packed: &dyn Fn(&Named) -> Packed,
) -> Result<Reached> {
    let documents = read_documents(project, limits)?;
    let mut walk = Walk {
        project,
        pending: BTreeSet::new(),
        seen: BTreeSet::new(),
        reading: BTreeSet::new(),
        read: BTreeSet::new(),
        products: BTreeMap::new(),
        problems: Vec::new(),
    };
    let index = AssetIndex::from_entries(documents.entries)
        .map_err(|error| walk.problems.push(error))
        .ok();
    for root in roots {
        match ProjectPath::new(root) {
            Ok(path) => {
                let named = Named {
                    place: "as a root".to_owned(),
                    target: path.as_str().to_owned(),
                };
                if packed(&named) == Packed::Product(EntryKind::CookedSound) {
                    walk.product(&path, &named, EntryKind::CookedSound);
                } else {
                    walk.seen.insert(path.clone());
                    walk.pending.insert(path);
                }
            }
            Err(error) => walk.problems.push(error),
        }
    }
    let mut layers = LayerCache::new();
    let mut files = BTreeMap::new();
    let mut parents = BTreeSet::new();
    while let Some(path) = walk.pending.pop_first() {
        let kind = if is_document(&path) {
            let resolved =
                match layers.resolve(project, path.as_str(), limits, &ComposeLimits::default()) {
                    Ok(resolved) => resolved,
                    Err(error) => {
                        walk.problems.push(error);
                        continue;
                    }
                };
            parents.extend(
                resolved
                    .inputs
                    .keys()
                    .filter_map(|n| ProjectPath::new(n).ok()),
            );
            let document = &resolved.document;
            walk.references(&path, document, index.as_ref(), packed);
            for rule in rules {
                let found = rule.document_files(project, &path, document);
                walk.named(&path, found, packed);
            }
            if document.header.doc_type == SCENE {
                EntryKind::Scene
            } else {
                EntryKind::Document
            }
        } else {
            if let Err(error) = project.read_bytes(&path) {
                walk.problems.push(error);
                continue;
            }
            for rule in rules {
                let found = rule.source_files(project, &path);
                walk.named(&path, found, packed);
            }
            kind_of(&path)
        };
        files.insert(path, kind);
    }
    walk.read_sources(rules);
    let unused = project
        .stamps()?
        .into_iter()
        .map(|(path, _)| path)
        .filter(|path| {
            !files.contains_key(path)
                && !parents.contains(path)
                && !walk.read.contains(path)
                && rules.iter().all(|rule| rule.is_content(path))
        })
        .collect();
    Ok(Reached {
        files,
        products: walk.products,
        unused,
        problems: walk.problems,
    })
}

/// Where the bytes of each reached file come from.
pub trait Products: Sync {
    /// The bytes of `path` in the pack, or `None` when there are none (not built).
    ///
    /// # Errors
    /// A coded error when the product exists and cannot be read.
    fn product(&self, path: &ProjectPath) -> Result<Option<Vec<u8>>>;

    /// The bytes of the product `wanted`, the entry `entry` of the pack, or `None` when there are
    /// none.
    ///
    /// # Errors
    /// A coded error when the source does not import.
    fn imported(&self, entry: &ProjectPath, wanted: &Product) -> Result<Option<Vec<u8>>>;
}

/// Products by the path of their entry.
impl Products for BTreeMap<ProjectPath, Vec<u8>> {
    fn product(&self, path: &ProjectPath) -> Result<Option<Vec<u8>>> {
        Ok(self.get(path).cloned())
    }

    fn imported(&self, entry: &ProjectPath, _wanted: &Product) -> Result<Option<Vec<u8>>> {
        Ok(self.get(entry).cloned())
    }
}

/// The products of `atlas build`: the built text of each document from the build cache, every
/// other file from the project.
#[derive(Debug)]
pub struct BuildProducts<'a> {
    project: &'a Project,
    store: Option<Store>,
    built: BTreeMap<ProjectPath, Hash>,
}

impl<'a> BuildProducts<'a> {
    /// Opens the build of `project`: the object store in the folder `cache` and the build
    /// manifest at `manifest` (both outside the export, and outside the project once the export
    /// moves the cache). Without a manifest nothing is built, and nothing is created.
    ///
    /// # Errors
    /// `ATL-PACK-0009` for a manifest that cannot be read or is not valid; `ATL-HIST-0006` when
    /// the store folder cannot be opened.
    pub fn open(project: &'a Project, cache: &Path, manifest: &Path) -> Result<Self> {
        let text = match std::fs::read_to_string(manifest) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    project,
                    store: None,
                    built: BTreeMap::new(),
                });
            }
            Err(error) => {
                return Err(err!(
                    BUILD_MANIFEST_INVALID,
                    reason = format!("it cannot be read ({error})")
                ));
            }
        };
        Ok(Self {
            project,
            built: parse_build_manifest(&text)?,
            store: Some(Store::open(cache)?),
        })
    }
}

impl Products for BuildProducts<'_> {
    fn product(&self, path: &ProjectPath) -> Result<Option<Vec<u8>>> {
        if !is_document(path) {
            return self.project.read_bytes(path).map(Some);
        }
        let (Some(hash), Some(store)) = (self.built.get(path), &self.store) else {
            return Ok(None);
        };
        let object = store.get(hash)?;
        match object.strip_prefix(BUILT_PREFIX.as_bytes()) {
            Some(text) => Ok(Some(text.to_vec())),
            None => Err(err!(
                BUILD_MANIFEST_INVALID,
                reason = format!("the product of `{path}` is not a built document")
            )),
        }
    }

    /// The build keeps no imported product; a host that has the importers makes them.
    fn imported(&self, _entry: &ProjectPath, _wanted: &Product) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }
}

/// A cooked pack and its report.
#[derive(Debug)]
pub struct Cooked {
    /// The bytes of the pack, for the caller to write.
    pub pack: Vec<u8>,
    /// Every entry besides the manifest with its kind and size in bytes, sorted by path.
    pub entries: Vec<(ProjectPath, EntryKind, u64)>,
    /// Content files nothing reaches (the same list as [`Reached::unused`]).
    pub unused: Vec<ProjectPath>,
}

/// Writes the reached content into a pack whose manifest is `manifest`.
///
/// # Errors
/// `ATL-PACK-0007` when the reach has problems (before any product is read), `ATL-PACK-0008` for a
/// reached file without a product, the errors of the products and those of the writer
/// (`ATL-PACK-0004` when the entry scene is not reached, `ATL-PACK-0006` for a project file named
/// `manifest.atl` or at the path of a product).
pub fn cook(reached: &Reached, products: &dyn Products, manifest: PackManifest) -> Result<Cooked> {
    cook_with(reached, products, manifest, |list| {
        list.iter().map(|p| make(products, *p)).collect()
    })
}

/// [`cook`] with the imported products made on `jobs`; the pack is the same on any number of
/// threads, and the error is the first in path order.
///
/// # Errors
/// As [`cook`].
pub fn cook_on(
    reached: &Reached,
    products: &dyn Products,
    manifest: PackManifest,
    jobs: &JobSystem,
) -> Result<Cooked> {
    cook_with(reached, products, manifest, |list| {
        let mut made: Vec<Result<Vec<u8>>> = list.iter().map(|_| Ok(Vec::new())).collect();
        jobs.parallel_map_into(list, &mut made, 1, |_, p| make(products, *p));
        made
    })
}

/// The bytes of the product `wanted`.
fn make(products: &dyn Products, (entry, wanted): (&ProjectPath, &Product)) -> Result<Vec<u8>> {
    match products.imported(entry, wanted)? {
        Some(bytes) => Ok(bytes),
        None => Err(err!(NOT_BUILT, path = wanted.source)),
    }
}

/// [`cook`] where `make_all` makes the imported products, in the order they are given.
fn cook_with(
    reached: &Reached,
    products: &dyn Products,
    manifest: PackManifest,
    make_all: impl FnOnce(&[(&ProjectPath, &Product)]) -> Vec<Result<Vec<u8>>>,
) -> Result<Cooked> {
    if let Some(first) = reached.problems.first() {
        return Err(err!(
            COOK_UNRESOLVED,
            count = reached.problems.len(),
            first = first
        ));
    }
    let mut writer = PackWriter::new(manifest);
    let mut entries = Vec::with_capacity(reached.files.len() + reached.products.len());
    let mut add = |path: &ProjectPath, kind: EntryKind, bytes: Vec<u8>| {
        entries.push((path.clone(), kind, bytes.len() as u64));
        writer.add(path.as_str(), kind, bytes)
    };
    for (path, kind) in &reached.files {
        let Some(bytes) = products.product(path)? else {
            return Err(err!(NOT_BUILT, path = path));
        };
        add(path, *kind, bytes)?;
    }
    let wanted: Vec<(&ProjectPath, &Product)> = reached.products.iter().collect();
    for ((path, product), bytes) in wanted.iter().zip(make_all(&wanted)) {
        add(path, product.kind, bytes?)?;
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(Cooked {
        pack: writer.finish()?,
        entries,
        unused: reached.unused.clone(),
    })
}

/// The text of the build manifest: the header line, then one line per built document with its
/// path, a tab and the hash of its stored object, sorted by path.
#[must_use]
pub fn build_manifest_text(outputs: &BTreeMap<String, Hash>) -> String {
    let mut text = String::from(MANIFEST_HEADER);
    for (name, hash) in outputs {
        let _ = writeln!(text, "{name}\t{hash}");
    }
    text
}

/// Reads the build manifest written by [`build_manifest_text`]; anything else is refused.
///
/// # Errors
/// `ATL-PACK-0009` naming the first line that is not what the writer produces.
pub fn parse_build_manifest(text: &str) -> Result<BTreeMap<ProjectPath, Hash>> {
    let invalid = |reason: String| err!(BUILD_MANIFEST_INVALID, reason = reason);
    let Some(body) = text.strip_prefix(MANIFEST_HEADER) else {
        return Err(invalid(
            "the first line is not `atlas-manifest 1`".to_owned(),
        ));
    };
    if !body.is_empty() && !body.ends_with('\n') {
        return Err(invalid("the last line has no line break".to_owned()));
    }
    let mut built = BTreeMap::new();
    let mut last: Option<&str> = None;
    for (number, line) in body.split_terminator('\n').enumerate() {
        let at = number + 2;
        let fields: Vec<&str> = line.split('\t').collect();
        let [name, hash] = fields.as_slice() else {
            return Err(invalid(format!(
                "line {at} is not a path, a tab and a hash"
            )));
        };
        let path = ProjectPath::new(name)
            .map_err(|_| invalid(format!("line {at} names `{name}`, not a project path")))?;
        let hash =
            Hash::from_hex(hash).ok_or_else(|| invalid(format!("line {at} has no valid hash")))?;
        if last.is_some_and(|last| last >= *name) {
            return Err(invalid(format!(
                "line {at} is not after the line before it in path order"
            )));
        }
        last = Some(name);
        built.insert(path, hash);
    }
    Ok(built)
}
