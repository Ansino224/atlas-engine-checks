//! `release.atl` (section 4 of the beta installer design) and the payload: a release folder
//! written as one zip with its `release.atl`, and read back into a new folder with every file
//! checked against its size and SHA-256 (section 5, step 2).

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Seek, Write};
use std::path::Path;

use atlas_core::{err, Result};
use atlas_reflect::Value;

use crate::doc::{bad, object, read, text, write, Fields};
use crate::errors::{BAD_ZIP, ENTRY_REFUSED, ENTRY_TOO_LARGE, FILE_CHANGED};
use crate::flush::{flush, write_flushed};
use crate::installed::date_ok;
use crate::manifest::{hex, unhex, version_ok, FileEntry, RelPath};
use crate::progress::{Counted, Meter};
use crate::sentinel::io_error;
use crate::zip::{Names, ZipReader, ZipWriter};

/// The release file's name, in a release folder and in its payload.
pub const RELEASE_FILE: &str = "release.atl"; // fixed: the layout of the beta installer, sections 3 and 4
/// The release file's format version (`docs/reference/formats.toml`, `release`).
pub const RELEASE_VERSION: u32 = 1; // fixed: format version, raised with a fixture and a migration
const DOC_TYPE: &str = "release"; // fixed: the format's document type
const MAX_CHANNEL: usize = 32; // fixed: a word such as beta or stable, far below a hostile text
const MAX_RELEASE: u64 = 64 * 1024 * 1024; // fixed: the install documents' own read limit

/// One release: its version, channel and day, and every file of its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Its version.
    pub version: String,
    /// Its channel (`beta`): lowercase letters, digits and `-`.
    pub channel: String,
    /// The day it was built, `yyyy-mm-dd`.
    pub date: String,
    /// Every file of the release folder but `release.atl`, relative to the folder.
    pub files: Vec<FileEntry>,
}

impl Release {
    /// Checks the release.
    ///
    /// # Errors
    /// `ATL-INSTALL-0001` for a bad version, channel or date, a path used twice (letter case
    /// aside) or as both a file and a folder, or `release.atl` itself listed.
    pub fn check(&self) -> Result<()> {
        self.check_as(RELEASE_FILE)
    }

    fn check_as(&self, file: &str) -> Result<()> {
        if !version_ok(&self.version) {
            let reason = format!("`{}` is not a release version", self.version.escape_debug());
            return Err(bad(file, reason));
        }
        let channel_ok = !self.channel.is_empty()
            && self.channel.len() <= MAX_CHANNEL
            && self
                .channel
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !channel_ok {
            let reason = format!("`{}` is not a channel name", self.channel.escape_debug());
            return Err(bad(file, reason));
        }
        if !date_ok(&self.date) {
            return Err(bad(file, "the date is not yyyy-mm-dd"));
        }
        let mut names = Names::default();
        for entry in &self.files {
            let path = entry.path.as_str();
            if path.eq_ignore_ascii_case(RELEASE_FILE) {
                return Err(bad(file, "it lists itself"));
            }
            names
                .file(&entry.path)
                .map_err(|reason| bad(file, format!("`{path}`: {reason}")))?;
        }
        Ok(())
    }

    /// Reads a release.
    ///
    /// # Errors
    /// A format error, `ATL-INSTALL-0001` or `0002`.
    pub fn parse(file: &str, text: &str) -> Result<Self> {
        let keys = ["version", "channel", "date", "files"];
        let mut fields = read(file, text, DOC_TYPE, RELEASE_VERSION, &keys)?;
        let mut files = Vec::new();
        for value in fields.list("files")? {
            let mut entry = Fields::of(file, value, &["path", "size", "sha256"])?;
            files.push(FileEntry {
                path: RelPath::parse(file, &entry.text("path")?)?,
                size: entry.number("size")?,
                sha256: unhex(file, &entry.text("sha256")?)?,
            });
        }
        let release = Self {
            version: fields.text("version")?,
            channel: fields.text("channel")?,
            date: fields.text("date")?,
            files,
        };
        release.check_as(file)?;
        Ok(release)
    }

    /// The canonical text.
    ///
    /// # Errors
    /// `ATL-INSTALL-0001` when the release does not pass [`Release::check`].
    pub fn to_text(&self) -> Result<String> {
        self.check()?;
        let files = self.files.iter().map(|entry| {
            object(vec![
                ("path", text(entry.path.as_str())),
                ("size", Value::UInt(entry.size)),
                ("sha256", text(&hex(&entry.sha256))),
            ])
        });
        write(
            DOC_TYPE,
            RELEASE_VERSION,
            object(vec![
                ("version", text(&self.version)),
                ("channel", text(&self.channel)),
                ("date", text(&self.date)),
                ("files", Value::List(files.collect())),
            ]),
        )
    }
}

/// Writes `files` of the release folder `folder` into `zip`, then the `release.atl` that lists
/// them with the sizes and hashes taken while they were written; `release` gives the version,
/// channel and date (its own files are replaced). Returns the release written.
///
/// # Errors
/// `ATL-INSTALL-0001` when `release.atl` is among `files` or the release does not pass its
/// check, `0007` when a file cannot be read, and what [`ZipWriter::add`] refuses.
pub fn write_payload<W: Write + Seek>(
    zip: &mut ZipWriter<W>,
    folder: &Path,
    release: Release,
    files: &[RelPath],
) -> Result<Release> {
    let mut release = Release {
        files: Vec::with_capacity(files.len()),
        ..release
    };
    if files
        .iter()
        .any(|path| path.as_str().eq_ignore_ascii_case(RELEASE_FILE))
    {
        return Err(bad(
            RELEASE_FILE,
            "the payload writes it; it is not one of the files",
        ));
    }
    for path in files {
        let full = path.on(folder);
        let mut source = File::open(&full).map_err(|error| io_error("read", &full, &error))?;
        release.files.push(zip.add(path, &mut source)?);
    }
    let text = release.to_text()?;
    zip.add(&RelPath::new(RELEASE_FILE)?, &mut text.as_bytes())?;
    Ok(release)
}

/// Reads the payload in `zip` into the new folder `target` (its parent may exist, it may not):
/// `release.atl` first, then each file it lists, checked against its size and SHA-256 while it
/// is written. Every entry must be listed and every listed file present. On any error the
/// folder is removed again, so a payload is installed whole or not at all.
///
/// # Errors
/// `ATL-INSTALL-0010`, naming the file, for a file missing, of another size or another hash;
/// `0009` for an entry `release.atl` does not list; `0008` for a payload without
/// `release.atl`; `0001` for a `release.atl` that is not valid; `0007` when `target` exists or
/// cannot be written; and what [`ZipReader::extract`] refuses.
pub fn extract_payload<R: Read + Seek>(zip: &mut ZipReader<R>, target: &Path) -> Result<Release> {
    extract_counting(zip, target, &mut Meter::silent())
}

/// [`extract_payload`], counting the bytes written in `meter`.
pub(crate) fn extract_counting<R: Read + Seek>(
    zip: &mut ZipReader<R>,
    target: &Path,
    meter: &mut Meter<'_>,
) -> Result<Release> {
    let file = zip.file().to_owned();
    let Some(index) = zip.find(RELEASE_FILE) else {
        return Err(err!(
            BAD_ZIP,
            file = file,
            reason = "it holds no release.atl"
        ));
    };
    if zip.entries()[index].size > MAX_RELEASE {
        let limit = MAX_RELEASE;
        return Err(err!(
            ENTRY_TOO_LARGE,
            name = RELEASE_FILE,
            file = file,
            limit = limit
        ));
    }
    let mut bytes = Vec::new();
    zip.extract(index, &mut bytes)?;
    let Ok(text) = String::from_utf8(bytes) else {
        return Err(bad(RELEASE_FILE, "it is not UTF-8 text"));
    };
    let release = Release::parse(RELEASE_FILE, &text)?;
    let changed =
        |name: &str, reason: String| err!(FILE_CHANGED, name = name, file = file, reason = reason);
    let listed: BTreeMap<&str, &FileEntry> = release
        .files
        .iter()
        .map(|entry| (entry.path.as_str(), entry))
        .collect();
    let mut in_zip = BTreeMap::new();
    for (index, entry) in zip.entries().iter().enumerate() {
        let name = entry.name.as_str();
        if name != RELEASE_FILE && !listed.contains_key(name) {
            let reason = "release.atl does not list it";
            return Err(err!(
                ENTRY_REFUSED,
                name = name,
                file = file,
                reason = reason
            ));
        }
        in_zip.insert(name, (index, entry.size));
    }
    let mut indices = Vec::with_capacity(release.files.len());
    for entry in &release.files {
        let name = entry.path.as_str();
        let Some(&(index, size)) = in_zip.get(name) else {
            return Err(changed(name, "the payload has no entry for it".to_owned()));
        };
        if size != entry.size {
            let reason = format!("it is {size} bytes, release.atl records {}", entry.size);
            return Err(changed(name, reason));
        }
        indices.push(index);
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| io_error("create", parent, &error))?;
    }
    fs::create_dir(target).map_err(|error| io_error("create", target, &error))?;
    write_files(zip, &release, &indices, target, &text, meter)
        .inspect_err(|_| {
            let _ = fs::remove_dir_all(target);
        })
        .map(|()| release)
}

/// Writes the files of `release` (entries `indices` of `zip`) and `release.atl` into the new
/// folder `target`, checking each SHA-256.
fn write_files<R: Read + Seek>(
    zip: &mut ZipReader<R>,
    release: &Release,
    indices: &[usize],
    target: &Path,
    text: &str,
    meter: &mut Meter<'_>,
) -> Result<()> {
    for (entry, &index) in release.files.iter().zip(indices) {
        let full = entry.path.on(target);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|error| io_error("create", parent, &error))?;
        }
        let created = File::create_new(&full).map_err(|error| io_error("create", &full, &error))?;
        let mut out = BufWriter::new(created);
        let got = zip.extract(index, &mut Counted::new(&mut out, meter))?;
        out.flush()
            .map_err(|error| io_error("write", &full, &error))?;
        flush(out.get_ref(), &full)?;
        if got.sha256 != entry.sha256 {
            let reason = "its SHA-256 is not the one release.atl records";
            let (name, file) = (entry.path.as_str(), zip.file());
            return Err(err!(
                FILE_CHANGED,
                name = name,
                file = file,
                reason = reason
            ));
        }
    }
    let full = target.join(RELEASE_FILE);
    write_flushed(&full, text.as_bytes())
}
