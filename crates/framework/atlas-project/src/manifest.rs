//! The project manifest: a typed `.atl` document of type `project`.
//!
//! ```text
//! //! atlas project 1
//! {
//!   name: "arena",
//!   engine_api: "0.1..0.2",
//!   trust: "full",
//!   entry_scene: "scenes/main.atl",
//!   settings: "settings.atl",
//! }
//! ```

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, to_text, Document, Limits};
use atlas_reflect::Value;

use crate::errors::{BAD_ENGINE_API, MANIFEST_INVALID};

/// The manifest file at the project root.
pub const MANIFEST_FILE: &str = "project.atl"; // fixed: the name of the manifest file
const DOC_TYPE: &str = "project"; // fixed: the document type of the manifest
const VERSION: u32 = 1; // fixed: the manifest schema version
const MAX_NAME: usize = 64; // fixed: longest project name
const MAX_PATH: usize = 256; // fixed: longest project path
const MAX_BYTES: usize = 64 << 10; // fixed: a manifest is small; refuse more before parsing
const KEYS: [&str; 5] = ["name", "engine_api", "trust", "entry_scene", "settings"]; // fixed: the schema keys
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

/// The project manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// Project name.
    pub name: String,
    /// Engine API range the project accepts.
    pub engine_api: EngineApi,
    /// Trust level.
    pub trust: Trust,
    /// Path of the entry scene.
    pub entry_scene: String,
    /// Path of the settings document.
    pub settings: String,
}

pub(crate) fn valid_path(path: &str) -> bool {
    path.len() <= MAX_PATH
        && path.strip_suffix(".atl").is_some()
        && path.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        })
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
            engine_api: DEFAULT_API,
            trust: Trust::Full,
            entry_scene: DEFAULT_SCENE.to_owned(),
            settings: DEFAULT_SETTINGS.to_owned(),
        };
        manifest.validate()?;
        Ok(manifest)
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
                    format!("{key} `{path}` must be a relative `/` path of at most {MAX_PATH} characters to an .atl file, with no `.` or `..` segment"),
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
        self.validate()?;
        let trust = match self.trust {
            Trust::Full => "full",
            Trust::Locked => "locked",
        };
        let text = |s: &str| Value::Str(s.to_owned());
        let value = Value::Struct(vec![
            ("name".into(), text(&self.name)),
            ("engine_api".into(), text(&self.engine_api.to_string())),
            ("trust".into(), text(trust)),
            ("entry_scene".into(), text(&self.entry_scene)),
            ("settings".into(), text(&self.settings)),
        ]);
        to_text(&Document::new(DOC_TYPE, VERSION, value))
    }
}
