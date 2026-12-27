//! The save container (save-games design, sections 5, 6 and 8): one file per slot, a header
//! readable without the payload, then the sections, each with its own hash.
//!
//! ```text
//! offset  size  what
//! 0       8     the save mark `ATLSAVE\0`
//! 8       4     container version (u32, little endian)
//! 12      4     header length H (u32, little endian)
//! 16      8     FNV-1a 64 hash of the header bytes (u64, little endian)
//! 24      H     header: a canonical `atlas-wire` value { game, slot, time, engine, tick,
//!               sections: [{ name, length, hash }], id }; `id` only for a game that has one
//! 24 + H  ...   the section bytes, in header order, nothing after the last
//! ```
//!
//! The reader treats the file as untrusted input: the size ceiling is checked before anything
//! else, the header has at most 1 MiB and 256 sections (`ATL-SAVE-0018`, at a write too), every
//! length is checked against the bytes there are, and nothing is built by name or run. A cut
//! file is `ATL-SAVE-0002`, a changed byte `ATL-SAVE-0003` naming the header or the section, a
//! file of a newer build `ATL-SAVE-0004`.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{err, AtlasError, Result};
use atlas_math::fnv1a64;
use atlas_reflect::Value;
use atlas_wire::Limits;

use crate::errors::{DAMAGED, HEADER_LIMIT, NOT_A_SAVE, TOO_LARGE, TRUNCATED, VERSION};

/// The first bytes of every save.
pub const MAGIC: [u8; 8] = *b"ATLSAVE\0"; // fixed: the save mark of the container
/// The container version this build writes.
pub const SAVE_VERSION: u32 = 1; // fixed: raised with a migration step and a fixture (format-upgrades.md)
/// The oldest container version this build reads.
pub const OLDEST_VERSION: u32 = 1; // fixed: no version was dropped
/// The engine version written in the header.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Bytes before the header: mark, version, header length, header hash.
pub(crate) const PREFIX: usize = 24; // fixed: the layout above
/// The most bytes a header may have. A slot list reads every header, so it is small whatever
/// the ceiling of the slots is.
pub(crate) const MAX_HEADER: usize = 1 << 20; // fixed: a header of 256 sections with names of 4 000 bytes
/// The most sections a save may have.
const MAX_SECTIONS: usize = 256; // fixed: a project run writes nine
/// The most values a header is decoded to.
const HEADER_ITEMS: usize = 4096; // fixed: four for each section and seven fields, with room to count a list that is too long
/// Nesting of the header value: the struct, the list of sections, one section.
const HEADER_DEPTH: usize = 4; // fixed: the header layout above, with one level to spare

/// One section as the header lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionEntry {
    /// The section's name (`world`, or a game's own).
    pub name: String,
    /// Its length in bytes.
    pub length: u64,
    /// The FNV-1a 64 hash of its bytes.
    pub hash: u64,
}

/// What a slot list shows without reading the payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveHeader {
    /// The container version of the file.
    pub version: u32,
    /// The game that wrote it.
    pub game: String,
    /// The id of that game (`id` of its project); empty when it has none.
    pub id: String,
    /// The slot it was written to.
    pub slot: String,
    /// When it was written, in seconds since 1970 (0 when the writer gave no time).
    pub time: u64,
    /// The engine version that wrote it.
    pub engine: String,
    /// The simulation tick of the saved world.
    pub tick: u64,
    /// The sections, in file order.
    pub sections: Vec<SectionEntry>,
}

/// A save: its header fields and its sections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveFile {
    /// The container version (after a load, the current one: older files are upgraded).
    pub version: u32,
    /// The game that writes it (a slot folder refuses a save of another game).
    pub game: String,
    /// The id of that game (`id` of its project); empty when it has none.
    pub id: String,
    /// The slot it belongs to.
    pub slot: String,
    /// When it was written, in seconds since 1970.
    pub time: u64,
    /// The engine version that wrote it.
    pub engine: String,
    /// The simulation tick of the saved world.
    pub tick: u64,
    sections: Vec<(String, Vec<u8>)>,
}

/// One step of the migration chain: turns a decoded save of version N into version N + 1.
pub type Upgrade = fn(&mut SaveFile) -> Result<()>;

/// The migration chain of the container: one step per version below the current one. A step
/// works on the decoded save and never on the old file, which stays as the slot's older
/// generation when the upgraded save is written.
#[derive(Clone, Debug)]
pub struct SaveMigrations {
    current: u32,
    steps: BTreeMap<u32, Upgrade>,
}

impl SaveMigrations {
    /// A chain that reads up to `current`, with no step yet.
    #[must_use]
    pub fn new(current: u32) -> Self {
        Self {
            current,
            steps: BTreeMap::new(),
        }
    }

    /// The engine's chain: [`SAVE_VERSION`] and its steps (none yet: version 1 is the first).
    #[must_use]
    pub fn engine() -> Self {
        Self::new(SAVE_VERSION)
    }

    /// The version the chain upgrades to.
    #[must_use]
    pub fn current(&self) -> u32 {
        self.current
    }

    /// Adds the step from version `from` to `from + 1`.
    ///
    /// # Errors
    /// `InvalidArgument` when `from` is not between [`OLDEST_VERSION`] and the current version
    /// (excluded), or has a step already.
    pub fn add(&mut self, from: u32, step: Upgrade) -> Result<()> {
        if from < OLDEST_VERSION || from >= self.current || self.steps.contains_key(&from) {
            return Err(AtlasError::InvalidArgument(format!(
                "no upgrade step can start at save version {from} (current {})",
                self.current
            )));
        }
        self.steps.insert(from, step);
        Ok(())
    }

    /// Whether every step from `version` to the current one is there.
    fn reaches(&self, version: u32) -> bool {
        (version..self.current).all(|v| self.steps.contains_key(&v))
    }

    /// Runs the steps from the file's version to the current one.
    fn upgrade(&self, file: &mut SaveFile) -> Result<()> {
        for (_, step) in self.steps.range(file.version..self.current) {
            step(file)?;
        }
        file.version = self.current;
        Ok(())
    }
}

impl SaveFile {
    /// An empty save of `game` for `slot`, at time 0 and tick 0.
    #[must_use]
    pub fn new(game: &str, slot: &str) -> Self {
        Self {
            version: SAVE_VERSION,
            game: game.to_owned(),
            id: String::new(),
            slot: slot.to_owned(),
            time: 0,
            engine: ENGINE_VERSION.to_owned(),
            tick: 0,
            sections: Vec::new(),
        }
    }

    /// This save, of the game with the id `id`.
    #[must_use]
    pub fn with_id(mut self, id: &str) -> Self {
        id.clone_into(&mut self.id);
        self
    }

    /// This save, written at `seconds` since 1970.
    #[must_use]
    pub fn with_time(mut self, seconds: u64) -> Self {
        self.time = seconds;
        self
    }

    /// This save, of the world at `tick`.
    #[must_use]
    pub fn with_tick(mut self, tick: u64) -> Self {
        self.tick = tick;
        self
    }

    /// Sets the section `name` (replacing one with the same name, keeping its place).
    pub fn add_section(&mut self, name: &str, bytes: Vec<u8>) {
        match self.sections.iter_mut().find(|(n, _)| n == name) {
            Some((_, old)) => *old = bytes,
            None => self.sections.push((name.to_owned(), bytes)),
        }
    }

    /// The bytes of the section `name`.
    #[must_use]
    pub fn section(&self, name: &str) -> Option<&[u8]> {
        self.sections
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, bytes)| bytes.as_slice())
    }

    /// The header of this save, with the length and hash of each section.
    #[must_use]
    pub fn header(&self) -> SaveHeader {
        SaveHeader {
            version: self.version,
            game: self.game.clone(),
            id: self.id.clone(),
            slot: self.slot.clone(),
            time: self.time,
            engine: self.engine.clone(),
            tick: self.tick,
            sections: self
                .sections
                .iter()
                .map(|(name, bytes)| SectionEntry {
                    name: name.clone(),
                    length: bytes.len() as u64,
                    hash: fnv1a64(bytes),
                })
                .collect(),
        }
    }

    /// The bytes of the save file.
    ///
    /// # Errors
    /// `ATL-SAVE-0005` when the file would be larger than `max_size` bytes, and `ATL-SAVE-0018`
    /// for more sections or a longer header than [`SaveFile::decode`] reads.
    pub fn encode(&self, max_size: u64) -> Result<Vec<u8>> {
        section_count(&self.slot, self.sections.len())?;
        let header = atlas_wire::encode(&header_value(&self.header()))?;
        header_size(&self.slot, header.len())?;
        let payload: usize = self.sections.iter().map(|(_, b)| b.len()).sum();
        let size = PREFIX + header.len() + payload;
        if size as u64 > max_size {
            return Err(err!(
                TOO_LARGE,
                slot = self.slot,
                size = size,
                limit = max_size
            ));
        }
        let header_len = u32::try_from(header.len())
            .map_err(|_| err!(TOO_LARGE, slot = self.slot, size = size, limit = max_size))?;
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(&header_len.to_le_bytes());
        out.extend_from_slice(&fnv1a64(&header).to_le_bytes());
        out.extend_from_slice(&header);
        for (_, bytes) in &self.sections {
            out.extend_from_slice(bytes);
        }
        Ok(out)
    }

    /// Reads a save of this build's version or an older one (through the engine's chain);
    /// `file` names it in errors.
    ///
    /// # Errors
    /// `ATL-SAVE-0005` above `max_size`; `ATL-SAVE-0001` when it is not a save; `ATL-SAVE-0002`
    /// when it is cut short; `ATL-SAVE-0003` when the header or a section does not match its
    /// hash or bytes follow the last section; `ATL-SAVE-0018` for a header of more than 1 MiB or
    /// 256 sections; `ATL-SAVE-0004` for a version this build cannot
    /// read; the error of a migration step.
    pub fn decode(file: &str, bytes: &[u8], max_size: u64) -> Result<Self> {
        decode_with(file, bytes, max_size, &SaveMigrations::engine()).map(|(save, _)| save)
    }

    /// Reads only the header: `bytes` may stop right after it (a slot list reads no payload).
    ///
    /// # Errors
    /// The errors of [`SaveFile::decode`] about the mark, the version and the header.
    pub fn decode_header(file: &str, bytes: &[u8], max_size: u64) -> Result<SaveHeader> {
        read_header(file, bytes, max_size, &SaveMigrations::engine()).map(|(header, _)| header)
    }
}

/// [`SaveFile::decode`] with a given migration chain; also says whether the save was upgraded.
///
/// # Errors
/// The errors of [`SaveFile::decode`].
pub fn decode_with(
    file: &str,
    bytes: &[u8],
    max_size: u64,
    chain: &SaveMigrations,
) -> Result<(SaveFile, bool)> {
    let (header, start) = read_header(file, bytes, max_size, chain)?;
    let damaged = |part: String| err!(DAMAGED, file = file, part = part);
    let mut end = start;
    let mut lengths = Vec::with_capacity(header.sections.len());
    for entry in &header.sections {
        let length = usize::try_from(entry.length)
            .ok()
            .filter(|length| end.checked_add(*length).is_some())
            .ok_or_else(|| damaged(format!("the section `{}` is too long", entry.name)))?;
        end += length;
        lengths.push(length);
    }
    if end > bytes.len() {
        return Err(err!(TRUNCATED, file = file, needed = end - bytes.len()));
    }
    if end < bytes.len() {
        let extra = bytes.len() - end;
        return Err(damaged(format!("{extra} byte(s) follow the last section")));
    }
    let mut at = start;
    let mut sections = Vec::with_capacity(header.sections.len());
    for (entry, length) in header.sections.iter().zip(lengths) {
        let next = at + length;
        let data = &bytes[at..next];
        if fnv1a64(data) != entry.hash {
            return Err(damaged(format!(
                "the section `{}` does not match its hash",
                entry.name
            )));
        }
        sections.push((entry.name.clone(), data.to_vec()));
        at = next;
    }
    let mut save = SaveFile {
        version: header.version,
        game: header.game,
        id: header.id,
        slot: header.slot,
        time: header.time,
        engine: header.engine,
        tick: header.tick,
        sections,
    };
    let migrated = save.version != chain.current();
    chain.upgrade(&mut save)?;
    Ok((save, migrated))
}

/// Checks the size, the mark, the version and the header; gives the header and where the
/// sections start.
fn read_header(
    file: &str,
    bytes: &[u8],
    max_size: u64,
    chain: &SaveMigrations,
) -> Result<(SaveHeader, usize)> {
    if bytes.len() as u64 > max_size {
        return Err(err!(
            TOO_LARGE,
            slot = file,
            size = bytes.len(),
            limit = max_size
        ));
    }
    let mark = bytes.len().min(MAGIC.len());
    if bytes[..mark] != MAGIC[..mark] {
        return Err(err!(NOT_A_SAVE, file = file));
    }
    if bytes.len() < PREFIX {
        return Err(err!(TRUNCATED, file = file, needed = PREFIX - bytes.len()));
    }
    let word =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let version = word(8);
    if version < OLDEST_VERSION || version > chain.current() || !chain.reaches(version) {
        return Err(err!(
            VERSION,
            file = file,
            found = version,
            oldest = OLDEST_VERSION,
            current = chain.current()
        ));
    }
    let header_len = word(12) as usize;
    header_size(file, header_len)?;
    let mut hash = [0_u8; 8];
    hash.copy_from_slice(&bytes[16..PREFIX]);
    let start = PREFIX + header_len;
    if start > bytes.len() {
        return Err(err!(TRUNCATED, file = file, needed = start - bytes.len()));
    }
    let header = &bytes[PREFIX..start];
    let damaged = |part: &str| err!(DAMAGED, file = file, part = part);
    if fnv1a64(header) != u64::from_le_bytes(hash) {
        return Err(damaged("the header does not match its hash"));
    }
    let limits = Limits {
        max_depth: HEADER_DEPTH,
        max_items: HEADER_ITEMS,
        max_str: header_len,
        max_bytes: header_len,
    };
    let value = atlas_wire::decode_with(header, &limits)
        .map_err(|_| damaged("the header cannot be read"))?;
    if let Some(Value::List(sections)) = value.field("sections") {
        section_count(file, sections.len())?;
    }
    let header =
        header_from(&value, version).ok_or_else(|| damaged("the header has another shape"))?;
    Ok((header, start))
}

/// Refuses a header of more than [`MAX_HEADER`] bytes.
fn header_size(file: &str, size: usize) -> Result<()> {
    if size > MAX_HEADER {
        let found = format!("a header of {size} bytes");
        return Err(err!(
            HEADER_LIMIT,
            file = file,
            found = found,
            limit = MAX_HEADER
        ));
    }
    Ok(())
}

/// Refuses more than [`MAX_SECTIONS`] sections.
fn section_count(file: &str, count: usize) -> Result<()> {
    if count > MAX_SECTIONS {
        let found = format!("{count} sections");
        return Err(err!(
            HEADER_LIMIT,
            file = file,
            found = found,
            limit = MAX_SECTIONS
        ));
    }
    Ok(())
}

pub(crate) fn header_value(header: &SaveHeader) -> Value {
    let sections = header
        .sections
        .iter()
        .map(|s| {
            Value::Struct(vec![
                ("name".into(), Value::Str(s.name.clone())),
                ("length".into(), Value::UInt(s.length)),
                ("hash".into(), Value::UInt(s.hash)),
            ])
        })
        .collect();
    let mut fields = vec![
        ("game".into(), Value::Str(header.game.clone())),
        ("slot".into(), Value::Str(header.slot.clone())),
        ("time".into(), Value::UInt(header.time)),
        ("engine".into(), Value::Str(header.engine.clone())),
        ("tick".into(), Value::UInt(header.tick)),
        ("sections".into(), Value::List(sections)),
    ];
    if !header.id.is_empty() {
        fields.push(("id".into(), Value::Str(header.id.clone())));
    }
    Value::Struct(fields)
}

fn text(value: &Value, name: &str) -> Option<String> {
    match value.field(name)? {
        Value::Str(s) => Some(s.clone()),
        _ => None,
    }
}

fn number(value: &Value, name: &str) -> Option<u64> {
    match value.field(name)? {
        Value::UInt(n) => Some(*n),
        _ => None,
    }
}

/// The header in `value`, or `None` when a field is missing, has another type, or a section
/// name repeats.
fn header_from(value: &Value, version: u32) -> Option<SaveHeader> {
    let Some(Value::List(items)) = value.field("sections") else {
        return None;
    };
    let mut sections: Vec<SectionEntry> = Vec::with_capacity(items.len());
    let mut names = BTreeSet::new();
    for item in items {
        let name = text(item, "name")?;
        if !names.insert(name.clone()) {
            return None;
        }
        sections.push(SectionEntry {
            name,
            length: number(item, "length")?,
            hash: number(item, "hash")?,
        });
    }
    Some(SaveHeader {
        version,
        game: text(value, "game")?,
        id: match value.field("id") {
            None => String::new(),
            Some(_) => text(value, "id")?,
        },
        slot: text(value, "slot")?,
        time: number(value, "time")?,
        engine: text(value, "engine")?,
        tick: number(value, "tick")?,
        sections,
    })
}
