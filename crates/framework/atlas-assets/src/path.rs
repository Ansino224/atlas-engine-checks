//! Project paths: names of files inside a project, checked once when they are made.

use std::fmt;

use atlas_core::{AtlasError, Diagnostic, Result};

use crate::errors::PATH_NOT_ALLOWED;

/// Longest path, in bytes.
const MAX_LEN: usize = 1024; // fixed: far above any real project path, bounds work on hostile text
/// The folder of machine state that is never part of the project's content.
const STATE_FOLDER: &str = ".atlas"; // fixed: the name the whole toolchain agrees on
/// Names Windows treats as devices whatever the extension.
const DEVICE_NAMES: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
]; // fixed: the reserved device names of Windows

/// A path of a file inside a project: relative, `/`-separated, normal (no `.` or `..` segment, no
/// empty segment), without drive letters, backslashes, control characters or device names, and not
/// inside the `.atlas` folder. The same text means the same file on every system.
///
/// ```
/// use atlas_assets::ProjectPath;
///
/// assert!(ProjectPath::new("assets/rock.atl").is_ok());
/// assert!(ProjectPath::new("../outside.atl").is_err());
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProjectPath(String);

fn refuse(text: &str, reason: &str) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &PATH_NOT_ALLOWED,
        &[
            ("path", text.escape_debug().to_string()),
            ("reason", reason.to_owned()),
        ],
    ))
}

fn segment_problem(segment: &str) -> Option<&'static str> {
    if segment.is_empty() {
        return Some("it has an empty segment");
    }
    if segment == "." || segment == ".." {
        return Some("it has a `.` or `..` segment");
    }
    if segment.ends_with(['.', ' ']) {
        return Some("a segment ends with a dot or a space");
    }
    let stem = segment.split('.').next().unwrap_or("");
    if DEVICE_NAMES.iter().any(|d| stem.eq_ignore_ascii_case(d)) {
        return Some("a segment is a device name");
    }
    None
}

impl ProjectPath {
    /// Checks a text and makes a path of it.
    ///
    /// # Errors
    /// `ATL-ASSET-0003` with the reason.
    pub fn new(text: &str) -> Result<Self> {
        if text.is_empty() {
            return Err(refuse(text, "it is empty"));
        }
        if text.len() > MAX_LEN {
            return Err(refuse(text, "it is longer than 1024 bytes"));
        }
        if text.starts_with('/') {
            return Err(refuse(text, "it is absolute"));
        }
        if text.contains(['\\', ':']) {
            return Err(refuse(text, "it uses a backslash or a colon"));
        }
        if text.chars().any(char::is_control) {
            return Err(refuse(text, "it has a control character"));
        }
        for segment in text.split('/') {
            if let Some(reason) = segment_problem(segment) {
                return Err(refuse(text, reason));
            }
        }
        if text
            .split('/')
            .next()
            .is_some_and(|first| first.eq_ignore_ascii_case(STATE_FOLDER))
        {
            return Err(refuse(text, "the `.atlas` folder holds machine state"));
        }
        Ok(Self(text.to_owned()))
    }

    /// The text, with `/` separators.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The segments, from the top of the project.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }
}

impl fmt::Display for ProjectPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
