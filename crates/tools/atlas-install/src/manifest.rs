//! `install-manifest.atl`: what an install owns, per group (section 4 of the beta installer
//! design), and the checked relative path every listed entry uses.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use atlas_core::{err, AtlasError, Result};
use atlas_reflect::Value;

use crate::doc::{bad, object, read, text, write, Fields};
use crate::errors::{PATH_OUTSIDE_ROOT, UNKNOWN_GROUP};
use crate::installed::INSTALLED_FILE;
use crate::sentinel::{PROJECT_MANIFEST, SENTINEL_FILE};

/// The manifest's file name in the install folder.
pub const MANIFEST_FILE: &str = "install-manifest.atl"; // fixed: the layout of the beta installer, section 3
/// The manifest's format version (`docs/reference/formats.toml`, `install_manifest`).
pub const MANIFEST_VERSION: u32 = 1; // fixed: format version, raised with a fixture and a migration
const DOC_TYPE: &str = "install_manifest"; // fixed: the format's document type
const MAX_PATH: usize = 1024; // fixed: far above Windows' long paths of 260, below a hostile text
const MAX_VERSION: usize = 64; // fixed: a semantic version with its pre-release and build parts
const MAX_VALUE_NAME: usize = 16_383; // fixed: the registry's own limit for a value name

/// A path relative to the install folder: parts separated by `/`, none empty, `.` or `..`, and
/// no drive, colon, backslash or character Windows refuses in a name. Joined to the install
/// folder it never leaves it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RelPath(String);

impl RelPath {
    /// Checks `text` (`ATL-INSTALL-0002`, naming `file` as where it was found).
    ///
    /// # Errors
    /// `ATL-INSTALL-0002` when the path could leave the install folder or is not a plain name.
    pub fn parse(file: &str, text: &str) -> Result<Self> {
        let plain = |part: &str| {
            !part.is_empty()
                && !part.ends_with('.')
                && !part.ends_with(' ')
                && !part.chars().any(|c| {
                    c.is_control() || matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                })
        };
        if text.is_empty() || text.len() > MAX_PATH || !text.split('/').all(plain) {
            return Err(err!(
                PATH_OUTSIDE_ROOT,
                path = text.escape_debug(),
                file = file
            ));
        }
        Ok(Self(text.to_owned()))
    }

    /// Checks `text` given by a caller (an installer step).
    ///
    /// # Errors
    /// `ATL-INSTALL-0002` as [`RelPath::parse`].
    pub fn new(text: &str) -> Result<Self> {
        Self::parse("the request", text)
    }

    /// The path as written, with `/`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The path under `root`.
    #[must_use]
    pub fn on(&self, root: &Path) -> PathBuf {
        self.0
            .split('/')
            .fold(root.to_path_buf(), |path, part| path.join(part))
    }

    /// Whether `self` is `other` or inside it, part by part.
    #[must_use]
    pub fn is_within(&self, other: &RelPath) -> bool {
        self.0 == other.0
            || (self.0.starts_with(&other.0) && self.0.as_bytes().get(other.0.len()) == Some(&b'/'))
    }

    /// The last part.
    #[must_use]
    pub fn name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// The number of parts.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.0.split('/').count()
    }

    /// `self` with one more part.
    ///
    /// # Errors
    /// `ATL-INSTALL-0002` when `name` is not a plain name.
    pub fn child(&self, name: &str) -> Result<Self> {
        Self::new(&format!("{}/{name}", self.0))
    }

    /// The folders above, outermost first (`a`, `a/b` for `a/b/c`).
    pub(crate) fn ancestors(&self) -> impl Iterator<Item = &str> {
        self.0.match_indices('/').map(|(index, _)| &self.0[..index])
    }
}

/// A group of what an install owns, removed or kept as one (section 6).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    /// One release, `engines/<version>`.
    Release(String),
    /// The Hub, its shortcut and the uninstall entry.
    Hub,
    /// `cache`, `logs` and `update`.
    Caches,
    /// `config` and `state`: settings and recent projects.
    Settings,
}

impl Group {
    /// Whether `path` is inside a sample of this release, `engines/<version>/samples/<name>/`:
    /// the one place where a release brings project manifests of its own.
    pub(crate) fn is_sample(&self, path: &RelPath) -> bool {
        let Self::Release(version) = self else {
            return false;
        };
        let parts: Vec<&str> = path.as_str().split('/').collect();
        matches!(parts.as_slice(), ["engines", v, "samples", _, _, ..] if v == version)
    }

    /// Reads `hub`, `caches`, `settings` or `release/<version>`.
    ///
    /// # Errors
    /// `ATL-INSTALL-0006` for any other name.
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "hub" => Ok(Self::Hub),
            "caches" => Ok(Self::Caches),
            "settings" => Ok(Self::Settings),
            _ => match name.strip_prefix("release/") {
                Some(version) if version_ok(version) => Ok(Self::Release(version.to_owned())),
                _ => Err(err!(UNKNOWN_GROUP, name = name.escape_debug())),
            },
        }
    }

    /// The name [`Group::parse`] reads.
    #[must_use]
    pub fn name(&self) -> String {
        match self {
            Self::Release(version) => format!("release/{version}"),
            Self::Hub => "hub".to_owned(),
            Self::Caches => "caches".to_owned(),
            Self::Settings => "settings".to_owned(),
        }
    }
}

/// Whether `version` is a release version the install files accept.
pub(crate) fn version_ok(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= MAX_VERSION
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
        && !version.starts_with('.')
}

/// The groups an uninstall keeps (`--keep`); every other group is removed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keep {
    releases: bool,
    groups: BTreeSet<Group>,
}

impl Keep {
    /// Keeps nothing: a full uninstall.
    #[must_use]
    pub fn nothing() -> Self {
        Self::default()
    }

    /// Reads a comma-separated list of group names, plus `releases` for every release.
    ///
    /// # Errors
    /// `ATL-INSTALL-0006` for an unknown name.
    pub fn parse(list: &str) -> Result<Self> {
        let mut keep = Self::default();
        for name in list
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            if name == "releases" {
                keep.releases = true;
            } else {
                keep.groups.insert(Group::parse(name)?);
            }
        }
        Ok(keep)
    }

    /// `self` also keeping `group`.
    #[must_use]
    pub fn with(mut self, group: Group) -> Self {
        self.groups.insert(group);
        self
    }

    /// Whether `group` stays.
    #[must_use]
    pub fn keeps(&self, group: &Group) -> bool {
        (self.releases && matches!(group, Group::Release(_))) || self.groups.contains(group)
    }
}

/// One installed file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    /// Where, under the install folder.
    pub path: RelPath,
    /// Its size in bytes.
    pub size: u64,
    /// Its SHA-256.
    pub sha256: [u8; 32],
}

/// What a registration outside the install folder is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RegKind {
    /// A shortcut file (`location` is its full path).
    Shortcut,
    /// One value under an `HKCU` key (`value` is its name, empty for the default value).
    RegistryValue,
    /// A whole `HKCU` key with its values.
    RegistryKey,
    /// The entry in Settings > Apps: a whole `HKCU` key, removed after everything else.
    UninstallKey,
}

impl RegKind {
    const ALL: [Self; 4] = [
        Self::Shortcut,
        Self::RegistryValue,
        Self::RegistryKey,
        Self::UninstallKey,
    ];

    /// The name in the manifest.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Shortcut => "shortcut",
            Self::RegistryValue => "registry_value",
            Self::RegistryKey => "registry_key",
            Self::UninstallKey => "uninstall_key",
        }
    }
}

/// Something an install made outside its folder.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Registration {
    /// What it is.
    pub kind: RegKind,
    /// The shortcut's full path, or the registry key under `HKCU\`.
    pub location: String,
    /// The value's name for [`RegKind::RegistryValue`], empty otherwise.
    pub value: String,
}

/// Whether `key` is a key under `HKCU\` with plain parts.
fn key_ok(key: &str) -> bool {
    key.len() <= MAX_PATH
        && key.strip_prefix("HKCU\\").is_some_and(|rest| {
            rest.split('\\').all(|part| {
                !part.is_empty()
                    && part != "."
                    && part != ".."
                    && !part.chars().any(char::is_control)
            })
        })
}

/// Whether `location` is the full path of a `.lnk` file with no `.` or `..` part.
fn shortcut_ok(location: &str) -> bool {
    let bytes = location.as_bytes();
    let drive = bytes.len() > 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    (drive || location.starts_with('/'))
        && location.len() <= MAX_PATH
        && location.to_ascii_lowercase().ends_with(".lnk")
        && !location.chars().any(char::is_control)
        && location
            .split(['\\', '/'])
            .all(|part| part != "." && part != "..")
}

impl Registration {
    /// A checked registration: a shortcut is a full path to a `.lnk`; a key is under `HKCU\`
    /// (nothing under `HKLM`, section 5).
    ///
    /// # Errors
    /// `ATL-INSTALL-0001` (naming the manifest) when it is not one of those.
    pub fn new(kind: RegKind, location: &str, value: &str) -> Result<Self> {
        let problem = match kind {
            RegKind::Shortcut if !shortcut_ok(location) => {
                Some("a shortcut is the full path of a .lnk file")
            }
            RegKind::Shortcut | RegKind::RegistryKey | RegKind::UninstallKey
                if !value.is_empty() =>
            {
                Some("only a registry value has a value name")
            }
            RegKind::RegistryValue
                if value.len() > MAX_VALUE_NAME || value.chars().any(char::is_control) =>
            {
                Some("the value name is too long or holds a control character")
            }
            RegKind::RegistryValue | RegKind::RegistryKey | RegKind::UninstallKey
                if !key_ok(location) =>
            {
                Some("a key is under HKCU\\ with no empty, `.` or `..` part")
            }
            _ => None,
        };
        match problem {
            Some(reason) => Err(bad(
                MANIFEST_FILE,
                format!(
                    "the {} `{}`: {reason}",
                    kind.name(),
                    location.escape_debug()
                ),
            )),
            None => Ok(Self {
                kind,
                location: location.to_owned(),
                value: value.to_owned(),
            }),
        }
    }
}

/// What one group owns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupEntries {
    /// The group.
    pub group: Group,
    /// Files, each removed on its own.
    pub files: Vec<FileEntry>,
    /// Folders the install created, removed when empty.
    pub folders: Vec<RelPath>,
    /// Registrations outside the install folder.
    pub registrations: Vec<Registration>,
    /// Derived roots: folders whose content is removed as a whole, each with its sentinel.
    pub derived: Vec<RelPath>,
}

impl GroupEntries {
    /// A group that owns nothing yet.
    #[must_use]
    pub fn new(group: Group) -> Self {
        Self {
            group,
            files: Vec::new(),
            folders: Vec::new(),
            registrations: Vec::new(),
            derived: Vec::new(),
        }
    }
}

/// The install manifest: every group and what it owns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    groups: Vec<GroupEntries>,
}

/// The kinds a listed path can have, to refuse one path listed as two.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    File,
    Folder,
    Derived,
}

impl Manifest {
    /// A checked manifest.
    ///
    /// # Errors
    /// `ATL-INSTALL-0001` for a group named twice, a path listed twice or inside a file or a
    /// derived root, a listed install file or project manifest, or a registration recorded
    /// twice.
    pub fn new(groups: Vec<GroupEntries>) -> Result<Self> {
        Self::checked(MANIFEST_FILE, groups)
    }

    fn checked(file: &str, groups: Vec<GroupEntries>) -> Result<Self> {
        let fail = |reason: String| -> AtlasError { bad(file, reason) };
        let mut names = BTreeSet::new();
        let mut files = BTreeSet::new();
        let mut folders = BTreeSet::new();
        let mut derived = BTreeSet::new();
        let mut registrations = BTreeSet::new();
        for entries in &groups {
            if !names.insert(&entries.group) {
                return Err(fail(format!(
                    "the group `{}` is listed twice",
                    entries.group.name()
                )));
            }
            let mut own = BTreeSet::new();
            for folder in &entries.folders {
                if !own.insert(folder.as_str()) {
                    return Err(fail(format!(
                        "the folder `{}` is listed twice",
                        folder.as_str()
                    )));
                }
                folders.insert(folder.as_str());
            }
            let leaves = entries.files.iter().map(|entry| (true, &entry.path));
            for (is_file, path) in leaves.chain(entries.derived.iter().map(|path| (false, path))) {
                let set = if is_file { &mut files } else { &mut derived };
                if !set.insert(path.as_str()) {
                    return Err(fail(format!("`{}` is listed twice", path.as_str())));
                }
            }
            for registration in &entries.registrations {
                if !registrations.insert(registration) {
                    return Err(fail(format!(
                        "the {} `{}` is recorded twice",
                        registration.kind.name(),
                        registration.location
                    )));
                }
            }
        }
        let listed = groups.iter().flat_map(|entries| {
            let group = &entries.group;
            let files = entries.files.iter().map(|entry| (&entry.path, Role::File));
            let folders = entries.folders.iter().map(|path| (path, Role::Folder));
            let derived = entries.derived.iter().map(|path| (path, Role::Derived));
            let all = files.chain(folders).chain(derived);
            all.map(move |(path, role)| (group, path, role))
        });
        for (group, path, role) in listed {
            let text = path.as_str();
            if [SENTINEL_FILE, MANIFEST_FILE, INSTALLED_FILE].contains(&text)
                || (path.name() == PROJECT_MANIFEST && !group.is_sample(path))
            {
                return Err(fail(format!(
                    "`{text}` is the install's own file or a project manifest, never a listed entry"
                )));
            }
            if let Some(above) = path
                .ancestors()
                .find(|above| files.contains(above) || derived.contains(above))
            {
                return Err(fail(format!(
                    "`{text}` is inside `{above}`, a listed file or derived root"
                )));
            }
            let twice = match role {
                Role::File => folders.contains(text) || derived.contains(text),
                Role::Folder => derived.contains(text),
                Role::Derived => false,
            };
            if twice {
                return Err(fail(format!("`{text}` is listed as two kinds of entry")));
            }
        }
        Ok(Self { groups })
    }

    /// The groups, in the manifest's order.
    #[must_use]
    pub fn groups(&self) -> &[GroupEntries] {
        &self.groups
    }

    /// The manifest of the groups `keep` keeps, or `None` when it keeps none.
    #[must_use]
    pub fn kept(&self, keep: &Keep) -> Option<Self> {
        let groups: Vec<_> = self
            .groups
            .iter()
            .filter(|entries| keep.keeps(&entries.group))
            .cloned()
            .collect();
        (!groups.is_empty()).then_some(Self { groups })
    }

    /// Reads a manifest.
    ///
    /// # Errors
    /// A format error, `ATL-INSTALL-0001`, `0002` or `0006`.
    pub fn parse(file: &str, text: &str) -> Result<Self> {
        let mut fields = read(file, text, DOC_TYPE, MANIFEST_VERSION, &["groups"])?;
        let groups = fields
            .list("groups")?
            .into_iter()
            .map(|value| group_from(file, value))
            .collect::<Result<Vec<_>>>()?;
        Self::checked(file, groups)
    }

    /// The canonical text.
    ///
    /// # Errors
    /// A format error (none for a checked manifest).
    pub fn to_text(&self) -> Result<String> {
        let paths =
            |paths: &[RelPath]| Value::List(paths.iter().map(|path| text(path.as_str())).collect());
        let groups = self
            .groups
            .iter()
            .map(|entries| {
                let files = entries.files.iter().map(|entry| {
                    object(vec![
                        ("path", text(entry.path.as_str())),
                        ("size", Value::UInt(entry.size)),
                        ("sha256", text(&hex(&entry.sha256))),
                    ])
                });
                let registrations = entries.registrations.iter().map(|registration| {
                    object(vec![
                        ("kind", text(registration.kind.name())),
                        ("location", text(&registration.location)),
                        ("value", text(&registration.value)),
                    ])
                });
                object(vec![
                    ("group", text(&entries.group.name())),
                    ("files", Value::List(files.collect())),
                    ("folders", paths(&entries.folders)),
                    ("registrations", Value::List(registrations.collect())),
                    ("derived", paths(&entries.derived)),
                ])
            })
            .collect();
        write(
            DOC_TYPE,
            MANIFEST_VERSION,
            object(vec![("groups", Value::List(groups))]),
        )
    }
}

fn group_from(file: &str, value: Value) -> Result<GroupEntries> {
    let keys = ["group", "files", "folders", "registrations", "derived"];
    let mut fields = Fields::of(file, value, &keys)?;
    let paths = |texts: Vec<String>| -> Result<Vec<RelPath>> {
        texts
            .iter()
            .map(|path| RelPath::parse(file, path))
            .collect()
    };
    let mut entries = GroupEntries::new(Group::parse(&fields.text("group")?)?);
    for value in fields.list("files")? {
        let mut entry = Fields::of(file, value, &["path", "size", "sha256"])?;
        entries.files.push(FileEntry {
            path: RelPath::parse(file, &entry.text("path")?)?,
            size: entry.number("size")?,
            sha256: unhex(file, &entry.text("sha256")?)?,
        });
    }
    entries.folders = paths(fields.texts("folders")?)?;
    for value in fields.list("registrations")? {
        let mut entry = Fields::of(file, value, &["kind", "location", "value"])?;
        let name = entry.text("kind")?;
        let Some(kind) = RegKind::ALL.into_iter().find(|kind| kind.name() == name) else {
            return Err(bad(
                file,
                format!("unknown registration kind `{}`", name.escape_debug()),
            ));
        };
        let registration =
            Registration::new(kind, &entry.text("location")?, &entry.text("value")?)?;
        entries.registrations.push(registration);
    }
    entries.derived = paths(fields.texts("derived")?)?;
    Ok(entries)
}

/// Lowercase hexadecimal.
pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub(crate) fn unhex(file: &str, text: &str) -> Result<[u8; 32]> {
    let digit = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    let mut out = [0u8; 32];
    let bytes = text.as_bytes();
    let ok = bytes.len() == 64
        && out
            .iter_mut()
            .zip(bytes.chunks_exact(2))
            .all(|(slot, pair)| match (digit(pair[0]), digit(pair[1])) {
                (Some(high), Some(low)) => {
                    *slot = high * 16 + low;
                    true
                }
                _ => false,
            });
    if ok {
        Ok(out)
    } else {
        Err(bad(file, "a sha256 is 64 lowercase hexadecimal digits"))
    }
}
