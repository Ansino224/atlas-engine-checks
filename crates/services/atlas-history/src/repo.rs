//! Project versions: snapshots, history, comparison and lossless restore.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_core::{err, Result};

use crate::errors::{BAD_RECORD, NOT_IN_VERSION, UNSAFE_PATH};
use crate::hash::Hash;
use crate::stat_table::{self, Row, StatTable};
use crate::store::{atomic_write, io_error, Store};
use crate::tree::{validate_path, Tree, HISTORY_DIR};

/// File of the stat table, inside the repository's own state folder.
const STAT_FILE: &str = "stat.txt"; // fixed: name of the cache file

/// A saved version: a file tree with its history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    /// Versions it comes from (the first is the previous one in time).
    pub parents: Vec<Hash>,
    /// Hash of the file tree.
    pub tree: Hash,
    /// Timestamp given by whoever saved (seconds since the Unix epoch, or whichever is used).
    pub time: u64,
    /// Short name.
    pub name: String,
    /// Note.
    pub note: String,
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\n")
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

impl Version {
    fn encode(&self) -> Vec<u8> {
        let mut lines = vec![format!("tree {}", self.tree)];
        lines.extend(self.parents.iter().map(|parent| format!("parent {parent}")));
        lines.push(format!("time {}", self.time));
        lines.push(format!("name {}", escape(&self.name)));
        lines.push(format!("note {}", escape(&self.note)));
        let mut out = lines.join("\n");
        out.push('\n');
        out.into_bytes()
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        let bad = |reason: &str| err!(BAD_RECORD, what = "a version", reason = reason);
        let text = std::str::from_utf8(bytes).map_err(|_| bad("not UTF-8"))?;
        let (mut tree, mut parents, mut time) = (None, Vec::new(), None);
        let (mut name, mut note) = (String::new(), String::new());
        for line in text.lines() {
            let (key, value) = line.split_once(' ').unwrap_or((line, ""));
            match key {
                "tree" => tree = Some(Hash::from_hex(value).ok_or_else(|| bad("invalid tree"))?),
                "parent" => {
                    parents.push(Hash::from_hex(value).ok_or_else(|| bad("invalid parent"))?);
                }
                "time" => time = Some(value.parse().map_err(|_| bad("invalid time"))?),
                "name" => name = unescape(value),
                "note" => note = unescape(value),
                _ => return Err(bad("unknown field")),
            }
        }
        Ok(Self {
            parents,
            tree: tree.ok_or_else(|| bad("missing tree"))?,
            time: time.ok_or_else(|| bad("missing time"))?,
            name,
            note,
        })
    }
}

/// What happened to a file between two versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    /// It is in the second and not in the first.
    Added,
    /// It is in the first and not in the second.
    Removed,
    /// It is in both with different content.
    Modified,
}

/// A change of a file between two versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Relative path.
    pub path: String,
    /// Kind of change.
    pub kind: ChangeKind,
}

/// Version history of a project folder.
///
/// The data lives in `<project>/.atlas/history`, which is never versioned. Restoring **deletes
/// nothing**: the current state is saved before touching files and the result is a new
/// version.
#[derive(Debug)]
pub struct Repo {
    root: PathBuf,
    store: Store,
    /// Files read in full by the scans of this repository.
    reads: AtomicU64,
}

impl Repo {
    /// Opens (or creates) the history of a project.
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the history folder cannot be created.
    pub fn open(project_root: impl Into<PathBuf>) -> Result<Self> {
        let root = project_root.into();
        let store = Store::open(root.join(HISTORY_DIR).join("history"))?;
        Ok(Self {
            root,
            store,
            reads: AtomicU64::new(0),
        })
    }

    /// Returns the object store.
    #[must_use]
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Number of files this repository has read in full while scanning (test hook).
    #[cfg(test)]
    pub(crate) fn reads(&self) -> u64 {
        self.reads.load(Ordering::Relaxed)
    }

    fn head_path(&self) -> PathBuf {
        self.store.root().join("HEAD")
    }

    /// Returns the last saved version.
    ///
    /// # Errors
    /// `ATL-HIST-0005` if the `HEAD` file is damaged.
    pub fn head(&self) -> Result<Option<Hash>> {
        let path = self.head_path();
        match fs::read_to_string(&path) {
            Ok(text) => Hash::from_hex(text.trim())
                .map(Some)
                .ok_or_else(|| err!(BAD_RECORD, what = "HEAD", reason = "invalid hash")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_error(&path, &e)),
        }
    }

    /// Saves the current state of the project as a new version.
    ///
    /// # Errors
    /// Disk failures, files that are too large, or names that cannot be versioned.
    pub fn snapshot(&self, name: &str, note: &str, time: u64) -> Result<Hash> {
        atlas_profile::zone!("history.save");
        let tree = atlas_profile::zone!("history.scan", self.scan_and_store()?);
        self.commit(&tree, name, note, time)
    }

    fn commit(&self, tree: &Tree, name: &str, note: &str, time: u64) -> Result<Hash> {
        let tree = self.store.put(&tree.encode())?;
        let version = Version {
            parents: self.head()?.into_iter().collect(),
            tree,
            time,
            name: name.to_owned(),
            note: note.to_owned(),
        };
        let id = self.store.put(&version.encode())?;
        atomic_write(&self.head_path(), id.to_string().as_bytes())?;
        Ok(id)
    }

    /// Returns the versions from the last to the first, following the main line.
    ///
    /// # Errors
    /// A missing or damaged object.
    pub fn versions(&self) -> Result<Vec<(Hash, Version)>> {
        let mut out = Vec::new();
        let mut next = self.head()?;
        while let Some(id) = next {
            let version = self.version(&id)?;
            next = version.parents.first().copied();
            out.push((id, version));
        }
        Ok(out)
    }

    /// Reads a version.
    ///
    /// # Errors
    /// `ATL-HIST-0001` if it does not exist and `ATL-HIST-0002` if it is damaged.
    pub fn version(&self, id: &Hash) -> Result<Version> {
        Version::decode(&self.store.get(id)?)
    }

    /// Returns the file tree of a version.
    ///
    /// # Errors
    /// Like [`Repo::version`], and `ATL-HIST-0003` if the tree contains an unsafe path.
    pub fn tree_of(&self, id: &Hash) -> Result<Tree> {
        let version = self.version(id)?;
        Tree::decode(&self.store.get(&version.tree)?)
    }

    /// Returns the changes between two versions, sorted by path.
    ///
    /// # Errors
    /// Like [`Repo::tree_of`].
    pub fn diff(&self, from: &Hash, to: &Hash) -> Result<Vec<Change>> {
        let (a, b) = (self.tree_of(from)?, self.tree_of(to)?);
        let paths: BTreeSet<&str> = a.paths().chain(b.paths()).collect();
        let mut changes = Vec::new();
        for path in paths {
            let kind = match (a.get(path), b.get(path)) {
                (None, Some(_)) => ChangeKind::Added,
                (Some(_), None) => ChangeKind::Removed,
                (Some(x), Some(y)) if x != y => ChangeKind::Modified,
                _ => continue,
            };
            changes.push(Change {
                path: path.to_owned(),
                kind,
            });
        }
        Ok(changes)
    }

    /// Returns the project to the state of a version **without losing anything**: if the current
    /// state is not saved it is saved first, and the result is a new "Restored from ..."
    /// version.
    ///
    /// # Errors
    /// Nonexistent or damaged version, unsafe path in its tree (nothing is touched) or disk
    /// failures.
    pub fn restore(&self, id: &Hash, time: u64) -> Result<Hash> {
        atlas_profile::zone!("history.restore");
        let target = self.tree_of(id)?;
        // All objects are read and checked before changing a single file.
        let current = self.scan_hashes()?;
        let mut writes = Vec::new();
        for (path, hash) in target.iter() {
            if current.get(path) != Some(hash) {
                writes.push((path.to_owned(), self.store.get(hash)?));
            }
        }
        self.save_current_state(time)?;
        for (path, bytes) in &writes {
            atomic_write(&self.work_path(path)?, bytes)?;
        }
        for path in current.paths() {
            if target.get(path).is_none() {
                self.remove_work_file(path)?;
            }
        }
        let name = format!("Restored from {}", &id.to_string()[..8]);
        self.commit(&target, &name, "", time)
    }

    /// Restores only some files of a version; the rest of the project is not touched. Like
    /// [`Repo::restore`], it saves the current state first.
    ///
    /// # Errors
    /// `ATL-HIST-0007` if the version lacks any of the files, `ATL-HIST-0003` for an unsafe path
    /// and those of [`Repo::restore`].
    pub fn restore_paths(&self, id: &Hash, paths: &[&str], time: u64) -> Result<Hash> {
        let target = self.tree_of(id)?;
        let mut writes = Vec::new();
        for path in paths {
            validate_path(path)?;
            let hash = target
                .get(path)
                .ok_or_else(|| err!(NOT_IN_VERSION, path = *path))?;
            writes.push(((*path).to_owned(), self.store.get(hash)?));
        }
        self.save_current_state(time)?;
        for (path, bytes) in &writes {
            atomic_write(&self.work_path(path)?, bytes)?;
        }
        let tree = self.scan_and_store()?;
        let name = format!("Partial restore from {}", &id.to_string()[..8]);
        self.commit(&tree, &name, &paths.join(", "), time)
    }

    /// Saves the current state as "Before restore" if it differs from the last version.
    fn save_current_state(&self, time: u64) -> Result<()> {
        let current = self.scan_and_store()?;
        let head_tree = match self.head()? {
            Some(head) => Some(self.tree_of(&head)?),
            None => None,
        };
        if head_tree.as_ref() != Some(&current) {
            self.commit(&current, "Before restore", "", time)?;
        }
        Ok(())
    }

    fn work_path(&self, relative: &str) -> Result<PathBuf> {
        validate_path(relative)?;
        Ok(self.root.join(relative))
    }

    fn remove_work_file(&self, relative: &str) -> Result<()> {
        let path = self.work_path(relative)?;
        fs::remove_file(&path).map_err(|e| io_error(&path, &e))?;
        // Folders left empty are pruned (without leaving the project).
        let mut dir = path.parent().map(Path::to_path_buf);
        while let Some(d) = dir {
            if d == self.root || fs::remove_dir(&d).is_err() {
                break;
            }
            dir = d.parent().map(Path::to_path_buf);
        }
        Ok(())
    }

    /// Walks the project saving each file into the store. A file whose size and time match a
    /// settled row of the stat table is not read: its stored hash is used if the object is
    /// still in the store. The table is replaced by what this scan saw.
    fn scan_and_store(&self) -> Result<Tree> {
        let table_path = self.store.root().join(STAT_FILE);
        let limit = self.store.max_object_size();
        let mut table = StatTable::load(&table_path, limit);
        let mut seen = BTreeMap::new();
        let mut tree = Tree::default();
        for (relative, path, metadata) in self.walk()? {
            let stat = stat_table::stat(&metadata);
            let known = stat.and_then(|(len, mtime)| table.lookup(&relative, len, mtime));
            let hash = match known {
                Some(hash) if self.store.contains(&hash) => hash,
                _ => {
                    let bytes = fs::read(&path).map_err(|e| io_error(&path, &e))?;
                    self.reads.fetch_add(1, Ordering::Relaxed);
                    self.store.put(&bytes)?
                }
            };
            if let Some((len, mtime_ns)) = stat.filter(|&(_, mtime)| stat_table::settled(mtime)) {
                seen.insert(
                    relative.clone(),
                    Row {
                        len,
                        mtime_ns,
                        hash,
                    },
                );
            }
            tree.insert(relative, hash)?;
        }
        let old = table.clone();
        table.replace(seen);
        if table != old {
            // The table is only a cache: failing to write it costs one full scan.
            let _ = atomic_write(&table_path, table.to_text().as_bytes());
        }
        Ok(tree)
    }

    /// Walks the project computing only the hashes (without writing to the store).
    fn scan_hashes(&self) -> Result<Tree> {
        let mut tree = Tree::default();
        for (relative, path, _) in self.walk()? {
            let bytes = fs::read(&path).map_err(|e| io_error(&path, &e))?;
            tree.insert(relative, Hash::of(&bytes))?;
        }
        Ok(tree)
    }

    /// Returns the regular files of the project as `(relative path, real path, metadata)`, without
    /// following symbolic links and without the history folder.
    fn walk(&self) -> Result<Vec<(String, PathBuf, Metadata)>> {
        let mut out = Vec::new();
        let mut pending = vec![(String::new(), self.root.clone())];
        while let Some((prefix, dir)) = pending.pop() {
            let entries = fs::read_dir(&dir).map_err(|e| io_error(&dir, &e))?;
            for entry in entries {
                let entry = entry.map_err(|e| io_error(&dir, &e))?;
                let path = entry.path();
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    return Err(err!(UNSAFE_PATH, path = path.display()));
                };
                if prefix.is_empty() && name == HISTORY_DIR {
                    continue;
                }
                // Does not follow links; on Windows it reuses the listing data (no extra system call).
                let metadata = entry.metadata().map_err(|e| io_error(&path, &e))?;
                let relative = if prefix.is_empty() {
                    name
                } else {
                    format!("{prefix}/{name}")
                };
                if metadata.is_dir() {
                    pending.push((relative, path));
                } else if metadata.is_file() {
                    out.push((relative, path, metadata));
                }
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }
}
