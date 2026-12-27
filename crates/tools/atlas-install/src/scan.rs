//! The leftover scan (`atlas doctor --residue`, contract 6.8): a manifest, or none after a full
//! uninstall, compared with the install folder, the shortcuts and the registry.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use atlas_core::Result;

use crate::manifest::{FileEntry, Keep, Manifest, RegKind, Registration};
use crate::plan::{unlisted, within};
use crate::sentinel::{io_error, path_key};
use crate::shortcut::Shortcut;

/// A registry value the installer writes: text (`REG_SZ`) or a 32-bit number (`REG_DWORD`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegValue {
    /// Text.
    Text(String),
    /// A 32-bit number.
    Number(u32),
}

/// The registry as the installer, the uninstaller and the scan see it: keys under `HKCU\`
/// written as the manifest records them. The operating system's is [`crate::SystemRegistry`]
/// (feature `system`, `atlas-platform-glue`, INS-3); [`MemoryRegistry`] stands in for it in tests.
pub trait Registry {
    /// The names of the values under `key`, sorted, or `None` when the key does not exist.
    ///
    /// # Errors
    /// When the registry cannot be read.
    fn value_names(&self, key: &str) -> Result<Option<Vec<String>>>;

    /// The value `name` of `key` (empty for the default value), `None` when either is absent.
    ///
    /// # Errors
    /// When the registry cannot be read or the value has another type.
    fn value(&self, key: &str, name: &str) -> Result<Option<RegValue>>;

    /// Sets the value `name` of `key`, creating the key when needed.
    ///
    /// # Errors
    /// When the registry refuses the key, the name or the value.
    fn write_value(&mut self, key: &str, name: &str, value: &RegValue) -> Result<()>;

    /// Removes the value `name` of `key`; `false` when it was not there.
    ///
    /// # Errors
    /// When the registry refuses.
    fn delete_value(&mut self, key: &str, name: &str) -> Result<bool>;

    /// Removes `key` with its values and subkeys; `false` when it was not there.
    ///
    /// # Errors
    /// When the registry refuses.
    fn delete_key(&mut self, key: &str) -> Result<bool>;

    /// Removes `key` when it holds no value and no subkey; `false` when it holds one or was not
    /// there.
    ///
    /// # Errors
    /// When the registry refuses.
    fn delete_empty_key(&mut self, key: &str) -> Result<bool>;

    /// The class that opens files ending in `extension` (with its dot) for every account of the
    /// machine. Nothing here writes it.
    ///
    /// # Errors
    /// When it cannot be read or is not text.
    fn machine_class(&self, extension: &str) -> Result<Option<String>>;

    /// Tells the system that a file association changed, so it draws the icons of files again.
    fn associations_changed(&mut self);
}

/// A registry in memory: keys, each with named values. Unlike the system's, key names compare
/// with their letter case and a key's parents are not created with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryRegistry {
    keys: BTreeMap<String, BTreeMap<String, RegValue>>,
    machine: BTreeMap<String, String>,
    told: usize,
}

impl MemoryRegistry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates `key` if needed and sets its value `name` to the text `data`.
    pub fn set(&mut self, key: &str, name: &str, data: &str) {
        self.keys
            .entry(key.to_owned())
            .or_default()
            .insert(name.to_owned(), RegValue::Text(data.to_owned()));
    }

    /// Creates `key` with no values if it does not exist.
    pub fn create_key(&mut self, key: &str) {
        self.keys.entry(key.to_owned()).or_default();
    }

    /// Removes the value `name` of `key`.
    pub fn remove_value(&mut self, key: &str, name: &str) {
        if let Some(values) = self.keys.get_mut(key) {
            values.remove(name);
        }
    }

    /// Removes `key`, its values and its subkeys.
    pub fn remove_key(&mut self, key: &str) {
        let below = format!("{key}\\");
        self.keys
            .retain(|name, _| name != key && !name.starts_with(&below));
    }

    /// Makes `class` the one every account of the machine opens `extension` with.
    pub fn set_machine_class(&mut self, extension: &str, class: &str) {
        self.machine.insert(extension.to_owned(), class.to_owned());
    }

    /// How often the system was told that an association changed.
    #[must_use]
    pub fn associations_told(&self) -> usize {
        self.told
    }

    /// Whether no key is left.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

impl Registry for MemoryRegistry {
    fn value_names(&self, key: &str) -> Result<Option<Vec<String>>> {
        Ok(self
            .keys
            .get(key)
            .map(|values| values.keys().cloned().collect()))
    }

    fn value(&self, key: &str, name: &str) -> Result<Option<RegValue>> {
        Ok(self
            .keys
            .get(key)
            .and_then(|values| values.get(name))
            .cloned())
    }

    fn write_value(&mut self, key: &str, name: &str, value: &RegValue) -> Result<()> {
        self.keys
            .entry(key.to_owned())
            .or_default()
            .insert(name.to_owned(), value.clone());
        Ok(())
    }

    fn delete_value(&mut self, key: &str, name: &str) -> Result<bool> {
        Ok(self
            .keys
            .get_mut(key)
            .is_some_and(|values| values.remove(name).is_some()))
    }

    fn delete_key(&mut self, key: &str) -> Result<bool> {
        let before = self.keys.len();
        self.remove_key(key);
        Ok(self.keys.len() != before)
    }

    fn delete_empty_key(&mut self, key: &str) -> Result<bool> {
        let below = format!("{key}\\");
        let empty = self.keys.get(key).is_some_and(BTreeMap::is_empty)
            && !self.keys.keys().any(|name| name.starts_with(&below));
        if empty {
            self.keys.remove(key);
        }
        Ok(empty)
    }

    fn machine_class(&self, extension: &str) -> Result<Option<String>> {
        Ok(self.machine.get(extension).cloned())
    }

    fn associations_changed(&mut self) {
        self.told += 1;
    }
}

/// The places outside the install folder the scan always looks at, manifest or not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Watch {
    /// Shortcuts the beta writes (the Start menu entry).
    pub shortcuts: Vec<PathBuf>,
    /// Keys Atlas owns whole (the uninstall key): anything in them that is not recorded is a
    /// leftover.
    pub owned_keys: Vec<String>,
    /// Keys Windows shares between programs (the shell's name cache): a value whose name starts
    /// with a path inside the install folder is a leftover.
    pub shared_keys: Vec<String>,
    /// Folders of shortcuts the person made (the taskbar pins of section 2.5): a shortcut whose
    /// target is inside the install folder is a leftover.
    pub pin_folders: Vec<PathBuf>,
}

/// One difference between what should exist and what does.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Finding {
    /// A listed file or folder is not there (relative path).
    Missing(String),
    /// A listed file has another size or SHA-256.
    Changed(String),
    /// Something under the install folder that no manifest lists (`.` for the folder itself).
    Stray(String),
    /// A recorded shortcut is not there.
    ShortcutMissing(PathBuf),
    /// A shortcut is there that no manifest records.
    ShortcutStray(PathBuf),
    /// A recorded registry key (`value` `None`) or value is not there.
    RegistryMissing {
        /// The key.
        key: String,
        /// The value's name, or `None` for the key.
        value: Option<String>,
    },
    /// A registry key (`value` `None`) or value is there that no manifest records.
    RegistryStray {
        /// The key.
        key: String,
        /// The value's name, or `None` for the key.
        value: Option<String>,
    },
}

/// Whether the file of `entry` is there with its size (and, with `verify`, its SHA-256).
fn file_finding(root: &Path, entry: &FileEntry) -> Result<Option<Finding>> {
    let full = entry.path.on(root);
    let name = || entry.path.as_str().to_owned();
    let meta = match std::fs::symlink_metadata(&full) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(Some(Finding::Missing(name())))
        }
        Err(error) => return Err(io_error("read", &full, &error)),
    };
    if !meta.is_file() || meta.len() != entry.size {
        return Ok(Some(Finding::Changed(name())));
    }
    #[cfg(feature = "verify")]
    if hash_file(&full)? != entry.sha256 {
        return Ok(Some(Finding::Changed(name())));
    }
    Ok(None)
}

/// The SHA-256 of a file, read in blocks.
#[cfg(feature = "verify")]
fn hash_file(path: &Path) -> Result<[u8; 32]> {
    use std::io::Read as _;
    const BLOCK: usize = 64 * 1024; // fixed: a read size that keeps the hash ahead of the disk
    let mut file = std::fs::File::open(path).map_err(|e| io_error("read", path, &e))?;
    let mut hasher = atlas_history::Sha256::new();
    let mut buffer = vec![0u8; BLOCK];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|e| io_error("read", path, &e))?;
        if read == 0 {
            return Ok(hasher.finish());
        }
        hasher.update(&buffer[..read]);
    }
}

/// Compares `manifest` (or nothing, after a full uninstall) with the install folder `root`, the
/// shortcuts and keys it records, the places of `watch`, and `registry`. Sorted findings; none
/// means the machine is as the manifest says.
///
/// # Errors
/// `ATL-INSTALL-0007` when a folder or file cannot be read, or the registry's error.
pub fn scan(
    root: &Path,
    manifest: Option<&Manifest>,
    registry: &dyn Registry,
    watch: &Watch,
) -> Result<Vec<Finding>> {
    let mut findings = Vec::new();
    let groups = manifest.map_or(&[][..], Manifest::groups);
    for entries in groups {
        for file in &entries.files {
            findings.extend(file_finding(root, file)?);
        }
        for folder in entries.folders.iter().chain(&entries.derived) {
            if !folder.on(root).is_dir() {
                findings.push(Finding::Missing(folder.as_str().to_owned()));
            }
        }
    }
    let left = unlisted(root, manifest, &Keep::nothing())?;
    if manifest.is_none() && left.is_empty() && std::fs::symlink_metadata(root).is_ok() {
        findings.push(Finding::Stray(".".to_owned()));
    }
    findings.extend(left.into_iter().map(Finding::Stray));

    let recorded: Vec<&Registration> = groups.iter().flat_map(|e| &e.registrations).collect();
    for registration in &recorded {
        let key = || registration.location.clone();
        match registration.kind {
            RegKind::Shortcut => {
                let path = PathBuf::from(&registration.location);
                if std::fs::symlink_metadata(&path).is_err() {
                    findings.push(Finding::ShortcutMissing(path));
                }
            }
            RegKind::RegistryValue => {
                let names = registry.value_names(&registration.location)?;
                if !names.is_some_and(|names| names.contains(&registration.value)) {
                    findings.push(Finding::RegistryMissing {
                        key: key(),
                        value: Some(registration.value.clone()),
                    });
                }
            }
            RegKind::RegistryKey | RegKind::UninstallKey => {
                if registry.value_names(&registration.location)?.is_none() {
                    findings.push(Finding::RegistryMissing {
                        key: key(),
                        value: None,
                    });
                }
            }
        }
    }
    for shortcut in &watch.shortcuts {
        let shortcut_key = path_key(&shortcut.to_string_lossy());
        let known = recorded
            .iter()
            .any(|r| r.kind == RegKind::Shortcut && path_key(&r.location) == shortcut_key);
        if !known && std::fs::symlink_metadata(shortcut).is_ok() {
            findings.push(Finding::ShortcutStray(shortcut.clone()));
        }
    }
    for key in &watch.owned_keys {
        let whole = recorded.iter().any(|r| {
            matches!(r.kind, RegKind::RegistryKey | RegKind::UninstallKey) && r.location == *key
        });
        if whole {
            continue;
        }
        let Some(names) = registry.value_names(key)? else {
            continue;
        };
        if names.is_empty() {
            findings.push(Finding::RegistryStray {
                key: key.clone(),
                value: None,
            });
        }
        for name in names {
            if !has_value(&recorded, key, &name) {
                findings.push(Finding::RegistryStray {
                    key: key.clone(),
                    value: Some(name),
                });
            }
        }
    }
    let root_key = path_key(&root.to_string_lossy());
    for key in &watch.shared_keys {
        for name in registry.value_names(key)?.unwrap_or_default() {
            if within(&path_key(&name), &root_key) && !has_value(&recorded, key, &name) {
                findings.push(Finding::RegistryStray {
                    key: key.clone(),
                    value: Some(name),
                });
            }
        }
    }
    for (pin, _) in pins_into(root, &watch.pin_folders)? {
        findings.push(Finding::ShortcutStray(pin));
    }
    findings.sort();
    findings.dedup();
    Ok(findings)
}

/// The shortcuts in `folders` whose target is inside `root`, with the target. A folder that is
/// not there holds none; a shortcut Atlas cannot read is not one of ours to judge and is skipped.
///
/// # Errors
/// `ATL-INSTALL-0007` when a folder cannot be read.
pub(crate) fn pins_into(root: &Path, folders: &[PathBuf]) -> Result<Vec<(PathBuf, String)>> {
    let root_key = path_key(&root.to_string_lossy());
    let mut pins = Vec::new();
    for folder in folders {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(io_error("read", folder, &error)),
        };
        for entry in entries {
            let path = entry.map_err(|e| io_error("read", folder, &e))?.path();
            let link = path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"));
            let Some(shortcut) = link.then(|| Shortcut::read(&path).ok()).flatten() else {
                continue;
            };
            if within(&path_key(&shortcut.target), &root_key) {
                pins.push((path, shortcut.target));
            }
        }
    }
    pins.sort();
    Ok(pins)
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = |value: &Option<String>| match value {
            Some(name) => format!(" value {name}"),
            None => String::new(),
        };
        match self {
            Self::Missing(path) => write!(f, "missing {path}"),
            Self::Changed(path) => write!(f, "changed {path}"),
            Self::Stray(path) => write!(f, "left {path}"),
            Self::ShortcutMissing(path) => write!(f, "shortcut missing {}", path.display()),
            Self::ShortcutStray(path) => write!(f, "shortcut left {}", path.display()),
            Self::RegistryMissing { key, value: v } => {
                write!(f, "registry missing {key}{}", value(v))
            }
            Self::RegistryStray { key, value: v } => write!(f, "registry left {key}{}", value(v)),
        }
    }
}

/// Whether `key` and its value `name` are recorded.
fn has_value(recorded: &[&Registration], key: &str, name: &str) -> bool {
    recorded
        .iter()
        .any(|r| r.kind == RegKind::RegistryValue && r.location == key && r.value == name)
}
