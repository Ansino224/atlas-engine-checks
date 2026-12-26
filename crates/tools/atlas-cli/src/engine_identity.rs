//! The identity of the engine's own executables (WID-2, beta-installer design section 2.4): one
//! table of their names, ids and titles, and `atlas stamp`, which writes the version
//! information, the app icon and the manifest into a release executable with the EXP-D editor; the
//! Hub also gets the icon of the `.atl` files (INS-10).
//! The release step stamps; a development build carries no identity of its own.

use std::path::{Path, PathBuf};

use atlas_core::{err, Result};

use crate::cli::{refused, Command, Outcome};
use crate::document_icon::document_icon_resources;
use crate::errors::{STAMP_FAILED, USAGE};
use crate::icon::app_icon_resources;
use crate::identity::{version_information, Identity, LANGUAGE, MANIFEST_TEXT};
use crate::pe_edit::{edit, Subsystem};
use crate::pe_resources::{Id, Resource, MANIFEST, VERSION};

/// Who publishes the engine, until the publisher name is chosen (IU-5).
pub const COMPANY: &str = "Atlas Engine"; // fixed: design section 2.4 and decision 12

/// An engine executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// `hub\atlas-hub.exe`: the start screen.
    Hub,
    /// `engines\<version>\atlas-studio.exe`: a project window.
    Studio,
    /// `engines\<version>\atlas.exe`: the command line.
    Cli,
    /// `AtlasSetup-<version>.exe`: the download.
    Setup,
}

/// One row of the identity table.
#[derive(Debug, PartialEq, Eq)]
pub struct EngineIdentity {
    /// The executable.
    pub role: Role,
    /// The word of `atlas stamp --as`.
    pub word: &'static str,
    /// The file name; `{version}` stands for the release.
    pub file: &'static str,
    /// `FileDescription` and `ProductName`: what Task Manager and Explorer show.
    pub description: &'static str,
    /// The process `AppUserModelID` of a release build (WID-1 adds `.Dev` to a development build);
    /// none for a console program.
    pub app_id: Option<&'static str>,
    /// The name its window shows (the Studio's ends a title `<scene> - <project> - Atlas Studio`).
    pub window_title: Option<&'static str>,
    /// How Windows starts it.
    pub subsystem: Subsystem,
}

/// The one home of the engine executables' identity (design section 2.4).
pub const TABLE: [EngineIdentity; 4] = [
    EngineIdentity {
        role: Role::Hub,
        word: "hub",
        file: "atlas-hub.exe",
        description: "Atlas Hub",
        app_id: Some("AtlasEngine.Hub"),
        window_title: Some("Atlas Hub"),
        subsystem: Subsystem::Window,
    },
    EngineIdentity {
        role: Role::Studio,
        word: "studio",
        file: "atlas-studio.exe",
        description: "Atlas Studio",
        app_id: Some("AtlasEngine.Studio"),
        window_title: Some("Atlas Studio"),
        subsystem: Subsystem::Window,
    },
    EngineIdentity {
        role: Role::Cli,
        word: "cli",
        file: "atlas.exe",
        description: "Atlas command line",
        app_id: None,
        window_title: None,
        subsystem: Subsystem::Console,
    },
    EngineIdentity {
        role: Role::Setup,
        word: "setup",
        file: "AtlasSetup-{version}.exe",
        description: "Atlas Setup",
        app_id: Some("AtlasEngine.Setup"),
        window_title: Some("Atlas Setup"),
        subsystem: Subsystem::Window,
    },
]; // fixed: the table of the beta-installer design, section 2.4

impl Role {
    /// The role named `word` (`hub`, `studio`, `cli` or `setup`).
    ///
    /// # Errors
    /// `ATL-CLI-0001` for any other word.
    pub fn parse(word: &str) -> Result<Self> {
        TABLE.iter().find(|e| e.word == word).map_or_else(
            || {
                let known: Vec<&str> = TABLE.iter().map(|e| e.word).collect();
                Err(err!(
                    USAGE,
                    reason = format!(
                        "`{word}` is not an engine executable; `--as` takes one of: {}",
                        known.join(", ")
                    )
                ))
            },
            |e| Ok(e.role),
        )
    }

    /// Its row of [`TABLE`].
    #[must_use]
    pub fn entry(self) -> &'static EngineIdentity {
        match self {
            Self::Hub => &TABLE[0],
            Self::Studio => &TABLE[1],
            Self::Cli => &TABLE[2],
            Self::Setup => &TABLE[3],
        }
    }

    /// Its file name for the release `version`.
    #[must_use]
    pub fn file_name(self, version: &EngineVersion) -> String {
        self.entry().file.replace("{version}", &version.to_string())
    }
}

/// A release version: `MAJOR.MINOR.PATCH` or `MAJOR.MINOR.PATCH-<label>.<N>`, each number at
/// most 65535. Its four numbers are `MAJOR.MINOR.PATCH.N`, with `N` 0 for a final release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineVersion {
    text: String,
    parts: [u16; 4],
}

impl EngineVersion {
    /// The version written `text`.
    ///
    /// # Errors
    /// `ATL-CLI-0001` for any other text.
    pub fn parse(text: &str) -> Result<Self> {
        Self::read(text).ok_or_else(|| {
            err!(
                USAGE,
                reason = format!(
                    "`{text}` is not a release version: give MAJOR.MINOR.PATCH or MAJOR.MINOR.PATCH-<label>.<number>, such as 0.1.0-beta.3"
                )
            )
        })
    }

    fn read(text: &str) -> Option<Self> {
        let number = |part: &str| -> Option<u16> {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse().ok()
        };
        let (release, pre) = match text.split_once('-') {
            Some((release, pre)) => (release, Some(pre)),
            None => (text, None),
        };
        let mut numbers = release.split('.').map(number);
        let (Some(Some(a)), Some(Some(b)), Some(Some(c)), None) = (
            numbers.next(),
            numbers.next(),
            numbers.next(),
            numbers.next(),
        ) else {
            return None;
        };
        let n = match pre {
            None => 0,
            Some(pre) => {
                let (label, n) = pre.split_once('.')?;
                if label.is_empty() || !label.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    return None;
                }
                number(n)?
            }
        };
        Some(Self {
            text: text.to_owned(),
            parts: [a, b, c, n],
        })
    }

    /// The four numbers.
    #[must_use]
    pub fn parts(&self) -> [u16; 4] {
        self.parts
    }

    /// The four numbers as the text of `FileVersion`, `0.1.0.3`.
    #[must_use]
    pub fn file_version(&self) -> String {
        let [a, b, c, d] = self.parts;
        format!("{a}.{b}.{c}.{d}")
    }
}

impl std::fmt::Display for EngineVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

/// The executable `bytes` stamped as `role` of the release `version`: its version information,
/// the app icon (the Hub: the document icon too, as its second), the manifest and the subsystem of
/// the table. The same input gives the same bytes.
///
/// # Errors
/// `ATL-EXPORT-0013` for bytes the editor cannot change (no whole PE32+ image, no room).
pub fn stamp(bytes: &[u8], role: Role, version: &EngineVersion) -> Result<Vec<u8>> {
    let entry = role.entry();
    let file = role.file_name(version);
    let file_version = version.file_version();
    let text = version.to_string();
    let identity = Identity {
        file: &file,
        name: file.strip_suffix(".exe").unwrap_or(&file),
        company: Some(COMPANY),
        copyright: None,
        product: entry.description,
        version: &text,
        file_version: &file_version,
        parts: version.parts(),
    };
    let resource = |kind: u16, bytes: Vec<u8>| Resource {
        kind: Id::Number(kind),
        name: Id::Number(1),
        language: LANGUAGE,
        bytes,
    };
    let mut resources = vec![
        resource(VERSION, version_information(&identity)),
        resource(MANIFEST, MANIFEST_TEXT.as_bytes().to_vec()),
    ];
    resources.extend(app_icon_resources()?);
    if role == Role::Hub {
        resources.extend(document_icon_resources()?);
    }
    edit(bytes, entry.subsystem, &resources)
}

/// Stamps the file `exe` in place: the stamped bytes go to a file beside it that replaces it.
///
/// # Errors
/// `ATL-CLI-0008` when the file cannot be read, stamped or written; it is then left as it was.
pub fn stamp_file(exe: &Path, role: Role, version: &EngineVersion) -> Result<()> {
    let failed = |reason: String| err!(STAMP_FAILED, path = exe.display(), reason = reason);
    let bytes = std::fs::read(exe).map_err(|e| failed(e.to_string()))?;
    let stamped = stamp(&bytes, role, version).map_err(|e| failed(e.to_string()))?;
    let mut beside = exe.as_os_str().to_owned();
    beside.push(format!(".stamp-{}", std::process::id()));
    let beside = PathBuf::from(beside);
    let written = std::fs::write(&beside, stamped).and_then(|()| std::fs::rename(&beside, exe));
    written.map_err(|e| {
        let _ = std::fs::remove_file(&beside);
        failed(e.to_string())
    })
}

/// Reads the arguments of `atlas stamp <exe> --as <role> --version <v>`.
pub(crate) fn parse(rest: &[&str]) -> Result<Command> {
    const USE: &str = "atlas stamp <exe> --as hub|studio|cli|setup --version <version>"; // fixed: the usage line of the command
    let (mut exe, mut role, mut version) = (None, None, None);
    let mut args = rest.iter().copied();
    while let Some(arg) = args.next() {
        match arg {
            "--as" | "--version" => {
                let Some(value) = args.next().filter(|v| !v.starts_with('-')) else {
                    return Err(err!(USAGE, reason = USE));
                };
                if arg == "--as" {
                    role = Some(Role::parse(value)?);
                } else {
                    version = Some(EngineVersion::parse(value)?);
                }
            }
            path if !path.starts_with('-') && exe.is_none() => exe = Some(PathBuf::from(path)),
            _ => return Err(err!(USAGE, reason = USE)),
        }
    }
    match (exe, role, version) {
        (Some(exe), Some(role), Some(version)) => Ok(Command::Stamp { exe, role, version }),
        _ => Err(err!(USAGE, reason = USE)),
    }
}

/// `atlas stamp`: the file `exe` (relative to `cwd`) stamped in place.
pub(crate) fn run(cwd: &Path, exe: &Path, role: Role, version: &EngineVersion) -> Outcome {
    match stamp_file(&cwd.join(exe), role, version) {
        Ok(()) => Outcome {
            code: 0,
            stdout: vec![format!(
                "atlas stamp: {} is {} {version}",
                exe.display(),
                role.entry().description
            )],
            stderr: Vec::new(),
        },
        Err(error) => refused(&error),
    }
}

#[cfg(test)]
#[path = "engine_identity_tests.rs"]
mod tests;
