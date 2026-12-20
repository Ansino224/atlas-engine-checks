//! Where a run reads its content and writes its data (build-system design, section 6.2, EX-3).
//!
//! A run reads the manifest, the settings, the input map, the entry scene, the scripts, the
//! interface documents, pictures and font, and the sounds through one [`ContentSource`]: a
//! [`FolderSource`] (the project folder, what `atlas run` and the Studio read) or a
//! [`PackSource`] (the cooked `.atlaspack` an exported game reads, held in memory; nothing of the
//! disk is read through it). Paths are project paths with `/`.
//!
//! The run writes its saves and reports where [`Writes`] says: under the project's `.atlas`
//! folder for a folder run, in the user's data folder (`%APPDATA%\<project>\` on Windows) for an
//! exported game, never beside the executable.
//!
//! A pack has the imported products of the models and mesh pictures (EXP-C1) and of the skeletons
//! and clips its scenes play (EXP-C2): a run draws and plays them without an import
//! ([`scene_draw`](crate::scene_draw), `anim`).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use atlas_assets::errors::NO_USER_FOLDER;
use atlas_assets::{PackManifest, PackReader};
use atlas_core::{err, Result};
use atlas_project::errors::PROJECT_IO;

use crate::project::{RATE_HZ, RUN_SEED};

/// The engine features of a project run this build has, by the names a pack's manifest uses.
pub const RUN_FEATURES: &[&str] = &[
    #[cfg(feature = "anim")]
    "anim",
    #[cfg(feature = "audio")]
    "audio",
    #[cfg(feature = "game-ui")]
    "game-ui",
    #[cfg(feature = "lua")]
    "lua",
    #[cfg(feature = "physics")]
    "physics",
    #[cfg(feature = "saves")]
    "saves",
    #[cfg(feature = "scripts")]
    "scripts",
]; // fixed: the Cargo features of a project run, sorted

/// The folder of a folder run's saves under the project.
pub(crate) const PROJECT_SAVES: &str = ".atlas/saves"; // fixed: next to the run's reports (L-save-04 for exported games)
/// The folder of a run's saves under its data folder.
const USER_SAVES: &str = "saves"; // fixed: build-system design section 6.2, contract item 3
/// The folder of a run's crash and hang reports under its data folder.
const USER_REPORTS: &str = "reports"; // fixed: build-system design section 6.2, contract item 3
/// The folder of the logs of an exported game under its data folder.
const USER_LOGS: &str = "logs"; // fixed: build-system design section 6.2, contract item 3

/// A reader that can seek, for a sound streamed while it plays.
pub trait ReadSeek: Read + Seek + Send {}

impl<T: Read + Seek + Send> ReadSeek for T {}

/// The files a run reads. Every method takes a project path (`/` separators, relative to the
/// project); a file that is not there is an error of kind `NotFound`.
pub trait ContentSource: Send + Sync {
    /// The whole content, for messages: the project folder or the pack file.
    fn name(&self) -> String;

    /// The file `path` in messages: the file on disk, or the pack and the entry.
    fn describe(&self, path: &str) -> String;

    /// The bytes of the file `path`.
    ///
    /// # Errors
    /// `NotFound` when there is no such file; the reading error of the disk.
    fn read(&self, path: &str) -> std::io::Result<Vec<u8>>;

    /// The size in bytes of the file `path`.
    ///
    /// # Errors
    /// As [`ContentSource::read`].
    fn size(&self, path: &str) -> std::io::Result<u64>;

    /// A reader over the file `path`, for a sound too large to decode at load.
    ///
    /// # Errors
    /// As [`ContentSource::read`].
    fn open(&self, path: &str) -> std::io::Result<Box<dyn ReadSeek>>;

    /// Every file under the folder `folder` (at any depth) as project paths, in path order; none
    /// when there is no such folder.
    ///
    /// # Errors
    /// The listing error of the disk.
    fn files_under(&self, folder: &str) -> std::io::Result<Vec<String>>;

    /// The project folder, when the content is one: the importers of models and animations and
    /// live reload read it. A source without one gives imported products.
    fn folder(&self) -> Option<&Path>;

    /// Where the cooked sounds of a project folder are kept between its runs (L-import-15); a
    /// source without one cooks them at each load, to the same samples.
    #[cfg(feature = "audio")]
    fn sounds(&self) -> Option<&dyn atlas_import::SoundCache>;
}

/// The text of the file `path` of `source`: `ATL-PROJECT-0005` naming it when it cannot be read
/// or is not UTF-8.
pub(crate) fn read_text(source: &dyn ContentSource, path: &str) -> Result<String> {
    let bytes = source.read(path).map_err(|e| io_error(source, path, &e))?;
    utf8(source, path, bytes)
}

/// [`read_text`], with `None` when there is no such file.
pub(crate) fn read_text_or_missing(
    source: &dyn ContentSource,
    path: &str,
) -> Result<Option<String>> {
    match source.read(path) {
        Ok(bytes) => utf8(source, path, bytes).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_error(source, path, &e)),
    }
}

/// The bytes of the file `path` as text.
pub(crate) fn utf8(source: &dyn ContentSource, path: &str, bytes: Vec<u8>) -> Result<String> {
    String::from_utf8(bytes).map_err(|_| {
        let invalid = std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "stream did not contain valid UTF-8",
        );
        io_error(source, path, &invalid)
    })
}

/// The scripts ending with `extension` (`.as`, `.lua`) of the project in `source`: those of the
/// settings' list (`scripts.files`), in its order, or every one under the scripts folder in path
/// order (as `atlas_project::script_files` reads a folder).
///
/// # Errors
/// `ATL-PROJECT-0005` when the settings or the scripts folder cannot be read; the refusals of
/// `atlas_project::script_files_of`.
#[cfg(any(feature = "scripts", feature = "lua"))]
pub(crate) fn script_files(
    source: &dyn ContentSource,
    manifest: &atlas_project::Manifest,
    extension: &str,
) -> Result<Vec<String>> {
    let is_script = |name: &str| name.len() > extension.len() && name.ends_with(extension);
    if let Some(text) = read_text_or_missing(source, &manifest.settings)? {
        if let Some(listed) = atlas_project::script_files_of(&manifest.settings, &text)? {
            return Ok(listed.into_iter().filter(|p| is_script(p)).collect());
        }
    }
    let folder = atlas_project::SCRIPTS_DIR;
    let found = source
        .files_under(folder)
        .map_err(|e| io_error(source, folder, &e))?;
    Ok(found
        .into_iter()
        .filter(|path| is_script(path.rsplit('/').next().unwrap_or_default()))
        .collect())
}

/// `ATL-PROJECT-0005`: the file `path` of `source` cannot be read.
pub(crate) fn io_error(
    source: &dyn ContentSource,
    path: &str,
    error: &std::io::Error,
) -> atlas_core::AtlasError {
    err!(
        PROJECT_IO,
        action = "read",
        path = source.describe(path),
        reason = error
    )
}

/// A project folder on disk.
#[derive(Clone, Debug)]
pub struct FolderSource {
    dir: PathBuf,
    #[cfg(feature = "audio")]
    sounds: Option<Arc<dyn atlas_import::SoundCache>>,
}

impl FolderSource {
    /// The project in the folder `dir`.
    #[must_use]
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            #[cfg(feature = "audio")]
            sounds: None,
        }
    }

    /// The same folder, its cooked sounds kept in `cache`.
    #[cfg(feature = "audio")]
    #[must_use]
    pub fn with_sounds(mut self, cache: Arc<dyn atlas_import::SoundCache>) -> Self {
        self.sounds = Some(cache);
        self
    }
}

/// Adds the files under `dir` (named `relative` from the project) to `out`.
fn collect(dir: &Path, relative: &str, out: &mut Vec<String>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = format!("{relative}/{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect(&entry.path(), &path, out)?;
        } else if kind.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

impl ContentSource for FolderSource {
    fn name(&self) -> String {
        self.dir.display().to_string()
    }

    fn describe(&self, path: &str) -> String {
        self.dir.join(path).display().to_string()
    }

    fn read(&self, path: &str) -> std::io::Result<Vec<u8>> {
        std::fs::read(self.dir.join(path))
    }

    fn size(&self, path: &str) -> std::io::Result<u64> {
        Ok(std::fs::metadata(self.dir.join(path))?.len())
    }

    fn open(&self, path: &str) -> std::io::Result<Box<dyn ReadSeek>> {
        Ok(Box::new(std::fs::File::open(self.dir.join(path))?))
    }

    fn files_under(&self, folder: &str) -> std::io::Result<Vec<String>> {
        let dir = self.dir.join(folder);
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        collect(&dir, folder, &mut out)?;
        out.sort();
        Ok(out)
    }

    fn folder(&self) -> Option<&Path> {
        Some(&self.dir)
    }

    #[cfg(feature = "audio")]
    fn sounds(&self) -> Option<&dyn atlas_import::SoundCache> {
        self.sounds.as_deref()
    }
}

/// A pack held in memory: checked whole when it is opened (its layout, the hash of every entry,
/// its manifest), then read by path.
#[derive(Clone, Debug)]
pub struct PackSource {
    file: String,
    bytes: Arc<[u8]>,
    /// The start and end of each entry's data, by path.
    entries: BTreeMap<String, (usize, usize)>,
    manifest: PackManifest,
}

impl PackSource {
    /// Checks the pack `bytes` (named `file` in messages) and keeps it.
    ///
    /// # Errors
    /// The refusals of `atlas_assets::PackReader::open`: `ATL-PACK-0001` to `0004`, and
    /// `ATL-FORMAT-0007` for a pack of a newer version.
    pub fn open(file: &str, bytes: Vec<u8>) -> Result<Self> {
        let (entries, manifest) = {
            let reader = PackReader::open(file, &bytes)?;
            let mut entries = BTreeMap::new();
            for entry in reader.entries() {
                // The reader checked every range against the bytes there are.
                let start = usize::try_from(entry.offset).unwrap_or(usize::MAX);
                let end = start.saturating_add(usize::try_from(entry.size).unwrap_or(usize::MAX));
                entries.insert(entry.path.clone(), (start, end));
            }
            (entries, reader.manifest().clone())
        };
        Ok(Self {
            file: file.to_owned(),
            bytes: bytes.into(),
            entries,
            manifest,
        })
    }

    /// The pack's manifest.
    #[must_use]
    pub fn manifest(&self) -> &PackManifest {
        &self.manifest
    }

    /// Checks that this build can run the pack: every engine feature it needs
    /// ([`RUN_FEATURES`]), the run's seed and tick rate.
    ///
    /// # Errors
    /// `ATL-PACK-0005` naming a missing feature; `ATL-PACK-0010` for another seed or tick rate.
    pub fn check_runtime(&self) -> Result<()> {
        self.manifest.check_features(&self.file, RUN_FEATURES)?;
        self.manifest.check_run(&self.file, RUN_SEED, RATE_HZ)
    }

    fn entry(&self, path: &str) -> std::io::Result<&[u8]> {
        self.entries
            .get(path)
            .and_then(|&(start, end)| self.bytes.get(start..end))
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "not in the pack"))
    }
}

impl ContentSource for PackSource {
    fn name(&self) -> String {
        self.file.clone()
    }

    fn describe(&self, path: &str) -> String {
        format!("{}: {path}", self.file)
    }

    fn read(&self, path: &str) -> std::io::Result<Vec<u8>> {
        self.entry(path).map(<[u8]>::to_vec)
    }

    fn size(&self, path: &str) -> std::io::Result<u64> {
        self.entry(path).map(|data| data.len() as u64)
    }

    fn open(&self, path: &str) -> std::io::Result<Box<dyn ReadSeek>> {
        Ok(Box::new(std::io::Cursor::new(self.read(path)?)))
    }

    fn files_under(&self, folder: &str) -> std::io::Result<Vec<String>> {
        let prefix = format!("{folder}/");
        Ok(self
            .entries
            .range(prefix.clone()..)
            .map(|(path, _)| path)
            .take_while(|path| path.starts_with(&prefix))
            .cloned()
            .collect())
    }

    fn folder(&self) -> Option<&Path> {
        None
    }

    #[cfg(feature = "audio")]
    fn sounds(&self) -> Option<&dyn atlas_import::SoundCache> {
        None
    }
}

/// Where a run writes its saves and its crash and hang reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Writes {
    /// Under the project folder of the source (`<project>/.atlas/saves`, `.atlas/reports`): a
    /// run from the Studio or `atlas run`. A source without a folder writes nothing there and
    /// is refused.
    Project,
    /// Under `<base>/<project name>/` (`saves`, `reports`), `base` being the user's data folder
    /// ([`user_base_folder`]): an exported game.
    User(PathBuf),
}

/// The folders a run writes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DataFolders {
    pub(crate) saves: PathBuf,
    pub(crate) reports: PathBuf,
}

impl Writes {
    /// The folders of a run of the project `name` read from `source`.
    ///
    /// # Errors
    /// `ATL-PACK-0011` for [`Writes::Project`] over a source without a folder.
    pub(crate) fn folders(&self, source: &dyn ContentSource, name: &str) -> Result<DataFolders> {
        match self {
            Self::Project => match source.folder() {
                Some(dir) => Ok(DataFolders {
                    saves: dir.join(PROJECT_SAVES),
                    reports: dir.join(crate::report::REPORTS_FOLDER),
                }),
                None => Err(err!(
                    NO_USER_FOLDER,
                    reason = format!("`{}` is not a folder to write into", source.name())
                )),
            },
            Self::User(base) => {
                let root = user_root(base, name);
                Ok(DataFolders {
                    saves: root.join(USER_SAVES),
                    reports: root.join(USER_REPORTS),
                })
            }
        }
    }
}

/// The data folder of the game `name` in the user's data folder `base`: the one place an exported
/// game writes to.
fn user_root(base: &Path, name: &str) -> PathBuf {
    base.join(name)
}

/// The logs of the game `name` in the user's data folder `base`.
pub(crate) fn user_logs(base: &Path, name: &str) -> PathBuf {
    user_root(base, name).join(USER_LOGS)
}

/// The user's data folder that holds one folder per game: `APPDATA` on Windows, else
/// `XDG_DATA_HOME`, else `$HOME/.local/share`. `var` reads an environment variable.
///
/// # Errors
/// `ATL-PACK-0011` when the variable is not set or is not an absolute folder.
pub fn user_base_folder(var: &dyn Fn(&str) -> Option<OsString>) -> Result<PathBuf> {
    user_base_reason(var).map_err(|reason| err!(NO_USER_FOLDER, reason = reason))
}

/// [`user_base_folder`], with the reason there is none.
pub(crate) fn user_base_reason(
    var: &dyn Fn(&str) -> Option<OsString>,
) -> std::result::Result<PathBuf, String> {
    let absolute = |name: &str, value: OsString| {
        let path = PathBuf::from(value);
        if path.is_absolute() {
            Ok(path)
        } else {
            Err(format!("`{name}` is not an absolute folder"))
        }
    };
    if cfg!(windows) {
        return match var("APPDATA") {
            Some(value) => absolute("APPDATA", value),
            None => Err("`APPDATA` is not set".to_owned()),
        };
    }
    if let Some(value) = var("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return absolute("XDG_DATA_HOME", value);
    }
    match var("HOME") {
        Some(home) => absolute("HOME", home).map(|home| home.join(".local").join("share")),
        None => Err("neither `XDG_DATA_HOME` nor `HOME` is set".to_owned()),
    }
}

#[cfg(test)]
#[path = "content_tests.rs"]
pub(crate) mod tests;
