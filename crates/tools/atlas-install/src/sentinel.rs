//! `.atlas-root`: the sentinel that marks a folder Atlas may remove as a whole, and the checks
//! an install folder passes before anything in it is planned (section 4 of the design).

use std::io::ErrorKind;
use std::path::Path;

use atlas_core::{err, AtlasError, Result};

use crate::doc::{bad, object, read, text, write, Fields};
use crate::errors::{BAD_ROOT, INSTALL_IO, NO_SENTINEL, PROJECT_INSIDE};
use crate::flush::write_flushed;

/// The sentinel's file name.
pub const SENTINEL_FILE: &str = ".atlas-root"; // fixed: the layout of the beta installer, section 3
/// The sentinel's format version (`docs/reference/formats.toml`, `install_root`).
pub const SENTINEL_VERSION: u32 = 1; // fixed: format version, raised with a fixture and a migration
/// The file that makes a folder an Atlas project (`atlas_project::MANIFEST_FILE`; a test checks
/// that the two agree).
pub const PROJECT_MANIFEST: &str = "project.atl"; // fixed: the project manifest's name
const DOC_TYPE: &str = "install_root"; // fixed: the format's document type
const ID_DIGITS: usize = 32; // fixed: 128 random bits, as hexadecimal

/// What a sentinel records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sentinel {
    /// The install's id: 32 lowercase hexadecimal digits, random, never sent anywhere.
    pub install_id: String,
    /// The folder it was written for, as text.
    pub root: String,
}

/// A new install id: 128 random bits as 32 lowercase hexadecimal digits, from the keys the
/// standard library draws from the system's random source (no new dependency).
#[must_use]
pub fn new_install_id() -> String {
    use std::fmt::Write as _;
    use std::hash::{BuildHasher, Hasher, RandomState};
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut id = String::with_capacity(ID_DIGITS);
    for part in 0..2u8 {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u128(nanos);
        hasher.write_u32(std::process::id());
        hasher.write_u8(part);
        let _ = write!(id, "{:016x}", hasher.finish());
    }
    id
}

/// An `ATL-INSTALL-0007` for a failed `action` on `path`.
pub(crate) fn io_error(action: &str, path: &Path, error: &std::io::Error) -> AtlasError {
    err!(
        INSTALL_IO,
        action = action,
        path = path.display(),
        detail = error
    )
}

/// A path as text compared the way the file system does: `/` for `\`, no trailing separator,
/// and on Windows without case.
pub(crate) fn path_key(text: &str) -> String {
    let mut key = text.replace('\\', "/");
    while key.len() > 1 && key.ends_with('/') {
        key.pop();
    }
    if cfg!(windows) {
        key.to_lowercase()
    } else {
        key
    }
}

impl Sentinel {
    /// A sentinel for `folder`.
    ///
    /// # Errors
    /// `ATL-INSTALL-0001` when the id is not 32 lowercase hexadecimal digits.
    pub fn new(install_id: &str, folder: &Path) -> Result<Self> {
        Self::checked(
            SENTINEL_FILE,
            install_id.to_owned(),
            folder.to_string_lossy().into_owned(),
        )
    }

    fn checked(file: &str, install_id: String, root: String) -> Result<Self> {
        let id_ok = install_id.len() == ID_DIGITS
            && install_id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !id_ok {
            return Err(bad(
                file,
                "the install id is 32 lowercase hexadecimal digits",
            ));
        }
        if root.is_empty() {
            return Err(bad(file, "the folder is empty"));
        }
        Ok(Self { install_id, root })
    }

    /// Reads a sentinel.
    ///
    /// # Errors
    /// A format error or `ATL-INSTALL-0001`.
    pub fn parse(file: &str, text: &str) -> Result<Self> {
        let mut fields: Fields<'_> = read(
            file,
            text,
            DOC_TYPE,
            SENTINEL_VERSION,
            &["install_id", "root"],
        )?;
        Self::checked(file, fields.text("install_id")?, fields.text("root")?)
    }

    /// The canonical text.
    ///
    /// # Errors
    /// A format error.
    pub fn to_text(&self) -> Result<String> {
        write(
            DOC_TYPE,
            SENTINEL_VERSION,
            object(vec![
                ("install_id", text(&self.install_id)),
                ("root", text(&self.root)),
            ]),
        )
    }

    /// The sentinel in `folder`, or `None` when there is none (or the name is not a file).
    ///
    /// # Errors
    /// `ATL-INSTALL-0007` when it cannot be read, or a reading error.
    pub fn read(folder: &Path) -> Result<Option<Self>> {
        let path = folder.join(SENTINEL_FILE);
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => return Ok(None),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io_error("read", &path, &error)),
        }
        let bytes = std::fs::read(&path).map_err(|error| io_error("read", &path, &error))?;
        let Ok(text) = String::from_utf8(bytes) else {
            return Err(bad(SENTINEL_FILE, "the file is not UTF-8 text"));
        };
        Self::parse(SENTINEL_FILE, &text).map(Some)
    }

    /// Whether it was written for `folder`.
    #[must_use]
    pub fn written_for(&self, folder: &Path) -> bool {
        path_key(&self.root) == path_key(&folder.to_string_lossy())
    }
}

/// Whether anything (a file, a folder or a link) has the name `path`.
pub(crate) fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Checks an install folder: not a drive root, no project manifest in it, and a sentinel
/// written for it. Returns the sentinel.
///
/// # Errors
/// `ATL-INSTALL-0005`, `0004` or `0003`.
pub fn check_root(root: &Path) -> Result<Sentinel> {
    if root.parent().is_none() {
        return Err(err!(BAD_ROOT, reason = "it is a drive or file-system root"));
    }
    if exists(&root.join(PROJECT_MANIFEST)) {
        return Err(err!(
            PROJECT_INSIDE,
            folder = ".",
            project = PROJECT_MANIFEST
        ));
    }
    let Some(sentinel) = Sentinel::read(root)? else {
        return Err(err!(NO_SENTINEL, folder = "."));
    };
    if !sentinel.written_for(root) {
        return Err(err!(
            BAD_ROOT,
            reason = "its sentinel was written for another folder (a copied install)"
        ));
    }
    Ok(sentinel)
}

/// Writes `text` to `path` through a temporary file beside it renamed over the old one, flushed to the
/// disk first, so a crash or a power cut leaves the old file or the new one, never half of one.
///
/// # Errors
/// `ATL-INSTALL-0007`.
pub fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let Some(name) = path.file_name() else {
        let error = std::io::Error::new(ErrorKind::InvalidInput, "the path names no file");
        return Err(io_error("write", path, &error));
    };
    let mut temporary = name.to_os_string();
    temporary.push(".tmp");
    let temporary = path.with_file_name(temporary);
    let placed = write_flushed(&temporary, text.as_bytes()).and_then(|()| {
        std::fs::rename(&temporary, path).map_err(|error| io_error("write", path, &error))
    });
    if placed.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    #[cfg(test)]
    crate::flush::events::note(crate::flush::events::Event::Placed(
        path.to_path_buf(),
        text.to_owned(),
    ));
    placed
}
