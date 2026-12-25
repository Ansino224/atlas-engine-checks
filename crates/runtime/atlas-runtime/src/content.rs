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
//! ([`scene_draw`](crate::scene_draw), `anim`). Its entry scene is cooked too (TG-13): a run loads it
//! without reading its text (`project::load`).

use std::ffi::OsString;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use atlas_assets::errors::NO_USER_FOLDER;
use atlas_assets::{refusal_in, Pack, PackManifest};
use atlas_core::{err, Result};
use atlas_project::errors::PROJECT_IO;
use atlas_project::{Manifest, MAX_RATE_HZ};
use atlas_scene_render::FolderImport;

/// The engine features of a project run this build has, by the names a pack's manifest uses.
pub const RUN_FEATURES: &[&str] = &[
    #[cfg(feature = "anim")]
    "anim",
    #[cfg(feature = "ats")]
    "ats",
    #[cfg(feature = "audio")]
    "audio",
    #[cfg(feature = "game-ui")]
    "game-ui",
    #[cfg(feature = "lua")]
    "lua",
    #[cfg(feature = "nav")]
    "nav",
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
pub(crate) const USER_SAVES: &str = "saves"; // fixed: build-system design section 6.2, contract item 3
/// The folder of a run's crash and hang reports under its data folder.
const USER_REPORTS: &str = "reports"; // fixed: build-system design section 6.2, contract item 3
/// The folder of the logs of an exported game under its data folder.
const USER_LOGS: &str = "logs"; // fixed: build-system design section 6.2, contract item 3

/// A reader that can seek, for a sound streamed while it plays.
pub trait ReadSeek: Read + Seek + Send {}

impl<T: Read + Seek + Send> ReadSeek for T {}

/// What a run imports the source files of its project folder with. A [`ContentSource`] over a pack
/// gives none, and nothing else of a run names an importer: the runner of an export opens nothing
/// but a pack, so the linker leaves every importer out of it (L-runner-04).
#[derive(Clone)]
pub struct Imports {
    /// The folder and the importers of its models and pictures.
    pub(crate) files: FolderImport,
    /// The skeletons and clips of its models.
    #[cfg(feature = "anim")]
    pub(crate) rigs: crate::anim::ImportRigs,
    /// Cooks one of its sounds.
    #[cfg(feature = "audio")]
    pub(crate) sound: crate::sound_files::CookSound,
}

impl Imports {
    /// The importers of the engine over the project in the folder `dir`.
    #[must_use]
    pub fn of(dir: &Path) -> Self {
        Self {
            files: FolderImport::new(dir),
            #[cfg(feature = "anim")]
            rigs: crate::anim::ImportRigs::standard(),
            #[cfg(feature = "audio")]
            sound: crate::sound_files::cook_file,
        }
    }
}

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

    /// The SHA-256 of the file `path` when the source knows it without reading the file (a pack's
    /// table), which tells whether the cooked form of a scene was made from it; `None` for a
    /// folder, whose files change.
    fn known_hash(&self, _path: &str) -> Option<[u8; 32]> {
        None
    }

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

    /// What imports the files of [`ContentSource::folder`] ([`Imports::of`]); `None` for a source
    /// of imported products.
    fn imports(&self) -> Option<Imports>;

    /// The seed and the ticks a second the content says it runs at (a pack's manifest), over the
    /// project's settings; `None` for a folder, which runs at its settings.
    fn run_at(&self) -> Option<(u64, u32)>;

    /// Where the cooked sounds of a project folder are kept between its runs (L-import-15); a
    /// source without one cooks them at each load, to the same samples.
    #[cfg(feature = "audio")]
    fn sounds(&self) -> Option<&dyn atlas_import::SoundCache>;

    /// Where the composed shaders of a project folder are kept between its runs (SH-6); a source
    /// without one composes them at each load, to the same text.
    fn shaders(&self) -> Option<Arc<dyn atlas_render::ShaderCache>> {
        None
    }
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

/// The scripts of the project in `source` with one of `extensions` (`as`, `ats`, `lua`): those of
/// the settings' list (`scripts.files`), in its order, or every one under the scripts folder in
/// path order (as `atlas_project::script_files` reads a folder).
///
/// # Errors
/// `ATL-PROJECT-0005` when the settings or the scripts folder cannot be read; the refusals of
/// `atlas_project::script_files_of` and `atlas_project::one_file_each_module`.
#[cfg(any(feature = "ats", feature = "lua"))]
pub(crate) fn script_files(
    source: &dyn ContentSource,
    manifest: &Manifest,
    extensions: &[&str],
) -> Result<Vec<String>> {
    let is_script = |name: &str| {
        let parts = name.rsplit_once('.');
        parts.is_some_and(|(stem, ending)| !stem.is_empty() && extensions.contains(&ending))
    };
    if let Some(text) = read_text_or_missing(source, &manifest.settings)? {
        if let Some(listed) = atlas_project::script_files_of(&manifest.settings, &text)? {
            return Ok(listed.into_iter().filter(|p| is_script(p)).collect());
        }
    }
    let folder = atlas_project::SCRIPTS_DIR;
    let found = source
        .files_under(folder)
        .map_err(|e| io_error(source, folder, &e))?;
    atlas_project::one_file_each_module(&found)?;
    Ok(found
        .into_iter()
        .filter(|path| is_script(path.rsplit('/').next().unwrap_or_default()))
        .collect())
}

/// `ATL-PROJECT-0005`: the file `path` of `source` cannot be read; a coded error the source gave
/// (a damaged entry of a pack, `ATL-PACK-0003`) is kept as it is.
pub(crate) fn io_error(
    source: &dyn ContentSource,
    path: &str,
    error: &std::io::Error,
) -> atlas_core::AtlasError {
    if let Some(refused) = refusal_in(error) {
        return refused;
    }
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
    shaders: Option<Arc<dyn atlas_render::ShaderCache>>,
}

impl FolderSource {
    /// The project in the folder `dir`.
    #[must_use]
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            #[cfg(feature = "audio")]
            sounds: None,
            shaders: None,
        }
    }

    /// The same folder, its composed shaders kept in `cache`.
    #[must_use]
    pub fn with_shaders(mut self, cache: Arc<dyn atlas_render::ShaderCache>) -> Self {
        self.shaders = Some(cache);
        self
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

    fn imports(&self) -> Option<Imports> {
        Some(Imports::of(&self.dir))
    }

    fn run_at(&self) -> Option<(u64, u32)> {
        None
    }

    #[cfg(feature = "audio")]
    fn sounds(&self) -> Option<&dyn atlas_import::SoundCache> {
        self.sounds.as_deref()
    }

    fn shaders(&self) -> Option<Arc<dyn atlas_render::ShaderCache>> {
        self.shaders.clone()
    }
}

/// A pack held in memory: its layout, table and manifest are checked when it is opened, and
/// each entry is decoded and checked against its hash when it is first read (EXP-I), then read
/// by path.
#[derive(Clone, Debug)]
pub struct PackSource {
    file: String,
    pack: Arc<Pack>,
}

impl PackSource {
    /// Checks the pack `bytes` (named `file` in messages) and keeps it.
    ///
    /// # Errors
    /// The refusals of `atlas_assets::Pack::open`: `ATL-PACK-0001` to `0004`, and
    /// `ATL-FORMAT-0007` for a pack of a newer version.
    pub fn open(file: &str, bytes: Vec<u8>) -> Result<Self> {
        Ok(Self {
            file: file.to_owned(),
            pack: Arc::new(Pack::open(file, bytes.into())?),
        })
    }

    /// The pack's manifest.
    #[must_use]
    pub fn manifest(&self) -> &PackManifest {
        self.pack.manifest()
    }

    /// Checks that this build can run the pack: every engine feature it needs
    /// ([`RUN_FEATURES`]) and its tick rate (1 to
    /// [`MAX_RATE_HZ`]). The run takes the seed and the rate of the pack.
    ///
    /// # Errors
    /// `ATL-PACK-0005` naming a missing feature; `ATL-PACK-0010` for a tick rate no run has.
    pub fn check_runtime(&self) -> Result<()> {
        let manifest = self.pack.manifest();
        manifest.check_features(&self.file, RUN_FEATURES)?;
        let nearest = manifest.tick_rate.clamp(1, MAX_RATE_HZ);
        manifest.check_run(&self.file, manifest.seed, nearest)
    }
}

/// The error of a path the pack does not have.
fn not_in_pack() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::NotFound, "not in the pack")
}

impl ContentSource for PackSource {
    fn name(&self) -> String {
        self.file.clone()
    }

    fn describe(&self, path: &str) -> String {
        format!("{}: {path}", self.file)
    }

    fn read(&self, path: &str) -> std::io::Result<Vec<u8>> {
        // A damaged entry is refused with its coded error (`ATL-PACK-0003`), kept by `io_error`.
        match self.pack.read(path) {
            Ok(Some(data)) => Ok(data.into_owned()),
            Ok(None) => Err(not_in_pack()),
            Err(error) => Err(std::io::Error::new(std::io::ErrorKind::InvalidData, error)),
        }
    }

    fn known_hash(&self, path: &str) -> Option<[u8; 32]> {
        self.pack.entry(path).map(|entry| entry.hash)
    }

    fn size(&self, path: &str) -> std::io::Result<u64> {
        self.pack
            .entry(path)
            .map(|entry| entry.size)
            .ok_or_else(not_in_pack)
    }

    fn open(&self, path: &str) -> std::io::Result<Box<dyn ReadSeek>> {
        Ok(Box::new(std::io::Cursor::new(self.read(path)?)))
    }

    fn files_under(&self, folder: &str) -> std::io::Result<Vec<String>> {
        let prefix = format!("{folder}/");
        // The rows are sorted by path, so the ones under the folder are together.
        Ok(self
            .pack
            .entries()
            .map(|entry| &entry.path)
            .skip_while(|path| path.as_str() < prefix.as_str())
            .take_while(|path| path.starts_with(&prefix))
            .cloned()
            .collect())
    }

    fn folder(&self) -> Option<&Path> {
        None
    }

    fn imports(&self) -> Option<Imports> {
        None
    }

    fn run_at(&self) -> Option<(u64, u32)> {
        let manifest = self.pack.manifest();
        Some((manifest.seed, manifest.tick_rate))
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
    /// Under `<base>/<id>/` (`saves`, `reports`), `base` being the user's data folder
    /// ([`user_base_folder`]) and `<id>` the project's id, or its name when it has none
    /// ([`Manifest::data_folder`]): an exported game.
    User(PathBuf),
}

/// The folders a run writes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DataFolders {
    pub(crate) saves: PathBuf,
    pub(crate) reports: PathBuf,
    /// The settings of the person ([`player_settings`](crate::player_settings)): a file only of
    /// an exported game that keeps them.
    pub(crate) settings: Option<PathBuf>,
    /// The name of the game's folder in the user's data folder ([`Manifest::data_folder`]).
    pub(crate) game: String,
    /// The folder an exported game had before its project had an id (`old_name`): only read.
    pub(crate) old: Option<PathBuf>,
}

impl Writes {
    /// The folders of a run of the project of `manifest` read from `source`.
    ///
    /// # Errors
    /// `ATL-PACK-0011` for [`Writes::Project`] over a source without a folder.
    pub(crate) fn folders(
        &self,
        source: &dyn ContentSource,
        manifest: &Manifest,
    ) -> Result<DataFolders> {
        let name = manifest.data_folder();
        match self {
            Self::Project => match source.folder() {
                Some(dir) => Ok(DataFolders {
                    saves: dir.join(PROJECT_SAVES),
                    reports: dir.join(crate::report::REPORTS_FOLDER),
                    settings: None,
                    game: name.to_owned(),
                    old: None,
                }),
                None => Err(err!(
                    NO_USER_FOLDER,
                    reason = format!("`{}` is not a folder to write into", source.name())
                )),
            },
            Self::User(base) => Ok(DataFolders {
                saves: user_root(base, name).join(USER_SAVES),
                reports: user_reports(base, name),
                settings: Some(user_root(base, name).join(crate::player_settings::SETTINGS_FILE)),
                game: name.to_owned(),
                old: manifest.old_name.as_ref().map(|old| user_root(base, old)),
            }),
        }
    }
}

/// The data folder `name` of a game ([`Manifest::data_folder`]) in the user's data folder `base`:
/// the one place an exported game writes to.
pub(crate) fn user_root(base: &Path, name: &str) -> PathBuf {
    base.join(name)
}

/// The logs of the game `name` in the user's data folder `base`.
pub(crate) fn user_logs(base: &Path, name: &str) -> PathBuf {
    user_root(base, name).join(USER_LOGS)
}

/// The reports of the game `name` in the user's data folder `base`.
pub(crate) fn user_reports(base: &Path, name: &str) -> PathBuf {
    user_root(base, name).join(USER_REPORTS)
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

#[cfg(test)]
#[cfg(feature = "saves")]
#[path = "game_id_tests.rs"]
mod game_id_tests;
