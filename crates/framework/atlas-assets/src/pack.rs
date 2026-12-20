//! The `atlaspack` format version 4 (build-system design, section 6.2): the cooked content of a
//! project in one file that the exported runtime reads, written the same way for the same input.
//!
//! ```text
//! offset  size  what (little endian)
//! 0       8     the pack mark `ATLPACK\0`
//! 8       4     pack version (u32)
//! 12      4     flags (u32, 0)
//! 16      4     entry count (u32)
//! 20      8     offset of the table of contents (u64)
//! 28      8     size of the table of contents (u64)
//! 36      32    SHA-256 of the table of contents
//! 68      12    zero
//! 80      ...   the data of each entry in path order, each starting on a 16-byte boundary,
//!               zero padding between them, uncompressed (codec 0)
//! toc     ...   one row per entry, sorted by path: path length (u16), path (UTF-8, `/`),
//!               kind (u8), codec (u8), offset (u64), size (u64), SHA-256 of the data (32);
//!               nothing after the last row
//! ```
//!
//! Version 2 (EXP-C1) added the kinds of imported products ([`EntryKind::Model`] and
//! [`EntryKind::Picture`]), each at the path of its source with an ending of its own
//! ([`product_path`]). A version 1 pack is read: its models and pictures are the sources, which no
//! run imports, and a product kind in it is refused. Version 3 (EXP-C2) added the skeleton of an
//! animated model ([`EntryKind::Skeleton`]) and its clips ([`EntryKind::Clip`], at [`clip_path`]);
//! a pack of version 2 is read, and its animators do not play. Version 4 (AU-P5b) added the cooked
//! sound ([`EntryKind::CookedSound`]); the sounds of an older pack are the source files, which are
//! played as they are.
//!
//! The entry `manifest.atl` is the [`PackManifest`]. The reader treats the bytes as untrusted:
//! every offset and length is checked against the bytes there are before it is used, the number
//! of rows is bounded by the size of the table before anything is allocated, every byte of the
//! file is covered by a check (the header fields, the zero padding, the table hash and the hash
//! of each entry), and nothing is decoded but the manifest text.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use atlas_core::{err, Result};
use atlas_format::errors::NEWER_VERSION;
use atlas_history::sha256;

use crate::errors::{
    NOT_A_PACK, PACK_DAMAGED, PACK_DUPLICATE_ENTRY, PACK_HASH_MISMATCH, PACK_MANIFEST_INVALID,
};
use crate::{PackManifest, ProjectPath};

/// The pack version this build writes and the newest it reads.
pub const PACK_VERSION: u32 = 4; // fixed: raised with a fixture and a migration (format-upgrades.md)
/// The path of the manifest entry.
pub const MANIFEST_PATH: &str = "manifest.atl"; // fixed: the name the runtime looks for
/// The first bytes of every pack.
const MAGIC: [u8; 8] = *b"ATLPACK\0"; // fixed: the pack mark of the layout above
/// Bytes of the header fields.
const HEADER_SIZE: usize = 68; // fixed: the layout above
/// Every entry and the table start on a multiple of this.
const ALIGN: usize = 16; // fixed: the layout above
/// Bytes of a table row besides its path.
const ROW_FIXED: usize = 52; // fixed: length 2, kind 1, codec 1, offset 8, size 8, hash 32
/// The codec of data stored as it is (the only codec).
const CODEC_NONE: u8 = 0; // fixed: the layout above

/// What an entry holds, stored as one byte in the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// A scene.
    Scene,
    /// Another document (prefab, UI screen, input map, settings, the manifest).
    Document,
    /// A script, as its checked text.
    Script,
    /// A picture as its source file (the pictures of an interface).
    Texture,
    /// A model as its source file.
    Mesh,
    /// A sound as its source file.
    Sound,
    /// A font.
    Font,
    /// Anything else.
    Other,
    /// An imported model: its meshes, materials and pictures (version 2).
    Model,
    /// An imported picture of a mesh (version 2).
    Picture,
    /// The skeleton of an animated model (version 3).
    Skeleton,
    /// One clip of an animated model, at its [`clip_path`] (version 3).
    Clip,
    /// A sound with its import settings applied (version 4).
    CookedSound,
}

/// The kinds in the order of their stored byte.
const KINDS: [EntryKind; 13] = [
    EntryKind::Scene,
    EntryKind::Document,
    EntryKind::Script,
    EntryKind::Texture,
    EntryKind::Mesh,
    EntryKind::Sound,
    EntryKind::Font,
    EntryKind::Other,
    EntryKind::Model,
    EntryKind::Picture,
    EntryKind::Skeleton,
    EntryKind::Clip,
    EntryKind::CookedSound,
]; // fixed: the stored byte of each kind; new kinds are added at the end

impl EntryKind {
    /// The byte stored in the table.
    #[must_use]
    pub fn code(self) -> u8 {
        match self {
            Self::Scene => 0,
            Self::Document => 1,
            Self::Script => 2,
            Self::Texture => 3,
            Self::Mesh => 4,
            Self::Sound => 5,
            Self::Font => 6,
            Self::Other => 7,
            Self::Model => 8,
            Self::Picture => 9,
            Self::Skeleton => 10,
            Self::Clip => 11,
            Self::CookedSound => 12,
        }
    }

    /// The first pack version that has the kind.
    fn since(self) -> u32 {
        match self {
            Self::Model | Self::Picture => 2,
            Self::Skeleton | Self::Clip => 3,
            Self::CookedSound => 4,
            _ => 1,
        }
    }

    /// The kind of a stored byte, `None` for a byte no kind uses.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        KINDS.get(usize::from(code)).copied()
    }
}

/// The path of the entry of kind `kind` made from the source file `source`: the source's path
/// with the ending of the kind (`models/hero.glb.model`), so several products of one source and
/// the source itself have entries of their own. `None` for a kind that is not an imported product
/// with one entry per source (a model has many clips, see [`clip_path`]).
#[must_use]
pub fn product_path(source: &str, kind: EntryKind) -> Option<String> {
    let ending = match kind {
        EntryKind::Model => "model",
        EntryKind::Picture => "picture",
        EntryKind::Skeleton => "skeleton",
        EntryKind::CookedSound => "sound",
        _ => return None,
    };
    Some(format!("{source}.{ending}"))
}

/// The path of the entry of the clip `clip` of the model `source` (`models/hero.glb.Walk.clip`). In
/// the name, every byte but an ASCII letter or digit, `-` and `_` is `~` and its two hexadecimal
/// digits, so any name is one part of a path and two names never share one.
#[must_use]
pub fn clip_path(source: &str, clip: &str) -> String {
    let mut out = format!("{source}.");
    for byte in clip.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "~{byte:02x}");
        }
    }
    out.push_str(".clip");
    out
}

/// One row of the table of contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackEntry {
    /// The path inside the project, with `/` separators.
    pub path: String,
    /// What it holds.
    pub kind: EntryKind,
    /// Where its data starts in the pack.
    pub offset: u64,
    /// Its size in bytes.
    pub size: u64,
    /// The SHA-256 of its data.
    pub hash: [u8; 32],
}

/// Builds a pack in memory: add the entries in any order, then [`PackWriter::finish`].
#[derive(Debug)]
pub struct PackWriter {
    manifest: PackManifest,
    entries: BTreeMap<String, (EntryKind, Vec<u8>)>,
}

impl PackWriter {
    /// A writer for a pack with this manifest.
    #[must_use]
    pub fn new(manifest: PackManifest) -> Self {
        Self {
            manifest,
            entries: BTreeMap::new(),
        }
    }

    /// Adds an entry.
    ///
    /// # Errors
    /// `ATL-ASSET-0003` for a path that is not a project path, `ATL-PACK-0006` for a path added
    /// twice or for `manifest.atl`, which the writer adds itself.
    pub fn add(&mut self, path: &str, kind: EntryKind, data: Vec<u8>) -> Result<()> {
        let path = ProjectPath::new(path)?;
        let path = path.as_str();
        if path == MANIFEST_PATH || self.entries.contains_key(path) {
            return Err(err!(PACK_DUPLICATE_ENTRY, path = path));
        }
        self.entries.insert(path.to_owned(), (kind, data));
        Ok(())
    }

    /// The bytes of the pack: the same entries and manifest always give the same bytes.
    ///
    /// # Errors
    /// `ATL-PACK-0004` when a manifest field is not valid or the entry scene is not in the pack.
    pub fn finish(self) -> Result<Vec<u8>> {
        let Self {
            manifest,
            mut entries,
        } = self;
        if !entries.contains_key(&manifest.entry_scene) {
            return Err(err!(
                PACK_MANIFEST_INVALID,
                file = MANIFEST_PATH,
                reason = format!(
                    "the entry scene `{}` is not in the pack",
                    manifest.entry_scene
                )
            ));
        }
        let assets: Vec<&str> = entries.keys().map(String::as_str).collect();
        let text = manifest.to_text(MANIFEST_PATH, PACK_VERSION, &assets)?;
        entries.insert(
            MANIFEST_PATH.to_owned(),
            (EntryKind::Document, text.into_bytes()),
        );
        let too_many = || {
            err!(
                PACK_MANIFEST_INVALID,
                file = MANIFEST_PATH,
                reason = "the pack would hold more entries than the format counts"
            )
        };
        let count = u32::try_from(entries.len()).map_err(|_| too_many())?;
        let mut out = vec![0_u8; align_up(HEADER_SIZE)];
        let mut toc = Vec::new();
        for (path, (kind, data)) in &entries {
            let offset = out.len() as u64;
            out.extend_from_slice(data);
            out.resize(align_up(out.len()), 0);
            // A project path has at most 1024 bytes, so its length fits the u16.
            let length = u16::try_from(path.len()).map_err(|_| too_many())?;
            toc.extend_from_slice(&length.to_le_bytes());
            toc.extend_from_slice(path.as_bytes());
            toc.push(kind.code());
            toc.push(CODEC_NONE);
            toc.extend_from_slice(&offset.to_le_bytes());
            toc.extend_from_slice(&(data.len() as u64).to_le_bytes());
            toc.extend_from_slice(&sha256(data));
        }
        let mut header = Vec::with_capacity(HEADER_SIZE);
        header.extend_from_slice(&MAGIC);
        header.extend_from_slice(&PACK_VERSION.to_le_bytes());
        header.extend_from_slice(&0_u32.to_le_bytes());
        header.extend_from_slice(&count.to_le_bytes());
        header.extend_from_slice(&(out.len() as u64).to_le_bytes());
        header.extend_from_slice(&(toc.len() as u64).to_le_bytes());
        header.extend_from_slice(&sha256(&toc));
        out[..HEADER_SIZE].copy_from_slice(&header);
        out.extend_from_slice(&toc);
        Ok(out)
    }
}

/// Reads a pack held in memory, after checking all of it.
#[derive(Debug)]
pub struct PackReader<'a> {
    rows: Vec<PackEntry>,
    data: Vec<&'a [u8]>,
    manifest: PackManifest,
}

impl<'a> PackReader<'a> {
    /// Checks a pack and reads its table and manifest. `file` names the pack in the errors.
    ///
    /// # Errors
    /// `ATL-PACK-0001` when the bytes are not a pack, `ATL-PACK-0002` for a damaged layout,
    /// `ATL-PACK-0003` naming an entry whose data does not match its hash, `ATL-PACK-0004` for a
    /// missing or invalid manifest, `ATL-FORMAT-0007` for a pack of a newer version.
    pub fn open(file: &str, bytes: &'a [u8]) -> Result<Self> {
        let damaged = |reason: String| err!(PACK_DAMAGED, file = file, reason = reason);
        let (version, count, toc_start) = check_header(file, bytes)?;
        let toc = &bytes[toc_start..];
        let mut rows: Vec<PackEntry> = Vec::with_capacity(count);
        let mut data = Vec::with_capacity(count);
        let mut cursor = Cursor::new(toc);
        let mut end = HEADER_SIZE;
        for _ in 0..count {
            let row = read_row(&mut cursor)
                .ok_or_else(|| damaged("its table of contents ends inside a row".to_owned()))?;
            let (path, kind, codec, offset, size, hash) = row;
            let path = std::str::from_utf8(path)
                .ok()
                .filter(|path| ProjectPath::new(path).is_ok())
                .ok_or_else(|| damaged("an entry path is not a project path".to_owned()))?;
            if rows.last().is_some_and(|last| last.path.as_str() >= path) {
                return Err(damaged(format!(
                    "its table of contents is not sorted by path at `{path}`"
                )));
            }
            let kind = EntryKind::from_code(kind)
                .filter(|kind| kind.since() <= version)
                .ok_or_else(|| {
                    damaged(format!("the entry `{path}` has the unknown kind {kind}"))
                })?;
            if codec != CODEC_NONE {
                return Err(damaged(format!(
                    "the entry `{path}` has the unknown codec {codec}"
                )));
            }
            let start = padded(bytes, end, toc_start)
                .filter(|&start| start as u64 == offset)
                .ok_or_else(|| {
                    damaged(format!(
                        "the entry `{path}` is not where the layout puts it"
                    ))
                })?;
            let stop = usize::try_from(size)
                .ok()
                .and_then(|size| start.checked_add(size))
                .filter(|&stop| stop <= toc_start)
                .ok_or_else(|| {
                    damaged(format!(
                        "the entry `{path}` runs past the table of contents"
                    ))
                })?;
            let slice = &bytes[start..stop];
            if sha256(slice) != hash {
                return Err(err!(PACK_HASH_MISMATCH, path = path, file = file));
            }
            end = stop;
            data.push(slice);
            rows.push(PackEntry {
                path: path.to_owned(),
                kind,
                offset,
                size,
                hash,
            });
        }
        if cursor.at != toc.len() {
            return Err(damaged(
                "its table of contents has bytes after the last row".to_owned(),
            ));
        }
        if padded(bytes, end, toc_start) != Some(toc_start) {
            return Err(damaged(
                "the bytes before its table of contents are not where the layout puts them"
                    .to_owned(),
            ));
        }
        let manifest = read_manifest(file, version, &rows, &data)?;
        Ok(Self {
            rows,
            data,
            manifest,
        })
    }

    /// The data of an entry, found by a binary search of the sorted table.
    #[must_use]
    pub fn entry(&self, path: &str) -> Option<&'a [u8]> {
        let index = self
            .rows
            .binary_search_by(|row| row.path.as_str().cmp(path))
            .ok()?;
        self.data.get(index).copied()
    }

    /// The rows of the table, sorted by path (byte order), the manifest included.
    pub fn entries(&self) -> impl Iterator<Item = &PackEntry> {
        self.rows.iter()
    }

    /// The manifest.
    #[must_use]
    pub fn manifest(&self) -> &PackManifest {
        &self.manifest
    }
}

/// Checks the header and the table hash: the version, the number of rows (bounded by the size
/// of the table) and where the table starts (it runs to the end of the bytes).
fn check_header(file: &str, bytes: &[u8]) -> Result<(u32, usize, usize)> {
    let damaged = |reason: String| err!(PACK_DAMAGED, file = file, reason = reason);
    if bytes.get(..MAGIC.len()) != Some(&MAGIC[..]) {
        return Err(err!(
            NOT_A_PACK,
            file = file,
            reason = "it does not start with the pack mark `ATLPACK`"
        ));
    }
    let Some((version, flags, count, toc_offset, toc_size, toc_hash)) = read_header(bytes) else {
        return Err(damaged("it ends inside the header".to_owned()));
    };
    if version > PACK_VERSION {
        return Err(err!(
            NEWER_VERSION,
            file = file,
            found = version,
            supported = PACK_VERSION
        ));
    }
    if version == 0 {
        return Err(damaged("its version is 0".to_owned()));
    }
    if flags != 0 {
        return Err(damaged(format!("it has the unknown flags {flags:#x}")));
    }
    let toc_range = usize::try_from(toc_offset)
        .ok()
        .zip(usize::try_from(toc_size).ok())
        .and_then(|(start, size)| Some((start, start.checked_add(size)?)));
    let (toc_start, toc_end) = match toc_range {
            Some((start, end))
                if end == bytes.len() && start >= align_up(HEADER_SIZE) && start % ALIGN == 0 =>
            {
                (start, end)
            }
            _ => {
                return Err(damaged(format!(
                    "its table of contents at {toc_offset} with {toc_size} bytes does not end the {} bytes of the pack",
                    bytes.len()
                )))
            }
        };
    let toc = &bytes[toc_start..toc_end];
    if sha256(toc) != toc_hash {
        return Err(damaged(
            "its table of contents does not match its hash".to_owned(),
        ));
    }
    // Every row has a path of one byte at least: this bounds what is allocated below.
    if u64::from(count) > (toc.len() / (ROW_FIXED + 1)) as u64 {
        return Err(damaged(format!(
            "its table of contents cannot hold {count} entries"
        )));
    }
    Ok((version, count as usize, toc_start))
}

/// Reads and checks the manifest entry against the table.
fn read_manifest(
    file: &str,
    version: u32,
    rows: &[PackEntry],
    data: &[&[u8]],
) -> Result<PackManifest> {
    let invalid = |reason: &str| err!(PACK_MANIFEST_INVALID, file = file, reason = reason);
    let index = rows
        .binary_search_by(|row| row.path.as_str().cmp(MANIFEST_PATH))
        .map_err(|_| invalid("the pack has no `manifest.atl`"))?;
    let text = data
        .get(index)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .ok_or_else(|| invalid("`manifest.atl` is not UTF-8 text"))?;
    let assets: Vec<&str> = rows
        .iter()
        .map(|row| row.path.as_str())
        .filter(|path| *path != MANIFEST_PATH)
        .collect();
    let manifest = PackManifest::parse(file, text, version, &assets)?;
    if !assets.contains(&manifest.entry_scene.as_str()) {
        return Err(invalid("the entry scene is not in the pack"));
    }
    Ok(manifest)
}

/// The header fields after the mark: version, flags, count, table offset, size and hash.
type Header = (u32, u32, u32, u64, u64, [u8; 32]);

fn read_header(bytes: &[u8]) -> Option<Header> {
    let mut cursor = Cursor::new(bytes);
    cursor.take(MAGIC.len())?;
    Some((
        cursor.u32()?,
        cursor.u32()?,
        cursor.u32()?,
        cursor.u64()?,
        cursor.u64()?,
        cursor.array()?,
    ))
}

/// One table row: path, kind, codec, offset, size, hash.
type Row<'a> = (&'a [u8], u8, u8, u64, u64, [u8; 32]);

fn read_row<'a>(cursor: &mut Cursor<'a>) -> Option<Row<'a>> {
    let length = cursor.u16()?;
    let path = cursor.take(usize::from(length))?;
    let kind = cursor.u8()?;
    let codec = cursor.u8()?;
    let offset = cursor.u64()?;
    let size = cursor.u64()?;
    let hash = cursor.array()?;
    Some((path, kind, codec, offset, size, hash))
}

/// Where the next entry starts after `end`: the next 16-byte boundary, when it is not past
/// `limit` and the padding up to it is zero.
fn padded(bytes: &[u8], end: usize, limit: usize) -> Option<usize> {
    let start = align_up(end);
    if start > limit {
        return None;
    }
    let padding = bytes.get(end..start)?;
    padding.iter().all(|&b| b == 0).then_some(start)
}

/// `n` rounded up to the alignment. Pack sizes are far below `usize::MAX`, so it saturates.
fn align_up(n: usize) -> usize {
    n.saturating_add(ALIGN - 1) / ALIGN * ALIGN
}

/// A bounds-checked reader of little-endian fields.
struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let slice = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(slice)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }
}
