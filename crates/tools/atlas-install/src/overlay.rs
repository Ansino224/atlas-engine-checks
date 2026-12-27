//! The one-file setup's layout (section 9 of the beta installer design): the stamped setup
//! executable, then the payload zip unchanged, then a trailer of [`TRAILER_LEN`] bytes at the
//! very end: the payload's length (u64, little-endian), its SHA-256, the layout's version (u32,
//! little-endian) and the magic `ATLSETUP`. A reader finds the payload from the end of the file
//! without parsing the executable. The release step (INS-6) writes it; the setup window (INS-7)
//! reads it. Authenticode signing (IU-5) will append its certificate after the trailer, which a
//! reader must then skip.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use atlas_core::{err, Result};
use atlas_history::Sha256;

use crate::errors::FILE_CHANGED;
use crate::install_source::copy_hashed;
use crate::progress::{Counted, Meter};
use crate::sentinel::io_error;

/// The trailer's last eight bytes.
pub const SETUP_MAGIC: [u8; 8] = *b"ATLSETUP"; // fixed: the setup layout, section 9
/// The layout's version (`docs/reference/formats.toml`, `setup`).
pub const SETUP_VERSION: u32 = 1; // fixed: format version, raised with a fixture and a reader of the old one
/// The trailer's length.
pub const TRAILER_LEN: usize = 52; // fixed: length 8, SHA-256 32, version 4, magic 8
const COPY_BUFFER: usize = 64 * 1024; // fixed: one read of the payload copy, far below memory trouble

/// The end of a setup: what it says of the payload before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetupTrailer {
    /// The payload's length in bytes.
    pub length: u64,
    /// The payload's SHA-256.
    pub sha256: [u8; 32],
}

impl SetupTrailer {
    /// Its bytes, as they end a setup.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; TRAILER_LEN] {
        let mut out = [0u8; TRAILER_LEN];
        out[..8].copy_from_slice(&self.length.to_le_bytes());
        out[8..40].copy_from_slice(&self.sha256);
        out[40..44].copy_from_slice(&SETUP_VERSION.to_le_bytes());
        out[44..].copy_from_slice(&SETUP_MAGIC);
        out
    }

    /// The trailer at the end of `bytes`, or `None` when they do not end with one of this
    /// version. It checks neither the length against the file nor the hash.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let at = bytes.len().checked_sub(TRAILER_LEN)?;
        let tail = &bytes[at..];
        if tail[44..] != SETUP_MAGIC || tail[40..44] != SETUP_VERSION.to_le_bytes() {
            return None;
        }
        let mut length = [0u8; 8];
        length.copy_from_slice(&tail[..8]);
        let mut sha256 = [0u8; 32];
        sha256.copy_from_slice(&tail[8..40]);
        Some(Self {
            length: u64::from_le_bytes(length),
            sha256,
        })
    }
}

/// Writes a setup into `out`: all of `exe`, all of `payload` (hashed on the way), then the
/// trailer. `file` names the setup in errors. Returns the trailer written.
///
/// # Errors
/// `ATL-INSTALL-0007` when an input cannot be read or the setup cannot be written.
pub fn write_setup(
    exe: &mut impl Read,
    payload: &mut impl Read,
    out: &mut impl Write,
    file: &Path,
) -> Result<SetupTrailer> {
    let failed = |error: &std::io::Error| io_error("write", file, error);
    std::io::copy(exe, out).map_err(|error| failed(&error))?;
    let mut hasher = Sha256::new();
    let mut length = 0u64;
    let mut buffer = vec![0u8; COPY_BUFFER];
    loop {
        let read = match payload.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(failed(&error)),
        };
        hasher.update(&buffer[..read]);
        out.write_all(&buffer[..read])
            .map_err(|error| failed(&error))?;
        length += read as u64;
    }
    let trailer = SetupTrailer {
        length,
        sha256: hasher.finish(),
    };
    out.write_all(&trailer.to_bytes())
        .map_err(|error| failed(&error))?;
    Ok(trailer)
}

/// The payload at the end of a setup file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupPayload {
    path: PathBuf,
    start: u64,
    trailer: SetupTrailer,
}

impl SetupPayload {
    /// The payload of the setup at `path`, or `None` when the file does not end with a setup's
    /// trailer (a plain program, a zip). It reads the trailer only; [`SetupPayload::check`] reads
    /// the payload.
    ///
    /// # Errors
    /// `ATL-INSTALL-0010` when the trailer names more bytes than the file holds, `0007` when the
    /// file cannot be read.
    pub fn find(path: &Path) -> Result<Option<Self>> {
        let failed = |error: std::io::Error| io_error("read", path, &error);
        let mut file = File::open(path).map_err(failed)?;
        let length = file.metadata().map_err(failed)?.len();
        let Some(end) = length.checked_sub(TRAILER_LEN as u64) else {
            return Ok(None);
        };
        let mut tail = [0u8; TRAILER_LEN];
        file.seek(SeekFrom::Start(end)).map_err(failed)?;
        file.read_exact(&mut tail).map_err(failed)?;
        let Some(trailer) = SetupTrailer::parse(&tail) else {
            return Ok(None);
        };
        let Some(start) = end.checked_sub(trailer.length) else {
            return Err(damaged(path, "the file is shorter than its trailer says"));
        };
        Ok(Some(Self {
            path: path.to_path_buf(),
            start,
            trailer,
        }))
    }

    /// The payload's length in bytes.
    pub(crate) fn length(&self) -> u64 {
        self.trailer.length
    }

    /// The payload alone, as a file of its own.
    pub(crate) fn open(&self) -> Result<Section> {
        let file = File::open(&self.path).map_err(|e| io_error("read", &self.path, &e))?;
        Ok(Section {
            file,
            start: self.start,
            length: self.trailer.length,
            at: 0,
        })
    }

    /// Reads the whole payload and checks its SHA-256, counting its bytes in `meter`.
    ///
    /// # Errors
    /// `ATL-INSTALL-0010` when it is not the payload the trailer names, `0007` when it cannot be
    /// read.
    pub(crate) fn check(&self, meter: &mut Meter<'_>) -> Result<()> {
        let mut out = Counted::new(std::io::sink(), meter);
        let (_, sha256) = copy_hashed(&mut self.open()?, &mut out, &self.path)?;
        if sha256 == self.trailer.sha256 {
            return Ok(());
        }
        let reason = "its SHA-256 is not the one the setup's trailer records";
        Err(damaged(&self.path, reason))
    }
}

fn damaged(path: &Path, reason: &str) -> atlas_core::AtlasError {
    let file = path.file_name().unwrap_or(path.as_os_str());
    let file = file.to_string_lossy();
    err!(FILE_CHANGED, name = "payload", file = file, reason = reason)
}

/// A run of bytes of a file, read as a file of its own: places count from its start and nothing
/// after its end is read.
pub(crate) struct Section {
    file: File,
    start: u64,
    length: u64,
    at: u64,
}

impl Section {
    /// All of `file`.
    pub(crate) fn whole(file: File) -> std::io::Result<Self> {
        let length = file.metadata()?.len();
        Ok(Self {
            file,
            start: 0,
            length,
            at: 0,
        })
    }
}

impl Read for Section {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let left = self.length.saturating_sub(self.at);
        let most = usize::try_from(left).map_or(buffer.len(), |left| left.min(buffer.len()));
        if most == 0 {
            return Ok(0);
        }
        self.file.seek(SeekFrom::Start(self.start + self.at))?;
        let read = self.file.read(&mut buffer[..most])?;
        self.at += read as u64;
        Ok(read)
    }
}

impl Seek for Section {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.length.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = at.ok_or(std::io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}
