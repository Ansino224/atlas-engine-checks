//! Tree of a version: relative path -> content hash.

use std::collections::BTreeMap;

use atlas_core::{err, Result};

use crate::errors::{BAD_RECORD, UNSAFE_PATH};
use crate::hash::Hash;

/// Folder of the history itself inside the project: never versioned.
pub(crate) const HISTORY_DIR: &str = ".atlas";

/// Checks that a path is relative, inside the project and does not touch the history.
pub(crate) fn validate_path(path: &str) -> Result<()> {
    let bad = path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path.chars().any(char::is_control)
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || path.split('/').next() == Some(HISTORY_DIR);
    if bad {
        return Err(err!(UNSAFE_PATH, path = path));
    }
    Ok(())
}

/// Set of files of a version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tree(BTreeMap<String, Hash>);

impl Tree {
    /// Adds a file.
    ///
    /// # Errors
    /// `ATL-HIST-0003` if the path is not safe.
    pub fn insert(&mut self, path: String, hash: Hash) -> Result<()> {
        validate_path(&path)?;
        self.0.insert(path, hash);
        Ok(())
    }

    /// Returns the content hash of a file.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&Hash> {
        self.0.get(path)
    }

    /// Returns the paths, sorted.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// Returns the files with their hash, sorted by path.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Hash)> {
        self.0.iter().map(|(path, hash)| (path.as_str(), hash))
    }

    /// Returns the number of files.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns whether there are no files.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns the canonical text: one `hash path` line per file, sorted by path.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = String::new();
        for (path, hash) in &self.0 {
            out.push_str(&hash.to_string());
            out.push(' ');
            out.push_str(path);
            out.push('\n');
        }
        out.into_bytes()
    }

    /// Parses the canonical text. It is untrusted data: all paths are validated.
    ///
    /// # Errors
    /// `ATL-HIST-0003` for an unsafe path and `ATL-HIST-0005` for an unreadable record.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let bad = |reason: &str| err!(BAD_RECORD, what = "a tree", reason = reason);
        let text = std::str::from_utf8(bytes).map_err(|_| bad("not UTF-8"))?;
        let mut tree = Self::default();
        for line in text.lines() {
            let (hex, path) = line.split_once(' ').ok_or_else(|| bad("missing path"))?;
            let hash = Hash::from_hex(hex).ok_or_else(|| bad("invalid hash"))?;
            if tree.0.contains_key(path) {
                return Err(bad("duplicate path"));
            }
            tree.insert(path.to_owned(), hash)?;
        }
        Ok(tree)
    }
}
