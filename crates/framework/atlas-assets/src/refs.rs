//! Resolving the references of a document against the project.
//!
//! [`atlas_format::check_references`] resolves identifiers inside one document only and would
//! reject a reference to another document (`{ ref: "tex_9q2x8" }`), so it is not used for a
//! project. Here an identifier resolves if the (resolved) document itself declares it as an
//! element, or if the [`AssetIndex`] has a document that declares it; a file reference resolves
//! if the file exists, relative to the project folder like every project path.
//!
//! The answer depends on things outside the document (the index, the files), so
//! [`check_references`] also returns them as **inputs** with the name and hash a task cache can
//! record, and [`input_hash`] says what such an input is worth now.

use std::collections::BTreeMap;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_format::{index_ids, references, Target};
use atlas_history::Hash;
use atlas_reflect::Value;

use crate::errors::{MISSING_FILE_REF, UNRESOLVED_ASSET_REF};
use crate::{AssetIndex, Project, ProjectPath};

/// Prefix of the input name of an asset id.
const ID_INPUT: &str = "ref-id:"; // fixed: names an input kind, part of the cache table format
/// Prefix of the input name of a file reference.
const FILE_INPUT: &str = "ref-file:"; // fixed: names an input kind, part of the cache table format

/// What checking the references of one document found.
#[derive(Debug, Default)]
pub struct RefCheck {
    /// One error per reference that does not resolve, in document order.
    pub problems: Vec<AtlasError>,
    /// What the answer depended on, to record in a cache: input name and [`input_hash`] value.
    pub inputs: BTreeMap<String, Hash>,
}

fn entry_hash(index: &AssetIndex, id: &atlas_format::StableId) -> Hash {
    match index.get(id) {
        Some(entry) => Hash::of(format!("present\0{}\0{}", entry.path, entry.hash).as_bytes()),
        None => Hash::of(b"absent"),
    }
}

fn file_hash(project: &Project, path: &ProjectPath) -> Hash {
    Hash::of(if project.exists(path) {
        b"present".as_slice()
    } else {
        b"absent"
    })
}

/// What the input `name` (from [`RefCheck::inputs`]) is worth now, or `None` if it is not a
/// reference input, its path is not allowed, or there is no index to ask.
#[must_use]
pub fn input_hash(project: &Project, index: Option<&AssetIndex>, name: &str) -> Option<Hash> {
    if let Some(id) = name.strip_prefix(ID_INPUT) {
        let id = atlas_format::StableId::parse(id).ok()?;
        return index.map(|index| entry_hash(index, &id));
    }
    let path = ProjectPath::new(name.strip_prefix(FILE_INPUT)?).ok()?;
    Some(file_hash(project, &path))
}

/// Checks every reference of `value`, the resolved document `file`.
///
/// With `index` of `None` (the ids of the project are ambiguous, so no lookup would be sound) only
/// the references to files are checked.
///
/// # Errors
/// The errors of reading the references (`ATL-FORMAT-0018`, `ATL-FORMAT-0011`, duplicate ids).
/// A reference that does not resolve is a [`RefCheck::problems`] entry, not an error:
/// `ATL-ASSET-0008` for an identifier, `ATL-ASSET-0009` for a file.
pub fn check_references(
    project: &Project,
    index: Option<&AssetIndex>,
    file: &str,
    value: &Value,
) -> Result<RefCheck> {
    let local = index_ids(file, value)?;
    let mut check = RefCheck::default();
    for reference in references(value)? {
        match &reference.target {
            Target::Id(id) => {
                let (Some(index), false) = (index, local.0.contains_key(id)) else {
                    continue;
                };
                check
                    .inputs
                    .insert(format!("{ID_INPUT}{}", id.as_str()), entry_hash(index, id));
                if index.get(id).is_none() {
                    check.problems.push(AtlasError::coded(Diagnostic::new(
                        &UNRESOLVED_ASSET_REF,
                        &[
                            ("file", file.to_owned()),
                            ("id", id.as_str().to_owned()),
                            ("path", reference.path.clone()),
                        ],
                    )));
                }
            }
            Target::File(text) => {
                let path = ProjectPath::new(text)?;
                let hash = file_hash(project, &path);
                check
                    .inputs
                    .insert(format!("{FILE_INPUT}{}", path.as_str()), hash);
                if !project.exists(&path) {
                    check.problems.push(AtlasError::coded(Diagnostic::new(
                        &MISSING_FILE_REF,
                        &[
                            ("file", file.to_owned()),
                            ("target", path.to_string()),
                            ("path", reference.path.clone()),
                        ],
                    )));
                }
            }
        }
    }
    Ok(check)
}
