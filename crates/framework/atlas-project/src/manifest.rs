//! The project manifest: a typed `.atl` document of type `project`.
//!
//! ```text
//! //! atlas project 1
//! {
//!   name: "arena",
//!   id: "arena-0123456789abcdef",
//!   engine_api: "0.1..0.2",
//!   trust: "full",
//!   entry_scene: "scenes/main.atl",
//!   settings: "settings.atl",
//! }
//! ```
//!
//! The `id` tells this game from another one of the same name (RR-26): it is made with the project,
//! no rename changes it, and what a person saves goes in the folder it names
//! ([`Manifest::data_folder`]). A project made before there were ids has none: it runs, and
//! is not exported until it has one ([`Manifest::require_id`]).

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, to_text, Document, Limits};
use atlas_reflect::Value;

use crate::create::new_project_id;
use crate::errors::{BAD_ENGINE_API, MANIFEST_INVALID, NO_GAME_ID};

/// The manifest file at the project root.
pub const MANIFEST_FILE: &str = "project.atl"; // fixed: the name of the manifest file
const DOC_TYPE: &str = "project"; // fixed: the document type of the manifest
const VERSION: u32 = 1; // fixed: the manifest schema version
pub(crate) const MAX_NAME: usize = 64; // fixed: longest project name and id
const MAX_PATH: usize = 256; // fixed: longest project path
const MAX_BYTES: usize = 64 << 10; // fixed: a manifest is small; refuse more before parsing
const KEYS: [&str; 7] = [
    "name",
    "id",
    "old_name",
    "engine_api",
    "trust",
    "entry_scene",
    "settings",
]; // fixed: the schema keys
const DEFAULT_API: EngineApi = EngineApi {
    min: ApiVersion { major: 0, minor: 1 },
    max: ApiVersion { major: 0, minor: 2 },
}; // fixed: the engine API this build targets
const DEFAULT_SCENE: &str = "scenes/main.atl"; // fixed: where a new project keeps its entry scene
const DEFAULT_SETTINGS: &str = "settings.atl"; // fixed: where a new project keeps its settings

fn invalid(file: &str, reason: impl std::fmt::Display) -> AtlasError {
    err!(MANIFEST_INVALID, file = file, reason = reason)
}

/// `major.minor` of the engine API.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ApiVersion {
    /// Major.
    pub major: u32,
    /// Minor.
    pub minor: u32,
}

impl ApiVersion {
    fn parse(text: &str) -> Option<Self> {
        let (major, minor) = text.split_once('.')?;
        let number = |s: &str| {
            if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            s.parse::<u32>().ok()
        };
        Some(Self {
            major: number(major)?,
            minor: number(minor)?,
        })
    }
}

/// A half-open range of engine API versions, written `0.1..0.2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineApi {
    /// Lowest version accepted.
    pub min: ApiVersion,
    /// First version not accepted.
    pub max: ApiVersion,
}

impl EngineApi {
    /// Reads `A.B..C.D`.
    ///
    /// # Errors
    /// `ATL-PROJECT-0002`.
    pub fn parse(text: &str) -> Result<Self> {
        let bad = |reason: &str| err!(BAD_ENGINE_API, text = text, reason = reason);
        let (min, max) = text
            .split_once("..")
            .ok_or_else(|| bad("expected MIN..MAX"))?;
        let min = ApiVersion::parse(min).ok_or_else(|| bad("MIN is not major.minor"))?;
        let max = ApiVersion::parse(max).ok_or_else(|| bad("MAX is not major.minor"))?;
        if min >= max {
            return Err(bad("MIN must be lower than MAX"));
        }
        Ok(Self { min, max })
    }

    /// Whether `version` is inside the range.
    #[must_use]
    pub fn contains(&self, version: ApiVersion) -> bool {
        self.min <= version && version < self.max
    }
}

impl std::fmt::Display for EngineApi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}.{}..{}.{}",
            self.min.major, self.min.minor, self.max.major, self.max.minor
        )
    }
}

/// Whether the project may carry native code (ADR 0041, decision 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    /// Native project crates are allowed.
    Full,
    /// Native code is refused.
    Locked,
}

/// The refusal of a project `name` without an id, with the lines that give it the id `id`.
#[must_use]
pub fn no_game_id(name: &str, id: &str) -> AtlasError {
    err!(
        NO_GAME_ID,
        file = MANIFEST_FILE,
        name = name,
        id = format!("id: \"{id}\","),
        old_name = format!("old_name: \"{name}\",")
    )
}

/// The project manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// Project name.
    pub name: String,
    /// What tells this game from another one of the same name (RR-26), never changed; `None` for a
    /// project made before there were ids.
    pub id: Option<String>,
    /// The name of a project that got its id later, as it was then: where its people's data is.
    pub old_name: Option<String>,
    /// Engine API range the project accepts.
    pub engine_api: EngineApi,
    /// Trust level.
    pub trust: Trust,
    /// Path of the entry scene.
    pub entry_scene: String,
    /// Path of the settings document.
    pub settings: String,
}

/// The marks a name may hold besides letters, digits and the space: none is reserved by
/// Windows, none is a separator or a pattern on any system.
const MARKS: &str = "_-.,()[]'&+!#"; // fixed: PJ-1, the punctuation of everyday file names
/// The device names Windows reserves, whatever follows the first dot (`con.atl` is no file).
const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
]; // fixed: the reserved names of the Windows file system
/// Letters and digits that normalisation form C (NFC) writes another way: the combining marks
/// (a letter and its accent are one letter in NFC), the Hangul jamo (one syllable), the
/// singletons and the letters excluded from composition (Unicode `CompositionExclusions.txt`
/// and the canonical singletons of `UnicodeData.txt`). A name holding one is refused, so a name
/// that passes is written one way only. Whole blocks are taken where that is simpler (the jamo,
/// the compatibility ideographs): a few letters NFC keeps are refused with them.
const NOT_NFC: [(char, char); 64] = [
    ('\u{300}', '\u{36f}'),
    ('\u{374}', '\u{374}'),
    ('\u{958}', '\u{95f}'),
    ('\u{9dc}', '\u{9dd}'),
    ('\u{9df}', '\u{9df}'),
    ('\u{a33}', '\u{a33}'),
    ('\u{a36}', '\u{a36}'),
    ('\u{a59}', '\u{a5b}'),
    ('\u{a5e}', '\u{a5e}'),
    ('\u{b5c}', '\u{b5d}'),
    ('\u{f43}', '\u{f43}'),
    ('\u{f4d}', '\u{f4d}'),
    ('\u{f52}', '\u{f52}'),
    ('\u{f57}', '\u{f57}'),
    ('\u{f5c}', '\u{f5c}'),
    ('\u{f69}', '\u{f69}'),
    ('\u{f73}', '\u{f73}'),
    ('\u{f75}', '\u{f76}'),
    ('\u{f78}', '\u{f78}'),
    ('\u{f81}', '\u{f81}'),
    ('\u{f93}', '\u{f93}'),
    ('\u{f9d}', '\u{f9d}'),
    ('\u{fa2}', '\u{fa2}'),
    ('\u{fa7}', '\u{fa7}'),
    ('\u{fac}', '\u{fac}'),
    ('\u{fb9}', '\u{fb9}'),
    ('\u{1100}', '\u{11ff}'),
    ('\u{1ab0}', '\u{1aff}'),
    ('\u{1dc0}', '\u{1dff}'),
    ('\u{1f71}', '\u{1f71}'),
    ('\u{1f73}', '\u{1f73}'),
    ('\u{1f75}', '\u{1f75}'),
    ('\u{1f77}', '\u{1f77}'),
    ('\u{1f79}', '\u{1f79}'),
    ('\u{1f7b}', '\u{1f7b}'),
    ('\u{1f7d}', '\u{1f7d}'),
    ('\u{1fbb}', '\u{1fbb}'),
    ('\u{1fbe}', '\u{1fbe}'),
    ('\u{1fc9}', '\u{1fc9}'),
    ('\u{1fcb}', '\u{1fcb}'),
    ('\u{1fd3}', '\u{1fd3}'),
    ('\u{1fdb}', '\u{1fdb}'),
    ('\u{1fe3}', '\u{1fe3}'),
    ('\u{1feb}', '\u{1feb}'),
    ('\u{1ff9}', '\u{1ff9}'),
    ('\u{1ffb}', '\u{1ffb}'),
    ('\u{20d0}', '\u{20ff}'),
    ('\u{2126}', '\u{2126}'),
    ('\u{212a}', '\u{212b}'),
    ('\u{a960}', '\u{a97f}'),
    ('\u{d7b0}', '\u{d7ff}'),
    ('\u{f900}', '\u{faff}'),
    ('\u{fb1d}', '\u{fb1d}'),
    ('\u{fb1f}', '\u{fb1f}'),
    ('\u{fb2a}', '\u{fb36}'),
    ('\u{fb38}', '\u{fb3c}'),
    ('\u{fb3e}', '\u{fb3e}'),
    ('\u{fb40}', '\u{fb41}'),
    ('\u{fb43}', '\u{fb44}'),
    ('\u{fb46}', '\u{fb4e}'),
    ('\u{fe20}', '\u{fe2f}'),
    ('\u{1d15e}', '\u{1d164}'),
    ('\u{1d1bb}', '\u{1d1c0}'),
    ('\u{2f800}', '\u{2fa1f}'),
]; // fixed: Unicode normalisation data, the letters NFC writes another way

/// Whether `c` may stand in a path segment: a letter or digit of any language in its NFC form,
/// the space or one of [`MARKS`].
fn path_char(c: char) -> bool {
    (c.is_alphanumeric() && !NOT_NFC.iter().any(|(lo, hi)| (*lo..=*hi).contains(&c)))
        || c == ' '
        || MARKS.contains(c)
}

/// One folder or file name of a path: not `.` or `..`, no space at either end and no dot at its
/// end (Windows drops them, so two names would be one file), and not a reserved device name.
fn valid_segment(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or(segment).trim_end();
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && !segment.starts_with(' ')
        && !segment.ends_with([' ', '.'])
        && !RESERVED.iter().any(|r| stem.eq_ignore_ascii_case(r))
        && segment.chars().all(path_char)
}

/// What a name of a path may hold, as a refusal says it.
pub(crate) const PATH_RULE: &str = "names of letters of any language written as one character each, digits, spaces and `_-.,()[]'&+!#`, no `.` or `..`, no space at either end or dot at the end of a name, and no name Windows reserves such as `con`"; // fixed: the words of valid_path

/// A scene or settings path: relative, `/` between names, ending in `.atl`, at most [`MAX_PATH`]
/// bytes (L-project-19: spaces and letters of any language, written one way).
pub(crate) fn valid_path(path: &str) -> bool {
    path.len() <= MAX_PATH
        && path.strip_suffix(".atl").is_some()
        && path.split('/').all(valid_segment)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

impl Manifest {
    /// A manifest with the defaults for `name`.
    ///
    /// # Errors
    /// `ATL-PROJECT-0001` if the name is not valid.
    pub fn new(name: &str) -> Result<Self> {
        let manifest = Self {
            name: name.to_owned(),
            id: None,
            old_name: None,
            engine_api: DEFAULT_API,
            trust: Trust::Full,
            entry_scene: DEFAULT_SCENE.to_owned(),
            settings: DEFAULT_SETTINGS.to_owned(),
        };
        manifest.validate()?;
        Ok(manifest)
    }

    /// The name of the folder of what a person saves in this game, in the user's data folder: the
    /// id, or the project's name when it has none.
    #[must_use]
    pub fn data_folder(&self) -> &str {
        self.id.as_deref().unwrap_or(&self.name)
    }

    /// Checks that the project has an id: an export needs one (L-runner-11), a run of the project
    /// folder does not.
    ///
    /// # Errors
    /// `ATL-PROJECT-0055` with the lines that give it one (a new id each time).
    pub fn require_id(&self) -> Result<()> {
        match self.id {
            Some(_) => Ok(()),
            None => Err(no_game_id(&self.name, &new_project_id(&self.name))),
        }
    }

    /// Checks every field.
    ///
    /// # Errors
    /// `ATL-PROJECT-0001`.
    pub fn validate(&self) -> Result<()> {
        self.check(MANIFEST_FILE)
    }

    fn check(&self, file: &str) -> Result<()> {
        if !valid_name(&self.name) {
            return Err(invalid(
                file,
                format!(
                    "name `{}` must be 1 to {MAX_NAME} characters of a-z, 0-9, `_` and `-`, not starting with `_` or `-`",
                    self.name
                ),
            ));
        }
        for (key, value) in [("id", &self.id), ("old_name", &self.old_name)] {
            // Each names a folder on the computer of who plays.
            if let Some(bad) = value
                .as_ref()
                .filter(|v| !valid_name(v) || !valid_segment(v))
            {
                return Err(invalid(
                    file,
                    format!(
                        "{key} `{bad}` must be 1 to {MAX_NAME} characters of a-z, 0-9, `_` and `-`, not starting with `_` or `-`, and no name Windows reserves such as `con`"
                    ),
                ));
            }
        }
        if self.old_name.is_some() && self.id.is_none() {
            return Err(invalid(file, "`old_name` needs an `id` beside it"));
        }
        if self.engine_api.min >= self.engine_api.max {
            return Err(invalid(file, "engine_api: MIN must be lower than MAX"));
        }
        for (key, path) in [
            ("entry_scene", &self.entry_scene),
            ("settings", &self.settings),
        ] {
            if !valid_path(path) {
                return Err(invalid(
                    file,
                    format!("{key} `{path}` must be a relative `/` path of at most {MAX_PATH} bytes to an .atl file: {PATH_RULE}"),
                ));
            }
        }
        Ok(())
    }

    /// Reads a manifest.
    ///
    /// # Errors
    /// A format error, or `ATL-PROJECT-0001` / `0002`.
    pub fn parse(file: &str, text: &str) -> Result<Self> {
        let limits = Limits {
            max_bytes: MAX_BYTES,
            ..Limits::default()
        };
        let document = parse(file, text, &limits)?;
        document.expect_version(file, VERSION)?;
        if document.header.doc_type != DOC_TYPE {
            return Err(invalid(
                file,
                format!(
                    "the document type is `{}`, not `{DOC_TYPE}`",
                    document.header.doc_type
                ),
            ));
        }
        let Value::Struct(fields) = &document.value else {
            return Err(invalid(file, "the content must be a struct"));
        };
        if let Some((key, _)) = fields.iter().find(|(key, _)| !KEYS.contains(&key.as_str())) {
            return Err(invalid(file, format!("unknown key `{key}`")));
        }
        let text_of = |key: &str| match document.value.field(key) {
            Some(Value::Str(text)) => Ok(text.as_str()),
            Some(_) => Err(invalid(file, format!("`{key}` must be text"))),
            None => Err(invalid(file, format!("missing key `{key}`"))),
        };
        let optional = |key: &str| {
            let given = document.value.field(key).is_some();
            given.then(|| text_of(key).map(str::to_owned)).transpose()
        };
        let trust = match text_of("trust")? {
            "full" => Trust::Full,
            "locked" => Trust::Locked,
            other => {
                return Err(invalid(
                    file,
                    format!("trust is `{other}`, expected `full` or `locked`"),
                ))
            }
        };
        let manifest = Self {
            name: text_of("name")?.to_owned(),
            id: optional("id")?,
            old_name: optional("old_name")?,
            engine_api: EngineApi::parse(text_of("engine_api")?)?,
            trust,
            entry_scene: text_of("entry_scene")?.to_owned(),
            settings: text_of("settings")?.to_owned(),
        };
        manifest.check(file)?;
        Ok(manifest)
    }

    /// The canonical text.
    ///
    /// # Errors
    /// `ATL-PROJECT-0001` if a field is not valid.
    pub fn to_text(&self) -> Result<String> {
        to_text(&self.document()?)
    }

    /// The text of the manifest written over `old`, the text the file holds now: only what
    /// differs changes, so the comments, blank lines and order a person wrote stay
    /// ([`atlas_format::update_text`], L-format-07).
    ///
    /// # Errors
    /// `ATL-PROJECT-0001` if a field is not valid.
    pub fn text_over(&self, old: &str) -> Result<String> {
        let limits = Limits::default();
        atlas_format::update_text(MANIFEST_FILE, Some(old), &self.document()?, &limits)
    }

    fn document(&self) -> Result<Document> {
        self.validate()?;
        let trust = match self.trust {
            Trust::Full => "full",
            Trust::Locked => "locked",
        };
        let text = |s: &str| Value::Str(s.to_owned());
        let mut fields = vec![("name".to_owned(), text(&self.name))];
        for (key, value) in [("id", &self.id), ("old_name", &self.old_name)] {
            fields.extend(value.as_ref().map(|v| (key.to_owned(), text(v))));
        }
        fields.extend([
            ("engine_api".to_owned(), text(&self.engine_api.to_string())),
            ("trust".to_owned(), text(trust)),
            ("entry_scene".to_owned(), text(&self.entry_scene)),
            ("settings".to_owned(), text(&self.settings)),
        ]);
        Ok(Document::new(DOC_TYPE, VERSION, Value::Struct(fields)))
    }
}
