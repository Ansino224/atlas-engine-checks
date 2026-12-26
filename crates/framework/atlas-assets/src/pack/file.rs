//! One entry of a pack on disk, without the rest of the pack in memory.

use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::Path;

use atlas_core::{err, Result};
use atlas_history::sha256;

use super::{
    expands, find, read_entry, read_header, read_row, Codec, Cursor, EntryKind, PackEntry,
    BLOCKS_SINCE, CODEC_BLOCKS, CODEC_STORED, HEADER_SIZE, MAGIC, PACK_VERSION,
};
use crate::codec::may_expand;
use crate::errors::{PACK_DAMAGED, PACK_HASH_MISMATCH};

/// A pack on disk, of which only the table is read; [`PackFile::read`] reads one entry. For who
/// needs a document of a pack it does not play. A game reads its pack through [`super::Pack`],
/// which checks the whole layout.
#[derive(Debug)]
pub struct PackFile {
    name: String,
    file: File,
    rows: Vec<PackEntry>,
}

impl PackFile {
    /// Reads the table of the pack `path`.
    ///
    /// # Errors
    /// `ATL-PACK-0002` when the file does not read or its header and table are not those of a
    /// pack of a version this build reads.
    pub fn open(path: &Path) -> Result<Self> {
        let name = path.display().to_string();
        let damaged = |reason: &str| err!(PACK_DAMAGED, file = name, reason = reason);
        let io = |error: std::io::Error| err!(PACK_DAMAGED, file = name, reason = error);
        let mut file = File::open(path).map_err(io)?;
        let length = file.metadata().map_err(io)?.len();
        let mut header = [0_u8; HEADER_SIZE];
        file.read_exact(&mut header).map_err(io)?;
        let header = read_header(&header).filter(|_| header.starts_with(&MAGIC));
        let (version, _, _, offset, size, hash) =
            header.ok_or_else(|| damaged("it has no pack header"))?;
        if !(1..=PACK_VERSION).contains(&version) || offset.checked_add(size) != Some(length) {
            return Err(damaged("its header is not one this build reads"));
        }
        let toc = read_at(&mut file, offset, size).map_err(io)?;
        if sha256(&toc) != hash {
            return Err(damaged("its table of contents does not match its hash"));
        }
        let mut rows = Vec::new();
        let mut cursor = Cursor::new(&toc);
        while cursor.at < toc.len() {
            let row = read_row(&mut cursor, version).and_then(
                |(path, kind, codec, offset, stored, size, hash)| {
                    Some(PackEntry {
                        path: std::str::from_utf8(path).ok()?.to_owned(),
                        kind: EntryKind::from_code(kind)?,
                        offset,
                        size,
                        hash,
                        codec: match codec {
                            CODEC_STORED => Codec::Stored,
                            CODEC_BLOCKS if version >= BLOCKS_SINCE => Codec::Blocks,
                            _ => return None,
                        },
                        stored,
                    })
                },
            );
            let row = row.ok_or_else(|| damaged("a row of its table is not whole"))?;
            if row.codec == Codec::Blocks && !may_expand(row.stored, row.size) {
                return Err(damaged(&expands(&row.path, row.stored, row.size)));
            }
            rows.push(row);
        }
        Ok(Self { name, file, rows })
    }

    /// The data of the entry `path`, checked against its hash; `None` when there is none.
    ///
    /// # Errors
    /// `ATL-PACK-0003` naming the entry when its data does not read, decode or match its hash.
    pub fn read(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        let Some(index) = find(&self.rows, path) else {
            return Ok(None);
        };
        let row = &self.rows[index];
        let stored = read_at(&mut self.file, row.offset, row.stored)
            .map_err(|_| err!(PACK_HASH_MISMATCH, path = path, file = self.name))?;
        // The bytes read are the entry's alone.
        let alone = PackEntry {
            offset: 0,
            ..row.clone()
        };
        read_entry(&self.name, &stored, &alone, true).map(|data| Some(data.into_owned()))
    }
}

/// The `size` bytes of `file` at `offset`, or as many as it has: what reads them checks a hash.
fn read_at(file: &mut File, offset: u64, size: u64) -> std::io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(size).read_to_end(&mut bytes)?;
    Ok(bytes)
}
