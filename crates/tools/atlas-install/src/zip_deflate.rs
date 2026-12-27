//! Deflated entries of a zip: the half of [`ZipWriter`] for a file sent to people (L-runner-07).

use std::io::{Read, Seek, SeekFrom, Write};
use std::ops::Range;

use atlas_core::{err, AtlasError, Result};
use atlas_image::deflate::{deflate_chunk, CHUNK, WINDOW};
use atlas_image::inflate::Crc32;
use atlas_jobs::JobSystem;

use super::{header, Method, Record, ZipWriter, BLOCK, DEFLATE, LOCAL_SIG, STORED};
use crate::errors::INSTALL_IO;
use crate::manifest::RelPath;

/// Pieces of a file in memory at once, per thread: enough that one slow piece holds nobody up.
const PIECES: usize = 4; // fixed: memory only, the bytes do not depend on it

/// How a file went into a zip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packed {
    /// Deflated, or stored when that is not smaller.
    pub method: Method,
    /// The bytes of the file.
    pub size: u64,
    /// The bytes it takes in the zip.
    pub packed: u64,
}

impl<W: Write + Seek> ZipWriter<W> {
    /// Adds the file `name` with the bytes of `source`, compressed on the threads of `jobs`, or
    /// stored when that is not smaller; the bytes written are the same with any number of
    /// threads. The zip may then hold files, places and counts that need zip64, which
    /// [`crate::ZipReader`] does not read. After an error other than a refused name, the zip is
    /// not usable.
    ///
    /// # Errors
    /// `ATL-INSTALL-0009` for a name already used (letter case aside), used as a folder, or a
    /// device name; `0007` when `source` cannot be read or gets shorter meanwhile, or the zip
    /// cannot be written.
    pub fn add_deflated(
        &mut self,
        name: &RelPath,
        source: &mut (impl Read + Seek),
        jobs: &JobSystem,
    ) -> Result<Packed> {
        self.zip64 = true;
        self.admit(name)?;
        let text = name.as_str();
        let unread = |error| err!(INSTALL_IO, action = "read", path = text, detail = error);
        let size = source.seek(SeekFrom::End(0)).map_err(unread)?;
        source.rewind().map_err(unread)?;
        let offset = self
            .out
            .stream_position()
            .map_err(|error| self.write_error(&error))?;
        let mut record = Record {
            method: DEFLATE,
            crc: 0,
            compressed: 0,
            size,
            offset,
        };
        let head = header(LOCAL_SIG, text, &record);
        let start = offset + head.len() as u64;
        self.write(&head)?;
        self.deflate(&mut record, source, jobs, &unread)?;
        if record.compressed >= size {
            (record.method, record.compressed) = (STORED, size);
            source.rewind().map_err(unread)?;
            self.out
                .seek(SeekFrom::Start(start))
                .map_err(|error| self.write_error(&error))?;
            self.store(&mut record, source, &unread)?;
        }
        self.record(text, &record, start + record.compressed)?;
        Ok(Packed {
            method: if record.method == DEFLATE {
                Method::Deflate
            } else {
                Method::Stored
            },
            size,
            packed: record.compressed,
        })
    }

    fn write(&mut self, bytes: &[u8]) -> Result<()> {
        let written = self.out.write_all(bytes);
        written.map_err(|error| self.write_error(&error))
    }

    /// Writes `source` compressed and gives `record` its sum and compressed size. Never more bytes
    /// than `source` has are written, so a file that does not shrink can be stored over them.
    fn deflate(
        &mut self,
        record: &mut Record,
        source: &mut impl Read,
        jobs: &JobSystem,
        unread: &impl Fn(std::io::Error) -> AtlasError,
    ) -> Result<()> {
        let mut crc = Crc32::new();
        let (mut read, mut written) = (0, 0);
        // The end of what was compressed before, then what is next.
        let mut window: Vec<u8> = Vec::new();
        let mut held: Vec<u8> = Vec::new();
        while read < record.size {
            let before = window.len().min(WINDOW);
            window.drain(..window.len() - before);
            let batch = (jobs.threads() * PIECES * CHUNK) as u64;
            let take = batch.min(record.size - read);
            window.resize(before + take as usize, 0);
            source.read_exact(&mut window[before..]).map_err(unread)?;
            crc.update(&window[before..]);
            read += take;

            let pieces: Vec<Range<usize>> = (before..window.len())
                .step_by(CHUNK)
                .map(|from| from..window.len().min(from + CHUNK))
                .collect();
            let mut packed = vec![Vec::new(); pieces.len()];
            jobs.parallel_map_into(&pieces, &mut packed, 1, |_, piece| {
                let last = read == record.size && piece.end == window.len();
                deflate_chunk(&window[..piece.end], piece.start, last)
            });
            for piece in packed {
                record.compressed += piece.len() as u64;
                held.extend_from_slice(&piece);
            }
            let now = held.len().min((read - written) as usize);
            self.write(&held[..now])?;
            held.drain(..now);
            written += now as u64;
        }
        record.crc = crc.finish();
        Ok(())
    }

    /// Writes `source` as it is and gives `record` the sum of what was written.
    fn store(
        &mut self,
        record: &mut Record,
        source: &mut impl Read,
        unread: &impl Fn(std::io::Error) -> AtlasError,
    ) -> Result<()> {
        let mut crc = Crc32::new();
        let mut left = record.size;
        let mut buffer = vec![0; left.min(BLOCK as u64) as usize];
        while left > 0 {
            let block = &mut buffer[..left.min(BLOCK as u64) as usize];
            source.read_exact(block).map_err(unread)?;
            crc.update(block);
            self.write(block)?;
            left -= block.len() as u64;
        }
        record.crc = crc.finish();
        Ok(())
    }
}

#[cfg(test)]
#[path = "zip_deflate_tests.rs"]
mod tests;
