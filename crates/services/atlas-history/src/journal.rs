//! Edit journal: checksummed records that survive a cut.
//!
//! Each record is `[length: u32 LE][sum: 8 bytes][payload]`, with the sum equal to the first 8
//! bytes of the SHA-256 of the payload. When reading, the first incomplete or damaged record
//! ends the replay: everything before it is kept.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;

use atlas_core::Result;

use crate::sha256::sha256;
use crate::store::{atomic_write, io_error};

// fixed: size of the record header
const HEADER: usize = 12;
/// Largest payload accepted in a record (64 MiB): a larger declared size is corruption.
// tunable: history.max_record_bytes (planned)
const MAX_RECORD: usize = 64 << 20;

pub(crate) fn encode_record(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER + payload.len());
    out.extend_from_slice(
        &u32::try_from(payload.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    out.extend_from_slice(&sha256(payload)[..8]);
    out.extend_from_slice(payload);
    out
}

/// Result of reading a journal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replay {
    /// Payloads of the valid records, in order.
    pub records: Vec<Vec<u8>>,
    /// Bytes of the file taken up by those records.
    pub valid_len: u64,
    /// There were bytes after the last valid record (truncated or damaged tail).
    pub truncated: bool,
}

/// Edit journal open for appending records.
#[derive(Debug)]
pub struct Journal {
    file: File,
}

impl Journal {
    /// Opens the journal for appending at the end; creates it if it does not exist.
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the disk fails.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| io_error(path, &e))?;
        Ok(Self { file })
    }

    /// Creates (atomically replacing) a journal that starts with one record and opens it.
    pub(crate) fn create_with(path: &Path, first: &[u8]) -> Result<Self> {
        atomic_write(path, &encode_record(first))?;
        Self::open(path)
    }

    /// Appends a record (a single write).
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the disk fails.
    pub fn append(&mut self, payload: &[u8]) -> Result<()> {
        self.file
            .write_all(&encode_record(payload))
            .map_err(|e| io_error(Path::new("journal"), &e))
    }

    /// Flushes what has been written so far to disk.
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the disk fails.
    pub fn flush(&mut self) -> Result<()> {
        self.file
            .sync_data()
            .map_err(|e| io_error(Path::new("journal"), &e))
    }

    /// Reads the valid records of a journal (empty if it does not exist).
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the file exists and cannot be read.
    pub fn read_all(path: &Path) -> Result<Replay> {
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(io_error(path, &e)),
        };
        let mut records = Vec::new();
        let mut at = 0_usize;
        while bytes.len() - at >= HEADER {
            let declared =
                u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
            let Ok(len) = usize::try_from(declared) else {
                break;
            };
            if len > MAX_RECORD || len > bytes.len() - at - HEADER {
                break;
            }
            let payload = &bytes[at + HEADER..at + HEADER + len];
            if bytes[at + 4..at + HEADER] != sha256(payload)[..8] {
                break;
            }
            records.push(payload.to_vec());
            at += HEADER + len;
        }
        Ok(Replay {
            records,
            valid_len: at as u64,
            truncated: at != bytes.len(),
        })
    }

    /// Truncates the journal to `len` bytes (to remove a damaged tail before appending more).
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the disk fails.
    pub fn truncate_to(path: &Path, len: u64) -> Result<()> {
        let file = OpenOptions::new()
            .write(true)
            .open(path)
            .map_err(|e| io_error(path, &e))?;
        file.set_len(len).map_err(|e| io_error(path, &e))?;
        file.sync_all().map_err(|e| io_error(path, &e))
    }
}
