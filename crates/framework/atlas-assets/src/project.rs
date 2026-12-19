//! A project folder on disk, confined: nothing is read from outside it, and links are not
//! followed out of it.
//!
//! The folder is resolved once when the project is opened. Every read names a [`ProjectPath`],
//! joins it to that root, resolves the result through the file system (so links are followed) and
//! refuses it unless the real location is still below the root. Listing skips every link, so a
//! document has one name. The check and the read are two steps: a link swapped in between them
//! is outside what this layer defends against (see the module document).

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_format::Source;

use crate::errors::{FILE_TOO_LARGE, IO, LINK_ESCAPES, TOO_MANY_FILES};
use crate::{FileStamp, ProjectPath};

/// Largest file read, in bytes.
const MAX_FILE_BYTES: u64 = 16 << 20; // fixed: the same bound as the text limit of `.atl` documents
/// Most files visited by one listing.
const MAX_FILES: usize = 1 << 17; // fixed: a safety bound for an untrusted tree, not a project size
/// Deepest folder nesting visited.
const MAX_DEPTH: usize = 32; // fixed: a safety bound for an untrusted tree

/// The extension of a document.
const EXTENSION: &str = ".atl"; // fixed: the extension of the `.atl` format

/// Bounds on what one project may make the tool read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectLimits {
    /// Bytes of one file.
    pub max_file_bytes: u64,
    /// Files visited by a listing (documents or not).
    pub max_files: usize,
    /// Folders between the root and a file.
    pub max_depth: usize,
}

impl Default for ProjectLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: MAX_FILE_BYTES,
            max_files: MAX_FILES,
            max_depth: MAX_DEPTH,
        }
    }
}

/// Something the listing did not follow or take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    /// The path as far as it could be told, with `/`.
    pub path: String,
    /// Why.
    pub reason: &'static str,
}

/// The documents of a project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// The `.atl` files, sorted by path.
    pub documents: Vec<ProjectPath>,
    /// Links and names that were left out.
    pub skipped: Vec<Skipped>,
}

/// A project folder.
#[derive(Clone, Debug)]
pub struct Project {
    root: PathBuf,
    limits: ProjectLimits,
}

fn io_error(path: &str, error: &std::io::Error) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &IO,
        &[("path", path.to_owned()), ("reason", error.to_string())],
    ))
}

fn io_reason(path: &str, reason: &str) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &IO,
        &[("path", path.to_owned()), ("reason", reason.to_owned())],
    ))
}

impl Project {
    /// Opens the folder (it must exist).
    ///
    /// # Errors
    /// `ATL-ASSET-0005` if the folder cannot be resolved.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref();
        let resolved = fs::canonicalize(root).map_err(|e| io_error(&root.to_string_lossy(), &e))?;
        if !resolved.is_dir() {
            return Err(io_reason(&root.to_string_lossy(), "it is not a folder"));
        }
        Ok(Self {
            root: resolved,
            limits: ProjectLimits::default(),
        })
    }

    /// The same project with other limits.
    #[must_use]
    pub fn with_limits(mut self, limits: ProjectLimits) -> Self {
        self.limits = limits;
        self
    }

    /// The resolved folder.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The bytes one file of this project may have.
    #[must_use]
    pub fn max_file_bytes(&self) -> u64 {
        self.limits.max_file_bytes
    }

    /// The place of a project path on disk (no check: for metadata, not for reading).
    pub(crate) fn full_path(&self, path: &ProjectPath) -> PathBuf {
        let mut full = self.root.clone();
        full.extend(path.segments());
        full
    }

    /// Reads a file as UTF-8 text.
    ///
    /// # Errors
    /// `ATL-ASSET-0004` if the file is reached through a link that leaves the project,
    /// `ATL-ASSET-0007` if it is over the limit, `ATL-ASSET-0005` if it cannot be read or is not
    /// a regular file with valid text.
    pub fn read(&self, path: &ProjectPath) -> Result<String> {
        String::from_utf8(self.read_bytes(path)?)
            .map_err(|_| io_reason(path.as_str(), "it is not valid UTF-8 text"))
    }

    /// Reads a file as bytes, with the same confinement and size limit as [`Project::read`].
    ///
    /// # Errors
    /// The errors of [`Project::read`] except the one for invalid text.
    pub fn read_bytes(&self, path: &ProjectPath) -> Result<Vec<u8>> {
        let name = path.as_str();
        let mut full = self.root.clone();
        full.extend(path.segments());
        let real = fs::canonicalize(&full).map_err(|e| io_error(name, &e))?;
        if !real.starts_with(&self.root) {
            return Err(AtlasError::coded(Diagnostic::new(
                &LINK_ESCAPES,
                &[("path", name.to_owned())],
            )));
        }
        let file = fs::File::open(&real).map_err(|e| io_error(name, &e))?;
        let metadata = file.metadata().map_err(|e| io_error(name, &e))?;
        if !metadata.is_file() {
            return Err(io_reason(name, "it is not a regular file"));
        }
        let limit = self.limits.max_file_bytes;
        let too_large = || {
            AtlasError::coded(Diagnostic::new(
                &FILE_TOO_LARGE,
                &[("path", name.to_owned()), ("limit", limit.to_string())],
            ))
        };
        if metadata.len() > limit {
            return Err(too_large());
        }
        // The size can change after the check: the read itself is bounded too.
        let mut bytes = Vec::new();
        file.take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|e| io_error(name, &e))?;
        if bytes.len() as u64 > limit {
            return Err(too_large());
        }
        Ok(bytes)
    }

    /// Whether `path` is a regular file inside the project (a link that leaves the project
    /// counts as not there). It reads nothing.
    #[must_use]
    pub fn exists(&self, path: &ProjectPath) -> bool {
        let mut full = self.root.clone();
        full.extend(path.segments());
        fs::canonicalize(&full).is_ok_and(|real| real.starts_with(&self.root) && real.is_file())
    }

    /// The files of the project with the given extension (without the dot, ignoring case), listed
    /// like [`Project::list_documents`].
    ///
    /// # Errors
    /// The errors of [`Project::list_documents`].
    pub fn list_files(&self, extension: &str) -> Result<Listing> {
        let suffix = format!(".{extension}").into_bytes();
        self.list_matching(|name| {
            name.len() > suffix.len()
                && name.as_bytes()[name.len() - suffix.len()..].eq_ignore_ascii_case(&suffix)
        })
    }

    /// The `.atl` documents of the project, sorted by path. Links, hidden folders (a name that
    /// starts with a dot, such as `.atlas` and `.git`) and names that are not valid project paths
    /// are not followed.
    ///
    /// # Errors
    /// `ATL-ASSET-0006` if the tree has more files or is deeper than the limits allow,
    /// `ATL-ASSET-0005` if a folder cannot be read.
    pub fn list_documents(&self) -> Result<Listing> {
        self.list_matching(|name| name.len() > EXTENSION.len() && name.ends_with(EXTENSION))
    }

    fn list_matching(&self, wanted: impl Fn(&str) -> bool) -> Result<Listing> {
        let mut documents = Vec::new();
        let skipped = self.walk(wanted, |path, _| documents.push(path))?;
        documents.sort();
        Ok(Listing { documents, skipped })
    }

    /// Every file of the project with its modification time and length, sorted by path, listed
    /// like [`Project::list_documents`] (links, hidden folders and names that are not project
    /// paths are left out). Nothing is read: the stamps come from the folder listing.
    ///
    /// # Errors
    /// The errors of [`Project::list_documents`].
    pub fn stamps(&self) -> Result<Vec<(ProjectPath, FileStamp)>> {
        let mut out = Vec::new();
        self.walk(
            |_| true,
            |path, entry| {
                if let Ok(meta) = entry.metadata() {
                    out.push((path, FileStamp::of(&meta)));
                }
            },
        )?;
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    /// The stamp of one file now (`None` when it is not a regular file of the project or the
    /// system cannot tell). It reads nothing.
    #[must_use]
    pub fn stamp(&self, path: &ProjectPath) -> Option<FileStamp> {
        let meta = fs::symlink_metadata(self.full_path(path)).ok()?;
        meta.is_file().then(|| FileStamp::of(&meta))
    }

    /// Walks the folder: `each` gets every regular file whose name is `wanted`, with its folder
    /// entry; returns what was left out, sorted.
    fn walk(
        &self,
        wanted: impl Fn(&str) -> bool,
        mut each: impl FnMut(ProjectPath, &fs::DirEntry),
    ) -> Result<Vec<Skipped>> {
        let mut listing = Listing::default();
        let mut visited = 0_usize;
        let mut pending: Vec<(PathBuf, String, usize)> =
            vec![(self.root.clone(), String::new(), 0)];
        while let Some((dir, prefix, depth)) = pending.pop() {
            let shown = if prefix.is_empty() { "." } else { &prefix };
            let mut entries: Vec<fs::DirEntry> = fs::read_dir(&dir)
                .map_err(|e| io_error(shown, &e))?
                .collect::<std::io::Result<_>>()
                .map_err(|e| io_error(shown, &e))?;
            entries.sort_by_key(fs::DirEntry::file_name);
            for entry in entries {
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    listing.skipped.push(Skipped {
                        path: format!("{prefix}{}", entry.file_name().to_string_lossy()),
                        reason: "the name is not valid text",
                    });
                    continue;
                };
                let relative = format!("{prefix}{name}");
                let kind = entry.file_type().map_err(|e| io_error(&relative, &e))?;
                if kind.is_symlink() {
                    listing.skipped.push(Skipped {
                        path: relative,
                        reason: "links are not followed",
                    });
                } else if kind.is_dir() {
                    if name.starts_with('.') {
                        continue;
                    }
                    if depth + 1 > self.limits.max_depth {
                        return Err(self.too_many("folders nested too deep"));
                    }
                    pending.push((entry.path(), format!("{relative}/"), depth + 1));
                } else if kind.is_file() {
                    visited += 1;
                    if visited > self.limits.max_files {
                        return Err(self.too_many("files"));
                    }
                    if wanted(&name) {
                        match ProjectPath::new(&relative) {
                            Ok(path) => each(path, &entry),
                            Err(_) => listing.skipped.push(Skipped {
                                path: relative,
                                reason: "the name is not a valid project path",
                            }),
                        }
                    }
                }
            }
        }
        listing.skipped.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(listing.skipped)
    }

    fn too_many(&self, what: &str) -> AtlasError {
        AtlasError::coded(Diagnostic::new(
            &TOO_MANY_FILES,
            &[
                ("limit", self.limits.max_files.to_string()),
                ("what", what.to_owned()),
            ],
        ))
    }
}

impl Source for Project {
    fn read(&self, path: &str) -> std::result::Result<String, String> {
        ProjectPath::new(path)
            .and_then(|path| Project::read(self, &path))
            .map_err(|error| error.to_string())
    }
}
