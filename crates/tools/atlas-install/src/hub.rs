//! The Hub's program in the install folder (INS-9, section 7.5 of the beta installer design): put
//! in its place in one rename, beside the copy of the version before, which names the release a
//! rollback goes back to.
//!
//! Windows refuses to replace a program that runs but lets it be renamed. Then the old one is
//! moved to the one place the update journal names ([`crate::journal`]) and removed once it ended.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use atlas_core::Result;

use crate::install::{HUB_EXE, STAGING};
use crate::install_source::{copy_file, hash_file};
use crate::installed::InstalledState;
use crate::journal::{aside_path, remove_file, Journal, Stage};
use crate::manifest::{FileEntry, Group, Manifest, RelPath};
use crate::progress::Meter;
use crate::sentinel::{check_root, io_error};

/// The start and the end of the path of the copy of the version before, around its version.
const KEPT: (&str, &str) = ("hub/atlas-hub.", ".exe"); // fixed: design section 7.5
/// A Hub's program on its way into `hub/`, and one on its way back.
const NEW: &str = "atlas-hub.exe.new"; // fixed: in the folder of work in progress
const BACK: &str = "atlas-hub.exe.back"; // fixed: its own name, an update may be using the other

/// The version the copy at `path` is of, when it is such a copy.
fn version_of(path: &RelPath) -> Option<&str> {
    path.as_str()
        .strip_prefix(KEPT.0)?
        .strip_suffix(KEPT.1)
        .filter(|version| !version.is_empty())
}

/// The copy of the version before that `manifest` lists, with its version.
pub(crate) fn kept(manifest: &Manifest) -> Option<(&str, &FileEntry)> {
    let hub = manifest.groups().iter().filter(|e| e.group == Group::Hub);
    hub.flat_map(|e| &e.files)
        .find_map(|file| version_of(&file.path).map(|version| (version, file)))
}

/// Whether every file `manifest` lists for the release `version` is there with its SHA-256.
pub(crate) fn release_is_whole(root: &Path, manifest: &Manifest, version: &str) -> bool {
    let mut groups = manifest.groups().iter();
    let release = groups.find(|e| matches!(&e.group, Group::Release(v) if v == version));
    release.is_some_and(|e| e.files.iter().all(|file| is_whole(root, &file.path, file)))
}

/// What `manifest` lists at `path`.
fn listed<'a>(manifest: &'a Manifest, path: &RelPath) -> Option<&'a FileEntry> {
    let mut files = manifest.groups().iter().flat_map(|e| &e.files);
    files.find(|file| file.path == *path)
}

/// The Hub's program in the folder of the release `version`.
fn in_release(version: &str) -> Result<RelPath> {
    RelPath::new(&format!("engines/{version}/{HUB_EXE}"))
}

/// Whether the file at `path` has the size and the SHA-256 of `entry`.
fn is_whole(root: &Path, path: &RelPath, entry: &FileEntry) -> bool {
    hash_file(&path.on(root)).is_ok_and(|found| found == (entry.size, entry.sha256))
}

/// The copy to have beside the Hub once `version` is the default: of the default release before
/// it, or, when `version` is the default already, the copy there is. `None` when there is no
/// release before it or its Hub is damaged: then there is nothing to go back to.
pub(crate) fn copy_to_keep(
    root: &Path,
    manifest: Option<&Manifest>,
    state: Option<&InstalledState>,
    version: &str,
) -> Result<Option<FileEntry>> {
    let (Some(manifest), Some(state)) = (manifest, state) else {
        return Ok(None);
    };
    let Some(before) = state.default_release.as_deref().filter(|d| *d != version) else {
        let Some((before, entry)) = kept(manifest).filter(|(before, _)| *before != version) else {
            return Ok(None);
        };
        let whole =
            is_whole(root, &entry.path, entry) || is_whole(root, &in_release(before)?, entry);
        return Ok(whole.then(|| entry.clone()));
    };
    let path = in_release(before)?;
    let Some(entry) = listed(manifest, &path).filter(|entry| is_whole(root, &path, entry)) else {
        return Ok(None);
    };
    Ok(Some(FileEntry {
        path: RelPath::new(&format!("{}{before}{}", KEPT.0, KEPT.1))?,
        ..entry.clone()
    }))
}

/// Removes the copy `manifest` lists, unless it is `keep`.
pub(crate) fn drop_copy(
    root: &Path,
    manifest: Option<&Manifest>,
    keep: Option<&FileEntry>,
) -> Result<()> {
    match manifest.and_then(kept) {
        Some((_, old)) if keep.is_none_or(|keep| keep.path != old.path) => {
            remove_file(&old.path.on(root))
        }
        _ => Ok(()),
    }
}

/// Makes the copy `keep` from the Hub of its release, unless it is there whole.
pub(crate) fn make_copy(root: &Path, keep: &FileEntry) -> Result<()> {
    let Some(version) = version_of(&keep.path).filter(|_| !is_whole(root, &keep.path, keep)) else {
        return Ok(());
    };
    let temporary = copied(root, &in_release(version)?.on(root), NEW)?;
    let to = keep.path.on(root);
    fs::rename(&temporary, &to).map_err(|error| io_error("write", &to, &error))
}

/// Copies the program `from` to `name` in the folder of work in progress, flushed, to be moved into
/// `hub/`.
fn copied(root: &Path, from: &Path, name: &str) -> Result<PathBuf> {
    let temporary = RelPath::new(STAGING)?.child(name)?.on(root);
    remove_file(&temporary)?;
    copy_file(from, &temporary, &mut Meter::silent())?;
    let hub = root.join("hub");
    fs::create_dir_all(&hub).map_err(|error| io_error("create", &hub, &error))?;
    Ok(temporary)
}

/// Puts the Hub of the release `version`, in `release_dir`, in its place, unless it is there. A
/// crash leaves the old Hub or the new one. Only when the old one runs, so that Windows refuses to
/// replace it, is it moved away first, named in the journal before; a crash between those two
/// renames leaves no `atlas-hub.exe` until [`put_back_hub`] or the next update.
pub(crate) fn place_hub(root: &Path, release_dir: &Path, version: &str) -> Result<()> {
    let hub = RelPath::new(HUB_EXE)?;
    let (from, to) = (hub.on(release_dir), hub.on(root));
    if to.is_file() && hash_file(&to)? == hash_file(&from)? {
        return Ok(());
    }
    let temporary = copied(root, &from, NEW)?;
    if fs::rename(&temporary, &to).is_ok() {
        return Ok(());
    }
    let journal = Journal::read(root).unwrap_or_default();
    Journal {
        aside: true,
        ..journal.unwrap_or_else(|| Journal::new(Stage::Done, version))
    }
    .write(root)?;
    let aside = aside_path(root);
    fs::rename(&to, &aside).map_err(|error| io_error("move", &to, &error))?;
    fs::rename(&temporary, &to).map_err(|error| {
        let _ = fs::rename(&aside, &to);
        io_error("write", &to, &error)
    })
}

/// Puts the Hub of the default release back when the program `exe` of an installed release starts
/// and an update that moved the running Hub away was stopped before the new one came. The copy is
/// checked against the manifest, and never replaces a Hub: one that came meanwhile stays. Returns
/// whether it put one back.
///
/// # Errors
/// `ATL-INSTALL-0007` when it cannot be written, or when the install's own files cannot be read.
pub fn put_back_hub(exe: &Path) -> Result<bool> {
    let mut above = exe.ancestors().skip(2);
    let (Some(engines), Some(root)) = (above.next(), above.next()) else {
        return Ok(false);
    };
    let to = RelPath::new(HUB_EXE)?.on(root);
    let installed = engines.file_name().is_some_and(|name| name == "engines");
    if !installed || fs::symlink_metadata(&to).is_ok() {
        return Ok(false);
    }
    check_root(root)?;
    if !Journal::read(root)?.is_some_and(|journal| journal.aside) {
        return Ok(false);
    }
    let Some(default) = crate::source::installed(root)?.default_release else {
        return Ok(false);
    };
    let path = in_release(&default)?;
    let manifest = crate::uninstall::read_manifest(root)?;
    if !listed(&manifest, &path).is_some_and(|entry| is_whole(root, &path, entry)) {
        return Ok(false);
    }
    let temporary = copied(root, &path.on(root), BACK)?;
    // Unlike a rename, a second name fails when the first is taken.
    let linked = fs::hard_link(&temporary, &to);
    remove_file(&temporary)?;
    match linked {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => {
            Err(io_error("write", &to, &error))
        }
        linked => Ok(linked.is_ok()),
    }
}
