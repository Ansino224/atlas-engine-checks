//! Autosave: periodic snapshots of unsaved documents plus an edit journal.
//!
//! Lives in `<project>/.atlas/autosave` and **never touches project files**. An open-session
//! marker indicates that the editor did not close cleanly: then [`Autosave::recoverable`]
//! returns the last valid snapshot and the later edits.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use atlas_core::Result;

use crate::hash::Hash;
use crate::journal::{Journal, Replay};
use crate::store::{atomic_write, io_error, Store};
use crate::tree::{Tree, HISTORY_DIR};

/// Unsaved work that can be recovered after an abnormal shutdown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recoverable {
    /// Documents of the last valid snapshot (path -> content).
    pub documents: BTreeMap<String, Vec<u8>>,
    /// Edits recorded after that snapshot, in order.
    pub edits: Vec<Vec<u8>>,
    /// Bytes at the end of the journal that could not be read (truncated or damaged tail).
    pub lost_bytes: u64,
}

/// Autosave of a project.
#[derive(Debug)]
pub struct Autosave {
    dir: PathBuf,
    store: Store,
    journal: Option<Journal>,
    ring: usize,
    seq: u64,
}

fn header(seq: u64) -> Vec<u8> {
    format!("seq {seq}").into_bytes()
}

impl Autosave {
    /// Opens (or creates) the autosave of the project, keeping the last `ring` snapshots (at
    /// least 1).
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the disk fails.
    pub fn open(project_root: impl Into<PathBuf>, ring: usize) -> Result<Self> {
        let dir = project_root.into().join(HISTORY_DIR).join("autosave");
        let store = Store::open(dir.join("store"))?;
        let photos = dir.join("photos");
        fs::create_dir_all(&photos).map_err(|e| io_error(&photos, &e))?;
        let mut auto = Self {
            dir,
            store,
            journal: None,
            ring: ring.max(1),
            seq: 0,
        };
        auto.seq = auto.photo_refs()?.last().map_or(0, |(seq, _)| *seq);
        Ok(auto)
    }

    fn marker(&self) -> PathBuf {
        self.dir.join("session")
    }

    fn journal_path(&self) -> PathBuf {
        self.dir.join("journal.log")
    }

    fn photos_dir(&self) -> PathBuf {
        self.dir.join("photos")
    }

    /// Returns the stored snapshots `(number, path)`, from oldest to newest.
    fn photo_refs(&self) -> Result<Vec<(u64, PathBuf)>> {
        let dir = self.photos_dir();
        let mut refs = Vec::new();
        for entry in fs::read_dir(&dir).map_err(|e| io_error(&dir, &e))? {
            let path = entry.map_err(|e| io_error(&dir, &e))?.path();
            let seq = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse::<u64>().ok());
            if let Some(seq) = seq {
                refs.push((seq, path));
            }
        }
        refs.sort();
        Ok(refs)
    }

    /// Starts a session: marks the project as "open" and prepares the journal.
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the disk fails.
    pub fn begin_session(&mut self) -> Result<()> {
        atomic_write(&self.marker(), b"open")?;
        if self.journal.is_none() {
            self.journal = Some(Journal::create_with(
                &self.journal_path(),
                &header(self.seq),
            )?);
        }
        Ok(())
    }

    /// Records an edit in the journal.
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the disk fails.
    pub fn record_edit(&mut self, payload: &[u8]) -> Result<()> {
        let journal = match self.journal.as_mut() {
            Some(journal) => journal,
            None => self.journal.insert(Journal::create_with(
                &self.journal_path(),
                &header(self.seq),
            )?),
        };
        journal.append(payload)
    }

    /// Flushes the journal to disk.
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the disk fails.
    pub fn flush(&mut self) -> Result<()> {
        match self.journal.as_mut() {
            Some(journal) => journal.flush(),
            None => Ok(()),
        }
    }

    /// Saves a snapshot of the unsaved documents and empties the journal (its edits are already
    /// in the snapshot). Only the last snapshots of the ring are kept.
    ///
    /// # Errors
    /// `ATL-HIST-0003` for an unsafe path and `ATL-HIST-0006` if the disk fails.
    pub fn photo(&mut self, documents: &BTreeMap<String, Vec<u8>>) -> Result<()> {
        let mut tree = Tree::default();
        for (path, bytes) in documents {
            tree.insert(path.clone(), Hash::of(bytes))?;
        }
        for bytes in documents.values() {
            self.store.put(bytes)?;
        }
        let tree_hash = self.store.put(&tree.encode())?;
        let seq = self.seq + 1;
        let reference = self.photos_dir().join(format!("{seq:08}.ref"));
        atomic_write(&reference, tree_hash.to_string().as_bytes())?;
        self.seq = seq;
        // The new journal is written after the snapshot: if the cut happens between the two, the
        // old journal carries the previous snapshot's number and is ignored on recovery.
        self.journal = None;
        self.journal = Some(Journal::create_with(&self.journal_path(), &header(seq))?);
        self.prune()
    }

    /// Deletes the surplus snapshots and the objects no longer used by any.
    fn prune(&self) -> Result<()> {
        let refs = self.photo_refs()?;
        let excess = refs.len().saturating_sub(self.ring);
        for (_, path) in &refs[..excess] {
            fs::remove_file(path).map_err(|e| io_error(path, &e))?;
        }
        let mut keep = std::collections::BTreeSet::new();
        for (_, path) in &refs[excess..] {
            let Some(tree_hash) = Self::read_ref(path) else {
                return Ok(()); // something unreadable: no object is deleted
            };
            let Ok(tree) = self.store.get(&tree_hash).and_then(|b| Tree::decode(&b)) else {
                return Ok(());
            };
            keep.insert(tree_hash);
            keep.extend(tree.iter().map(|(_, hash)| *hash));
        }
        for hash in self.store.hashes()? {
            if !keep.contains(&hash) {
                self.store.remove(&hash)?;
            }
        }
        Ok(())
    }

    fn read_ref(path: &std::path::Path) -> Option<Hash> {
        Hash::from_hex(fs::read_to_string(path).ok()?.trim())
    }

    /// Loads the documents of a snapshot; `None` if something is missing or damaged.
    fn load_photo(&self, path: &std::path::Path) -> Option<BTreeMap<String, Vec<u8>>> {
        let tree = Tree::decode(&self.store.get(&Self::read_ref(path)?).ok()?).ok()?;
        let mut documents = BTreeMap::new();
        for (doc, hash) in tree.iter() {
            documents.insert(doc.to_owned(), self.store.get(hash).ok()?);
        }
        Some(documents)
    }

    /// Returns the recoverable work if the previous session did not end cleanly: the last valid
    /// snapshot (if the most recent is damaged the previous one is used) plus the later edits.
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the disk fails.
    pub fn recoverable(&self) -> Result<Option<Recoverable>> {
        if !self.marker().is_file() {
            return Ok(None);
        }
        let mut found = None;
        for (seq, path) in self.photo_refs()?.into_iter().rev() {
            if let Some(documents) = self.load_photo(&path) {
                found = Some((seq, documents));
                break;
            }
        }
        let (photo_seq, documents) = found.unwrap_or((0, BTreeMap::new()));
        let Replay {
            records,
            valid_len,
            truncated,
        } = Journal::read_all(&self.journal_path())?;
        let total = fs::metadata(self.journal_path()).map_or(0, |m| m.len());
        let lost_bytes = if truncated { total - valid_len } else { 0 };
        let mut records = records.into_iter();
        let edits = if records.next().as_deref() == Some(header(photo_seq).as_slice()) {
            records.collect()
        } else {
            Vec::new() // journal older than the snapshot, or without a header: already in it
        };
        if documents.is_empty() && edits.is_empty() && lost_bytes == 0 && photo_seq == 0 {
            // Open session that never saved anything.
            return Ok(None);
        }
        Ok(Some(Recoverable {
            documents,
            edits,
            lost_bytes,
        }))
    }

    /// Ends the session normally: everything stored is deleted.
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the disk fails.
    pub fn end_session(&mut self) -> Result<()> {
        self.journal = None;
        self.clear()
    }

    /// Discards the recoverable work.
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the disk fails.
    pub fn discard(mut self) -> Result<()> {
        self.journal = None;
        self.clear()
    }

    fn clear(&self) -> Result<()> {
        match fs::remove_dir_all(&self.dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_error(&self.dir, &e)),
        }
        let photos = self.photos_dir();
        fs::create_dir_all(&photos).map_err(|e| io_error(&photos, &e))?;
        let objects = self.dir.join("store").join("objects");
        fs::create_dir_all(&objects).map_err(|e| io_error(&objects, &e))
    }
}
