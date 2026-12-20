//! What the Files panel lists: the project's files, its folders (empty ones too) and the type of
//! each document (walked by `crate::live`, in the window on a thread of its own); the rows of the tree; the
//! folders the person folded, in the person's layer of the project.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use atlas_assets::{Project, ProjectPath};
use atlas_core::{err, AtlasError, Result};
use atlas_project::errors::PROJECT_IO;

/// The file of the folders the person folded (the person's layer of the project folder).
pub const FOLDED_FILE: &str = ".atlas/studio-files.atl"; // fixed: the person's layer of the project folder
/// The first line of the folded file, with its version.
const FOLDED_HEADER: &str = "atlas-folded 1"; // fixed: the version of the folded file
/// The bytes read of a document for its type: the header line.
const HEADER_BYTES: u64 = 128; // fixed: `//! atlas <type> <version>` is far shorter
/// The most folders listed, and the deepest.
const FOLDERS: (usize, usize) = (10_000, 64); // fixed: a bound on a walk of a person's folder

/// One row: a folder or a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The project path (`scenes/main.atl`), the row's name in the tree.
    pub path: String,
    /// The last part of the path.
    pub name: String,
    /// Folders above it.
    pub depth: usize,
    /// A folder.
    pub folder: bool,
}

/// A folder while the rows are built.
#[derive(Default)]
struct Folder {
    folders: BTreeMap<String, Folder>,
    files: Vec<String>,
}

impl Folder {
    fn at(&mut self, path: &str) -> &mut Self {
        path.split('/').fold(self, |at, part| {
            at.folders.entry(part.to_owned()).or_default()
        })
    }

    fn rows(&self, prefix: &str, depth: usize, folded: &BTreeSet<String>, out: &mut Vec<Row>) {
        let mut folders: Vec<(&String, &Folder)> = self.folders.iter().collect();
        folders.sort_by(|a, b| order(a.0, b.0));
        for (name, inner) in folders {
            let path = format!("{prefix}{name}");
            let open = !folded.contains(&path);
            out.push(Row {
                path: path.clone(),
                name: name.clone(),
                depth,
                folder: true,
            });
            if open {
                inner.rows(&format!("{path}/"), depth + 1, folded, out);
            }
        }
        let mut files = self.files.clone();
        files.sort_by(|a, b| order(a, b));
        for name in files {
            out.push(Row {
                path: format!("{prefix}{name}"),
                name,
                depth,
                folder: false,
            });
        }
    }
}

/// The order of names in the tree: without case, then by bytes, so it is total and the same on
/// every machine.
fn order(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

/// The rows of project paths: at each level the folders, then the files; nothing under a folded
/// folder.
#[must_use]
pub fn rows_of(files: &[String], folders: &[String], folded: &BTreeSet<String>) -> Vec<Row> {
    let mut tree = Folder::default();
    for p in folders {
        tree.at(p);
    }
    for p in files {
        match p.rsplit_once('/') {
            Some((parent, name)) => tree.at(parent).files.push(name.to_owned()),
            None => tree.files.push(p.clone()),
        }
    }
    let mut out = Vec::new();
    tree.rows("", 0, folded, &mut out);
    out
}

/// What a walk of the project's folder found.
#[derive(Debug)]
pub struct Listed {
    files: Vec<String>,
    folders: Vec<String>,
    types: BTreeMap<String, String>,
}

/// The document type of the `.atl` file at `path`, from its header line.
pub(crate) fn document_type(path: &Path) -> Option<String> {
    let mut head = Vec::new();
    let file = std::fs::File::open(path).ok()?;
    file.take(HEADER_BYTES).read_to_end(&mut head).ok()?;
    let text = String::from_utf8_lossy(&head);
    let line = text.lines().next()?.trim_start_matches('\u{feff}');
    let kind = line.strip_prefix("//! atlas ")?.split(' ').next()?;
    Some(kind.to_owned())
}

/// The folders of `root`, links and hidden ones out, as the listing of the files leaves them.
fn folders(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut pending: Vec<(PathBuf, String, usize)> = vec![(root.to_path_buf(), String::new(), 0)];
    while let Some((dir, prefix, depth)) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let is_folder = entry.file_type().is_ok_and(|t| t.is_dir());
            let path = format!("{prefix}{name}");
            if !is_folder || name.starts_with('.') || ProjectPath::new(&path).is_err() {
                continue;
            }
            if out.len() >= FOLDERS.0 {
                return out;
            }
            if depth < FOLDERS.1 {
                pending.push((entry.path(), format!("{path}/"), depth + 1));
            }
            out.push(path);
        }
    }
    out
}

/// Walks the folder of `project`.
///
/// # Errors
/// The folder cannot be listed (too many files, too deep, unreadable).
pub fn walk(project: &Project) -> Result<Listed> {
    let files: Vec<String> = project
        .stamps()?
        .into_iter()
        .map(|(p, _)| p.as_str().to_owned())
        .collect();
    let types = files
        .iter()
        .filter(|p| extension(p) == "atl")
        .filter_map(|p| Some((p.clone(), document_type(&project.root().join(p))?)))
        .collect();
    Ok(Listed {
        files,
        folders: folders(project.root()),
        types,
    })
}

/// The last extension of a path.
#[must_use]
pub fn extension(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map_or("", |(_, e)| e)
}

/// The project's files as last listed and the watcher revision they were listed at.
#[derive(Debug, Default)]
pub struct Listing {
    files: Vec<String>,
    folders: Vec<String>,
    types: BTreeMap<String, String>,
    at: Option<u64>,
}

impl Listing {
    /// The paths of the files, sorted.
    #[must_use]
    pub fn paths(&self) -> &[String] {
        &self.files
    }

    /// The paths of the folders.
    #[must_use]
    pub fn folders(&self) -> &[String] {
        &self.folders
    }

    /// The document type of a listed `.atl` file (`scene`, `ui`).
    #[must_use]
    pub fn document_type(&self, path: &str) -> Option<&str> {
        self.types.get(path).map(String::as_str)
    }

    /// The revision of the last listing.
    #[must_use]
    pub fn revision(&self) -> Option<u64> {
        self.at
    }

    /// Takes the walk made at `revision`. One that failed keeps the paths of the last one and
    /// gives its coded error.
    pub fn take(&mut self, revision: u64, walked: Result<Listed>) -> Option<AtlasError> {
        self.at = Some(revision);
        match walked {
            Ok(l) => {
                self.files = l.files;
                self.folders = l.folders;
                self.types = l.types;
                None
            }
            Err(e) => Some(e),
        }
    }
}

/// The folders folded in the project at `root`; none when the file is missing, damaged or of
/// another version.
#[must_use]
pub fn load_folded(root: &Path) -> BTreeSet<String> {
    let text = std::fs::read_to_string(root.join(FOLDED_FILE)).unwrap_or_default();
    let mut lines = text.lines();
    if lines.next() != Some(FOLDED_HEADER) {
        return BTreeSet::new();
    }
    lines.filter(|l| !l.is_empty()).map(str::to_owned).collect()
}

/// Saves the folded folders of the project at `root`.
///
/// # Errors
/// `ATL-PROJECT-0005` when the file cannot be written.
pub fn save_folded(root: &Path, folded: &BTreeSet<String>) -> Result<()> {
    let mut text = format!("{FOLDED_HEADER}\n");
    for path in folded {
        text.push_str(path);
        text.push('\n');
    }
    let path = root.join(FOLDED_FILE);
    path.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, text))
        .map_err(|e| {
            err!(
                PROJECT_IO,
                action = "write",
                path = path.display(),
                reason = e
            )
        })
}
