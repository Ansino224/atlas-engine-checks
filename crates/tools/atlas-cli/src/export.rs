//! `atlas export` and `atlas clean` (build-system design, sections 6, 6.1 and 6.2, EX-4): one
//! library entry, [`export_project`], that the command line, the MCP command `project.export`
//! and the Studio share.
//!
//! ```text
//! project ──build (cache outside the project)──> reach ──cook──> <name>.atlaspack
//! prebuilt runner (or the project's own release binary) ──identity──> <name>.exe
//! runner-notices.txt ──(with `notices`)──> THIRD-PARTY-NOTICES.txt
//! ```
//!
//! - The export folder holds only [`allowed_files`]: the executable and its pack (and the runner's
//!   symbol file with `symbols`, the licence notices with `notices`). A folder holding anything else is
//!   refused before anything is written (`ATL-EXPORT-0004`); an export never deletes a file.
//! - The build goes to the cache folder of the project and profile outside the project
//!   (`%LOCALAPPDATA%\Atlas\cache\<name>-<id>\<profile>\`, [`atlas_project::cache_folder`]);
//!   [`clean_project`] empties it with the project's own `.atlas/cache` and `.atlas/build`.
//! - A data project ships the prebuilt runner ([`Method::Prebuilt`], no compiler); a project with
//!   a `Cargo.toml` builds its own binary in release with the developer's cargo
//!   ([`Method::Native`], `ATL-EXPORT-0005` without one). Both play the same pack.
//! - Both take the build settings of [`crate::shipped`]: no VC++ runtime needed, no folder of the
//!   builder's machine, no build time; the report warns about an executable built without them.
//! - The executable gets the game's identity ([`crate::identity`]): icon, version information,
//!   manifest, and no console window but in a debug export.
//! - The report names the profile the executable was really built with ([`profile_of`]), not the
//!   preset's, and warns when they differ.
//! - A file the runner does not show is a coded warning, and a refusal with `strict`
//!   ([`crate::export_content`]); with `verify` the exported game is run and compared with its
//!   project ([`crate::export_verify`]).
//! - Every other refusal (a missing reference, a document with problems, a target the engine does not
//!   build) comes before the first write.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use atlas_assets::{
    cook_on, reach_products, BuildProducts, Cooked, EntryKind, PackManifest, Project,
    ProjectLimits, Reached,
};
use atlas_core::{err, Result};
use atlas_import::{ImportRules, ImporterSet};
use atlas_jobs::JobSystem;
use atlas_project::{
    cache_folder, included, project_cache, BuildProfile, ExportTarget, Manifest, Preset,
    MANIFEST_FILE,
};
use atlas_runtime::project::{RATE_HZ, RUN_SEED};

use crate::cli::{refused, Outcome};
use crate::errors::{
    BAD_ICON, BUILD_FAILED, NATIVE_BUILD_FAILED, NEEDS_COMPILER, NO_CACHE_FOLDER, NO_OUT,
    NO_RUNNER, OUT_NOT_EMPTY, STRICT_NOT_SHOWN, TARGET_NOT_BUILT, VERIFY_FAILED, WRITE_FAILED,
};
use crate::export_content::{check_strict, packed, Animators, ExportProducts, NotShown};
use crate::export_verify::verify_export;
use crate::identity::identify;
use crate::native::is_native;
use crate::notices::RUNNER_NOTICES;
use crate::project_commands::project_limits;
use crate::shipped::{
    cargo_args, faults, flags, path_sources, process_places, Places, FLAG_VARIABLES,
    NATIVE_EXPORT_FLAG, TRIPLE,
};
use crate::sound_cache::ActionSounds;
use crate::tasks::{run_in, Mode, CACHE_DIRS, STATE_DIR};

pub use crate::export_report::{export_value, ExportReport, Method, Verified};

/// The licence notices beside the game.
pub const NOTICES_FILE: &str = "THIRD-PARTY-NOTICES.txt"; // fixed: ADR 0010's notices file
/// The prebuilt runner beside the `atlas` executable (the source tree's `target/<profile>/`).
pub const RUNNER_FILE: &str = "atlas-runner.exe"; // fixed: the binary of `atlas-runner` on Windows
/// The symbol file of the prebuilt runner, next to it.
const RUNNER_SYMBOLS: &str = "atlas_runner.pdb"; // fixed: the name the linker gives the runner's symbols
/// The extension of the game executable on the one target the engine builds.
const EXE_EXTENSION: &str = "exe"; // fixed: Windows x64 executables
/// The extension of the pack beside it.
const PACK_EXTENSION: &str = atlas_runtime::PACK_EXTENSION; // fixed: the runner contract, item 1
/// The folder of the build cache under the user's local data folder.
const CACHE_UNDER_LOCAL: &str = "Atlas/cache"; // fixed: build-system design section 6.1 item 2
/// The folder of the build cache under a Unix cache folder.
const CACHE_UNDER_XDG: &str = "atlas/cache"; // fixed: the XDG naming of the same folder

/// What an export needs of the installed engine.
#[derive(Clone, Debug)]
pub struct Engine {
    /// The prebuilt runner of the target and profile.
    pub runner: PathBuf,
    /// The folder of every project's build cache (`%LOCALAPPDATA%\Atlas\cache`).
    pub cache_base: PathBuf,
    /// The cargo program of a native build (`cargo`, found on the `PATH`).
    pub cargo: OsString,
    /// Extra environment for cargo.
    pub cargo_env: Vec<(OsString, OsString)>,
    /// The folders of this machine no shipped executable names.
    pub places: Places,
    /// The threads the imported products are made on; the pack is the same on any number.
    pub threads: usize,
    /// The target folder of a native build instead of the cache's (a test keeps a warm one).
    pub native_target: Option<PathBuf>,
}

impl Engine {
    /// The engine with this runner and cache folder, building native projects with `cargo`.
    #[must_use]
    pub fn new(runner: PathBuf, cache_base: PathBuf) -> Self {
        Self {
            runner,
            cache_base,
            cargo: OsString::from("cargo"),
            cargo_env: Vec::new(),
            places: Places::default(),
            threads: std::thread::available_parallelism().map_or(1, std::num::NonZero::get),
            native_target: None,
        }
    }

    /// The engine this `atlas` belongs to: the runner beside the executable and the cache under
    /// the user's local data folder ([`cache_base_from`] with the process environment).
    ///
    /// # Errors
    /// `ATL-EXPORT-0002` when the executable's folder is unknown; `ATL-EXPORT-0009` when no
    /// cache folder is set.
    pub fn installed() -> Result<Self> {
        let exe =
            std::env::current_exe().map_err(|e| err!(NO_RUNNER, path = RUNNER_FILE, reason = e))?;
        let runner = exe.with_file_name(RUNNER_FILE);
        Ok(Self {
            places: process_places(),
            ..Self::new(runner, process_cache_base()?)
        })
    }
}

/// The folder of every project's build cache, from the environment `var`: `LOCALAPPDATA`
/// `\Atlas\cache` on Windows, else `$XDG_CACHE_HOME/atlas/cache`, else
/// `$HOME/.cache/atlas/cache`.
///
/// # Errors
/// `ATL-EXPORT-0009` when none of the three is set.
pub fn cache_base_from(var: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf> {
    let set = |k: &str| var(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(local) = set("LOCALAPPDATA") {
        return Ok(local.join(CACHE_UNDER_LOCAL));
    }
    if let Some(xdg) = set("XDG_CACHE_HOME") {
        return Ok(xdg.join(CACHE_UNDER_XDG));
    }
    match set("HOME") {
        Some(home) => Ok(home.join(".cache").join(CACHE_UNDER_XDG)),
        None => Err(err!(
            NO_CACHE_FOLDER,
            reason = "none of LOCALAPPDATA, XDG_CACHE_HOME and HOME is set"
        )),
    }
}

/// The only place that reads the build cache's variables of the process environment
/// ([`cache_base_from`] over it); the library entries take the folder as a value.
///
/// # Errors
/// The errors of [`cache_base_from`].
pub fn process_cache_base() -> Result<PathBuf> {
    cache_base_from(|k| std::env::var_os(k))
}

/// The build profile of the prebuilt runner `runner`: cargo and the release store name its folder
/// after the profile (`target/release/`, `runners/<target>/<profile>/`). `None` for a folder that
/// names none of the three (`ci-release`, `bin`).
#[must_use]
pub fn profile_of(runner: &Path) -> Option<BuildProfile> {
    BuildProfile::from_key(runner.parent()?.file_name()?.to_str()?)
}

/// The only files an export of the project `name` writes, sorted: the executable and its pack, and
/// with `symbols` the runner's symbol file. With the preset's `notices` it adds [`NOTICES_FILE`].
#[must_use]
pub fn allowed_files(name: &str, symbols: bool) -> Vec<String> {
    let mut files = vec![
        format!("{name}.{EXE_EXTENSION}"),
        format!("{name}.{PACK_EXTENSION}"),
    ];
    if symbols {
        files.push(RUNNER_SYMBOLS.to_owned());
    }
    files.sort();
    files
}

/// What an export checks besides writing its files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExportOptions {
    /// Refuse files the runner does not show instead of warning about them.
    pub strict: bool,
    /// Run the exported game and compare its result with the project's ([`crate::export_verify`]).
    pub verify: bool,
}

/// Exports the project in `dir` with `preset` and the installed engine ([`Engine::installed`]).
///
/// # Errors
/// The errors of [`Engine::installed`] and [`export_project_with`].
pub fn export_project(dir: &Path, preset: &Preset) -> Result<ExportReport> {
    export_project_with(dir, preset, &Engine::installed()?)
}

/// One file of the export: its name and where its bytes come from.
enum Source {
    Copy(PathBuf),
    Bytes(Vec<u8>),
}

fn write_failed(path: &Path, reason: impl std::fmt::Display) -> atlas_core::AtlasError {
    err!(WRITE_FAILED, path = path.display(), reason = reason)
}

/// The output folder of `preset` for the project in `dir`.
fn out_folder(dir: &Path, preset: &Preset) -> Result<PathBuf> {
    let Some(out) = &preset.out else {
        return Err(err!(NO_OUT, preset = preset.name));
    };
    Ok(dir.join(out))
}

/// Refuses an output folder that holds anything but `names` (the files this export writes): an
/// export never deletes or mixes with a file it did not write. A missing folder is fine.
///
/// # Errors
/// `ATL-EXPORT-0004` naming the first other file, in name order.
pub fn check_out(out: &Path, names: &[String]) -> Result<()> {
    let Ok(entries) = std::fs::read_dir(out) else {
        return Ok(());
    };
    let mut found: Vec<String> = entries
        .filter_map(std::result::Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !names.contains(n))
        .collect();
    found.sort();
    match found.first() {
        Some(file) => Err(err!(OUT_NOT_EMPTY, file = file)),
        None => Ok(()),
    }
}

/// The engine features the reached content needs, sorted: `scripts` for an Atlas script, `lua`
/// for a Lua script, `audio` for a sound or the product of one.
fn needed_features(reached: &Reached) -> Vec<String> {
    let mut features: Vec<String> = Vec::new();
    let products = reached.products.iter().map(|(path, p)| (path, &p.kind));
    for (path, kind) in reached.files.iter().chain(products) {
        let feature = match kind {
            EntryKind::Script
                if Path::new(path.as_str())
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("lua")) =>
            {
                Some("lua")
            }
            EntryKind::Script => Some("scripts"),
            EntryKind::Sound | EntryKind::CookedSound => Some("audio"),
            _ => None,
        };
        if let Some(feature) = feature.filter(|f| !features.iter().any(|g| g == f)) {
            features.push(feature.to_owned());
        }
    }
    features.sort();
    features
}

/// Builds the project's own crate in `dir` with the developer's cargo and returns its binary and
/// the profile cargo built.
fn build_native(
    dir: &Path,
    name: &str,
    preset: &Preset,
    engine: &Engine,
    cache: &Path,
) -> Result<(PathBuf, BuildProfile)> {
    let target = engine
        .native_target
        .clone()
        .unwrap_or_else(|| cache.join("target"));
    let (profile_args, built): (&[&str], BuildProfile) = match preset.profile {
        BuildProfile::Debug => (&[], BuildProfile::Debug),
        BuildProfile::Profiling | BuildProfile::Release => (&["--release"], BuildProfile::Release),
    };
    let mut args: Vec<OsString> = vec!["build".into()];
    args.extend(profile_args.iter().map(OsString::from));
    args.push("--target-dir".into());
    args.push(target.clone().into_os_string());
    let typed = format!(
        "cargo {}",
        args.iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    );
    let mut shipped = flags(&engine.places, &path_sources(dir), &target);
    shipped.push(NATIVE_EXPORT_FLAG.to_owned());
    args.extend(cargo_args(&shipped).into_iter().map(OsString::from));
    let mut command = Command::new(&engine.cargo);
    command
        .args(&args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for name in FLAG_VARIABLES {
        command.env_remove(name);
    }
    for (key, value) in &engine.cargo_env {
        command.env(key, value);
    }
    let status = command.status().map_err(|e| {
        err!(
            NEEDS_COMPILER,
            cargo = engine.cargo.to_string_lossy(),
            reason = e.kind(),
            command = typed,
            folder = dir.display()
        )
    })?;
    if !status.success() {
        return Err(err!(
            NATIVE_BUILD_FAILED,
            command = typed,
            code = status.code().unwrap_or(-1)
        ));
    }
    let binary = target
        .join(TRIPLE)
        .join(built.key())
        .join(format!("{name}.{EXE_EXTENSION}"));
    if binary.is_file() {
        Ok((binary, built))
    } else {
        Err(err!(
            NO_RUNNER,
            path = binary.display(),
            reason = "cargo built the crate but its binary is not there"
        ))
    }
}

/// The manifest of the project in `dir`.
pub(crate) fn read_manifest(dir: &Path) -> Result<Manifest> {
    let path = dir.join(MANIFEST_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        err!(
            atlas_project::errors::PROJECT_IO,
            action = "read",
            path = path.display(),
            reason = e
        )
    })?;
    Manifest::parse(MANIFEST_FILE, &text)
}

/// The content of an export.
struct Content {
    cooked: Cooked,
    not_shown: Vec<NotShown>,
    /// The place that asks for each imported product, by entry.
    reasons: Vec<(String, String)>,
}

/// Builds the project in `dir` into `cache` and cooks what its manifest and the preset's globs
/// reach into a pack whose entry is the manifest's entry scene.
fn build_and_cook(
    dir: &Path,
    preset: &Preset,
    manifest: &Manifest,
    cache: &Path,
    engine: &Engine,
) -> Result<Content> {
    let limits = project_limits(dir)?;
    let project = Project::open(dir)?.with_limits(ProjectLimits {
        max_file_bytes: u64::try_from(limits.max_bytes).unwrap_or(u64::MAX),
        ..ProjectLimits::default()
    });
    let summary = run_in(&project, Mode::Build, &limits, cache)?;
    if let Some((path, message)) = summary.failures.first() {
        return Err(err!(
            BUILD_FAILED,
            count = summary.failures.len(),
            first = format!("{path}: {message}")
        ));
    }
    let mut roots = vec![MANIFEST_FILE.to_owned()];
    for (path, _) in project.stamps()? {
        if included(path.as_str(), &preset.include, &preset.exclude) {
            roots.push(path.as_str().to_owned());
        }
    }
    let root_refs: Vec<&str> = roots.iter().map(String::as_str).collect();
    let animators = Animators::default();
    let set = ImporterSet::standard();
    let sounds = ActionSounds::of(&manifest.name, dir, &engine.cache_base);
    let rules = ImportRules::new(&set).with_sounds(&sounds);
    let mut reached = reach_products(
        &project,
        &root_refs,
        &[&animators, &rules],
        &limits,
        &packed,
    )?;
    let built = BuildProducts::open(
        &project,
        &cache.join(CACHE_DIRS[0]),
        &cache.join(CACHE_DIRS[1]).join("manifest.txt"),
    )?;
    let pack_manifest = PackManifest {
        engine_version: env!("CARGO_PKG_VERSION").to_owned(),
        entry_scene: manifest.entry_scene.clone(),
        seed: RUN_SEED,
        tick_rate: RATE_HZ,
        features: needed_features(&reached),
    };
    let mut products = ExportProducts::new(&project, &set, built, &sounds);
    let not_shown = products.add_animations(animators, &mut reached);
    let cooked = cook_on(
        &reached,
        &products,
        pack_manifest,
        &JobSystem::new(engine.threads)?,
    )?;
    let reasons = reached
        .products
        .into_iter()
        .map(|(entry, product)| (entry.as_str().to_owned(), product.reason))
        .collect();
    Ok(Content {
        cooked,
        not_shown,
        reasons,
    })
}

/// Writes `files` into `out` (made if missing) and returns each name with its size.
fn write_files(out: &Path, files: Vec<(String, Source)>) -> Result<Vec<(String, u64)>> {
    std::fs::create_dir_all(out).map_err(|e| write_failed(out, e))?;
    let mut written = Vec::with_capacity(files.len());
    for (name, source) in files {
        let path = out.join(&name);
        let size = match source {
            Source::Copy(from) => {
                std::fs::copy(&from, &path).map_err(|e| write_failed(&path, e))?
            }
            Source::Bytes(bytes) => {
                atlas_core::fs::write_atomically(&path, &bytes)
                    .map_err(|e| write_failed(&path, e))?;
                bytes.len() as u64
            }
        };
        written.push((name, size));
    }
    Ok(written)
}

/// Why `executable` is not fit to ship: the runtime it needs, the user's folder or the project's
/// in it.
fn executable_faults(dir: &Path, executable: &[u8], places: &Places) -> Vec<String> {
    let project = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut paths: Vec<&Path> = places.home.as_deref().into_iter().collect();
    if places
        .home
        .as_deref()
        .is_some_and(|home| !project.starts_with(home))
    {
        paths.push(&project);
    }
    faults(executable, &paths)
}

/// Exports the project in `dir` with `preset` and `engine` into the preset's output folder
/// (relative to `dir` unless absolute; the command line gives it as `--out`).
///
/// # Errors
/// `ATL-EXPORT-0001` for a target other than windows-x64; `ATL-EXPORT-0003` without an output
/// folder; the errors of opening the project and its manifest; `ATL-EXPORT-0007` when a document
/// has problems; the errors of the cook step (`ATL-PACK-0007` for a missing reference);
/// `ATL-EXPORT-0002` for a missing runner or symbol file; `ATL-EXPORT-0005` and `0006` for a
/// native build; `ATL-EXPORT-0004` when the output folder holds other files; `ATL-EXPORT-0008`
/// when a file cannot be written; `ATL-EXPORT-0013` for an executable and `ATL-EXPORT-0014` for
/// an icon the game's identity cannot be made of. Nothing is written before the last two checks pass.
pub fn export_project_with(dir: &Path, preset: &Preset, engine: &Engine) -> Result<ExportReport> {
    export_project_checked(dir, preset, engine, &ExportOptions::default())
}

/// [`export_project_with`] with the checks of `options`.
///
/// # Errors
/// The errors of [`export_project_with`]; with `strict` `ATL-EXPORT-0011` when the runner does not
/// show a file of the export (nothing is written); with `verify` `ATL-EXPORT-0012` when the
/// exported game does not run as its project does (its files are left to look at).
pub fn export_project_checked(
    dir: &Path,
    preset: &Preset,
    engine: &Engine,
    options: &ExportOptions,
) -> Result<ExportReport> {
    if preset.target != ExportTarget::WindowsX64 {
        return Err(err!(TARGET_NOT_BUILT, target = preset.target.key()));
    }
    let out = out_folder(dir, preset)?;
    let manifest = read_manifest(dir)?;
    let root = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let cache = cache_folder(&engine.cache_base, &manifest.name, &root, preset.profile);
    let Content {
        cooked,
        not_shown,
        reasons,
    } = build_and_cook(dir, preset, &manifest, &cache, engine)?;
    if options.strict {
        check_strict(&not_shown)?;
    }
    let (method, executable, profile) = if is_native(dir) {
        let (binary, built) = build_native(dir, &manifest.name, preset, engine, &cache)?;
        (Method::Native, binary, Some(built))
    } else {
        let runner = engine.runner.clone();
        let profile = profile_of(&runner);
        (Method::Prebuilt, runner, profile)
    };
    if !executable.is_file() {
        return Err(err!(
            NO_RUNNER,
            path = executable.display(),
            reason = "there is no file"
        ));
    }
    let built = std::fs::read(&executable)
        .map_err(|e| err!(NO_RUNNER, path = executable.display(), reason = e))?;
    let file = format!("{}.{EXE_EXTENSION}", manifest.name);
    let game = identify(dir, &manifest.name, &file, preset, &built)?;
    let found = executable_faults(dir, &game, &engine.places);
    let mut files: Vec<(String, Source)> = vec![
        (file, Source::Bytes(game)),
        (
            format!("{}.{PACK_EXTENSION}", manifest.name),
            Source::Bytes(cooked.pack),
        ),
    ];
    if preset.notices {
        files.push((
            NOTICES_FILE.to_owned(),
            Source::Bytes(RUNNER_NOTICES.as_bytes().to_vec()),
        ));
    }
    if preset.symbols {
        let symbols = executable.with_file_name(RUNNER_SYMBOLS);
        if !symbols.is_file() {
            return Err(err!(
                NO_RUNNER,
                path = symbols.display(),
                reason = "the runner has no symbol file beside it"
            ));
        }
        files.push((RUNNER_SYMBOLS.to_owned(), Source::Copy(symbols)));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let names: Vec<String> = files.iter().map(|(n, _)| n.clone()).collect();
    check_out(&out, &names)?;
    let mut report = ExportReport {
        preset: preset.name.clone(),
        target: preset.target,
        profile,
        preset_profile: preset.profile,
        notices: preset.notices,
        method,
        files: write_files(&out, files)?,
        out,
        entries: cooked
            .entries
            .into_iter()
            .map(|(p, k, s)| (p.as_str().to_owned(), k, s))
            .collect(),
        products: reasons,
        not_shown,
        verified: None,
        faults: found,
        unused: cooked
            .unused
            .iter()
            .map(|p| p.as_str().to_owned())
            .filter(|p| preset.identity.icon.as_ref() != Some(p))
            .collect(),
        cache,
    };
    if options.verify {
        report.verified = Some(verify_export(dir, &report)?);
    }
    Ok(report)
}

/// What [`clean_project`] removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    /// Files removed.
    pub files: u64,
    /// Their bytes.
    pub bytes: u64,
}

/// Counts the files and bytes under `path`.
fn measure(path: &Path, into: &mut Cleaned) {
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    for entry in entries.filter_map(std::result::Result::ok) {
        match entry.file_type() {
            Ok(t) if t.is_dir() => measure(&entry.path(), into),
            Ok(_) => {
                into.files += 1;
                into.bytes += entry.metadata().map_or(0, |m| m.len());
            }
            Err(_) => {}
        }
    }
}

/// Empties the build cache of the project in `dir`: its folder of every profile under
/// `cache_base` and the project's own `.atlas/cache` and `.atlas/build` (`atlas check` and
/// `atlas build` keep theirs there). Nothing else of `.atlas` (notes, history, saves) is touched.
///
/// # Errors
/// The errors of reading the manifest; `ATL-EXPORT-0008` when a folder cannot be removed.
pub fn clean_project(dir: &Path, cache_base: &Path) -> Result<Cleaned> {
    let manifest = read_manifest(dir)?;
    let root = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut folders = vec![project_cache(cache_base, &manifest.name, &root)];
    folders.extend(CACHE_DIRS.iter().map(|d| dir.join(STATE_DIR).join(d)));
    let mut cleaned = Cleaned::default();
    for folder in folders.iter().filter(|f| f.is_dir()) {
        measure(folder, &mut cleaned);
        std::fs::remove_dir_all(folder).map_err(|e| write_failed(folder, e))?;
    }
    Ok(cleaned)
}

/// The exit code of a refused export: 1 when the project is at fault (a document with problems,
/// a missing reference, a crate that does not build, a refused check), 2 when the command could not run.
pub(crate) fn exit_code(error: &atlas_core::AtlasError) -> u8 {
    let project = [
        BAD_ICON.code,
        BUILD_FAILED.code,
        NATIVE_BUILD_FAILED.code,
        STRICT_NOT_SHOWN.code,
        VERIFY_FAILED.code,
        atlas_assets::errors::COOK_UNRESOLVED.code,
    ];
    if project.contains(&error.code()) {
        1
    } else {
        2
    }
}

/// The preset `atlas export` uses: the project's (the first, or the default), its folder replaced by
/// `out` when given and its notices turned on by `notices`.
pub(crate) fn command_preset(
    dir: &Path,
    name: Option<&str>,
    out: Option<PathBuf>,
    notices: bool,
) -> Result<Preset> {
    let mut preset = atlas_project::export_preset(dir, name)?;
    if let Some(out) = out {
        preset.out = Some(out.to_string_lossy().into_owned());
    }
    preset.notices |= notices;
    Ok(preset)
}

/// `atlas export [folder] [--preset <name>] [--out <dir>] [--notices] [--strict] [--verify]`:
/// [`command_preset`] exported with the installed engine.
pub(crate) fn export_command(
    dir: &Path,
    preset: Option<&str>,
    out: Option<PathBuf>,
    notices: bool,
    options: ExportOptions,
) -> Outcome {
    let result = command_preset(dir, preset, out, notices)
        .and_then(|preset| export_project_checked(dir, &preset, &Engine::installed()?, &options));
    match result {
        Ok(report) => Outcome {
            code: 0,
            stdout: report.lines(),
            stderr: Vec::new(),
        },
        Err(error) => Outcome {
            code: exit_code(&error),
            stdout: Vec::new(),
            stderr: vec![format!("error: {error}")],
        },
    }
}

/// `atlas clean [folder]`: [`clean_project`] under the user's cache folder.
pub(crate) fn clean_command(dir: &Path) -> Outcome {
    match process_cache_base().and_then(|base| clean_project(dir, &base)) {
        Ok(cleaned) => Outcome {
            code: 0,
            stdout: vec![format!(
                "atlas clean: removed {} files ({} bytes)",
                cleaned.files, cleaned.bytes
            )],
            stderr: Vec::new(),
        },
        Err(error) => refused(&error),
    }
}
