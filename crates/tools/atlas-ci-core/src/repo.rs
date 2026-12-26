//! The repository on disk: finding its root, walking it in a fixed order and reading text.
//! Every path handed out is relative to the root and uses `/`, so findings read the same on every
//! operating system.

use std::fs;
use std::path::{Path, PathBuf};

/// Folders that are never part of the repository's own content: build output, version-control
/// data and the work trees of other branches.
pub const SKIPPED_FOLDERS: [&str; 3] = ["target", ".git", ".worktrees"];

/// A repository root and the helpers to look at its files.
#[derive(Debug, Clone)]
pub struct Repo {
    root: PathBuf,
}

impl Repo {
    /// Wraps a root directory (no check that it exists; reads of missing files report errors).
    pub fn open(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Finds the workspace root at or above `start`: the first folder whose `Cargo.toml` has a
    /// `[workspace]` table.
    pub fn find_root(start: &Path) -> Option<PathBuf> {
        let mut dir = Some(start);
        while let Some(current) = dir {
            if let Ok(text) = fs::read_to_string(current.join("Cargo.toml")) {
                if text.lines().any(|line| line.trim() == "[workspace]") {
                    return Some(current.to_path_buf());
                }
            }
            dir = current.parent();
        }
        None
    }

    /// The root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The absolute path of a relative `/` path.
    pub fn path(&self, rel: &str) -> PathBuf {
        let mut path = self.root.clone();
        for part in rel.split('/').filter(|part| !part.is_empty()) {
            path.push(part);
        }
        path
    }

    /// True when the path exists (file or folder).
    pub fn exists(&self, rel: &str) -> bool {
        self.path(rel).exists()
    }

    /// True when the path is an existing file.
    pub fn is_file(&self, rel: &str) -> bool {
        self.path(rel).is_file()
    }

    /// Reads a text file. Bytes that are not UTF-8 become U+FFFD, a leading byte-order mark is
    /// dropped.
    ///
    /// # Errors
    /// A message that names the path when the file cannot be read.
    pub fn read_text(&self, rel: &str) -> Result<String, String> {
        let bytes =
            fs::read(self.path(rel)).map_err(|error| format!("cannot read {rel}: {error}"))?;
        let text = String::from_utf8_lossy(&bytes);
        Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
    }

    /// Every file under the given files and folders (relative paths), sorted by path, skipping
    /// [`SKIPPED_FOLDERS`] and symbolic links. A path that does not exist contributes nothing.
    pub fn files(&self, entries: &[&str]) -> Vec<String> {
        let mut found = Vec::new();
        for entry in entries {
            let path = self.path(entry);
            if path.is_file() {
                found.push(entry.trim_matches('/').to_string());
            } else if path.is_dir() {
                walk(&path, entry.trim_matches('/'), &mut found);
            }
        }
        found.sort();
        found.dedup();
        found
    }

    /// Like [`Repo::files`] but only the files whose name ends with one of the extensions
    /// (given without the dot).
    pub fn files_with_extension(&self, entries: &[&str], extensions: &[&str]) -> Vec<String> {
        self.files(entries)
            .into_iter()
            .filter(|rel| {
                rel.rsplit_once('.')
                    .is_some_and(|(_, extension)| extensions.contains(&extension))
            })
            .collect()
    }
}

fn walk(dir: &Path, prefix: &str, found: &mut Vec<String>) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read.filter_map(Result::ok).collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if kind.is_dir() {
            if !SKIPPED_FOLDERS.contains(&name.as_str()) {
                walk(&entry.path(), &rel, found);
            }
        } else if kind.is_file() {
            found.push(rel);
        }
    }
}

/// The main checkout of the worktree at `root` (its `.git` file names
/// `<main>/.git/worktrees/<name>`), or `None` for a main checkout or an unreadable file.
pub fn main_checkout(root: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(root.join(".git")).ok()?;
    let gitdir = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
    let worktrees = gitdir.parent()?;
    let dot_git = worktrees.parent()?;
    if worktrees.file_name()? != "worktrees" || dot_git.file_name()? != ".git" {
        return None;
    }
    dot_git.parent().map(Path::to_path_buf)
}

/// True for test code: a file named `tests.rs` or `*_tests.rs`, or any file under a `tests` or
/// `benches` folder. The path is relative with `/`.
pub fn is_test_file(rel: &str) -> bool {
    let mut parts: Vec<&str> = rel.split('/').collect();
    let name = parts.pop().unwrap_or("");
    name == "tests.rs"
        || name.ends_with("_tests.rs")
        || parts
            .iter()
            .any(|part| *part == "tests" || *part == "benches")
}
