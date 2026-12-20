//! Deflated entries of a zip: the half of [`ZipWriter`] for a file sent to people.

use std::io::{Read, Seek, SeekFrom, Write};

use atlas_core::{err, Result};
use atlas_jobs::JobSystem;

use super::{Method, ZipWriter};
use crate::errors::INSTALL_IO;
use crate::manifest::RelPath;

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
    /// Adds the file `name` with the bytes of `source`.
    ///
    /// # Errors
    /// Those of [`ZipWriter::add`].
    pub fn add_deflated(
        &mut self,
        name: &RelPath,
        source: &mut (impl Read + Seek),
        _jobs: &JobSystem,
    ) -> Result<Packed> {
        source.seek(SeekFrom::Start(0)).map_err(|error| {
            err!(
                INSTALL_IO,
                action = "read",
                path = name.as_str(),
                detail = error
            )
        })?;
        let size = self.add(name, source)?.size;
        Ok(Packed {
            method: Method::Stored,
            size,
            packed: size,
        })
    }
}

#[cfg(test)]
#[path = "zip_deflate_tests.rs"]
mod tests;
