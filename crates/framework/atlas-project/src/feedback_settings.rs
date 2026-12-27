//! The feedback upload settings of a project: whether `atlas feedback push` sends the agents'
//! notes of `.atlas/feedback/` as GitHub issues (`feedback.upload`, default on, owner decision
//! 2026-11-29) and to which repository (`feedback.repository`, default the engine's,
//! `Ansino224/Atlas-Engine`). Each project sets its own; nothing here changes the engine or
//! another project. Declared once through `atlas-config`, so they appear in the generated
//! settings reference.
//!
//! ```text
//! //! atlas settings 1
//! { feedback: { upload: false, repository: "studio-x/engine-fork" } }
//! ```

use std::path::Path;

use atlas_config::{Apply, Config, Configurable, Scope, Spec};
use atlas_core::{err, AtlasError, Result};
use atlas_reflect::Value;

use crate::errors::BAD_FEEDBACK_SETTING;
use crate::manifest::Manifest;
use crate::settings::{parse_settings, read_settings};

/// The repository notes go to when the project names none.
pub const DEFAULT_REPOSITORY: &str = "Ansino224/Atlas-Engine"; // fixed: the engine's repository (owner decision 2026-11-29)
/// The section of the settings that holds the feedback settings.
const FEEDBACK: &str = "feedback"; // fixed: the settings key prefix of the feedback upload
/// The key of the switch, under [`FEEDBACK`].
const UPLOAD: &str = "upload"; // fixed: the settings key of the switch
/// The key of the repository, under [`FEEDBACK`].
const REPOSITORY: &str = "repository"; // fixed: the settings key of the repository
/// The longest owner of a GitHub repository.
const MAX_OWNER: usize = 39; // fixed: GitHub's limit for a user or organisation name
/// The longest name of a GitHub repository.
const MAX_NAME: usize = 100; // fixed: GitHub's limit for a repository name

/// The feedback settings of a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectFeedback {
    /// Whether `atlas feedback push` (and the end of an MCP session) sends unsent notes.
    pub upload: bool,
    /// `owner/name` of the GitHub repository the notes go to.
    pub repository: String,
}

impl Default for ProjectFeedback {
    /// Upload on, to the engine's repository.
    fn default() -> Self {
        Self {
            upload: true,
            repository: DEFAULT_REPOSITORY.to_owned(),
        }
    }
}

impl Configurable for ProjectFeedback {
    const PREFIX: &'static str = FEEDBACK;

    fn specs() -> Vec<Spec> {
        let d = Self::default();
        vec![
            Spec::new("feedback.upload", d.upload)
                .scope(Scope::Security)
                .apply(Apply::Live)
                .doc("Send the agents' notes of `.atlas/feedback/` as GitHub issues with the person's own `gh` session (`atlas feedback push`, and at the end of an `atlas mcp serve` session); no project file is sent"),
            Spec::new("feedback.repository", d.repository.as_str())
                .scope(Scope::Security)
                .apply(Apply::Live)
                .doc("The GitHub repository the notes go to, as owner/name"),
        ]
    }

    fn read(config: &Config) -> Self {
        let d = Self::default();
        Self {
            upload: config.get_bool("feedback.upload").unwrap_or(d.upload),
            repository: config
                .get_text("feedback.repository")
                .filter(|r| is_repository(r))
                .map_or(d.repository, str::to_owned),
        }
    }
}

/// One part of `owner/name`: 1 to `max` characters, ASCII letters, digits and `extra`, not
/// starting with `-`.
fn is_part(part: &str, max: usize, extra: &[u8]) -> bool {
    !part.is_empty()
        && part.len() <= max
        && !part.starts_with('-')
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || extra.contains(&b))
}

/// Whether `name` is a GitHub repository as `owner/name`: the owner of letters, digits and `-`
/// (at most 39), the name of letters, digits, `-`, `.` and `_` (at most 100, not `.` or `..`),
/// neither starting with `-` (so it is never read as an option of `gh`), with one `/` between.
#[must_use]
pub fn is_repository(name: &str) -> bool {
    match name.split_once('/') {
        Some((owner, repo)) => {
            is_part(owner, MAX_OWNER, b"-")
                && is_part(repo, MAX_NAME, b"-._")
                && !matches!(repo, "." | "..")
        }
        None => false,
    }
}

/// The feedback settings of the settings text `text` (read from `file`): the defaults
/// ([`ProjectFeedback::default`]) with `feedback.upload` and `feedback.repository` where they
/// are set.
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0030` naming the key when `feedback`
/// is not a struct, `feedback.upload` is not true or false, or `feedback.repository` is not a
/// GitHub repository as `owner/name` ([`is_repository`]).
pub fn feedback_settings_of(file: &str, text: &str) -> Result<ProjectFeedback> {
    let bad = |key: &str, reason: &str| -> AtlasError {
        err!(
            BAD_FEEDBACK_SETTING,
            key = key,
            file = file,
            reason = reason
        )
    };
    let mut out = ProjectFeedback::default();
    let document = parse_settings(file, text)?;
    let section = match document.value.field(FEEDBACK) {
        None => return Ok(out),
        Some(s @ Value::Struct(_)) => s,
        Some(_) => return Err(bad(FEEDBACK, "it must be a struct of settings")),
    };
    if let Some(upload) = section.field(UPLOAD) {
        let Value::Bool(upload) = upload else {
            return Err(bad(
                &format!("{FEEDBACK}.{UPLOAD}"),
                "it must be true or false",
            ));
        };
        out.upload = *upload;
    }
    if let Some(repository) = section.field(REPOSITORY) {
        out.repository = match repository {
            Value::Str(r) if is_repository(r) => r.clone(),
            _ => {
                return Err(bad(
                    &format!("{FEEDBACK}.{REPOSITORY}"),
                    "it must be a GitHub repository as owner/name",
                ))
            }
        };
    }
    Ok(out)
}

/// The feedback settings of the project in `dir`: [`feedback_settings_of`] over its settings
/// document, or the defaults when the project has no settings file.
///
/// # Errors
/// `ATL-PROJECT-0005` when the settings file exists but cannot be read; the errors of
/// [`feedback_settings_of`].
pub fn feedback_settings(dir: &Path, manifest: &Manifest) -> Result<ProjectFeedback> {
    match read_settings(dir, manifest)? {
        Some(text) => feedback_settings_of(&manifest.settings, &text),
        None => Ok(ProjectFeedback::default()),
    }
}
