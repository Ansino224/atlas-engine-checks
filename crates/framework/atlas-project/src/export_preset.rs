//! The export presets of a project (build-system design, sections 6 and 6.1, EX-4): named
//! recipes in the project's `export.atl` that `atlas export --preset`, the MCP command
//! `project.export` and the Studio share, the content globs of a preset, and the folder of the
//! build cache outside the project.
//!
//! ```text
//! //! atlas export 2
//! {
//!   presets: [
//!     { name: "Windows x64", target: "windows-x64", profile: "release", out: "dist",
//!       include: ["extra/**"], exclude: ["extra/drafts/*"], symbols: false,
//!       notices: false,
//!       identity: { icon: "art/icon.png", company: "Acme", copyright: "Copyright 2026 Acme",
//!         product: "Fall Game", version: "1.2.0" } },
//!   ],
//! }
//! ```
//!
//! `package: "zip"` and `sign: true` are optional fields of version 2 (EXP-H, 2026-12-18), written
//! only when set: a zip of the export beside it, and the signing hook, whose command is in the
//! environment (`ATLAS_SIGN_COMMAND`), never in the project.
//!
//! `name` and `target` are required; `profile` is `release`, `out` none (the command line gives
//! it), the globs empty, `symbols` and `notices` off by default (`notices` since 2026-12-02, an
//! optional field of version 1). `identity` and each of its fields are optional (version 2,
//! 2026-12-03, EXP-D; a version 1 file loads without one): what the exported executable says it is
//! ([`GameIdentity`]), else the project's name and the engine's icon. A project without the file has one preset,
//! [`Preset::default`] (`Windows x64`, release).
//!
//! Globs are project paths with `/`: `*` is any run of characters inside one segment, `?` one
//! character, and a `**` segment any number of segments (none included).

use std::path::{Path, PathBuf};

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, to_text, Document, Limits};
use atlas_history::Hash;
use atlas_reflect::Value;

use crate::errors::{BAD_EXPORT_PRESET, PROJECT_IO, RETIRED_TARGET, UNKNOWN_PRESET};
use crate::export_identity::{self, GameIdentity};
use crate::log_settings::{read_log, LogSettings};

/// Where the presets live in a project.
pub const EXPORT_FILE: &str = "export.atl"; // fixed: the design's file of export presets (EX-4)
/// The version of the presets file this build reads; a newer one is refused.
pub const EXPORT_VERSION: u32 = 2; // fixed: the presets schema; a change is a format upgrade
/// The document type of the presets file.
const DOC_TYPE: &str = "export"; // fixed: the header type of the presets file
/// The name of the preset of a project without `export.atl`.
pub const DEFAULT_PRESET: &str = "Windows x64"; // fixed: the one target the engine builds today
/// The longest preset name.
const MAX_NAME: usize = 64; // fixed: a name fits a menu row and a command line
/// The longest glob.
const MAX_GLOB: usize = 256; // fixed: longer than any project path pattern a person writes
/// The fields of a preset.
const FIELDS: [&str; 12] = [
    "name", "target", "profile", "out", "include", "exclude", "symbols", "notices", "identity",
    "log", "package", "sign",
]; // fixed: the v1 fields of the design (EX-4), the identity of v2 (EXP-D), its optional log (LOG-2), package and sign (EXP-H)
/// The fields of version 1: without the identity and the fields after it.
const FIELDS_V1: usize = 8; // fixed: what version 1 reads
/// The target of 32-bit Windows, which files from before ADR 0049 may name.
const RETIRED_TARGET_KEY: &str = "windows-x86"; // fixed: ADR 0049, no 32-bit x86
/// The number of hexadecimal digits of the folder hash in a cache folder name.
const ID_DIGITS: usize = 16; // fixed: 64 bits, no collision between one person's projects

/// The platform and architecture an export is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportTarget {
    /// Windows on x86-64 (tier 1, the one the engine builds today).
    WindowsX64,
    /// Windows on ARM64.
    WindowsArm64,
    /// The web.
    Web,
}

impl ExportTarget {
    /// Every target, in the order of the design.
    pub const ALL: [Self; 3] = [Self::WindowsX64, Self::WindowsArm64, Self::Web]; // fixed: the targets of the design (section 6)

    /// The name in `export.atl` (`windows-x64`).
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::WindowsX64 => "windows-x64",
            Self::WindowsArm64 => "windows-arm64",
            Self::Web => "web",
        }
    }

    /// The target named `key`.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.key() == key)
    }
}

/// The error for the target `key` written at `place` when the engine no longer builds it (32-bit
/// Windows, ADR 0049): `ATL-PROJECT-0052`, which says what to use instead. `None` for any other
/// name.
#[must_use]
pub fn retired_target(key: &str, place: &str) -> Option<AtlasError> {
    (key == RETIRED_TARGET_KEY).then(|| err!(RETIRED_TARGET, target = key, place = place))
}

/// What an export writes besides its folder of files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Package {
    /// The files alone.
    #[default]
    Folder,
    /// The files and a zip of them, `<name>-<version>-<target>.zip`.
    Zip,
}

impl Package {
    /// The name in `export.atl` (`zip`).
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::Zip => "zip",
        }
    }
}

/// How the game is compiled: symbols, checks and optimisation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildProfile {
    /// Checks and symbols, little optimisation.
    Debug,
    /// Optimised, with the profiler's symbols.
    Profiling,
    /// Optimised and stripped: what ships.
    Release,
}

impl BuildProfile {
    /// Every profile.
    pub const ALL: [Self; 3] = [Self::Debug, Self::Profiling, Self::Release]; // fixed: the profiles of the design

    /// The name in `export.atl` and in the cache folder (`release`).
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Profiling => "profiling",
            Self::Release => "release",
        }
    }

    /// The profile named `key`.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == key)
    }
}

/// One named export recipe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preset {
    /// The name `--preset` gives.
    pub name: String,
    /// The platform and architecture.
    pub target: ExportTarget,
    /// The build profile.
    pub profile: BuildProfile,
    /// The output folder, relative to the project folder unless absolute; none when the caller
    /// gives it.
    pub out: Option<String>,
    /// Globs of project files packed besides what the entry scene reaches.
    pub include: Vec<String>,
    /// Globs of project files that `include` leaves out.
    pub exclude: Vec<String>,
    /// Ship the runner's symbol file next to the executable.
    pub symbols: bool,
    /// Write the third-party licence notices beside the game.
    pub notices: bool,
    /// What the exported executable says it is.
    pub identity: GameIdentity,
    /// The log fields laid over the project's (an optional field of version 2, LOG-2).
    pub log: LogSettings,
    /// What the export writes besides its files.
    pub package: Package,
    /// Have the executable signed by the command of the environment (yes or no only).
    pub sign: bool,
}

impl Default for Preset {
    /// [`DEFAULT_PRESET`]: Windows x64, release, no globs, no symbols, no notices, no folder.
    fn default() -> Self {
        Self {
            name: DEFAULT_PRESET.to_owned(),
            target: ExportTarget::WindowsX64,
            profile: BuildProfile::Release,
            out: None,
            include: Vec::new(),
            exclude: Vec::new(),
            symbols: false,
            notices: false,
            identity: GameIdentity::default(),
            log: LogSettings::default(),
            package: Package::Folder,
            sign: false,
        }
    }
}

/// Whether `glob` is a pattern of project paths: 1 to [`MAX_GLOB`] characters, `/` separators,
/// no empty, `.` or `..` segment, no leading `/`, no `\` and no control character.
pub(crate) fn valid_glob(glob: &str) -> bool {
    !glob.is_empty()
        && glob.len() <= MAX_GLOB
        && !glob.contains('\\')
        && !glob.chars().any(char::is_control)
        && glob
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
}

/// Whether the segment `text` matches the segment pattern `pattern` (`*` and `?`).
fn segment_matches(pattern: &[char], text: &[char]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some(('*', rest)) => (0..=text.len()).any(|skip| {
            text.get(skip..)
                .is_some_and(|tail| segment_matches(rest, tail))
        }),
        Some(('?', rest)) => text
            .split_first()
            .is_some_and(|(_, tail)| segment_matches(rest, tail)),
        Some((c, rest)) => text
            .split_first()
            .is_some_and(|(first, tail)| first == c && segment_matches(rest, tail)),
    }
}

fn segments_match(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|skip| {
            path.get(skip..)
                .is_some_and(|tail| segments_match(rest, tail))
        }),
        Some((first, rest)) => path.split_first().is_some_and(|(segment, tail)| {
            let first: Vec<char> = first.chars().collect();
            let segment: Vec<char> = segment.chars().collect();
            segment_matches(&first, &segment) && segments_match(rest, tail)
        }),
    }
}

/// Whether the project path `path` matches the glob `pattern` (see the module documentation).
#[must_use]
pub fn glob_matches(pattern: &str, path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let pattern: Vec<&str> = pattern.split('/').collect();
    let path: Vec<&str> = path.split('/').collect();
    segments_match(&pattern, &path)
}

/// Whether `path` matches one of `include` and none of `exclude`.
#[must_use]
pub fn included(path: &str, include: &[String], exclude: &[String]) -> bool {
    include.iter().any(|g| glob_matches(g, path)) && !exclude.iter().any(|g| glob_matches(g, path))
}

/// The cache folder of every profile of the project named `name` in the folder `root`, under
/// `base` (`%LOCALAPPDATA%\Atlas\cache` for the command line): `<name>-<id>`, where the id is the
/// first 16 hexadecimal digits of the SHA-256 of the folder path, so two projects of one name
/// never share a cache and the same folder always finds its own.
#[must_use]
pub fn project_cache(base: &Path, name: &str, root: &Path) -> PathBuf {
    let hash = Hash::of(root.to_string_lossy().as_bytes()).to_string();
    let id = hash.get(..ID_DIGITS).unwrap_or(&hash);
    base.join(format!("{name}-{id}"))
}

/// The cache folder of one profile of a project: [`project_cache`] and the profile's name.
#[must_use]
pub fn cache_folder(base: &Path, name: &str, root: &Path, profile: BuildProfile) -> PathBuf {
    project_cache(base, name, root).join(profile.key())
}

/// The fields of the struct `value` at `at`, refusing a field not in `allowed`.
pub(crate) fn fields<'a>(
    value: &'a Value,
    allowed: &[&str],
    at: &str,
    bad: &dyn Fn(&str, &str) -> AtlasError,
) -> Result<&'a [(String, Value)]> {
    let Value::Struct(fields) = value else {
        return Err(bad(at, "it must be a struct"));
    };
    if let Some((name, _)) = fields.iter().find(|(n, _)| !allowed.contains(&n.as_str())) {
        let key = if at.is_empty() {
            name.clone()
        } else {
            format!("{at}.{name}")
        };
        return Err(bad(&key, "this field is not part of an export preset"));
    }
    Ok(fields)
}

fn globs(value: &Value, at: &str, bad: &dyn Fn(&str, &str) -> AtlasError) -> Result<Vec<String>> {
    let Value::List(items) = value else {
        return Err(bad(at, "it must be a list of project path globs"));
    };
    items
        .iter()
        .enumerate()
        .map(|(i, item)| match item {
            Value::Str(glob) if valid_glob(glob) => Ok(glob.clone()),
            _ => Err(bad(
                &format!("{at}[{i}]"),
                "a glob is a project path with `/`, `*`, `?` and `**`, without `..`",
            )),
        })
        .collect()
}

/// The name and the preset of an entry of the list, at `at`. The preset is an error of its own when
/// its target is a retired one ([`retired_target`]), so the others of the file still work.
fn preset(
    file: &str,
    value: &Value,
    allowed: &[&str],
    at: &str,
    bad: &dyn Fn(&str, &str) -> AtlasError,
) -> Result<(String, Result<Preset>)> {
    let fields = fields(value, allowed, at, bad)?;
    let get = |n: &str| fields.iter().find(|(k, _)| k == n).map(|(_, v)| v);
    let key = |n: &str| format!("{at}.{n}");
    let name = match get("name") {
        Some(Value::Str(name))
            if !name.is_empty()
                && name.chars().count() <= MAX_NAME
                && !name.chars().any(char::is_control) =>
        {
            name.clone()
        }
        _ => {
            return Err(bad(
                &key("name"),
                "a preset needs its name as text of 1 to 64 characters",
            ))
        }
    };
    let target = match get("target") {
        Some(Value::Str(target)) => {
            if let Some(error) = retired_target(target, &format!("{file}: {}", key("target"))) {
                return Ok((name, Err(error)));
            }
            ExportTarget::from_key(target)
        }
        _ => None,
    }
    .ok_or_else(|| {
        bad(
            &key("target"),
            "a target is windows-x64, windows-arm64 or web",
        )
    })?;
    let profile = match get("profile") {
        None => BuildProfile::Release,
        Some(Value::Str(profile)) => BuildProfile::from_key(profile)
            .ok_or_else(|| bad(&key("profile"), "a profile is debug, profiling or release"))?,
        Some(_) => {
            return Err(bad(
                &key("profile"),
                "a profile is debug, profiling or release",
            ))
        }
    };
    let out = match get("out") {
        None => None,
        Some(Value::Str(out)) if !out.is_empty() => Some(out.clone()),
        Some(_) => return Err(bad(&key("out"), "the output folder is a path as text")),
    };
    let package = match get("package") {
        None => Package::Folder,
        Some(Value::Str(key)) if key == "folder" => Package::Folder,
        Some(Value::Str(key)) if key == "zip" => Package::Zip,
        Some(_) => return Err(bad(&key("package"), "a package is folder or zip")),
    };
    let list = |n: &str| get(n).map_or(Ok(Vec::new()), |v| globs(v, &key(n), bad));
    let switch = |n: &str| match get(n) {
        None => Ok(false),
        Some(Value::Bool(on)) => Ok(*on),
        Some(_) => Err(bad(&key(n), "it must be true or false")),
    };
    let preset = Preset {
        name: name.clone(),
        target,
        profile,
        out,
        include: list("include")?,
        exclude: list("exclude")?,
        symbols: switch("symbols")?,
        notices: switch("notices")?,
        identity: match get("identity") {
            None => GameIdentity::default(),
            Some(identity) => export_identity::read(identity, &key("identity"), bad)?,
        },
        log: match get("log") {
            None => LogSettings::default(),
            Some(log) => read_log(log, &key("log"), bad)?,
        },
        package,
        sign: switch("sign")?,
    };
    Ok((name, Ok(preset)))
}

/// The presets of the text `text` (read from `file`), in their order.
///
/// # Errors
/// The parse error of the document (`ATL-FORMAT-0007` when it is newer than this build);
/// `ATL-PROJECT-0031` naming the key for another document type, an unknown field, an empty list,
/// a missing or bad name, target or profile, a bad folder, glob or switch, or a name used
/// twice; `ATL-PROJECT-0052` when one preset has a retired target ([`retired_target`]): the list
/// is never given without it, so a program that writes the list back cannot drop a preset.
pub fn export_presets_of(file: &str, text: &str) -> Result<Vec<Preset>> {
    named_presets(file, text)?
        .into_iter()
        .map(|(_, preset)| preset)
        .collect()
}

/// Every entry of the text `text` in its order ([`preset`]).
fn named_presets(file: &str, text: &str) -> Result<Vec<(String, Result<Preset>)>> {
    let bad = |key: &str, reason: &str| -> AtlasError {
        err!(BAD_EXPORT_PRESET, file = file, key = key, reason = reason)
    };
    let document = parse(file, text, &Limits::default())?;
    document.expect_version(file, EXPORT_VERSION)?;
    if document.header.doc_type != DOC_TYPE {
        return Err(bad("(header)", "the document type must be export"));
    }
    let top = fields(&document.value, &["presets"], "", &bad)?;
    let Some(Value::List(items)) = top.iter().find(|(k, _)| k == "presets").map(|(_, v)| v) else {
        return Err(bad("presets", "it must be a list of presets"));
    };
    if items.is_empty() {
        return Err(bad("presets", "the list needs at least one preset"));
    }
    let allowed = match document.header.version {
        1 => &FIELDS[..FIELDS_V1],
        _ => &FIELDS[..],
    };
    let mut out: Vec<(String, Result<Preset>)> = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let at = format!("presets[{i}]");
        let read = preset(file, item, allowed, &at, &bad)?;
        if out.iter().any(|(name, _)| *name == read.0) {
            return Err(bad(
                &format!("{at}.name"),
                "the name is used by an earlier preset",
            ));
        }
        out.push(read);
    }
    Ok(out)
}

fn text_list(items: &[String]) -> Value {
    Value::List(items.iter().map(|s| Value::Str(s.clone())).collect())
}

/// The canonical text of `presets`.
///
/// # Errors
/// The error of the writer (never for presets in practice).
pub fn export_presets_text(presets: &[Preset]) -> Result<String> {
    let list = presets
        .iter()
        .map(|p| {
            let mut fields = vec![
                ("name".to_owned(), Value::Str(p.name.clone())),
                ("target".to_owned(), Value::Str(p.target.key().to_owned())),
                ("profile".to_owned(), Value::Str(p.profile.key().to_owned())),
            ];
            if let Some(out) = &p.out {
                fields.push(("out".to_owned(), Value::Str(out.clone())));
            }
            fields.push(("include".to_owned(), text_list(&p.include)));
            fields.push(("exclude".to_owned(), text_list(&p.exclude)));
            fields.push(("symbols".to_owned(), Value::Bool(p.symbols)));
            fields.push(("notices".to_owned(), Value::Bool(p.notices)));
            if let Some(identity) = export_identity::value(&p.identity) {
                fields.push(("identity".to_owned(), identity));
            }
            if let Some(log) = p.log.value() {
                fields.push(("log".to_owned(), log));
            }
            if p.package != Package::Folder {
                fields.push(("package".to_owned(), Value::Str(p.package.key().to_owned())));
            }
            if p.sign {
                fields.push(("sign".to_owned(), Value::Bool(true)));
            }
            Value::Struct(fields)
        })
        .collect();
    let value = Value::Struct(vec![("presets".to_owned(), Value::List(list))]);
    to_text(&Document::new(DOC_TYPE, EXPORT_VERSION, value))
}

/// The preset `name` of the project in `dir` (the first one when `name` is `None`). A project
/// without `export.atl` has [`Preset::default`] only.
///
/// # Errors
/// `ATL-PROJECT-0005` when the file exists but cannot be read; the errors of
/// [`export_presets_of`], where a retired target refuses only the preset that has it;
/// `ATL-PROJECT-0032` listing the presets when none has the name.
pub fn export_preset(dir: &Path, name: Option<&str>) -> Result<Preset> {
    let path = dir.join(EXPORT_FILE);
    let presets = match std::fs::read_to_string(&path) {
        Ok(text) => named_presets(EXPORT_FILE, &text)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            vec![(DEFAULT_PRESET.to_owned(), Ok(Preset::default()))]
        }
        Err(e) => {
            return Err(err!(
                PROJECT_IO,
                action = "read",
                path = path.display(),
                reason = e
            ))
        }
    };
    let known: Vec<&str> = presets.iter().map(|(name, _)| name.as_str()).collect();
    let unknown = err!(
        UNKNOWN_PRESET,
        name = name.unwrap_or_default(),
        known = known.join(", ")
    );
    presets
        .into_iter()
        .find(|(known, _)| name.is_none_or(|name| known == name))
        .map_or(Err(unknown), |(_, preset)| preset)
}
