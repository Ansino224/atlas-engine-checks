//! The log of a run as a file: plain text, bounded, and never a reason for the run to stop. The
//! file starts with a header; when it holds half of its limit it becomes `<stem>.1.log` (the one
//! before it is gone) and a new `<stem>.log` starts with the same header, so the newest lines are
//! always there and the two files together stay under the limit.

use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

/// The end of a log file's name.
const EXTENSION: &str = ".log"; // fixed: the file type of a text log
/// The end of the stem of the older half of a log.
const OLDER: &str = ".1"; // fixed: the name a rotated log has by convention
/// The most bytes of one line; the rest of it is dropped.
const LINE_BYTES: usize = 4096; // fixed: a long message fits, and no line fills the file

/// A log file being written.
#[derive(Debug)]
pub struct LogFile {
    path: PathBuf,
    older: PathBuf,
    header: String,
    half: u64,
    written: u64,
    /// None when the older half could not be put aside: the rest is dropped.
    file: Option<File>,
}

/// `text` on one line, cut at [`LINE_BYTES`], with its line end.
fn one_line(text: &str) -> String {
    let mut line = text.replace(['\r', '\n'], " ");
    line.truncate(line.floor_char_boundary(LINE_BYTES));
    line.push('\n');
    line
}

impl LogFile {
    /// Opens `<folder>/<stem>.log` (the folder is made, an existing file is written on) with the
    /// line `header` first; `limit` bounds the bytes of the file and of its older half together
    /// (two lines, when it is smaller than that).
    ///
    /// # Errors
    /// The folder or the file cannot be made or written.
    pub fn create(folder: &Path, stem: &str, header: &str, limit: u64) -> io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let path = folder.join(format!("{stem}{EXTENSION}"));
        let file = OpenOptions::new().append(true).create(true).open(&path)?;
        let mut log = Self {
            older: folder.join(format!("{stem}{OLDER}{EXTENSION}")),
            header: one_line(header),
            half: limit / 2,
            written: file.metadata()?.len(),
            file: Some(file),
            path,
        };
        log.put_header()?;
        Ok(log)
    }

    /// The file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Adds a line. One that cannot be written is dropped: a log never stops its run.
    pub fn line(&mut self, text: &str) {
        let line = one_line(text);
        let _ = self.put(&line);
    }

    /// Removes the file, its older half, and the folder when it is left empty.
    pub(crate) fn remove(self) {
        // Closed before it is removed.
        drop(self.file);
        for path in [&self.path, &self.older] {
            let _ = std::fs::remove_file(path);
        }
        if let Some(folder) = self.path.parent() {
            // Only an empty folder goes.
            let _ = std::fs::remove_dir(folder);
        }
    }

    fn put(&mut self, line: &str) -> io::Result<()> {
        if self.file.is_some() && self.written + line.len() as u64 > self.half {
            // Closed before it is renamed.
            self.file = None;
            std::fs::rename(&self.path, &self.older)?;
            self.file = Some(File::create(&self.path)?);
            self.written = 0;
            self.put_header()?;
        }
        self.append(line)
    }

    fn put_header(&mut self) -> io::Result<()> {
        let header = self.header.clone();
        self.append(&header)
    }

    fn append(&mut self, line: &str) -> io::Result<()> {
        if let Some(file) = self.file.as_mut() {
            file.write_all(line.as_bytes())?;
            self.written += line.len() as u64;
        }
        Ok(())
    }

    /// Removes the logs of `folder` beyond the `keep` whose stems sort last (stems that start
    /// with the time sort by time), with their older halves. Only a file whose stem `own` accepts
    /// is ever removed; a file that cannot be removed stays.
    ///
    /// # Errors
    /// The folder cannot be listed.
    pub fn keep_last(folder: &Path, keep: usize, own: &dyn Fn(&str) -> bool) -> io::Result<()> {
        let mut stems = std::collections::BTreeSet::new();
        for entry in std::fs::read_dir(folder)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            let Some(stem) = name.strip_suffix(EXTENSION) else {
                continue;
            };
            let stem = stem.strip_suffix(OLDER).unwrap_or(stem);
            if own(stem) {
                stems.insert(stem.to_owned());
            }
        }
        let extra = stems.len().saturating_sub(keep);
        for stem in stems.into_iter().take(extra) {
            for older in ["", OLDER] {
                let _ = std::fs::remove_file(folder.join(format!("{stem}{older}{EXTENSION}")));
            }
        }
        Ok(())
    }
}
