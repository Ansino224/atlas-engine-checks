//! The uninstall plan of section 6: for the groups not kept, what is removed and in which order,
//! what is left and why, and the `--dry-run` text. Building a plan only reads the disk.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use atlas_core::{err, Result};

use crate::errors::{NO_SENTINEL, PROJECT_INSIDE};
use crate::install_source::hash_file;
use crate::installed::INSTALLED_FILE;
use crate::manifest::MANIFEST_FILE;
use crate::manifest::{Group, GroupEntries, Keep, Manifest, RegKind, Registration, RelPath};
use crate::sentinel::{check_root, io_error, path_key, Sentinel, PROJECT_MANIFEST, SENTINEL_FILE};

/// The install's own files at the root, in the order a full uninstall removes them (the
/// sentinel last, section 6 step 6).
pub(crate) const INSTALL_FILES: [&str; 3] = [MANIFEST_FILE, INSTALLED_FILE, SENTINEL_FILE]; // fixed: section 6 step 6

/// One step of an uninstall, in the order the plan lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Remove a shortcut or a registry value or key (the uninstall key comes after the files).
    RemoveRegistration(Registration),
    /// Remove one listed file (clearing its read-only attribute first).
    RemoveFile {
        /// The file.
        path: RelPath,
        /// Its size on disk now.
        size: u64,
    },
    /// Remove a derived root and everything in it (it carries this install's sentinel).
    RemoveTree {
        /// The folder.
        path: RelPath,
        /// The size of what it holds now.
        size: u64,
    },
    /// Remove a listed folder if nothing is left in it.
    RemoveEmptyFolder(RelPath),
    /// Remove one of the install's own files at the root (the manifest, `installed.atl`, the
    /// sentinel), once every group went.
    RemoveInstallFile(&'static str),
    /// Remove the install folder itself if nothing is left in it (the last step of a full
    /// uninstall).
    RemoveInstallFolder,
}

/// An uninstall plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The steps, in order.
    pub actions: Vec<Action>,
    /// The groups that stay.
    pub kept: Vec<Group>,
    /// What is in an owned folder that no manifest lists (put there by hand): reported, never
    /// removed. Paths relative to the install folder, with `/`.
    pub left: Vec<String>,
    /// Listed files and folders that are not there any more.
    pub absent: Vec<RelPath>,
    /// The manifest that stays (the kept groups), or `None` when everything goes.
    pub remaining: Option<Manifest>,
    /// The bytes the files and derived roots hold.
    pub bytes: u64,
}

impl Plan {
    /// Every path on disk the plan removes: the install folder joined with a listed path, or a
    /// recorded shortcut.
    #[must_use]
    pub fn paths(&self, root: &Path) -> Vec<PathBuf> {
        self.actions
            .iter()
            .filter_map(|action| match action {
                Action::RemoveRegistration(registration) => (registration.kind
                    == RegKind::Shortcut)
                    .then(|| PathBuf::from(&registration.location)),
                Action::RemoveFile { path, .. }
                | Action::RemoveTree { path, .. }
                | Action::RemoveEmptyFolder(path) => Some(path.on(root)),
                Action::RemoveInstallFile(name) => Some(root.join(name)),
                Action::RemoveInstallFolder => Some(root.to_path_buf()),
            })
            .collect()
    }

    /// The `--dry-run` text: one line per step, then what stays and the total.
    #[must_use]
    pub fn dry_run_text(&self, root: &Path) -> String {
        let mut out = format!("uninstall plan for {}\n", root.display());
        for action in &self.actions {
            let _ = match action {
                Action::RemoveRegistration(r) if r.value.is_empty() => {
                    writeln!(out, "remove {} {}", r.kind.name(), r.location)
                }
                Action::RemoveRegistration(r) => {
                    writeln!(
                        out,
                        "remove {} {} value {}",
                        r.kind.name(),
                        r.location,
                        r.value
                    )
                }
                Action::RemoveFile { path, size } => {
                    writeln!(out, "remove file {} ({size} bytes)", path.as_str())
                }
                Action::RemoveTree { path, size } => writeln!(
                    out,
                    "remove folder and its content {} ({size} bytes)",
                    path.as_str()
                ),
                Action::RemoveEmptyFolder(path) => {
                    writeln!(out, "remove folder if empty {}", path.as_str())
                }
                Action::RemoveInstallFile(name) => writeln!(out, "remove {name}"),
                Action::RemoveInstallFolder => writeln!(out, "remove the install folder if empty"),
            };
        }
        for group in &self.kept {
            let _ = writeln!(out, "keep group {}", group.name());
        }
        for path in &self.absent {
            let _ = writeln!(out, "already gone {}", path.as_str());
        }
        for path in &self.left {
            let _ = writeln!(out, "leave {path} (not installed by Atlas)");
        }
        let _ = write!(out, "total {} bytes", self.bytes);
        out
    }
}

/// Whether the key `inner` is `outer` or inside it (keys of [`path_key`]).
pub(crate) fn within(inner: &str, outer: &str) -> bool {
    inner == outer
        || (inner.starts_with(outer)
            && (outer.ends_with('/') || inner.as_bytes().get(outer.len()) == Some(&b'/')))
}

/// Refuses a registered project that holds the install folder or lies in what goes.
fn check_projects(root: &Path, removed: &[&GroupEntries], projects: &[PathBuf]) -> Result<()> {
    let root_key = path_key(&root.to_string_lossy());
    for project in projects {
        let key = path_key(&project.to_string_lossy());
        let shown = project.display();
        if within(&root_key, &key) {
            return Err(err!(PROJECT_INSIDE, folder = ".", project = shown));
        }
        if !within(&key, &root_key) {
            continue;
        }
        let rest = key[root_key.len()..].trim_start_matches('/');
        for entries in removed {
            for derived in &entries.derived {
                if within(rest, &path_key(derived.as_str())) {
                    return Err(err!(
                        PROJECT_INSIDE,
                        folder = derived.as_str(),
                        project = shown
                    ));
                }
            }
            let mut paths = entries
                .files
                .iter()
                .map(|file| &file.path)
                .chain(&entries.folders);
            if paths.any(|path| within(&path_key(path.as_str()), rest)) {
                return Err(err!(PROJECT_INSIDE, folder = rest, project = shown));
            }
        }
    }
    Ok(())
}

/// The size of everything in the derived root `folder`, refusing one that holds a project. Links
/// are counted as themselves and never followed.
pub(crate) fn tree_size(root: &Path, folder: &RelPath) -> Result<u64> {
    let mut size = 0;
    let mut stack = vec![folder.on(root)];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| io_error("read", &dir, &e))?;
        for entry in entries {
            let entry = entry.map_err(|e| io_error("read", &dir, &e))?;
            let path = entry.path();
            if entry.file_name() == PROJECT_MANIFEST {
                let inside = path.strip_prefix(root).unwrap_or(&path);
                let project = inside.to_string_lossy().replace('\\', "/");
                return Err(err!(
                    PROJECT_INSIDE,
                    folder = folder.as_str(),
                    project = project
                ));
            }
            let kind = entry.file_type().map_err(|e| io_error("read", &path, &e))?;
            if kind.is_dir() {
                stack.push(path);
            } else if kind.is_file() {
                size += entry
                    .metadata()
                    .map_err(|e| io_error("read", &path, &e))?
                    .len();
            }
        }
    }
    Ok(size)
}

/// What is under the install folder that no manifest group lists: the install folder and every
/// listed folder no kept group lists are looked into, and the folders above listed paths.
pub(crate) fn unlisted(
    root: &Path,
    manifest: Option<&Manifest>,
    keep: &Keep,
) -> Result<Vec<String>> {
    let groups = manifest.map_or(&[][..], Manifest::groups);
    let mut skip = BTreeSet::new();
    let mut folders: BTreeMap<&str, bool> = BTreeMap::new();
    let mut above = BTreeSet::new();
    for entries in groups {
        let kept = keep.keeps(&entries.group);
        let leaves = entries
            .files
            .iter()
            .map(|file| &file.path)
            .chain(&entries.derived);
        for path in leaves {
            skip.insert(path.as_str());
            above.extend(path.ancestors());
        }
        for folder in &entries.folders {
            let open = folders.entry(folder.as_str()).or_insert(true);
            *open = *open && !kept;
            above.extend(folder.ancestors());
        }
    }
    let mut left = Vec::new();
    let mut queue = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = queue.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(io_error("read", &dir, &error)),
        };
        for entry in entries {
            let entry = entry.map_err(|e| io_error("read", &dir, &e))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if prefix.is_empty() && manifest.is_some() && INSTALL_FILES.contains(&name.as_str()) {
                continue;
            }
            let rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if skip.contains(rel.as_str()) {
                continue;
            }
            let open = match folders.get(rel.as_str()) {
                Some(open) => Some(*open),
                None => above.contains(rel.as_str()).then_some(true),
            };
            match open {
                Some(true) if is_dir => queue.push((entry.path(), rel)),
                Some(_) => {}
                None => left.push(rel),
            }
        }
    }
    left.sort();
    Ok(left)
}

/// Builds the uninstall plan of `manifest` for the groups `keep` does not keep. `projects` are
/// the registered project folders: none of them is ever inside what the plan removes.
///
/// # Errors
/// `ATL-INSTALL-0005`, `0004` or `0003` for the install folder ([`check_root`]); `0003` for a
/// derived root without this install's sentinel; `0004` for a project inside what would go;
/// `0007` when a folder cannot be read.
pub fn plan(root: &Path, manifest: &Manifest, keep: &Keep, projects: &[PathBuf]) -> Result<Plan> {
    let sentinel = check_root(root)?;
    let (kept, removed): (Vec<&GroupEntries>, Vec<&GroupEntries>) = manifest
        .groups()
        .iter()
        .partition(|entries| keep.keeps(&entries.group));
    check_projects(root, &removed, projects)?;
    let mut plan = Plan {
        actions: Vec::new(),
        kept: kept.iter().map(|entries| entries.group.clone()).collect(),
        left: unlisted(root, Some(manifest), keep)?,
        absent: Vec::new(),
        remaining: manifest.kept(keep),
        bytes: 0,
    };
    let registrations = removed.iter().flat_map(|entries| &entries.registrations);
    for registration in registrations.clone() {
        if registration.kind != RegKind::UninstallKey {
            plan.actions
                .push(Action::RemoveRegistration(registration.clone()));
        }
    }
    let files = removed
        .iter()
        .flat_map(|entries| entries.files.iter().map(|file| (&entries.group, file)));
    for (group, file) in files {
        let full = file.path.on(root);
        match std::fs::symlink_metadata(&full) {
            Ok(meta) if meta.is_dir() => plan.left.push(file.path.as_str().to_owned()),
            // A sample the person changed is the person's work.
            Ok(_)
                if group.is_sample(&file.path) && hash_file(&full)? != (file.size, file.sha256) =>
            {
                plan.left.push(file.path.as_str().to_owned());
            }
            Ok(meta) => {
                plan.bytes += meta.len();
                plan.actions.push(Action::RemoveFile {
                    path: file.path.clone(),
                    size: meta.len(),
                });
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                plan.absent.push(file.path.clone());
            }
            Err(error) => return Err(io_error("read", &full, &error)),
        }
    }
    for derived in removed.iter().flat_map(|entries| &entries.derived) {
        let full = derived.on(root);
        match std::fs::symlink_metadata(&full) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(err!(NO_SENTINEL, folder = derived.as_str())),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                plan.absent.push(derived.clone());
                continue;
            }
            Err(error) => return Err(io_error("read", &full, &error)),
        }
        let ours = Sentinel::read(&full)?.is_some_and(|found| {
            found.install_id == sentinel.install_id && found.written_for(&full)
        });
        if !ours {
            return Err(err!(NO_SENTINEL, folder = derived.as_str()));
        }
        let size = tree_size(root, derived)?;
        plan.bytes += size;
        plan.actions.push(Action::RemoveTree {
            path: derived.clone(),
            size,
        });
    }
    let kept_folders: BTreeSet<&RelPath> = kept.iter().flat_map(|e| &e.folders).collect();
    let mut folders: Vec<&RelPath> = removed
        .iter()
        .flat_map(|entries| &entries.folders)
        .filter(|folder| !kept_folders.contains(folder))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    folders.sort_by(|a, b| b.depth().cmp(&a.depth()).then_with(|| a.cmp(b)));
    for folder in folders {
        if folder.on(root).is_dir() {
            plan.actions.push(Action::RemoveEmptyFolder(folder.clone()));
        } else {
            plan.absent.push(folder.clone());
        }
    }
    for registration in registrations {
        if registration.kind == RegKind::UninstallKey {
            plan.actions
                .push(Action::RemoveRegistration(registration.clone()));
        }
    }
    if kept.is_empty() {
        plan.actions
            .extend(INSTALL_FILES.map(Action::RemoveInstallFile));
        plan.actions.push(Action::RemoveInstallFolder);
    }
    plan.absent.sort();
    plan.left.sort();
    Ok(plan)
}
