//! The id-to-path index: which document declares which stable id, and where it is now.
//!
//! The id lives in the document (`id: "mat_9q2x8"` at the top level, the stable identifiers of
//! `atlas-format`), so moving or renaming a file never changes it. The index is **derived data**:
//! [`scan`] rebuilds all of it from the files, nothing else is the source of truth, and it is
//! built from entries by a function that does not depend on their order.

use std::collections::BTreeMap;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_format::{parse_layer, Limits, Op, StableId, Target};
use atlas_history::Hash;
use atlas_reflect::Value;

use crate::errors::{DUPLICATE_ID, UNKNOWN_ID};
use crate::project::{Project, Skipped};
use crate::stat_table::{self, Row, StatTable};
use crate::ProjectPath;

/// One asset: the id a document declares, where the document is, and the hash of its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetEntry {
    /// The id the document declares.
    pub id: StableId,
    /// The document.
    pub path: ProjectPath,
    /// SHA-256 of the document's bytes as read.
    pub hash: Hash,
}

/// Ids to documents and back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssetIndex {
    by_id: BTreeMap<StableId, AssetEntry>,
    by_path: BTreeMap<ProjectPath, StableId>,
}

impl AssetIndex {
    /// Builds the index from entries in any order; the result is the same for every order.
    ///
    /// # Errors
    /// `ATL-ASSET-0001` naming the two smallest paths of the smallest id that two documents
    /// declare (the same error for every order). A path under two ids is a bug of the caller (one
    /// document has one id) and is an internal error.
    pub fn from_entries(entries: impl IntoIterator<Item = AssetEntry>) -> Result<Self> {
        let mut groups: BTreeMap<StableId, Vec<AssetEntry>> = BTreeMap::new();
        for entry in entries {
            groups.entry(entry.id.clone()).or_default().push(entry);
        }
        let mut index = Self::default();
        for (id, mut group) in groups {
            group.sort_by(|a, b| a.path.cmp(&b.path));
            if let [first, second, ..] = group.as_slice() {
                return Err(AtlasError::coded(Diagnostic::new(
                    &DUPLICATE_ID,
                    &[
                        ("id", id.as_str().to_owned()),
                        ("first", first.path.to_string()),
                        ("second", second.path.to_string()),
                    ],
                )));
            }
            for entry in group {
                if let Some(other) = index.by_path.insert(entry.path.clone(), id.clone()) {
                    return Err(AtlasError::Internal(format!(
                        "`{}` is indexed under two ids, `{other}` and `{id}`",
                        entry.path,
                        other = other.as_str(),
                        id = id.as_str(),
                    )));
                }
                index.by_id.insert(id.clone(), entry);
            }
        }
        Ok(index)
    }

    /// How many assets.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// The entry of an id.
    #[must_use]
    pub fn get(&self, id: &StableId) -> Option<&AssetEntry> {
        self.by_id.get(id)
    }

    /// The entries, sorted by id.
    pub fn iter(&self) -> impl Iterator<Item = &AssetEntry> {
        self.by_id.values()
    }

    /// The document that declares `id`.
    ///
    /// # Errors
    /// `ATL-ASSET-0002` if none does.
    pub fn path_of(&self, id: &StableId) -> Result<&ProjectPath> {
        self.by_id.get(id).map(|entry| &entry.path).ok_or_else(|| {
            AtlasError::coded(Diagnostic::new(
                &UNKNOWN_ID,
                &[("id", id.as_str().to_owned())],
            ))
        })
    }

    /// The id a document declares, if it declares one.
    #[must_use]
    pub fn id_at(&self, path: &ProjectPath) -> Option<&StableId> {
        self.by_path.get(path)
    }

    /// The document a reference points at: an id is looked up, a file path is checked and kept
    /// (whether the file exists is for the project to say).
    ///
    /// # Errors
    /// `ATL-ASSET-0002` for an unknown id, `ATL-ASSET-0003` for a file path that is not allowed.
    pub fn resolve(&self, target: &Target) -> Result<ProjectPath> {
        match target {
            Target::Id(id) => self.path_of(id).cloned(),
            Target::File(text) => ProjectPath::new(text),
        }
    }
}

/// The id a document declares: a top-level `id` field that is a stable identifier. Any other `id`
/// (a list key such as `rock1`, a number, a field of an inner struct) is an ordinary field. A
/// document that extends another declares an id of its own only if it sets one.
///
/// # Errors
/// The errors of reading the document (`ATL-FORMAT-0001` to `0007`).
pub fn declared_id(file: &str, text: &str, limits: &Limits) -> Result<Option<StableId>> {
    let layer = parse_layer(file, text, limits)?;
    // The parser refuses two edits of one path, so there is at most one edit of `id`.
    let declared = layer.edits.iter().find(|edit| edit.path == ["id"]);
    Ok(match declared.map(|edit| &edit.op) {
        Some(Op::Set(Value::Str(text)) | Op::Replace(Value::Str(text))) => {
            StableId::parse(text).ok()
        }
        _ => None,
    })
}

/// What reading the documents of a project found, before the ids are put in one index.
#[derive(Debug)]
pub struct Documents {
    /// One entry per document that declares an id (two may declare the same one).
    pub entries: Vec<AssetEntry>,
    /// The hash of every document that could be read, with or without an id.
    pub documents: BTreeMap<ProjectPath, Hash>,
    /// Documents that could not be read or parsed, with the error.
    pub problems: Vec<(ProjectPath, AtlasError)>,
    /// Links and names the listing left out.
    pub skipped: Vec<Skipped>,
}

/// What a scan found.
#[derive(Debug)]
pub struct Scan {
    /// The assets, by id.
    pub index: AssetIndex,
    /// The hash of every document that could be read, with or without an id.
    pub documents: BTreeMap<ProjectPath, Hash>,
    /// Documents that could not be read or parsed, with the error; the rest is still indexed.
    pub problems: Vec<(ProjectPath, AtlasError)>,
    /// Links and names the listing left out.
    pub skipped: Vec<Skipped>,
}

/// Reads every `.atl` document of the project once: its hash and the id it declares. Nothing is
/// refused because of what the documents say (two with one id are both returned), so a tool can
/// still check the rest; [`scan`] builds the index from this.
///
/// A document that cannot be read or parsed is a [`Documents::problems`] entry.
///
/// # Errors
/// The errors of listing: `ATL-ASSET-0005` and `0006`.
pub fn read_documents(project: &Project, limits: &Limits) -> Result<Documents> {
    read_documents_with(
        project,
        limits,
        &mut StatTable::new(project.max_file_bytes()),
    )
}

/// [`read_documents`] with the modification-time fast path: a document whose size and
/// modification time are those in `table` is not read, hashed or parsed again; `table` is
/// updated to what this scan saw (see [`StatTable`] for when a row is trusted).
///
/// # Errors
/// The errors of listing: `ATL-ASSET-0005` and `0006`.
pub fn read_documents_with(
    project: &Project,
    limits: &Limits,
    table: &mut StatTable,
) -> Result<Documents> {
    let listing = project.list_documents()?;
    let mut documents = BTreeMap::new();
    let mut problems = Vec::new();
    let mut entries = Vec::new();
    let mut seen = BTreeMap::new();
    for path in listing.documents {
        let name = path.as_str();
        let stat = stat_table::stat(&project.full_path(&path));
        if let Some((len, mtime_ns)) = stat {
            if let Some(row) = table.lookup(name, len, mtime_ns) {
                if let Some(id) = &row.id {
                    entries.push(AssetEntry {
                        id: id.clone(),
                        path: path.clone(),
                        hash: row.hash,
                    });
                }
                documents.insert(path.clone(), row.hash);
                seen.insert(name.to_owned(), row.clone());
                continue;
            }
        }
        let text = match project.read(&path) {
            Ok(text) => text,
            Err(error) => {
                problems.push((path, error));
                continue;
            }
        };
        let hash = Hash::of(text.as_bytes());
        match declared_id(name, &text, limits) {
            Ok(id) => {
                if let Some(id) = &id {
                    entries.push(AssetEntry {
                        id: id.clone(),
                        path: path.clone(),
                        hash,
                    });
                }
                if let Some((len, mtime_ns)) = stat.filter(|(_, time)| stat_table::settled(*time)) {
                    seen.insert(
                        name.to_owned(),
                        Row {
                            len,
                            mtime_ns,
                            hash,
                            id,
                        },
                    );
                }
            }
            Err(error) => problems.push((path.clone(), error)),
        }
        documents.insert(path, hash);
    }
    table.replace(seen);
    Ok(Documents {
        entries,
        documents,
        problems,
        skipped: listing.skipped,
    })
}

/// Reads every `.atl` document of the project and builds the index.
///
/// A document that cannot be read or parsed is a [`Scan::problems`] entry, so one broken file
/// does not hide the assets of the rest.
///
/// # Errors
/// The errors of listing (`ATL-ASSET-0005`, `0006`) and `ATL-ASSET-0001` when two documents
/// declare one id.
pub fn scan(project: &Project, limits: &Limits) -> Result<Scan> {
    let read = read_documents(project, limits)?;
    Ok(Scan {
        index: AssetIndex::from_entries(read.entries)?,
        documents: read.documents,
        problems: read.problems,
        skipped: read.skipped,
    })
}
