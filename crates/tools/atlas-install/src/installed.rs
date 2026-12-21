//! `installed.atl`: the releases installed, the default one, the Hub's version and the sources
//! (section 4 of the design).

use std::cmp::Ordering;
use std::collections::BTreeSet;

use atlas_core::Result;
use atlas_reflect::Value;

use crate::doc::{bad, object, read, text, write, Fields};
use crate::manifest::{version_ok, RelPath};

/// The installed state's file name in the install folder.
pub const INSTALLED_FILE: &str = "installed.atl"; // fixed: the layout of the beta installer, section 3
/// The installed state's format version (`docs/reference/formats.toml`, `installed`).
pub const INSTALLED_VERSION: u32 = 1; // fixed: format version, raised with a fixture and a migration
const DOC_TYPE: &str = "installed"; // fixed: the format's document type
const MAX_SOURCE: usize = 1024; // fixed: a folder path or an `owner/repo`, far below a hostile text

/// One installed release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledRelease {
    /// Its version.
    pub version: String,
    /// Its folder under the install folder (`engines/<version>`).
    pub folder: RelPath,
    /// The day it was installed, `yyyy-mm-dd`.
    pub date: String,
}

/// What is installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledState {
    /// The releases, in the order they were installed.
    pub releases: Vec<InstalledRelease>,
    /// The release a project without a pin opens with, if any release is installed.
    pub default_release: Option<String>,
    /// The Hub's version.
    pub hub: String,
    /// The update sources in use, as `sources.atl` names them.
    pub sources: Vec<String>,
}

/// Whether `version` is the release `pin` names: the same version, or one of the line `pin` (a
/// version that continues it with a `.` part).
fn pinned(version: &str, pin: &str) -> bool {
    version == pin
        || version
            .strip_prefix(pin)
            .is_some_and(|rest| rest.starts_with('.'))
}

/// Release order: the dot parts of `MAJOR.MINOR.PATCH` as numbers, a prerelease (`-beta.3`)
/// before its release with its own dot parts compared the same way, and build text after `+`
/// ignored.
pub(crate) fn version_order(a: &str, b: &str) -> Ordering {
    fn split(version: &str) -> (&str, Option<&str>) {
        let version = version.split_once('+').map_or(version, |(core, _)| core);
        version
            .split_once('-')
            .map_or((version, None), |(core, pre)| (core, Some(pre)))
    }
    let ((core_a, pre_a), (core_b, pre_b)) = (split(a), split(b));
    dotted_order(core_a, core_b).then_with(|| match (pre_a, pre_b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => dotted_order(a, b),
    })
}

/// Dot parts in turn: two numbers by value (any length, no overflow), a number before text,
/// text by its bytes; fewer parts first when one list starts the other.
fn dotted_order(a: &str, b: &str) -> Ordering {
    fn number(part: &str) -> Option<&str> {
        (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.trim_start_matches('0'))
    }
    let part_order = |a: &str, b: &str| match (number(a), number(b)) {
        (Some(a), Some(b)) => a.len().cmp(&b.len()).then_with(|| a.cmp(b)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.cmp(b),
    };
    let (mut a, mut b) = (a.split('.'), b.split('.'));
    loop {
        match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => match part_order(x, y) {
                Ordering::Equal => {}
                order => return order,
            },
        }
    }
}

/// Whether `date` is `yyyy-mm-dd` in digits.
pub(crate) fn date_ok(date: &str) -> bool {
    let bytes = date.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

impl InstalledState {
    /// Checks the state.
    ///
    /// # Errors
    /// `ATL-INSTALL-0001` for a bad or repeated version, a bad date, or a default that is not
    /// installed.
    pub fn check(&self) -> Result<()> {
        self.check_as(INSTALLED_FILE)
    }

    fn check_as(&self, file: &str) -> Result<()> {
        let mut versions = BTreeSet::new();
        for release in &self.releases {
            if !version_ok(&release.version) {
                return Err(bad(
                    file,
                    format!(
                        "`{}` is not a release version",
                        release.version.escape_debug()
                    ),
                ));
            }
            if !versions.insert(release.version.as_str()) {
                return Err(bad(
                    file,
                    format!("the release {} is listed twice", release.version),
                ));
            }
            if !date_ok(&release.date) {
                return Err(bad(
                    file,
                    format!("the date of {} is not yyyy-mm-dd", release.version),
                ));
            }
        }
        if let Some(default) = &self.default_release {
            if !versions.contains(default.as_str()) {
                return Err(bad(
                    file,
                    format!(
                        "the default release `{}` is not installed",
                        default.escape_debug()
                    ),
                ));
            }
        }
        if !version_ok(&self.hub) {
            return Err(bad(file, "the Hub's version is not a release version"));
        }
        if let Some(source) = self
            .sources
            .iter()
            .find(|source| source.is_empty() || source.len() > MAX_SOURCE)
        {
            return Err(bad(
                file,
                format!(
                    "the source `{}` is empty or too long",
                    source.escape_debug()
                ),
            ));
        }
        Ok(())
    }

    /// The release a project opens with. A `pin` is an exact version (that release) or a line
    /// `MAJOR.MINOR` (its newest release; versioning design section 4.1); a project with no pin
    /// opens with the default release, or the newest when the install names none. `None` when
    /// no installed release fits.
    #[must_use]
    pub fn release_for(&self, pin: Option<&str>) -> Option<&InstalledRelease> {
        let newest =
            |a: &&InstalledRelease, b: &&InstalledRelease| version_order(&a.version, &b.version);
        match pin {
            Some(pin) => self
                .releases
                .iter()
                .filter(|release| pinned(&release.version, pin))
                .max_by(newest),
            None => self
                .default_release
                .as_ref()
                .and_then(|default| self.releases.iter().find(|r| &r.version == default))
                .or_else(|| self.releases.iter().max_by(newest)),
        }
    }

    /// Reads the state.
    ///
    /// # Errors
    /// A format error, `ATL-INSTALL-0001` or `0002`.
    pub fn parse(file: &str, text: &str) -> Result<Self> {
        let keys = ["releases", "default", "hub", "sources"];
        let mut fields = read(file, text, DOC_TYPE, INSTALLED_VERSION, &keys)?;
        let mut releases = Vec::new();
        for value in fields.list("releases")? {
            let mut release = Fields::of(file, value, &["version", "folder", "date"])?;
            releases.push(InstalledRelease {
                version: release.text("version")?,
                folder: RelPath::parse(file, &release.text("folder")?)?,
                date: release.text("date")?,
            });
        }
        let default = fields.text("default")?;
        let state = Self {
            releases,
            default_release: (!default.is_empty()).then_some(default),
            hub: fields.text("hub")?,
            sources: fields.texts("sources")?,
        };
        state.check_as(file)?;
        Ok(state)
    }

    /// The canonical text.
    ///
    /// # Errors
    /// `ATL-INSTALL-0001` when the state does not pass [`InstalledState::check`].
    pub fn to_text(&self) -> Result<String> {
        self.check()?;
        let releases = self.releases.iter().map(|release| {
            object(vec![
                ("version", text(&release.version)),
                ("folder", text(release.folder.as_str())),
                ("date", text(&release.date)),
            ])
        });
        write(
            DOC_TYPE,
            INSTALLED_VERSION,
            object(vec![
                ("releases", Value::List(releases.collect())),
                (
                    "default",
                    text(self.default_release.as_deref().unwrap_or("")),
                ),
                ("hub", text(&self.hub)),
                (
                    "sources",
                    Value::List(self.sources.iter().map(|source| text(source)).collect()),
                ),
            ]),
        )
    }
}
