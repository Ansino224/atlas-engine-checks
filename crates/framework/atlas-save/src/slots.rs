//! Save slots (save-games design, sections 5, 7 and 11; decisions SG-1 and SG-3): one file per
//! slot in a folder, written through the shared atomic write with a read-back check, three
//! generations kept, and a size ceiling that refuses a save instead of writing a broken one.
//!
//! A write goes in three steps: the verified new file under a staging name (`<slot>.atlsave.new`),
//! then the rotation (`.1` becomes `.2`, the current file becomes `.1`), then the staging file
//! becomes `<slot>.atlsave`. A crash at any point leaves the previous good file in place, as
//! the current file or as generation 1, and a staging file left by a crash is the newest save:
//! the loader reads it first and the next write finishes its rotation.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use atlas_core::{err, AtlasError, Result};

use crate::container::{decode_with, SaveFile, SaveHeader, SaveMigrations, PREFIX};
use crate::errors::{BAD_SLOT, IO, NO_SAVE, OTHER_GAME, TOO_LARGE};

/// The default size ceiling of a slot (SG-3); a game sets its own with
/// [`SaveSlots::with_max_size`].
pub const DEFAULT_MAX_SIZE: u64 = 64 << 20; // fixed: SG-3, 64 MiB per slot
/// Files kept per slot: the current one and two older generations (SG-3).
pub const GENERATIONS: usize = 3; // fixed: SG-3, current plus two older generations
/// The extension of a save file.
pub const SAVE_EXTENSION: &str = "atlsave"; // fixed: the file name of a slot
/// The longest slot name.
const MAX_SLOT: usize = 32; // fixed: short enough for every file system with the suffixes
/// The suffix of the staging file of a write.
const STAGING: &str = "new"; // fixed: the staging name of a write

/// A slot of the list: its name and the header of its newest readable file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotInfo {
    /// The slot name.
    pub slot: String,
    /// The header of the newest file that reads, or `None` when no file of the slot reads (or
    /// it belongs to another game).
    pub header: Option<SaveHeader>,
}

/// A save read from a slot.
#[derive(Debug)]
pub struct Loaded {
    /// The save, upgraded to the current version.
    pub file: SaveFile,
    /// Which file it came from: 0 the current one, 1 and 2 the older generations.
    pub generation: usize,
    /// The errors of the newer files that did not read, newest first.
    pub skipped: Vec<AtlasError>,
    /// Whether it was upgraded from an older version (the next write keeps the old file as a
    /// generation).
    pub migrated: bool,
}

/// The save slots of a game in one folder.
#[derive(Clone, Debug)]
pub struct SaveSlots {
    folder: PathBuf,
    game: String,
    max_size: u64,
}

/// Checks a slot name: 1 to 32 lowercase ASCII letters, digits, `_` or `-`.
///
/// # Errors
/// `ATL-SAVE-0006` otherwise.
pub fn check_slot_name(slot: &str) -> Result<()> {
    let good = (1..=MAX_SLOT).contains(&slot.len())
        && slot
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if good {
        Ok(())
    } else {
        Err(err!(BAD_SLOT, slot = slot))
    }
}

fn io(action: &str, path: &Path, error: &std::io::Error) -> AtlasError {
    err!(IO, action = action, path = path.display(), reason = error)
}

impl SaveSlots {
    /// The slots of `game` in `folder` (made at the first write), with the default ceiling.
    #[must_use]
    pub fn new(folder: impl Into<PathBuf>, game: &str) -> Self {
        Self {
            folder: folder.into(),
            game: game.to_owned(),
            max_size: DEFAULT_MAX_SIZE,
        }
    }

    /// These slots with a ceiling of `bytes` per save.
    #[must_use]
    pub fn with_max_size(mut self, bytes: u64) -> Self {
        self.max_size = bytes;
        self
    }

    /// The size ceiling of a save.
    #[must_use]
    pub fn max_size(&self) -> u64 {
        self.max_size
    }

    /// The folder of the slots.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The game whose saves these are.
    #[must_use]
    pub fn game(&self) -> &str {
        &self.game
    }

    /// The file of generation `generation` of `slot` (0 is the current file).
    ///
    /// # Errors
    /// `ATL-SAVE-0006` for a bad slot name.
    pub fn path_of(&self, slot: &str, generation: usize) -> Result<PathBuf> {
        check_slot_name(slot)?;
        Ok(self.file(slot, generation))
    }

    fn file(&self, slot: &str, generation: usize) -> PathBuf {
        let name = if generation == 0 {
            format!("{slot}.{SAVE_EXTENSION}")
        } else {
            format!("{slot}.{SAVE_EXTENSION}.{generation}")
        };
        self.folder.join(name)
    }

    fn staging(&self, slot: &str) -> PathBuf {
        self.folder
            .join(format!("{slot}.{SAVE_EXTENSION}.{STAGING}"))
    }

    /// The files of `slot`, newest first, with their generation.
    fn candidates(&self, slot: &str) -> Vec<(PathBuf, usize)> {
        std::iter::once((self.staging(slot), 0))
            .chain((0..GENERATIONS).map(|g| (self.file(slot, g), g)))
            .collect()
    }

    /// Writes `file` to its slot, keeping the older generations.
    ///
    /// # Errors
    /// `ATL-SAVE-0006` for a bad slot name; `ATL-SAVE-0009` for a save of another game;
    /// `ATL-SAVE-0005` above the ceiling (nothing is written); `ATL-SAVE-0008` when the folder or
    /// a file cannot be written, or the file read back is not the save (the old files stay).
    pub fn write(&self, file: &SaveFile) -> Result<()> {
        check_slot_name(&file.slot)?;
        if file.game != self.game {
            return Err(err!(
                OTHER_GAME,
                file = file.slot,
                found = file.game,
                expected = self.game
            ));
        }
        let bytes = file.encode(self.max_size)?;
        fs::create_dir_all(&self.folder).map_err(|e| io("create", &self.folder, &e))?;
        self.finish(&file.slot)?;
        let staging = self.staging(&file.slot);
        let max = self.max_size;
        atlas_core::fs::write_atomically_verified(&staging, &bytes, |back| {
            SaveFile::decode(&file.slot, back, max).is_ok()
        })
        .map_err(|e| io("write", &staging, &e))?;
        self.finish(&file.slot)
    }

    /// Rotates the generations and puts the staging file of `slot` in place, if there is one.
    fn finish(&self, slot: &str) -> Result<()> {
        let staging = self.staging(slot);
        if !staging.is_file() {
            return Ok(());
        }
        let rename =
            |from: &Path, to: &Path| fs::rename(from, to).map_err(|e| io("rename", from, &e));
        for generation in (0..GENERATIONS - 1).rev() {
            let from = self.file(slot, generation);
            if from.is_file() {
                rename(&from, &self.file(slot, generation + 1))?;
            }
        }
        rename(&staging, &self.file(slot, 0))
    }

    /// Reads the newest file of `slot` that reads; a damaged newer file is skipped and named in
    /// [`Loaded::skipped`].
    ///
    /// # Errors
    /// `ATL-SAVE-0006` for a bad slot name; `ATL-SAVE-0007` when the slot has no file; the error
    /// of the newest file when none reads.
    pub fn read(&self, slot: &str) -> Result<Loaded> {
        check_slot_name(slot)?;
        let mut skipped = Vec::new();
        for (path, generation) in self.candidates(slot) {
            if !path.is_file() {
                continue;
            }
            match self.read_file(slot, &path) {
                Ok((file, migrated)) => {
                    return Ok(Loaded {
                        file,
                        generation,
                        skipped,
                        migrated,
                    })
                }
                Err(error) => skipped.push(error),
            }
        }
        Err(skipped
            .into_iter()
            .next()
            .unwrap_or_else(|| err!(NO_SAVE, slot = slot)))
    }

    fn read_file(&self, slot: &str, path: &Path) -> Result<(SaveFile, bool)> {
        let size = fs::metadata(path).map_err(|e| io("read", path, &e))?.len();
        if size > self.max_size {
            return Err(err!(
                TOO_LARGE,
                slot = slot,
                size = size,
                limit = self.max_size
            ));
        }
        let bytes = fs::read(path).map_err(|e| io("read", path, &e))?;
        let (file, migrated) = decode_with(slot, &bytes, self.max_size, &SaveMigrations::engine())?;
        if file.game != self.game {
            return Err(err!(
                OTHER_GAME,
                file = slot,
                found = file.game,
                expected = self.game
            ));
        }
        Ok((file, migrated))
    }

    /// The bytes of the file [`SaveSlots::read`] takes for `slot`, or of the newest one when none
    /// reads; `None` when the slot has no file. With [`SaveSlots::put`] in an empty slot of the
    /// same game, the copy reads, or fails to read, as this slot does. A file above the ceiling
    /// is cut one byte after it, which is as refused.
    ///
    /// # Errors
    /// `ATL-SAVE-0006` for a bad slot name; `ATL-SAVE-0008` when a file cannot be read.
    pub fn copy(&self, slot: &str) -> Result<Option<Vec<u8>>> {
        check_slot_name(slot)?;
        let mut newest = None;
        for (path, _) in self.candidates(slot) {
            if !path.is_file() {
                continue;
            }
            let mut bytes = Vec::new();
            File::open(&path)
                .and_then(|file| {
                    file.take(self.max_size.saturating_add(1))
                        .read_to_end(&mut bytes)
                })
                .map_err(|e| io("read", &path, &e))?;
            let reads = SaveFile::decode(slot, &bytes, self.max_size)
                .is_ok_and(|file| file.game == self.game);
            if reads {
                return Ok(Some(bytes));
            }
            newest.get_or_insert(bytes);
        }
        Ok(newest)
    }

    /// Makes `bytes` the only file of `slot`, as they are: a copy kept with a recording, which
    /// may be damaged on purpose. A game saves with [`SaveSlots::write`].
    ///
    /// # Errors
    /// `ATL-SAVE-0006` for a bad slot name; `ATL-SAVE-0008` when the folder or the file cannot be
    /// written.
    pub fn put(&self, slot: &str, bytes: &[u8]) -> Result<()> {
        self.delete(slot)?;
        fs::create_dir_all(&self.folder).map_err(|e| io("create", &self.folder, &e))?;
        let path = self.file(slot, 0);
        atlas_core::fs::write_atomically(&path, bytes).map_err(|e| io("write", &path, &e))
    }

    /// Whether `slot` has a file (a bad name has none).
    #[must_use]
    pub fn exists(&self, slot: &str) -> bool {
        check_slot_name(slot).is_ok() && self.candidates(slot).iter().any(|(p, _)| p.is_file())
    }

    /// The slots of the folder in name order, each with the header of its newest readable file;
    /// only the headers are read. No folder: no slot.
    ///
    /// # Errors
    /// `ATL-SAVE-0008` when the folder cannot be listed.
    pub fn list(&self) -> Result<Vec<SlotInfo>> {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io("list", &self.folder, &e)),
        };
        let mut slots = BTreeSet::new();
        for entry in entries {
            let entry = entry.map_err(|e| io("list", &self.folder, &e))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(slot) = slot_of(&name) {
                slots.insert(slot.to_owned());
            }
        }
        Ok(slots
            .into_iter()
            .map(|slot| {
                let header = self
                    .candidates(&slot)
                    .iter()
                    .filter(|(p, _)| p.is_file())
                    .find_map(|(p, _)| self.read_head(&slot, p));
                SlotInfo { slot, header }
            })
            .collect())
    }

    /// The header of the save at `path`, reading only the prefix and the header.
    fn read_head(&self, slot: &str, path: &Path) -> Option<SaveHeader> {
        let mut file = File::open(path).ok()?;
        let mut head = Vec::new();
        (&mut file)
            .take(PREFIX as u64)
            .read_to_end(&mut head)
            .ok()?;
        let length = head
            .get(12..16)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))?;
        file.take(u64::from(length).min(self.max_size))
            .read_to_end(&mut head)
            .ok()?;
        SaveFile::decode_header(slot, &head, self.max_size)
            .ok()
            .filter(|h| h.game == self.game)
    }

    /// Deletes every file of `slot`; `false` when it had none.
    ///
    /// # Errors
    /// `ATL-SAVE-0006` for a bad slot name; `ATL-SAVE-0008` when a file cannot be removed.
    pub fn delete(&self, slot: &str) -> Result<bool> {
        check_slot_name(slot)?;
        let mut removed = false;
        for (path, _) in self.candidates(slot) {
            if path.is_file() {
                fs::remove_file(&path).map_err(|e| io("delete", &path, &e))?;
                removed = true;
            }
        }
        Ok(removed)
    }
}

/// The slot a file of the folder belongs to: `<slot>.atlsave`, its staging file or a
/// generation, with a valid slot name.
fn slot_of(name: &str) -> Option<&str> {
    let (slot, rest) = name.split_once(&format!(".{SAVE_EXTENSION}"))?;
    let known = rest.is_empty()
        || rest == format!(".{STAGING}")
        || (1..GENERATIONS).any(|g| rest == format!(".{g}"));
    (known && check_slot_name(slot).is_ok()).then_some(slot)
}
