//! Where an install reads a release from (section 5 step 2): a payload zip, a one-file setup that
//! ends with one (INS-7) or a release folder, each with its `release.atl`. The release is read and its file list checked before anything is
//! written; staging then copies every file into a new folder under the install, checked against
//! its size and SHA-256 while it is written.

use std::fs::{self, File};
use std::io::{BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use atlas_core::{err, Result};

use crate::doc::bad;
use crate::errors::{ENTRY_REFUSED, FILE_CHANGED, RELEASE_DIFFERS};
use crate::flush::{flush, write_flushed};
use crate::manifest::{FileEntry, RelPath};
use crate::overlay::{Section, SetupPayload};
use crate::progress::{Counted, Meter};
use crate::release::{extract_counting, Release, RELEASE_FILE};
use crate::sentinel::io_error;
use crate::zip::{ZipLimits, ZipReader};

const BLOCK: usize = 64 * 1024; // fixed: a read size that keeps the hash ahead of the disk
const MAX_RELEASE_TEXT: u64 = 64 * 1024 * 1024; // fixed: the install documents' own read limit

/// A release to install: where it comes from, what its `release.atl` says and that text.
pub(crate) struct Opened {
    from: From,
    /// The setup the payload is the end of.
    setup: Option<SetupPayload>,
    /// What `release.atl` records.
    pub(crate) release: Release,
    /// The text of `release.atl`, written as it is into the installed release.
    pub(crate) text: String,
}

enum From {
    Zip(ZipReader<Section>),
    Folder(PathBuf),
}

/// The name of `path` for messages: its last part.
fn shown(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Copies `input` into `out`, returning its size and SHA-256.
pub(crate) fn copy_hashed(
    input: &mut impl Read,
    out: &mut impl Write,
    path: &Path,
) -> Result<(u64, [u8; 32])> {
    let mut hasher = atlas_history::Sha256::new();
    let mut buffer = vec![0u8; BLOCK];
    let mut size = 0u64;
    loop {
        let read = input
            .read(&mut buffer)
            .map_err(|error| io_error("read", path, &error))?;
        if read == 0 {
            return Ok((size, hasher.finish()));
        }
        hasher.update(&buffer[..read]);
        out.write_all(&buffer[..read])
            .map_err(|error| io_error("write", path, &error))?;
        size += read as u64;
    }
}

/// The size and SHA-256 of the file at `path`.
pub(crate) fn hash_file(path: &Path) -> Result<(u64, [u8; 32])> {
    let mut file = File::open(path).map_err(|error| io_error("read", path, &error))?;
    copy_hashed(&mut file, &mut std::io::sink(), path)
}

/// Copies the file `from` into the new file `to` and flushes it, counting its bytes in `meter`, and returns its
/// size and SHA-256.
pub(crate) fn copy_file(from: &Path, to: &Path, meter: &mut Meter<'_>) -> Result<(u64, [u8; 32])> {
    let mut input = File::open(from).map_err(|error| io_error("read", from, &error))?;
    let created = File::create_new(to).map_err(|error| io_error("create", to, &error))?;
    let mut out = BufWriter::new(created);
    let got = copy_hashed(&mut input, &mut Counted::new(&mut out, meter), from)?;
    out.flush().map_err(|error| io_error("write", to, &error))?;
    flush(out.get_ref(), to)?;
    Ok(got)
}

/// Every file under `folder`, relative with `/`; a link or another kind of entry is refused.
fn files_of(folder: &Path, source: &str) -> Result<Vec<String>> {
    let mut files = Vec::new();
    let mut stack = vec![(folder.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|error| io_error("read", &dir, &error))?;
        for entry in entries {
            let entry = entry.map_err(|error| io_error("read", &dir, &error))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let kind = entry
                .file_type()
                .map_err(|error| io_error("read", &entry.path(), &error))?;
            if kind.is_dir() {
                stack.push((entry.path(), rel));
            } else if kind.is_file() {
                files.push(rel);
            } else {
                let reason = "it is a link, not a file";
                return Err(err!(
                    ENTRY_REFUSED,
                    name = rel,
                    file = source,
                    reason = reason
                ));
            }
        }
    }
    Ok(files)
}

impl Opened {
    /// Reads the release at `path`: a payload zip, a one-file setup that ends with one, or a
    /// folder holding `release.atl`. A setup's payload is checked whole by [`Opened::check`].
    ///
    /// # Errors
    /// What [`SetupPayload::find`], [`ZipReader::open`] and [`Release::parse`] refuse; for a folder, `ATL-INSTALL-0009`
    /// for a file `release.atl` does not list and `0010` for a listed file missing or of another
    /// size; `0007` when it cannot be read.
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let source = shown(path);
        let meta = fs::metadata(path).map_err(|error| io_error("read", path, &error))?;
        if meta.is_dir() {
            let file = path.join(RELEASE_FILE);
            let text = read_text(
                &mut File::open(&file).map_err(|e| io_error("read", &file, &e))?,
                &file,
            )?;
            let release = Release::parse(RELEASE_FILE, &text)?;
            let present = files_of(path, &source)?;
            for name in &present {
                let listed = release
                    .files
                    .iter()
                    .any(|entry| entry.path.as_str() == name);
                if name != RELEASE_FILE && !listed {
                    let reason = "release.atl does not list it";
                    return Err(err!(
                        ENTRY_REFUSED,
                        name = name,
                        file = source,
                        reason = reason
                    ));
                }
            }
            for entry in &release.files {
                let full = entry.path.on(path);
                let size = match fs::metadata(&full) {
                    Ok(meta) => meta.len(),
                    Err(error) if error.kind() == ErrorKind::NotFound => {
                        return Err(changed(entry, &source, "the folder has no file for it"));
                    }
                    Err(error) => return Err(io_error("read", &full, &error)),
                };
                if size != entry.size {
                    let reason = format!("it is {size} bytes, release.atl records {}", entry.size);
                    return Err(changed(entry, &source, &reason));
                }
            }
            return Ok(Self {
                from: From::Folder(path.to_path_buf()),
                setup: None,
                release,
                text,
            });
        }
        let setup = SetupPayload::find(path)?;
        let payload = match &setup {
            Some(setup) => setup.open()?,
            None => File::open(path)
                .and_then(Section::whole)
                .map_err(|error| io_error("read", path, &error))?,
        };
        let mut zip = ZipReader::open(&source, payload, ZipLimits::default())?;
        let Some(index) = zip.find(RELEASE_FILE) else {
            return Err(bad(RELEASE_FILE, "the payload holds none"));
        };
        let mut bytes = Vec::new();
        if zip.entries()[index].size > MAX_RELEASE_TEXT {
            return Err(bad(
                RELEASE_FILE,
                "it is larger than an install document may be",
            ));
        }
        zip.extract(index, &mut bytes)?;
        let text = read_text(&mut bytes.as_slice(), path)?;
        let release = Release::parse(RELEASE_FILE, &text)?;
        Ok(Self {
            from: From::Zip(zip),
            setup,
            release,
            text,
        })
    }

    /// The bytes an install from here goes through: a setup's payload once to check it, and every
    /// file of the release.
    pub(crate) fn bytes(&self) -> u64 {
        let files: u64 = self.release.files.iter().map(|file| file.size).sum();
        files + self.setup.as_ref().map_or(0, SetupPayload::length)
    }

    /// Checks the whole payload of a one-file setup against its trailer, before anything is
    /// written. A zip and a folder are checked file by file as they are staged.
    ///
    /// # Errors
    /// What [`SetupPayload::check`] refuses.
    pub(crate) fn check(&self, meter: &mut Meter<'_>) -> Result<()> {
        self.setup
            .as_ref()
            .map_or(Ok(()), |setup| setup.check(meter))
    }

    /// Writes the release into the new folder `target`, every file checked while it is written,
    /// and its `release.atl`, counting the bytes in `meter`. On any error `target` is removed
    /// again.
    ///
    /// # Errors
    /// `ATL-INSTALL-0010` for a file whose bytes are not the ones `release.atl` records, `0007`
    /// when `target` exists or cannot be written, and what [`extract_counting`] refuses.
    pub(crate) fn stage(&mut self, target: &Path, meter: &mut Meter<'_>) -> Result<()> {
        match &mut self.from {
            From::Zip(zip) => {
                let release = extract_counting(zip, target, meter)?;
                if release != self.release {
                    let _ = fs::remove_dir_all(target);
                    return Err(bad(RELEASE_FILE, "it changed while it was read"));
                }
                Ok(())
            }
            From::Folder(folder) => {
                let folder = folder.clone();
                fs::create_dir(target).map_err(|error| io_error("create", target, &error))?;
                self.copy_folder(&folder, target, meter).inspect_err(|_| {
                    let _ = fs::remove_dir_all(target);
                })
            }
        }
    }

    fn copy_folder(&self, folder: &Path, target: &Path, meter: &mut Meter<'_>) -> Result<()> {
        let source = shown(folder);
        for entry in &self.release.files {
            let to = entry.path.on(target);
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(|error| io_error("create", parent, &error))?;
            }
            let (size, sha256) = copy_file(&entry.path.on(folder), &to, meter)?;
            if size != entry.size || sha256 != entry.sha256 {
                let reason = "its SHA-256 is not the one release.atl records".to_owned();
                return Err(changed(entry, &source, &reason));
            }
        }
        let full = target.join(RELEASE_FILE);
        write_flushed(&full, self.text.as_bytes())
    }

    /// Checks that the installed release folder `folder` holds this release: the same
    /// `release.atl` and every file with its size and SHA-256.
    ///
    /// # Errors
    /// `ATL-INSTALL-0015` naming what differs, `0007` when a file cannot be read.
    pub(crate) fn check_present(&self, folder: &Path) -> Result<()> {
        let version = &self.release.version;
        let differs = |reason: String| err!(RELEASE_DIFFERS, version = version, reason = reason);
        let file = folder.join(RELEASE_FILE);
        let text = match File::open(&file) {
            Ok(mut opened) => read_text(&mut opened, &file)?,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Err(differs("its folder has no release.atl".to_owned()));
            }
            Err(error) => return Err(io_error("read", &file, &error)),
        };
        if text != self.text {
            return Err(differs("its release.atl is another one".to_owned()));
        }
        for entry in &self.release.files {
            let full = entry.path.on(folder);
            let same = match fs::symlink_metadata(&full) {
                Ok(meta) if meta.is_file() => hash_file(&full)? == (entry.size, entry.sha256),
                Ok(_) => false,
                Err(error) if error.kind() == ErrorKind::NotFound => false,
                Err(error) => return Err(io_error("read", &full, &error)),
            };
            if !same {
                return Err(differs(format!(
                    "`{}` is not the recorded file",
                    entry.path.as_str()
                )));
            }
        }
        Ok(())
    }
}

fn changed(entry: &FileEntry, source: &str, reason: &str) -> atlas_core::AtlasError {
    let name = entry.path.as_str();
    err!(FILE_CHANGED, name = name, file = source, reason = reason)
}

/// Reads UTF-8 text of at most the install documents' limit.
fn read_text(input: &mut impl Read, path: &Path) -> Result<String> {
    let mut bytes = Vec::new();
    input
        .take(MAX_RELEASE_TEXT + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| io_error("read", path, &error))?;
    if bytes.len() as u64 > MAX_RELEASE_TEXT {
        return Err(bad(
            RELEASE_FILE,
            "it is larger than an install document may be",
        ));
    }
    String::from_utf8(bytes).map_err(|_| bad(RELEASE_FILE, "it is not UTF-8 text"))
}

/// The entry of `text` written as `release.atl` at `path`.
pub(crate) fn text_entry(path: RelPath, text: &str) -> FileEntry {
    FileEntry {
        path,
        size: text.len() as u64,
        sha256: atlas_history::sha256(text.as_bytes()),
    }
}
