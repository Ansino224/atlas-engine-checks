//! The recent projects list: an editor preference of the person (not of a project), kept in the
//! user's state folder as a versioned `.atl` document (`//! atlas recent 1`, design
//! `studio-settings-and-new-project.md` sections 2 and 3). A missing file is an empty list; a
//! damaged one is an empty list and a coded problem, never a stop; the file is written whole
//! through a temporary file beside it.

use std::path::{Path, PathBuf};

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, to_text, Document, Limits};
use atlas_project::errors::{NO_MANIFEST, PROJECT_IO};
use atlas_reflect::Value;

use crate::errors::RECENT_DAMAGED;

/// The version of the recent projects document.
pub const RECENT_VERSION: u32 = 1; // fixed: the recent list schema; a change is a format upgrade
/// The file of the list in the user's state folder.
pub const RECENT_FILE: &str = "recent-projects.atl"; // fixed: one file per concern in `state/`
/// Unpinned projects kept; older ones drop off the list (their files stay).
pub const RECENT_KEPT: usize = 20; // fixed: a list that fits the start screen without scrolling far
/// The document type of the header.
const DOC_TYPE: &str = "recent"; // fixed: the header word of the format

/// One project of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentProject {
    /// The project folder as it was opened.
    pub path: String,
    /// The project name from its manifest when it was last opened.
    pub name: String,
    /// When it was last opened, seconds since the Unix epoch.
    pub opened: u64,
    /// Pinned projects stay first and are never dropped from the list.
    pub pinned: bool,
}

/// The list, pinned projects first, then the most recently opened.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecentProjects {
    entries: Vec<RecentProject>,
}

fn damaged(file: &str, place: &str, reason: &str) -> AtlasError {
    err!(RECENT_DAMAGED, file = file, place = place, reason = reason)
}

fn entry_of(file: &str, i: usize, value: &Value) -> Result<RecentProject> {
    let at = |name: &str| format!("projects[{i}].{name}");
    let text = |name: &str| match value.field(name) {
        Some(Value::Str(s)) => Ok(s.clone()),
        _ => Err(damaged(file, &at(name), "it must be a text")),
    };
    let (path, name) = (text("path")?, text("name")?);
    let opened = match value.field("opened") {
        Some(Value::UInt(n)) => *n,
        _ => {
            return Err(damaged(
                file,
                &at("opened"),
                "it must be a whole number of seconds",
            ))
        }
    };
    let pinned = match value.field("pinned") {
        Some(Value::Bool(b)) => *b,
        _ => return Err(damaged(file, &at("pinned"), "it must be true or false")),
    };
    Ok(RecentProject {
        path,
        name,
        opened,
        pinned,
    })
}

impl RecentProjects {
    /// Reads the document `text` (read from `file`).
    ///
    /// # Errors
    /// The parse error of the document (`ATL-FORMAT-0007` for a newer version);
    /// `ATL-STUDIO-0008` naming the place when it is not a recent list or a field is missing or
    /// of the wrong kind.
    pub fn parse(file: &str, text: &str) -> Result<Self> {
        let document = parse(file, text, &Limits::default())?;
        document.expect_version(file, RECENT_VERSION)?;
        if document.header.doc_type != DOC_TYPE {
            return Err(damaged(
                file,
                "header",
                "it is not a recent projects list (`//! atlas recent 1`)",
            ));
        }
        let Some(Value::List(items)) = document.value.field("projects") else {
            return Err(damaged(file, "projects", "it must be a list"));
        };
        let mut list = Self::default();
        for (i, item) in items.iter().enumerate() {
            let entry = entry_of(file, i, item)?;
            if !list.entries.iter().any(|e| e.path == entry.path) {
                list.entries.push(entry);
            }
        }
        list.order();
        Ok(list)
    }

    /// The canonical text of the list.
    ///
    /// # Errors
    /// `ATL-FORMAT-0008` (a bug: the field names are fixed).
    pub fn to_text(&self) -> Result<String> {
        let projects = self
            .entries
            .iter()
            .map(|e| {
                Value::Struct(vec![
                    ("path".into(), Value::Str(e.path.clone())),
                    ("name".into(), Value::Str(e.name.clone())),
                    ("opened".into(), Value::UInt(e.opened)),
                    ("pinned".into(), Value::Bool(e.pinned)),
                ])
            })
            .collect();
        let value = Value::Struct(vec![("projects".into(), Value::List(projects))]);
        to_text(&Document::new(DOC_TYPE, RECENT_VERSION, value))
    }

    /// The list in `file`: a missing file is an empty list with no problem; a file that cannot
    /// be read is an empty list and its coded problem (the Studio still starts).
    #[must_use]
    pub fn load(file: &Path) -> (Self, Option<AtlasError>) {
        let name = file.display().to_string();
        match std::fs::read_to_string(file) {
            Ok(text) => match Self::parse(&name, &text) {
                Ok(mut list) => {
                    list.merge();
                    (list, None)
                }
                Err(e) => (Self::default(), Some(e)),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Self::default(), None),
            Err(e) => (
                Self::default(),
                Some(damaged(&name, "file", &e.kind().to_string())),
            ),
        }
    }

    /// Writes the list to `file` (its folder is made if missing) through a temporary file
    /// beside it, so a failed write leaves the old list.
    ///
    /// # Errors
    /// `ATL-PROJECT-0005` naming the file when it cannot be written.
    pub fn save(&self, file: &Path) -> Result<()> {
        write_whole(file, &self.to_text()?)
    }

    /// The projects in the order shown.
    #[must_use]
    pub fn entries(&self) -> &[RecentProject] {
        &self.entries
    }

    /// The entry of `path`.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&RecentProject> {
        self.entries.iter().find(|e| e.path == path)
    }

    /// Pinned first, then the newest; unpinned ones beyond [`RECENT_KEPT`] drop off.
    fn order(&mut self) {
        self.entries.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then(b.opened.cmp(&a.opened))
                .then(a.path.cmp(&b.path))
        });
        let mut unpinned = 0;
        self.entries.retain(|e| {
            unpinned += usize::from(!e.pinned);
            e.pinned || unpinned <= RECENT_KEPT
        });
    }

    /// Records that the project in `path` named `name` was opened at `now`: the entry of that
    /// folder, however it is spelled, keeps its pin and its path and takes the new name.
    pub fn touch(&mut self, path: &str, name: &str, now: u64) {
        let here = real(Path::new(path));
        let known = |e: &RecentProject| {
            e.path == path || (here.is_some() && real(Path::new(&e.path)) == here)
        };
        match self.entries.iter_mut().find(|e| known(e)) {
            Some(e) => {
                name.clone_into(&mut e.name);
                e.opened = now;
            }
            None => self.entries.push(RecentProject {
                path: path.to_owned(),
                name: name.to_owned(),
                opened: now,
                pinned: false,
            }),
        }
        self.order();
    }

    /// Makes one entry of the entries of one folder: the first shown (a pinned one goes before the
    /// rest, so a pin stays), with the newest time (a list written before paths were compared by folder).
    fn merge(&mut self) {
        let mut kept: Vec<(Option<PathBuf>, RecentProject)> = Vec::new();
        for e in std::mem::take(&mut self.entries) {
            let folder = real(Path::new(&e.path));
            let same = kept
                .iter_mut()
                .find(|(f, _)| folder.is_some() && *f == folder);
            match same {
                Some((_, k)) => {
                    k.opened = k.opened.max(e.opened);
                }
                None => kept.push((folder, e)),
            }
        }
        self.entries = kept.into_iter().map(|(_, e)| e).collect();
        self.order();
    }

    /// Pins or unpins `path`; `false` when it is not in the list.
    pub fn toggle_pin(&mut self, path: &str) -> bool {
        let Some(e) = self.entries.iter_mut().find(|e| e.path == path) else {
            return false;
        };
        e.pinned = !e.pinned;
        self.order();
        true
    }

    /// Removes `path` from the list (never its files); `false` when it is not in the list.
    pub fn remove(&mut self, path: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.path != path);
        self.entries.len() != before
    }

    /// Points the entry of `old` at the folder `new`, keeping its pin and its time, and returns
    /// the project name read from the folder's manifest.
    ///
    /// # Errors
    /// `ATL-PROJECT-0004` when `new` holds no manifest, the manifest's own error when it does
    /// not read (the list is unchanged).
    pub fn locate(&mut self, old: &str, new: &Path) -> Result<String> {
        let name = project_name(new)?;
        let path = new.to_string_lossy().into_owned();
        self.entries
            .retain(|e| e.path == old || !same_folder(Path::new(&e.path), new));
        match self.entries.iter_mut().find(|e| e.path == old) {
            Some(e) => {
                e.path = path;
                name.clone_into(&mut e.name);
            }
            None => self.touch(&path, &name, 0),
        }
        self.order();
        Ok(name)
    }
}

/// Whether two paths name one folder, however each is spelled; folders that are not there are
/// compared by their text.
#[must_use]
pub fn same_folder(a: &Path, b: &Path) -> bool {
    a == b || real(a).is_some_and(|a| real(b) == Some(a))
}

/// The folder a path leads to, when it is there: one value per folder.
fn real(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok()
}

/// `path` in full, so it means the same from any working folder.
#[must_use]
pub fn full_path(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Writes `text` to the state file `file` (its folder is made if missing) through a temporary
/// file beside it, so a failed write leaves the old file: the pattern of every document in the
/// person's state folder (the recent list, the preferences).
///
/// # Errors
/// `ATL-PROJECT-0005` naming the file when it cannot be written.
pub fn write_whole(file: &Path, text: &str) -> Result<()> {
    let io = |e: &std::io::Error| {
        err!(
            PROJECT_IO,
            action = "write",
            path = file.display(),
            reason = e
        )
    };
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io(&e))?;
    }
    let temp = file.with_extension("atl.tmp");
    std::fs::write(&temp, text).map_err(|e| io(&e))?;
    std::fs::rename(&temp, file).map_err(|e| io(&e))
}

/// The name in the manifest of the project folder `dir`.
///
/// # Errors
/// `ATL-PROJECT-0004` when `dir` holds no manifest; the manifest's error when it does not read.
pub fn project_name(dir: &Path) -> Result<String> {
    let file = dir.join(atlas_project::MANIFEST_FILE);
    let text =
        std::fs::read_to_string(&file).map_err(|_| err!(NO_MANIFEST, path = dir.display()))?;
    Ok(atlas_project::Manifest::parse(atlas_project::MANIFEST_FILE, &text)?.name)
}
