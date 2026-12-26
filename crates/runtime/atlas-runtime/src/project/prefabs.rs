//! The prefabs of a project in its run (SPN-1, scene-prefabs-and-overrides section 11.2).
//!
//! - The library is every `.atl` document under `prefabs/`, read through the run's
//!   [`ContentSource`] (the same for a folder and a pack); a prefab's name is its file's stem.
//!   Two files with one stem, a document of another type and a prefab with an `Environment` (a
//!   property of the scene) are refused naming the file. A project without the folder reads
//!   nothing.
//! - The entry scene is flattened with it once, at load, and the **flattened** scene is the
//!   document the run reads: the spawned components and the looks, lights and cameras read from
//!   the document, so an override of a `Look` or a `Light` is seen without a rule of its own. A
//!   scene without instances is kept as it is (its hash does not change).
//! - An unknown or cyclic prefab (`ATL-SCENE-0003`, `0004`) names the files: the scene, or the
//!   file of each prefab, instead of the library's names.

use std::collections::BTreeMap;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_reflect::Value;
use atlas_scene::errors::{BAD_PREFAB, PREFAB_CYCLE, UNKNOWN_PREFAB};
use atlas_scene::{flatten, FlattenLimits, Prefab, PrefabLibrary, PREFAB_VERSION};

use crate::content::{io_error, read_text, ContentSource};

/// The folder of a project's prefabs.
const PREFABS_DIR: &str = "prefabs"; // fixed: scene-prefabs-and-overrides section 11.2
/// The extension of a prefab document.
const EXTENSION: &str = ".atl"; // fixed: the extension of the engine's documents
/// The header type of a prefab document.
const PREFAB_TYPE: &str = "prefab"; // fixed: `//! atlas prefab 1`
/// The component that is a property of the scene, never of a prefab.
const ENVIRONMENT: &str = "Environment"; // fixed: the scene's environment of atlas-scene
/// The name `atlas_scene::flatten` gives the document it flattens in its errors.
const ROOT_NAME: &str = "(document)"; // fixed: the root name of atlas-scene's flatten
/// What separates the prefabs of a cycle in `ATL-SCENE-0004`.
const CYCLE_SEPARATOR: &str = " -> "; // fixed: the wording of ATL-SCENE-0004

/// The prefabs of a project and the file of each, by name.
#[derive(Debug, Default)]
pub(super) struct Library {
    prefabs: PrefabLibrary,
    files: BTreeMap<String, String>,
}

/// `ATL-SCENE-0002`: the prefab `file` cannot be used, at `path`.
fn bad(file: &str, path: &str, reason: &str) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &BAD_PREFAB,
        &[
            ("file", file.to_owned()),
            ("path", path.to_owned()),
            ("reason", reason.to_owned()),
        ],
    ))
}

/// The documents under `prefabs/` of `source`, in path order.
///
/// # Errors
/// `ATL-PROJECT-0005` when the folder cannot be read.
pub(super) fn prefab_files(source: &dyn ContentSource) -> Result<Vec<String>> {
    let mut found = source
        .files_under(PREFABS_DIR)
        .map_err(|e| io_error(source, PREFABS_DIR, &e))?;
    found.retain(|path| path.ends_with(EXTENSION));
    Ok(found)
}

impl Library {
    /// Reads every prefab under `prefabs/` of `source`, in path order.
    ///
    /// # Errors
    /// `ATL-PROJECT-0005` when the folder or a file cannot be read; the errors of reading a
    /// document (`ATL-FORMAT-*`, `ATL-FORMAT-0007` for a newer version) and of a prefab
    /// (`ATL-SCENE-0002`), which also refuses two files of one stem (naming both), a document of
    /// another type and an entity with an `Environment`.
    pub(super) fn read(source: &dyn ContentSource, limits: &atlas_format::Limits) -> Result<Self> {
        let mut library = Self::default();
        for path in prefab_files(source)? {
            let file_name = path.rsplit('/').next().unwrap_or_default();
            let Some(name) = file_name.strip_suffix(EXTENSION).filter(|n| !n.is_empty()) else {
                continue;
            };
            if let Some(first) = library.files.get(name) {
                return Err(bad(
                    &path,
                    "(the file name)",
                    &format!("the prefab name `{name}` is also the name of `{first}`; rename one"),
                ));
            }
            let prefab = read_prefab(source, &path, limits)?;
            library.prefabs.insert(name, prefab);
            library.files.insert(name.to_owned(), path);
        }
        Ok(library)
    }

    /// The prefabs by name, and their names in order, for the spawns of the run (SPN-3).
    pub(super) fn into_parts(self) -> (PrefabLibrary, Vec<String>) {
        (self.prefabs, self.files.into_keys().collect())
    }

    /// The entry scene `value` (the document of `path`) with every instance replaced by the
    /// entities of its prefab, the overrides applied; the other fields of the document stay. A
    /// scene without instances is returned as it is.
    ///
    /// # Errors
    /// The errors of reading the scene as a prefab and of flattening it (`ATL-SCENE-0002` to
    /// `0011`), the unknown and cyclic prefabs naming their files.
    pub(super) fn flatten_scene(&self, path: &str, value: Value) -> Result<Value> {
        let Value::Struct(fields) = value else {
            return Ok(value);
        };
        let has_instances = fields.iter().any(|(name, field)| {
            name == "instances" && !matches!(field, Value::List(l) if l.is_empty())
        });
        if !has_instances {
            return Ok(Value::Struct(fields));
        }
        let table: Vec<(String, Value)> = fields
            .iter()
            .filter(|(name, _)| matches!(name.as_str(), "entities" | "relations" | "instances"))
            .cloned()
            .collect();
        let scene = Prefab::from_value(path, &Value::Struct(table))?;
        let flat = flatten(&scene, &self.prefabs, &FlattenLimits::default())
            .map_err(|e| self.name_files(e, path))?;
        let Value::Struct(mut made) = flat.to_prefab().to_value() else {
            return Err(AtlasError::Internal(
                "a flattened prefab is a struct".into(),
            ));
        };
        let mut out = Vec::with_capacity(fields.len() + 1);
        for (name, field) in fields {
            match name.as_str() {
                "instances" => {}
                "entities" | "relations" => {
                    if let Some(at) = made.iter().position(|(n, _)| *n == name) {
                        out.push(made.remove(at));
                    }
                }
                _ => out.push((name, field)),
            }
        }
        out.extend(made);
        Ok(Value::Struct(out))
    }

    /// The files the `Mesh` fields of each prefab name (its instances flattened), by prefab name,
    /// in field order without repeats: what a `preload` of it loads (BL-2). A prefab that does
    /// not flatten (a cycle, an unknown prefab inside it) has none: no spawn can make it.
    pub(super) fn mesh_files(&self) -> crate::scene_draw::PrefabFiles {
        let mut out = BTreeMap::new();
        for name in self.files.keys() {
            let Some(prefab) = self.prefabs.get(name) else {
                continue;
            };
            let Ok(flat) = flatten(prefab, &self.prefabs, &FlattenLimits::default()) else {
                continue;
            };
            let mut files: Vec<(String, atlas_scene_render::Kind)> = Vec::new();
            let meshes = flat
                .entities
                .iter()
                .filter_map(|e| atlas_scene_render::field(&e.fields, atlas_scene_render::MESH));
            for mesh in meshes {
                for (path, kind) in atlas_scene_render::mesh_files(mesh) {
                    if !files.iter().any(|(p, _)| p == path) {
                        files.push((path.to_owned(), kind));
                    }
                }
            }
            out.insert(name.clone(), files);
        }
        out
    }

    /// `error` with the files of the prefabs it names instead of their names: the scene `scene`
    /// for the document being flattened. Other errors are returned as they are.
    fn name_files(&self, error: AtlasError, scene: &str) -> AtlasError {
        let AtlasError::Coded(diagnostic) = &error else {
            return error;
        };
        let file = |name: &str| match name {
            ROOT_NAME => scene.to_owned(),
            _ => self
                .files
                .get(name)
                .cloned()
                .unwrap_or_else(|| name.to_owned()),
        };
        let info = if diagnostic.code == UNKNOWN_PREFAB.code {
            &UNKNOWN_PREFAB
        } else if diagnostic.code == PREFAB_CYCLE.code {
            &PREFAB_CYCLE
        } else {
            return error;
        };
        let args: Vec<(&str, String)> = diagnostic
            .args
            .iter()
            .map(|(key, value)| {
                let value = match key.as_str() {
                    "host" => file(value),
                    "cycle" => value
                        .split(CYCLE_SEPARATOR)
                        .map(file)
                        .collect::<Vec<_>>()
                        .join(CYCLE_SEPARATOR),
                    _ => value.clone(),
                };
                (key.as_str(), value)
            })
            .collect();
        AtlasError::coded(Diagnostic::new(info, &args))
    }
}

/// The prefab document `path` of `source`.
fn read_prefab(
    source: &dyn ContentSource,
    path: &str,
    limits: &atlas_format::Limits,
) -> Result<Prefab> {
    let document = atlas_format::parse(path, &read_text(source, path)?, limits)?;
    let kind = document.header.doc_type.as_str();
    if kind != PREFAB_TYPE {
        return Err(bad(
            path,
            "(the header)",
            &format!("a prefab document starts with `//! atlas prefab 1`, not a `{kind}` header"),
        ));
    }
    document.expect_version(path, PREFAB_VERSION)?;
    let prefab = Prefab::from_value(path, &document.value)?;
    if let Some(at) = prefab
        .entities
        .iter()
        .position(|e| e.fields.iter().any(|(name, _)| name == ENVIRONMENT))
    {
        return Err(bad(
            path,
            &format!("entities[{at}].{ENVIRONMENT}"),
            "an Environment is a property of the scene, not of a prefab",
        ));
    }
    Ok(prefab)
}

#[cfg(test)]
#[path = "prefabs_tests.rs"]
mod tests;
