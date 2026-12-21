//! The documentation folder: listing, confinement and reading. Everything here is read-only.
//!
//! Confinement: a name is a relative path with forward slashes (or the same path without the
//! `.md` extension, called the id). Absolute paths, drive letters, `..`, `.`, empty segments,
//! backslashes, control characters, other extensions and symbolic links (also junctions) are
//! refused before the file system is touched; the walk then checks every component with
//! `symlink_metadata` and finally compares the canonical path with the canonical root.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use atlas_core::{err, Result};

use crate::errors::{DOC_IO, DOC_NOT_FOUND, DOC_PATH};

/// Largest number of bytes read from one document.
// fixed: safety limit of the read-only docs server, not a project setting
pub const MAX_DOC_BYTES: usize = 2 << 20;
/// Longest accepted name.
// fixed: safety limit of the read-only docs server, not a project setting
const MAX_NAME: usize = 256;
/// Deepest folder level that is listed.
// fixed: safety limit of the read-only docs server, not a project setting
const MAX_DEPTH: usize = 8;
/// Most documents listed.
// fixed: safety limit of the read-only docs server, not a project setting
const MAX_DOCS: usize = 20_000;

/// What a document is for, from the folder it lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocKind {
    /// `design/`.
    Design,
    /// `modules/`: one document per crate.
    Module,
    /// `adr/`: architecture decisions.
    Adr,
    /// `errors/`: one page per error code.
    Errors,
    /// `reference/`: generated references.
    Reference,
    /// `plans/`: implementation plans.
    Plan,
    /// `specs/`.
    Spec,
    /// `migration/`.
    Migration,
    /// Anything else.
    Other,
}

impl DocKind {
    /// The name used in tool arguments and results.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Design => "design",
            Self::Module => "module",
            Self::Adr => "adr",
            Self::Errors => "errors",
            Self::Reference => "reference",
            Self::Plan => "plan",
            Self::Spec => "spec",
            Self::Migration => "migration",
            Self::Other => "other",
        }
    }

    /// Reads a name written by [`DocKind::as_str`].
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [
            Self::Design,
            Self::Module,
            Self::Adr,
            Self::Errors,
            Self::Reference,
            Self::Plan,
            Self::Spec,
            Self::Migration,
            Self::Other,
        ]
        .into_iter()
        .find(|k| k.as_str() == name)
    }
}

/// The kind of the document at a relative path.
#[must_use]
pub fn kind_of(path: &str) -> DocKind {
    match path.split('/').next().unwrap_or("") {
        "design" => DocKind::Design,
        "modules" => DocKind::Module,
        "adr" => DocKind::Adr,
        "errors" => DocKind::Errors,
        "reference" => DocKind::Reference,
        "plans" => DocKind::Plan,
        "specs" => DocKind::Spec,
        "migration" => DocKind::Migration,
        _ => DocKind::Other,
    }
}

/// The text of the first level-one heading, or `fallback`.
#[must_use]
pub fn title_of(body: &str, fallback: &str) -> String {
    body.lines()
        .filter_map(|line| line.strip_prefix("# "))
        .map(str::trim)
        .find(|title| !title.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

/// A listed document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocInfo {
    /// Path without the extension.
    pub id: String,
    /// Relative path with forward slashes.
    pub path: String,
    /// First heading, or the file name.
    pub title: String,
    /// Kind, from the folder.
    pub kind: DocKind,
    /// Size on disk in bytes.
    pub bytes: u64,
}

/// A documentation folder.
#[derive(Clone, Debug)]
pub struct DocsRoot {
    root: PathBuf,
}

fn bad_path(path: &str, why: &str) -> atlas_core::AtlasError {
    let shown: String = path.chars().take(80).collect();
    err!(DOC_PATH, path = format!("{shown:?}"), why = why)
}

fn io_error(path: &Path, error: &std::io::Error) -> atlas_core::AtlasError {
    err!(
        DOC_IO,
        path = path.display().to_string(),
        detail = error.to_string()
    )
}

/// Checks a name and returns the relative path with the `.md` extension.
fn normalize(name: &str) -> Result<Vec<String>> {
    if name.is_empty() {
        return Err(bad_path(name, "the name is empty"));
    }
    if name.len() > MAX_NAME {
        return Err(bad_path(name, "the name is too long"));
    }
    if name.starts_with('/') {
        return Err(bad_path(name, "absolute paths are not allowed"));
    }
    if name.contains(':') {
        return Err(bad_path(name, "drive letters and streams are not allowed"));
    }
    if name.contains('\\') {
        return Err(bad_path(name, "use forward slashes"));
    }
    if name.chars().any(char::is_control) {
        return Err(bad_path(name, "control characters are not allowed"));
    }
    let mut segments: Vec<String> = Vec::new();
    for segment in name.split('/') {
        if segment.is_empty() {
            return Err(bad_path(name, "empty path segment"));
        }
        if segment == "." || segment == ".." {
            return Err(bad_path(name, "`.` and `..` are not allowed"));
        }
        if segment.ends_with('.') || segment.ends_with(' ') {
            return Err(bad_path(name, "a segment cannot end with a dot or a space"));
        }
        segments.push(segment.to_owned());
    }
    if let Some(last) = segments.last_mut() {
        if let Some(stem) = last.strip_suffix(".md") {
            if stem.is_empty() {
                return Err(bad_path(name, "the document has no name"));
            }
        } else if last.contains('.') {
            return Err(bad_path(name, "only Markdown documents can be read"));
        } else {
            last.push_str(".md");
        }
    }
    Ok(segments)
}

fn has_md_extension(name: &str) -> bool {
    name.len() > 3
        && name.is_char_boundary(name.len() - 3)
        && name[name.len() - 3..].eq_ignore_ascii_case(".md")
}

fn read_capped(path: &Path) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_DOC_BYTES as u64)
        .read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

impl DocsRoot {
    /// Opens a documentation folder.
    ///
    /// # Errors
    /// `ATL-MCP-0006` if the folder does not exist or cannot be read.
    pub fn open(dir: &Path) -> Result<Self> {
        let root = fs::canonicalize(dir).map_err(|e| io_error(dir, &e))?;
        if !root.is_dir() {
            return Err(io_error(
                dir,
                &std::io::Error::other("it is not a directory"),
            ));
        }
        Ok(Self { root })
    }

    /// The canonical folder.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Lists every Markdown document, sorted by path. Links and hidden entries are skipped.
    ///
    /// # Errors
    /// `ATL-MCP-0006` if the folder cannot be read.
    pub fn list(&self) -> Result<Vec<DocInfo>> {
        Ok(self.load()?.into_iter().map(|(info, _)| info).collect())
    }

    /// Every document with its text, sorted by path. Same rules as [`DocsRoot::list`].
    ///
    /// # Errors
    /// `ATL-MCP-0006` if the folder cannot be read.
    pub fn load(&self) -> Result<Vec<(DocInfo, String)>> {
        let mut out = Vec::new();
        Self::walk(&self.root, "", 0, &mut out)?;
        out.sort_by(|a, b| a.0.path.cmp(&b.0.path));
        Ok(out)
    }

    fn walk(
        dir: &Path,
        prefix: &str,
        depth: usize,
        out: &mut Vec<(DocInfo, String)>,
    ) -> Result<()> {
        let entries = fs::read_dir(dir).map_err(|e| io_error(dir, &e))?;
        for entry in entries {
            let entry = entry.map_err(|e| io_error(dir, &e))?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.starts_with('.') || out.len() >= MAX_DOCS {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let rel = format!("{prefix}{name}");
            if kind.is_dir() && depth < MAX_DEPTH {
                Self::walk(&entry.path(), &format!("{rel}/"), depth + 1, out)?;
            } else if kind.is_file() && name.len() > 3 && has_md_extension(&name) {
                let body = read_capped(&entry.path()).map_err(|e| io_error(&entry.path(), &e))?;
                let stem = &name[..name.len() - 3];
                let bytes = entry.metadata().map_or(0, |m| m.len());
                let info = DocInfo {
                    id: rel[..rel.len() - 3].to_owned(),
                    title: title_of(&body, stem),
                    kind: kind_of(&rel),
                    path: rel,
                    bytes,
                };
                out.push((info, body));
            }
        }
        Ok(())
    }

    /// Finds the file for a path or an id, inside the folder.
    ///
    /// # Errors
    /// `ATL-MCP-0004` for a name that is not allowed or a link, `ATL-MCP-0005` if nothing is
    /// there.
    pub fn resolve(&self, name: &str) -> Result<PathBuf> {
        let segments = normalize(name)?;
        let mut current = self.root.clone();
        for (i, segment) in segments.iter().enumerate() {
            current.push(segment);
            let meta = match fs::symlink_metadata(&current) {
                Ok(meta) => meta,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err(err!(DOC_NOT_FOUND, what = format!("{name:?}")));
                }
                Err(e) => return Err(io_error(&current, &e)),
            };
            if meta.file_type().is_symlink() {
                return Err(bad_path(name, "links are not followed"));
            }
            let last = i + 1 == segments.len();
            if last != meta.is_file() {
                return Err(bad_path(name, "it is not a document"));
            }
        }
        let canonical = fs::canonicalize(&current).map_err(|e| io_error(&current, &e))?;
        if !canonical.starts_with(&self.root) {
            return Err(bad_path(name, "the path leaves the documentation folder"));
        }
        Ok(canonical)
    }

    /// Reads a document (at most [`MAX_DOC_BYTES`] bytes). Returns its relative path and text.
    ///
    /// # Errors
    /// The errors of [`DocsRoot::resolve`], and `ATL-MCP-0006` if the read fails.
    pub fn read(&self, name: &str) -> Result<(String, String)> {
        let full = self.resolve(name)?;
        let body = read_capped(&full).map_err(|e| io_error(&full, &e))?;
        let rel = full.strip_prefix(&self.root).map_or_else(
            |_| name.to_owned(),
            |p| p.to_string_lossy().replace('\\', "/"),
        );
        Ok((rel, body))
    }
}
