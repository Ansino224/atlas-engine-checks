//! The payload zip (INS-2 of `docs/design/distribution/beta-installer.md`, section 9): our own
//! writer of stored entries and reader of stored and deflated ones, written for untrusted input.
//!
//! The reader trusts nothing it reads. Before [`ZipReader::open`] returns, every entry's name is a
//! checked relative path ([`RelPath`]) that is no Windows device name and not used twice (letter
//! case aside) nor as both a file and a folder; its local header agrees with the central
//! directory; its data lies inside the file, before the central directory and apart from every
//! other entry's; and its size is within [`ZipLimits`]. [`ZipReader::extract`] then checks the
//! size and the CRC-32 of what it gives. Each refusal is a coded error (`ATL-INSTALL-0002` and
//! `0008` to `0011`), never a panic.
//!
//! Not read: zip64, archives over several disks, encryption, methods other than stored and deflate,
//! and a name that is not ASCII unless its entry says UTF-8.
//!
//! The writer has two kinds of entry, both with a fixed date, so the same files give the same
//! bytes: [`ZipWriter::add`] stores a file of the payload and keeps the zip one this reader takes
//! (no zip64); [`ZipWriter::add_deflated`] compresses a file of a zip that is sent to people, of
//! any size.

#[path = "zip_deflate.rs"]
mod zip_deflate;

use std::collections::BTreeSet;
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};

use atlas_core::{err, AtlasError, Result};
use atlas_history::Sha256;
use atlas_image::inflate::{inflate, Crc32};

use crate::errors::{BAD_ZIP, ENTRY_REFUSED, ENTRY_TOO_LARGE, FILE_CHANGED, INSTALL_IO};
use crate::manifest::{FileEntry, RelPath};

pub use zip_deflate::Packed;

const LOCAL_SIG: u32 = 0x0403_4b50; // fixed: APPNOTE 4.3.7, the local file header's signature
const CENTRAL_SIG: u32 = 0x0201_4b50; // fixed: APPNOTE 4.3.12, a central directory record's
const END_SIG: u32 = 0x0605_4b50; // fixed: APPNOTE 4.3.16, the end record's
const LOCAL_LEN: usize = 30; // fixed: APPNOTE 4.3.7, the local header before its name
const CENTRAL_LEN: usize = 46; // fixed: APPNOTE 4.3.12, a central record before its name
const END_LEN: usize = 22; // fixed: APPNOTE 4.3.16, the end record without its comment
const MAX_COMMENT: usize = 65_535; // fixed: the comment's length is 16 bits
const VERSION: u16 = 20; // fixed: APPNOTE 4.4.3, 2.0 (folders, deflate): what every reader takes
const DOS_DATE: u16 = 0x21; // fixed: 1980-01-01, the first DOS date: no clock in the payload
const FLAG_ENCRYPTED: u16 = 1; // fixed: APPNOTE 4.4.4, bit 0
const FLAG_DESCRIPTOR: u16 = 1 << 3; // fixed: APPNOTE 4.4.4, bit 3: the sizes follow the data
const FLAG_UTF8: u16 = 1 << 11; // fixed: APPNOTE 4.4.4, bit 11: the name is UTF-8
const STORED: u16 = 0; // fixed: APPNOTE 4.4.5, method 0
const DEFLATE: u16 = 8; // fixed: APPNOTE 4.4.5, method 8
const VERSION_ZIP64: u16 = 45; // fixed: APPNOTE 4.4.3, 4.5: the record has zip64 fields
const EXTRA_ZIP64: u16 = 1; // fixed: APPNOTE 4.5.3, the zip64 extra field
const END64_SIG: u32 = 0x0606_4b50; // fixed: APPNOTE 4.3.14, the zip64 end record's signature
const LOCATOR_SIG: u32 = 0x0706_4b50; // fixed: APPNOTE 4.3.15, the zip64 locator's
const ZIP64: u64 = 0xffff_ffff; // fixed: a 32-bit field at its maximum means zip64
const MAX_SIZE: u64 = 0xffff_fffe; // fixed: the largest size or offset a zip without zip64 holds
const MAX_ENTRIES: usize = 65_534; // fixed: the end record's count is 16 bits, its maximum zip64
const BLOCK: usize = 64 * 1024; // fixed: a copy block that keeps the hashes ahead of the disk
const DEVICES: [&str; 4] = ["CON", "PRN", "AUX", "NUL"]; // fixed: names Windows keeps for devices

/// How an entry's data is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// As it is (method 0).
    Stored,
    /// Deflated (method 8, RFC 1951), inflated with `atlas-image`'s own inflate.
    Deflate,
}

/// The sizes a reader accepts, checked against what the central directory says before any data
/// is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZipLimits {
    /// The largest entry, in bytes.
    pub max_entry: u64,
    /// The largest deflated entry once inflated, in bytes; it is inflated in memory.
    pub max_inflated: u64,
    /// The largest sum of all entries, in bytes.
    pub max_total: u64,
}

impl Default for ZipLimits {
    fn default() -> Self {
        Self {
            max_entry: MAX_SIZE,
            max_inflated: 256 * 1024 * 1024, // fixed: far above a deflated text, below memory trouble
            max_total: 64 * 1024 * 1024 * 1024, // fixed: a whole release many times over
        }
    }
}

/// One file of a zip, as the central directory and its local header agree it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZipEntry {
    /// Its checked name.
    pub name: RelPath,
    /// How its data is kept.
    pub method: Method,
    /// Its size, in bytes.
    pub size: u64,
    /// Its CRC-32.
    pub crc32: u32,
    data_start: u64,
    compressed: u64,
}

/// The names of a zip, letter case aside, so none is used twice or as both a file and a folder.
#[derive(Default)]
pub(crate) struct Names {
    files: BTreeSet<String>,
    folders: BTreeSet<String>,
}

impl Names {
    /// Adds a file; the reason it cannot be added.
    pub(crate) fn file(&mut self, name: &RelPath) -> std::result::Result<(), &'static str> {
        let key = name.as_str().to_lowercase();
        if self.files.contains(&key) {
            return Err("another entry has the same name, letter case aside");
        }
        if self.folders.contains(&key) {
            return Err("it names a file where another entry has a folder");
        }
        let folders: Vec<String> = name.ancestors().map(str::to_lowercase).collect();
        if folders.iter().any(|folder| self.files.contains(folder)) {
            return Err("it names a folder where another entry has a file");
        }
        self.folders.extend(folders);
        self.files.insert(key);
        Ok(())
    }

    /// Adds a folder; the reason it cannot be added.
    fn folder(&mut self, name: &RelPath) -> std::result::Result<(), &'static str> {
        let key = name.as_str().to_lowercase();
        let mut folders: Vec<String> = name.ancestors().map(str::to_lowercase).collect();
        folders.push(key);
        if folders.iter().any(|folder| self.files.contains(folder)) {
            return Err("it names a folder where another entry has a file");
        }
        self.folders.extend(folders);
        Ok(())
    }
}

/// Whether a part of `name` is a name Windows keeps for a device (`CON`, `NUL.txt`, `com1`).
pub(crate) fn is_device(name: &RelPath) -> bool {
    name.as_str().split('/').any(|part| {
        let stem = part.split('.').next().unwrap_or(part).to_ascii_uppercase();
        let numbered = stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9');
        numbered || DEVICES.contains(&stem.as_str())
    })
}

fn refused(file: &str, name: &str, reason: impl std::fmt::Display) -> AtlasError {
    err!(
        ENTRY_REFUSED,
        name = name.escape_debug(),
        file = file,
        reason = reason
    )
}

fn bad_zip(file: &str, reason: impl std::fmt::Display) -> AtlasError {
    err!(BAD_ZIP, file = file, reason = reason)
}

fn too_large(file: &str, name: &str, limit: u64) -> AtlasError {
    err!(ENTRY_TOO_LARGE, name = name, file = file, limit = limit)
}

/// A read error: a zip that ends early is damaged, anything else is the machine's.
fn read_error(file: &str, error: &std::io::Error) -> AtlasError {
    if error.kind() == ErrorKind::UnexpectedEof {
        bad_zip(file, "it ends before what it describes")
    } else {
        err!(INSTALL_IO, action = "read", path = file, detail = error)
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Reads `length` bytes at `at`; the caller has checked they lie inside the file.
fn read_at<R: Read + Seek>(input: &mut R, file: &str, at: u64, length: usize) -> Result<Vec<u8>> {
    let mut bytes = vec![0; length];
    input
        .seek(SeekFrom::Start(at))
        .and_then(|_| input.read_exact(&mut bytes))
        .map_err(|error| read_error(file, &error))?;
    Ok(bytes)
}

/// The entry's name: ASCII, or UTF-8 when the entry says so, a checked relative path and no
/// device; whether it is a folder (ends with `/`).
fn entry_name(file: &str, raw: &[u8], flags: u16) -> Result<(RelPath, bool)> {
    let shown = String::from_utf8_lossy(raw);
    if !raw.is_ascii() && flags & FLAG_UTF8 == 0 {
        return Err(refused(
            file,
            &shown,
            "its name is not ASCII and is not marked UTF-8",
        ));
    }
    let Ok(text) = std::str::from_utf8(raw) else {
        return Err(refused(file, &shown, "its name is not valid UTF-8"));
    };
    let (path, folder) = match text.strip_suffix('/') {
        Some(path) => (path, true),
        None => (text, false),
    };
    let name = RelPath::parse(file, path)?;
    if is_device(&name) {
        return Err(refused(
            file,
            text,
            "a part of its name is a device name of Windows",
        ));
    }
    Ok((name, folder))
}

/// Where the central directory is: its record count, start and length.
fn end_record<R: Read + Seek>(input: &mut R, file: &str, length: u64) -> Result<(usize, u64, u64)> {
    let tail_len = length.min((END_LEN + MAX_COMMENT) as u64);
    let tail = read_at(input, file, length - tail_len, tail_len as usize)?;
    let found = (0..=tail.len().saturating_sub(END_LEN))
        .rev()
        .filter(|&at| tail.len() >= at + END_LEN)
        .find(|&at| {
            u32_at(&tail, at) == END_SIG
                && usize::from(u16_at(&tail, at + 20)) == tail.len() - at - END_LEN
        });
    let Some(at) = found else {
        return Err(bad_zip(file, "it has no end of central directory record"));
    };
    let end = &tail[at..at + END_LEN];
    let (on_disk, total) = (u16_at(end, 8), u16_at(end, 10));
    let (size, start) = (u64::from(u32_at(end, 12)), u64::from(u32_at(end, 16)));
    if on_disk == u16::MAX || total == u16::MAX || size == ZIP64 || start == ZIP64 {
        return Err(bad_zip(file, "it is a zip64 archive, which is not read"));
    }
    if u16_at(end, 4) != 0 || u16_at(end, 6) != 0 || on_disk != total {
        return Err(bad_zip(file, "it spans several disks"));
    }
    let end_at = length - tail_len + at as u64;
    if start + size > end_at {
        return Err(bad_zip(file, "its central directory lies outside it"));
    }
    Ok((usize::from(total), start, size))
}

/// What [`ZipReader::open`] carries from one central record to the next.
struct Opening<'a, R> {
    input: &'a mut R,
    file: &'a str,
    /// Where the central directory starts: every entry's data ends before it.
    start: u64,
    limits: ZipLimits,
    names: Names,
    total: u64,
}

impl<R: Read + Seek> Opening<'_, R> {
    /// Checks one central record (`record`, its name `raw`) and its local header: the entry and
    /// the bytes it spans, or nothing for a folder.
    fn entry(&mut self, record: &[u8], raw: &[u8]) -> Result<Option<(ZipEntry, (u64, u64))>> {
        let file = self.file;
        if u32_at(record, 0) != CENTRAL_SIG {
            return Err(bad_zip(
                file,
                "a central directory record has a wrong signature",
            ));
        }
        let (flags, code) = (u16_at(record, 8), u16_at(record, 10));
        let crc32 = u32_at(record, 16);
        let compressed = u64::from(u32_at(record, 20));
        let size = u64::from(u32_at(record, 24));
        let offset = u64::from(u32_at(record, 42));
        let shown = String::from_utf8_lossy(raw);
        if flags & FLAG_ENCRYPTED != 0 {
            return Err(refused(file, &shown, "it is encrypted"));
        }
        let method = match code {
            STORED => Method::Stored,
            DEFLATE => Method::Deflate,
            other => {
                let reason = format!("its method {other} is neither stored nor deflate");
                return Err(refused(file, &shown, reason));
            }
        };
        let (name, folder) = entry_name(file, raw, flags)?;
        if folder {
            if size != 0 || compressed != 0 {
                return Err(bad_zip(
                    file,
                    format!("the folder entry `{shown}` holds data"),
                ));
            }
            self.names
                .folder(&name)
                .map_err(|reason| refused(file, &shown, reason))?;
            return Ok(None);
        }
        self.check_sizes(&shown, method, compressed, size)?;
        self.names
            .file(&name)
            .map_err(|reason| refused(file, &shown, reason))?;
        let disagrees = || {
            let reason =
                format!("the local header of `{shown}` disagrees with the central directory");
            bad_zip(file, reason)
        };
        let local = read_at(self.input, file, offset, LOCAL_LEN)?;
        let data_start = offset
            + (LOCAL_LEN + usize::from(u16_at(&local, 26))) as u64
            + u64::from(u16_at(&local, 28));
        let sizes_agree = flags & FLAG_DESCRIPTOR != 0
            || (u32_at(&local, 14) == crc32
                && u64::from(u32_at(&local, 18)) == compressed
                && u64::from(u32_at(&local, 22)) == size);
        let agrees = u32_at(&local, 0) == LOCAL_SIG
            && u16_at(&local, 8) == code
            && usize::from(u16_at(&local, 26)) == raw.len()
            && sizes_agree
            && data_start + compressed <= self.start
            && read_at(self.input, file, offset + LOCAL_LEN as u64, raw.len())? == raw;
        if !agrees {
            return Err(disagrees());
        }
        let entry = ZipEntry {
            name,
            method,
            size,
            crc32,
            data_start,
            compressed,
        };
        Ok(Some((entry, (offset, data_start + compressed))))
    }

    /// The sizes of one file against each other and the limits.
    fn check_sizes(
        &mut self,
        shown: &str,
        method: Method,
        compressed: u64,
        size: u64,
    ) -> Result<()> {
        let (file, limits) = (self.file, self.limits);
        if method == Method::Stored && compressed != size {
            let reason = format!("the two sizes of the stored entry `{shown}` differ");
            return Err(bad_zip(file, reason));
        }
        if size > limits.max_entry {
            return Err(too_large(file, shown, limits.max_entry));
        }
        if method == Method::Deflate
            && (size > limits.max_inflated || compressed > limits.max_inflated)
        {
            return Err(too_large(file, shown, limits.max_inflated));
        }
        self.total += size;
        if self.total > limits.max_total {
            return Err(too_large(file, shown, limits.max_total));
        }
        Ok(())
    }
}

/// Reads a zip from any seekable input (a file, or memory in tests).
pub struct ZipReader<R> {
    input: R,
    file: String,
    entries: Vec<ZipEntry>,
}

impl<R: Read + Seek> ZipReader<R> {
    /// Reads and checks the central directory and every local header of `input`; `file` names
    /// the zip in errors.
    ///
    /// # Errors
    /// `ATL-INSTALL-0008` for a damaged or unsupported zip (sizes that disagree, data outside the
    /// zip or shared by two entries, zip64, several disks), `0002` for a name that leaves the
    /// folder, `0009` for a name used twice, a device name, encryption or another method,
    /// `0011` for an entry over `limits`, `0007` when the input cannot be read.
    pub fn open(file: &str, mut input: R, limits: ZipLimits) -> Result<Self> {
        let length = input
            .seek(SeekFrom::End(0))
            .map_err(|error| read_error(file, &error))?;
        let (count, start, size) = end_record(&mut input, file, length)?;
        let central = read_at(&mut input, file, start, size as usize)?;
        let mut opening = Opening {
            input: &mut input,
            file,
            start,
            limits,
            names: Names::default(),
            total: 0,
        };
        let mut entries = Vec::new();
        let mut ranges = Vec::new();
        let mut at = 0;
        for _ in 0..count {
            let cut = || bad_zip(file, "its central directory is cut short");
            let record = central.get(at..at + CENTRAL_LEN).ok_or_else(cut)?;
            let name_len = usize::from(u16_at(record, 28));
            let raw = central
                .get(at + CENTRAL_LEN..at + CENTRAL_LEN + name_len)
                .ok_or_else(cut)?;
            at += CENTRAL_LEN
                + name_len
                + usize::from(u16_at(record, 30))
                + usize::from(u16_at(record, 32));
            if let Some((entry, range)) = opening.entry(record, raw)? {
                entries.push(entry);
                ranges.push(range);
            }
        }
        if at != central.len() {
            return Err(bad_zip(
                file,
                "its central directory holds more than its count says",
            ));
        }
        ranges.sort_unstable();
        if ranges.windows(2).any(|pair| pair[0].1 > pair[1].0) {
            return Err(bad_zip(file, "two entries share bytes"));
        }
        Ok(Self {
            input,
            file: file.to_owned(),
            entries,
        })
    }

    /// The zip's name in errors.
    pub(crate) fn file(&self) -> &str {
        &self.file
    }

    /// The files, in the order of the central directory (folder entries are left out).
    #[must_use]
    pub fn entries(&self) -> &[ZipEntry] {
        &self.entries
    }

    /// The index of the file named exactly `name`.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.name.as_str() == name)
    }

    /// Writes entry `index` into `out` and returns its path, size and SHA-256. On an error `out`
    /// may hold part of a stored entry; a deflated one is checked before anything is written.
    ///
    /// # Errors
    /// `ATL-INSTALL-0010`, naming the entry, when its data is damaged, does not give its size or
    /// its CRC-32 differs; `0008` for an index past the entries or a zip cut short; `0007`
    /// when `out` cannot be written.
    pub fn extract(&mut self, index: usize, out: &mut impl Write) -> Result<FileEntry> {
        let file = self.file.as_str();
        let Some(entry) = self.entries.get(index) else {
            return Err(bad_zip(file, format!("it has no entry {index}")));
        };
        let changed = |reason: String| {
            err!(
                FILE_CHANGED,
                name = entry.name.as_str(),
                file = file,
                reason = reason
            )
        };
        let written = |error: std::io::Error| {
            let path = format!("`{}` of {file}", entry.name.as_str());
            err!(INSTALL_IO, action = "write", path = path, detail = error)
        };
        let mut sha = Sha256::new();
        let mut crc = Crc32::new();
        match entry.method {
            Method::Stored => {
                self.input
                    .seek(SeekFrom::Start(entry.data_start))
                    .map_err(|error| read_error(file, &error))?;
                let mut buffer = vec![0; BLOCK.min(entry.size as usize)];
                let mut left = entry.size;
                while left > 0 {
                    let take = BLOCK.min(left as usize);
                    let block = &mut buffer[..take];
                    self.input
                        .read_exact(block)
                        .map_err(|error| read_error(file, &error))?;
                    sha.update(block);
                    crc.update(block);
                    out.write_all(block).map_err(written)?;
                    left -= take as u64;
                }
            }
            Method::Deflate => {
                let data = read_at(
                    &mut self.input,
                    file,
                    entry.data_start,
                    entry.compressed as usize,
                )?;
                let bytes = inflate(&data, entry.size as usize)
                    .map_err(|error| changed(format!("its deflate data is damaged ({error})")))?;
                if bytes.len() as u64 != entry.size {
                    return Err(changed(format!(
                        "it inflates to {} bytes, not the {} its header says",
                        bytes.len(),
                        entry.size
                    )));
                }
                sha.update(&bytes);
                crc.update(&bytes);
                out.write_all(&bytes).map_err(written)?;
            }
        }
        if crc.finish() != entry.crc32 {
            return Err(changed(
                "its CRC-32 is not the one its header records".to_owned(),
            ));
        }
        Ok(FileEntry {
            path: entry.name.clone(),
            size: entry.size,
            sha256: sha.finish(),
        })
    }
}

/// What the two headers of an entry say of it.
struct Record {
    method: u16,
    crc: u32,
    compressed: u64,
    size: u64,
    /// Where its local header starts.
    offset: u64,
}

/// `value` in a 32-bit field, or the mark that the zip64 extra field has it.
fn field32(value: u64) -> [u8; 4] {
    (value.min(ZIP64) as u32).to_le_bytes()
}

/// The local header of the entry named `text`, or with `CENTRAL_SIG` its central record. What
/// does not fit 32 bits is in a zip64 extra field (APPNOTE 4.5.3); a local header has both sizes
/// there when the file itself does not fit.
fn header(signature: u32, text: &str, record: &Record) -> Vec<u8> {
    let central = signature == CENTRAL_SIG;
    let wide: Vec<u64> = if central {
        let fields = [record.size, record.compressed, record.offset];
        fields.into_iter().filter(|&v| v > MAX_SIZE).collect()
    } else if record.size > MAX_SIZE {
        vec![record.size, record.compressed]
    } else {
        Vec::new()
    };
    let (version, extra) = if wide.is_empty() {
        (VERSION, 0)
    } else {
        (VERSION_ZIP64, 4 + 8 * wide.len() as u16)
    };
    let compressed = if !central && extra > 0 {
        ZIP64
    } else {
        record.compressed
    };
    let flags = if text.is_ascii() { 0 } else { FLAG_UTF8 };
    let mut out = Vec::with_capacity(CENTRAL_LEN + text.len() + usize::from(extra));
    out.extend_from_slice(&signature.to_le_bytes());
    if central {
        out.extend_from_slice(&version.to_le_bytes());
    }
    for field in [version, flags, record.method, 0, DOS_DATE] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(&record.crc.to_le_bytes());
    out.extend_from_slice(&field32(compressed));
    out.extend_from_slice(&field32(record.size));
    out.extend_from_slice(&(text.len() as u16).to_le_bytes());
    out.extend_from_slice(&extra.to_le_bytes());
    if central {
        // No comment, the first disk, no attributes.
        out.extend_from_slice(&[0; 10]);
        out.extend_from_slice(&field32(record.offset));
    }
    out.extend_from_slice(text.as_bytes());
    if extra > 0 {
        out.extend_from_slice(&EXTRA_ZIP64.to_le_bytes());
        out.extend_from_slice(&(extra - 4).to_le_bytes());
        for value in wide {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out
}

/// Writes a zip into any seekable output (a file, or memory in tests): each
/// local header is written first and its CRC-32 and sizes filled in once the data is through, so
/// a file is read once.
pub struct ZipWriter<W> {
    out: W,
    file: String,
    central: Vec<u8>,
    count: usize,
    names: Names,
    /// The zip may pass what 32-bit places and a 16-bit count say.
    zip64: bool,
}

impl<W: Write + Seek> ZipWriter<W> {
    /// A writer into `out`, which starts empty; `file` names the zip in errors.
    pub fn new(file: &str, out: W) -> Self {
        Self {
            out,
            file: file.to_owned(),
            central: Vec::new(),
            count: 0,
            names: Names::default(),
            zip64: false,
        }
    }

    fn write_error(&self, error: &std::io::Error) -> AtlasError {
        err!(
            INSTALL_IO,
            action = "write",
            path = self.file,
            detail = error
        )
    }

    /// Takes `name` for an entry.
    fn admit(&mut self, name: &RelPath) -> Result<()> {
        let refused = |reason| refused(&self.file, name.as_str(), reason);
        if is_device(name) {
            return Err(refused("a part of its name is a device name of Windows"));
        }
        self.names.file(name).map_err(refused)
    }

    /// Writes the local header of an entry whose data ends at `end`, and keeps its central record.
    fn record(&mut self, text: &str, record: &Record, end: u64) -> Result<()> {
        self.out
            .seek(SeekFrom::Start(record.offset))
            .and_then(|_| self.out.write_all(&header(LOCAL_SIG, text, record)))
            .and_then(|()| self.out.seek(SeekFrom::Start(end)))
            .map_err(|error| self.write_error(&error))?;
        self.central
            .extend_from_slice(&header(CENTRAL_SIG, text, record));
        self.count += 1;
        Ok(())
    }

    /// Adds the file `name` with the bytes of `data`, stored, and returns its path, size and
    /// SHA-256. After an error other than a refused name, the zip is not usable.
    ///
    /// # Errors
    /// `ATL-INSTALL-0009` for a name already used (letter case aside), used as a folder, or a
    /// device name, or a 65 535th entry; `0011` for a file of 4 GiB or more or a zip that would
    /// pass 4 GiB; `0007` when `data` cannot be read or the zip cannot be written.
    pub fn add(&mut self, name: &RelPath, data: &mut impl Read) -> Result<FileEntry> {
        let file = self.file.clone();
        let text = name.as_str();
        if self.count == MAX_ENTRIES {
            return Err(refused(
                &file,
                text,
                "the zip holds the most entries it can without zip64",
            ));
        }
        self.admit(name)?;
        let offset = self
            .out
            .stream_position()
            .map_err(|error| self.write_error(&error))?;
        let data_start = offset + (LOCAL_LEN + text.len()) as u64;
        if data_start > MAX_SIZE {
            return Err(too_large(&file, text, MAX_SIZE));
        }
        let mut record = Record {
            method: STORED,
            crc: 0,
            compressed: 0,
            size: 0,
            offset,
        };
        self.out
            .write_all(&header(LOCAL_SIG, text, &record))
            .map_err(|error| self.write_error(&error))?;
        let (mut sha, mut crc, mut size) = (Sha256::new(), Crc32::new(), 0u64);
        let mut buffer = vec![0; BLOCK];
        loop {
            let read = match data.read(&mut buffer) {
                Ok(read) => read,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(err!(
                        INSTALL_IO,
                        action = "read",
                        path = text,
                        detail = error
                    ))
                }
            };
            if read == 0 {
                break;
            }
            size += read as u64;
            if data_start + size > MAX_SIZE {
                return Err(too_large(&file, text, MAX_SIZE));
            }
            let block = &buffer[..read];
            sha.update(block);
            crc.update(block);
            self.out
                .write_all(block)
                .map_err(|error| self.write_error(&error))?;
        }
        (record.crc, record.compressed, record.size) = (crc.finish(), size, size);
        self.record(text, &record, data_start + size)?;
        Ok(FileEntry {
            path: name.clone(),
            size,
            sha256: sha.finish(),
        })
    }

    /// Writes the central directory and the end record, and gives the output back.
    ///
    /// # Errors
    /// `ATL-INSTALL-0011` when the zip would pass 4 GiB; `0007` when it cannot be written.
    pub fn finish(mut self) -> Result<W> {
        let start = self
            .out
            .stream_position()
            .map_err(|error| self.write_error(&error))?;
        let size = self.central.len() as u64;
        let wide = start + size > MAX_SIZE || self.count > MAX_ENTRIES;
        if wide && !self.zip64 {
            return Err(too_large(&self.file, "the central directory", MAX_SIZE));
        }
        let mut end = Vec::with_capacity(END_LEN);
        if wide {
            let count = self.count as u64;
            end.extend_from_slice(&END64_SIG.to_le_bytes());
            // The bytes after this field.
            end.extend_from_slice(&44_u64.to_le_bytes());
            end.extend_from_slice(&VERSION_ZIP64.to_le_bytes());
            end.extend_from_slice(&VERSION_ZIP64.to_le_bytes());
            end.extend_from_slice(&[0; 8]);
            for field in [count, count, size, start] {
                end.extend_from_slice(&field.to_le_bytes());
            }
            end.extend_from_slice(&LOCATOR_SIG.to_le_bytes());
            end.extend_from_slice(&[0; 4]);
            end.extend_from_slice(&(start + size).to_le_bytes());
            end.extend_from_slice(&1_u32.to_le_bytes());
        }
        let count = self.count.min(usize::from(u16::MAX)) as u16;
        end.extend_from_slice(&END_SIG.to_le_bytes());
        end.extend_from_slice(&[0; 4]);
        end.extend_from_slice(&count.to_le_bytes());
        end.extend_from_slice(&count.to_le_bytes());
        end.extend_from_slice(&field32(size));
        end.extend_from_slice(&field32(start));
        end.extend_from_slice(&0u16.to_le_bytes());
        self.out
            .write_all(&self.central)
            .and_then(|()| self.out.write_all(&end))
            .and_then(|()| self.out.flush())
            .map_err(|error| self.write_error(&error))?;
        Ok(self.out)
    }
}
