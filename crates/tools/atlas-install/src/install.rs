//! `atlas install` (INS-4, section 5 of the beta installer design): one release into a per-user
//! install folder, the Hub's copy, the Start menu shortcut, the entry in Settings > Apps and the
//! `.atl` association (INS-10).
//!
//! The steps, in order: check the folder and read the release (nothing written yet); make the
//! folder with its sentinel and the derived roots with theirs (adopting folders a development
//! build made, when the person agreed); stage the release under `update/<version>` with every
//! file checked; write the manifest that names everything the install will own; move the release
//! to `engines/<version>` in one rename and make it read-only; copy the Hub; write the shortcut
//! and the uninstall key, then the association; write `installed.atl`; check that the machine holds what the manifest
//! says. A failure before the manifest is written removes what this run made, so a bad payload
//! installs nothing; after it, the manifest names everything that might exist and running the
//! same install again finishes it.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use atlas_core::{err, Result};

use crate::association::{is_association, Association};
use crate::doc::{bad, read_doc};
use crate::errors::{ADOPT_ASKED, BAD_ROOT, FILE_CHANGED, PROJECT_INSIDE};
use crate::flush::write_flushed;
use crate::hub::{copy_to_keep, drop_copy, make_copy, place_hub};
use crate::install_source::{text_entry, Opened};
use crate::installed::{InstalledRelease, InstalledState, INSTALLED_FILE};
use crate::manifest::{
    FileEntry, Group, GroupEntries, Keep, Manifest, RegKind, Registration, RelPath, MANIFEST_FILE,
};
use crate::plan::{tree_size, within};
use crate::progress::{Meter, Progress};
use crate::release::{Release, RELEASE_FILE};
use crate::scan::{scan, Finding, RegValue, Registry, Watch};
use crate::sentinel::{
    io_error, path_key, write_atomic, Sentinel, PROJECT_MANIFEST, SENTINEL_FILE,
};
use crate::shortcut::Shortcut;

/// The Hub's path, in a release folder and in the install folder (sections 3 and 8).
pub const HUB_EXE: &str = "hub/atlas-hub.exe"; // fixed: the layout of the beta installer, section 3
/// The Start menu shortcut's file name (section 5).
pub const SHORTCUT_FILE: &str = "Atlas Hub.lnk"; // fixed: the one Start menu entry, decision 7
/// The entry in Settings > Apps (section 5).
pub const UNINSTALL_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\AtlasEngine"; // fixed: section 5
/// The name Settings > Apps shows.
const DISPLAY_NAME: &str = "Atlas Engine"; // fixed: section 5
/// The derived roots and their groups (section 3: caches, logs and downloads; settings and state).
const DERIVED: [(&str, bool); 5] = [
    ("cache", false),
    ("logs", false),
    ("update", false),
    ("config", true),
    ("state", true),
]; // fixed: the layout of section 3; `true` is the settings group
/// The folder the Hub's copy is written in before it is renamed into `hub/`.
pub(crate) const STAGING: &str = "update"; // fixed: section 3, the folder of work in progress

/// Where an install writes. Every place is given by the caller, so a test installs into folders
/// of its own and the command line passes the person's real ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    /// The install folder (`%LOCALAPPDATA%\Atlas` by default).
    pub root: PathBuf,
    /// The folder the Start menu shortcut goes in (it must exist).
    pub start_menu: PathBuf,
    /// The uninstall key under `HKCU\` ([`UNINSTALL_KEY`]).
    pub uninstall_key: String,
    /// The person's classes under `HKCU\` ([`crate::CLASSES_KEY`]), for the `.atl` files.
    pub classes_key: String,
    /// System folders: the install folder may be neither one nor inside one.
    pub system_folders: Vec<PathBuf>,
    /// The person's own folders (the profile, `%LOCALAPPDATA%`, `%APPDATA%`): the install folder
    /// may be inside one but neither one nor above one.
    pub user_folders: Vec<PathBuf>,
}

/// What to install and how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallRequest {
    /// A payload zip, a one-file setup that ends with one, or a release folder.
    pub source: PathBuf,
    /// Where it goes.
    pub places: Places,
    /// The Hub's `AppUserModelID`, carried by the shortcut (`AtlasEngine.Hub`).
    pub app_id: String,
    /// The publisher Settings > Apps shows.
    pub publisher: String,
    /// Today, `yyyy-mm-dd`.
    pub date: String,
    /// The id of a new install ([`new_install_id`]); an existing install keeps its own.
    pub install_id: String,
    /// The person agreed to adopt folders of the layout made before this install (a development
    /// build's `cache` and `state`), which hold no sentinel.
    pub adopt: bool,
    /// The person gives the `.atl` files to Atlas although another program opens them
    /// ([`crate::association_owner`]); without it that program keeps them.
    pub take_association: bool,
}

/// What an install did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// The release installed.
    pub version: String,
    /// The manifest written.
    pub manifest: Manifest,
    /// The Start menu shortcut.
    pub shortcut: PathBuf,
    /// The folders adopted (relative to the install folder).
    pub adopted: Vec<String>,
    /// The class of the other program that keeps the `.atl` files, if one does.
    pub association_kept: Option<String>,
}

/// The points between steps where a test stops a run as if the process were killed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Root,
    Staged,
    Manifest,
    Moved,
    ReadOnly,
    HubKept,
    Hub,
    Shortcut,
    Key,
    Association,
    State,
}

#[cfg(test)]
impl Step {
    pub(crate) const ALL: [Self; 11] = [
        Self::Root,
        Self::Staged,
        Self::Manifest,
        Self::Moved,
        Self::ReadOnly,
        Self::HubKept,
        Self::Hub,
        Self::Shortcut,
        Self::Key,
        Self::Association,
        Self::State,
    ];
}

/// The day of `unix_seconds` (UTC) as `yyyy-mm-dd` (the civil-from-days algorithm).
#[must_use]
pub fn date_of(unix_seconds: u64) -> String {
    let days = i64::try_from(unix_seconds / 86_400).unwrap_or(i64::MAX / 2) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// What this run made before the manifest was written, removed again on a failure.
#[derive(Default)]
pub(crate) struct Made(Vec<(PathBuf, bool)>);

impl Made {
    fn file(&mut self, path: PathBuf) {
        self.0.push((path, false));
    }

    fn folder(&mut self, path: PathBuf) {
        self.0.push((path, true));
    }

    /// Removes what was made, newest first; a folder only when it is empty.
    fn undo(self) {
        for (path, folder) in self.0.into_iter().rev() {
            let _ = if folder {
                fs::remove_dir(&path)
            } else {
                fs::remove_file(&path)
            };
        }
    }
}

/// What the checks found in the install folder.
pub(crate) struct Target {
    sentinel: Option<Sentinel>,
    exists: bool,
    /// Derived roots present without this install's sentinel.
    adopt: Vec<&'static str>,
    pub(crate) manifest: Option<Manifest>,
    installed: Option<InstalledState>,
}

fn refused(reason: &str) -> atlas_core::AtlasError {
    err!(BAD_ROOT, reason = reason)
}

/// Section 5 step 1: the folder is not a drive root, a system folder, one of the person's own
/// folders or above one; it holds no project; it is new, empty, an install of its own or holds
/// only folders of the layout (adopted only when `adopt`). Nothing is written.
pub(crate) fn check_target(places: &Places, adopt: bool) -> Result<Target> {
    let root = &places.root;
    if root.parent().is_none() {
        return Err(refused("it is a drive or file-system root"));
    }
    let key = path_key(&root.to_string_lossy());
    let of = |paths: &[PathBuf]| -> Vec<String> {
        paths
            .iter()
            .map(|p| path_key(&p.to_string_lossy()))
            .collect()
    };
    if of(&places.system_folders)
        .iter()
        .any(|system| within(&key, system))
    {
        return Err(refused("it is a system folder or inside one"));
    }
    if of(&places.user_folders)
        .iter()
        .any(|user| within(user, &key))
    {
        return Err(refused(
            "it is one of the person's own folders or holds one",
        ));
    }
    let mut target = Target {
        sentinel: None,
        exists: false,
        adopt: Vec::new(),
        manifest: None,
        installed: None,
    };
    match fs::symlink_metadata(root) {
        Ok(meta) if meta.is_dir() => target.exists = true,
        Ok(_) => return Err(refused("it is a file or a link")),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(target),
        Err(error) => return Err(io_error("read", root, &error)),
    }
    if fs::symlink_metadata(root.join(PROJECT_MANIFEST)).is_ok() {
        let project = PROJECT_MANIFEST;
        return Err(err!(PROJECT_INSIDE, folder = ".", project = project));
    }
    target.sentinel = Sentinel::read(root)?;
    match &target.sentinel {
        Some(sentinel) if !sentinel.written_for(root) => {
            return Err(refused(
                "its sentinel was written for another folder (a copied install)",
            ));
        }
        Some(_) => {
            target.manifest = read_doc(root, MANIFEST_FILE, Manifest::parse)?;
            target.installed = read_doc(root, INSTALLED_FILE, InstalledState::parse)?;
        }
        None => {
            let entries = fs::read_dir(root).map_err(|error| io_error("read", root, &error))?;
            for entry in entries {
                let entry = entry.map_err(|error| io_error("read", root, &error))?;
                let name = entry.file_name();
                let layout = DERIVED.iter().any(|(derived, _)| name == *derived);
                if !layout || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    return Err(refused("it holds files and no sentinel (.atlas-root)"));
                }
            }
        }
    }
    for name in ["engines", "hub"] {
        if fs::symlink_metadata(root.join(name)).is_ok_and(|meta| !meta.is_dir()) {
            return Err(refused("a folder of its layout is a file or a link"));
        }
    }
    for (name, _) in DERIVED {
        let full = root.join(name);
        match fs::symlink_metadata(&full) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(refused("a folder of its layout is a file or a link")),
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(io_error("read", &full, &error)),
        }
        let ours = match (&target.sentinel, Sentinel::read(&full)?) {
            (Some(root_sentinel), Some(found)) => {
                found.install_id == root_sentinel.install_id && found.written_for(&full)
            }
            _ => false,
        };
        if !ours {
            tree_size(root, &RelPath::new(name)?)?;
            target.adopt.push(name);
        }
    }
    if !target.adopt.is_empty() && !adopt {
        let folders = target.adopt.join(", ");
        return Err(err!(ADOPT_ASKED, folder = folders));
    }
    Ok(target)
}

/// Writes `sentinel` into `folder`.
fn write_sentinel(folder: &Path, install_id: &str) -> Result<()> {
    let text = Sentinel::new(install_id, folder)?.to_text()?;
    let path = folder.join(SENTINEL_FILE);
    write_flushed(&path, text.as_bytes())
}

/// The release's group: its folders and files under `engines/<version>`, with `release.atl`.
fn release_group(release: &Release, text: &str) -> Result<GroupEntries> {
    let base = RelPath::new("engines")?.child(&release.version)?;
    let mut entries = GroupEntries::new(Group::Release(release.version.clone()));
    let mut folders = std::collections::BTreeSet::new();
    folders.insert(RelPath::new("engines")?);
    folders.insert(base.clone());
    for file in &release.files {
        let path = RelPath::new(&format!("{}/{}", base.as_str(), file.path.as_str()))?;
        for above in path.ancestors() {
            folders.insert(RelPath::new(above)?);
        }
        entries.files.push(FileEntry {
            path,
            size: file.size,
            sha256: file.sha256,
        });
    }
    entries
        .files
        .push(text_entry(base.child(RELEASE_FILE)?, text));
    entries.folders = folders.into_iter().collect();
    Ok(entries)
}

/// What the Hub's group of `manifest` registers outside the install folder.
fn hub_registrations(manifest: Option<&Manifest>) -> Vec<Registration> {
    let groups = manifest.map(Manifest::groups).unwrap_or_default().iter();
    groups
        .filter(|e| e.group == Group::Hub)
        .flat_map(|e| e.registrations.clone())
        .collect()
}

/// The manifest after this install: the other releases kept, this release, the Hub with its
/// shortcut, uninstall key and association, and the derived roots.
fn next_manifest(
    old: Option<&Manifest>,
    release: &Release,
    text: &str,
    shortcut: &Path,
    key: &str,
    association: &[Registration],
    kept: Option<FileEntry>,
) -> Result<Manifest> {
    let Some(hub) = release.files.iter().find(|f| f.path.as_str() == HUB_EXE) else {
        return Err(bad(RELEASE_FILE, format!("it lists no {HUB_EXE}")));
    };
    let mut groups: Vec<GroupEntries> = old
        .map(Manifest::groups)
        .unwrap_or_default()
        .iter()
        .filter(|e| matches!(&e.group, Group::Release(v) if *v != release.version))
        .cloned()
        .collect();
    groups.push(release_group(release, text)?);
    let mut hub_group = GroupEntries::new(Group::Hub);
    hub_group.folders.push(RelPath::new("hub")?);
    hub_group.files.push(FileEntry {
        path: RelPath::new(HUB_EXE)?,
        ..hub.clone()
    });
    hub_group.files.extend(kept);
    let link = shortcut.to_string_lossy();
    hub_group.registrations = vec![
        Registration::new(RegKind::Shortcut, &link, "")?,
        Registration::new(RegKind::UninstallKey, key, "")?,
    ];
    hub_group.registrations.extend_from_slice(association);
    // The association is planned again by each install; the rest of an older one stays recorded.
    let mut old_hub = hub_registrations(old);
    old_hub.retain(|registration| !is_association(&registration.location));
    for registration in old_hub {
        if !hub_group.registrations.contains(&registration) {
            hub_group.registrations.push(registration);
        }
    }
    groups.push(hub_group);
    groups.extend(derived_groups()?);
    Manifest::new(groups)
}

/// The groups of the derived roots: the caches, then the settings.
pub(crate) fn derived_groups() -> Result<Vec<GroupEntries>> {
    let mut groups = Vec::new();
    for settings in [false, true] {
        let group = if settings {
            Group::Settings
        } else {
            Group::Caches
        };
        let mut entries = GroupEntries::new(group);
        for (name, in_settings) in DERIVED {
            if in_settings == settings {
                entries.derived.push(RelPath::new(name)?);
            }
        }
        groups.push(entries);
    }
    Ok(groups)
}

/// The values of the uninstall key (section 5).
fn key_values(
    request: &InstallRequest,
    version: &str,
    bytes: u64,
    hub: &str,
) -> Vec<(&'static str, RegValue)> {
    let root = request.places.root.to_string_lossy().into_owned();
    let text = |s: &str| RegValue::Text(s.to_owned());
    let kib = u32::try_from(bytes.div_ceil(1024)).unwrap_or(u32::MAX);
    vec![
        ("DisplayName", text(DISPLAY_NAME)),
        ("DisplayVersion", text(version)),
        ("Publisher", text(&request.publisher)),
        ("DisplayIcon", text(hub)),
        ("InstallLocation", text(&root)),
        ("InstallDate", text(&request.date.replace('-', ""))),
        ("EstimatedSize", RegValue::Number(kib)),
        ("UninstallString", text(&format!("\"{hub}\" --uninstall"))),
        (
            "QuietUninstallString",
            text(&format!("\"{hub}\" --uninstall --yes")),
        ),
        ("NoModify", RegValue::Number(1)),
        ("NoRepair", RegValue::Number(1)),
    ]
}

/// Sets the read-only attribute of every file of `entries` (the installed release).
fn make_read_only(root: &Path, entries: &GroupEntries) -> Result<()> {
    for file in &entries.files {
        let full = file.path.on(root);
        let mut permissions = fs::metadata(&full)
            .map_err(|error| io_error("read", &full, &error))?
            .permissions();
        if !permissions.readonly() {
            permissions.set_readonly(true);
            fs::set_permissions(&full, permissions)
                .map_err(|error| io_error("protect", &full, &error))?;
        }
    }
    Ok(())
}

/// Installs the release `request.source` (section 5, steps 1 to 7) and returns what it did.
///
/// # Errors
/// `ATL-INSTALL-0005` for a refused install folder, `0004` for a project in it, `0014` for
/// folders of its layout that need the person's agreement, `0015` for an installed release of
/// the same version with other files, what reading the payload refuses (`0008` to `0011`, `0001`),
/// `0012` for a shortcut that cannot be written, and `0007` when the disk or the registry fails.
pub fn install(request: &InstallRequest, registry: &mut dyn Registry) -> Result<Installed> {
    install_reporting(request, registry, &mut |_| {})
}

/// [`install`], telling `report` how far it is: the bytes of a setup's payload checked and of the
/// release written, of all there are.
///
/// # Errors
/// What [`install`] refuses.
pub fn install_reporting(
    request: &InstallRequest,
    registry: &mut dyn Registry,
    report: &mut dyn FnMut(Progress),
) -> Result<Installed> {
    run(request, registry, None, report)?.ok_or_else(|| refused("the install stopped"))
}

/// The release at `source` (a payload zip, a one-file setup or a release folder): what
/// [`install`] would install. It only reads, and leaves the files unchecked.
///
/// # Errors
/// What opening the source refuses (`0008` to `0011`, `0001`), `0007` when it cannot be read.
pub fn read_release(source: &Path) -> Result<Release> {
    Ok(Opened::open(source)?.release)
}

/// The folders at `places.root` an install there would adopt (a development build's `cache` and
/// `state`), relative to it: the person agrees to them first ([`InstallRequest::adopt`]). It only
/// reads.
///
/// # Errors
/// `ATL-INSTALL-0005` and `0004` as [`install`], `0007` when the folder cannot be read.
pub fn folders_to_adopt(places: &Places) -> Result<Vec<String>> {
    let target = check_target(places, true)?;
    Ok(target.adopt.iter().map(|name| (*name).to_owned()).collect())
}

/// [`install`], stopping without any clean-up before `stop` as a killed process would.
pub(crate) fn run(
    request: &InstallRequest,
    registry: &mut dyn Registry,
    stop: Option<Step>,
    report: &mut dyn FnMut(Progress),
) -> Result<Option<Installed>> {
    run_as(request, registry, stop, report, false)
}

/// [`run`]; going `back`, the release installed keeps no copy of the Hub before it, so there is
/// nothing to go back to after it.
pub(crate) fn run_as(
    request: &InstallRequest,
    registry: &mut dyn Registry,
    stop: Option<Step>,
    report: &mut dyn FnMut(Progress),
    back: bool,
) -> Result<Option<Installed>> {
    let places = &request.places;
    let root = &places.root;
    let target = check_target(places, request.adopt)?;
    let mut opened = Opened::open(&request.source)?;
    let mut meter = Meter::new(opened.bytes(), report);
    opened.check(&mut meter)?;
    let version = opened.release.version.clone();
    let shortcut = places.start_menu.join(SHORTCUT_FILE);
    let hub = RelPath::new(HUB_EXE)?.on(root);
    let association = Association::plan(
        registry,
        &places.classes_key,
        &hub.to_string_lossy(),
        &hub_registrations(target.manifest.as_ref()),
        request.take_association,
    )?;
    let before = target.manifest.as_ref();
    let kept = if back {
        None
    } else {
        copy_to_keep(root, before, target.installed.as_ref(), &version)?
    };
    let manifest = next_manifest(
        before,
        &opened.release,
        &opened.text,
        &shortcut,
        &places.uninstall_key,
        &association.records,
        kept.clone(),
    )?;
    let release_dir = RelPath::new("engines")?.child(&version)?.on(root);
    let staging = RelPath::new(STAGING)?.child(&version)?.on(root);

    let mut made = Made::default();
    let prepared = prepare(request, &target, &mut made).and_then(|()| {
        if stop == Some(Step::Root) {
            return Ok(false);
        }
        if fs::symlink_metadata(&release_dir).is_ok() {
            opened.check_present(&release_dir)?;
        } else {
            if fs::symlink_metadata(&staging).is_ok() {
                fs::remove_dir_all(&staging).map_err(|e| io_error("remove", &staging, &e))?;
            }
            opened.stage(&staging, &mut meter)?;
        }
        Ok(true)
    });
    match prepared {
        Ok(true) => {}
        Ok(false) => return Ok(None),
        Err(error) => {
            made.undo();
            return Err(error);
        }
    }
    if stop == Some(Step::Staged) {
        return Ok(None);
    }
    if !place_release(root, before, &manifest, &version, kept.as_ref(), stop)? {
        return Ok(None);
    }
    place_hub(root, &release_dir, &version)?;
    if stop == Some(Step::Hub) {
        return Ok(None);
    }
    write_shortcut(request, &hub, &shortcut)?;
    if stop == Some(Step::Shortcut) {
        return Ok(None);
    }
    write_key(request, &manifest, &version, &hub, registry)?;
    if stop == Some(Step::Key) {
        return Ok(None);
    }
    association.write(registry)?;
    if stop == Some(Step::Association) {
        return Ok(None);
    }
    let state = next_state(target.installed, &version, &request.date)?;
    write_atomic(&root.join(INSTALLED_FILE), &state.to_text()?)?;
    if stop == Some(Step::State) {
        return Ok(None);
    }
    verify(
        root,
        &manifest,
        &version,
        registry,
        &shortcut,
        &places.uninstall_key,
    )?;
    meter.finish();
    Ok(Some(Installed {
        version,
        manifest,
        shortcut,
        adopted: target.adopt.iter().map(|name| (*name).to_owned()).collect(),
        association_kept: association.kept,
    }))
}

/// Writes `manifest`, then puts the staged release `version` in its folder, read only, and the copy
/// of the Hub before it, `kept`, beside the Hub. `false` when a test stops it.
fn place_release(
    root: &Path,
    before: Option<&Manifest>,
    manifest: &Manifest,
    version: &str,
    kept: Option<&FileEntry>,
    stop: Option<Step>,
) -> Result<bool> {
    drop_copy(root, before, kept)?;
    write_atomic(&root.join(MANIFEST_FILE), &manifest.to_text()?)?;
    if stop == Some(Step::Manifest) {
        return Ok(false);
    }
    move_release(root, version)?;
    if stop == Some(Step::Moved) {
        return Ok(false);
    }
    let group = Group::Release(version.to_owned());
    if let Some(entries) = manifest.groups().iter().find(|e| e.group == group) {
        make_read_only(root, entries)?;
    }
    if stop == Some(Step::ReadOnly) {
        return Ok(false);
    }
    if let Some(kept) = kept {
        make_copy(root, kept)?;
    }
    if stop == Some(Step::HubKept) {
        return Ok(false);
    }
    Ok(true)
}

/// Writes the Start menu shortcut of the Hub at `hub`.
fn write_shortcut(request: &InstallRequest, hub: &Path, shortcut: &Path) -> Result<()> {
    let working = RelPath::new("hub")?.on(&request.places.root);
    Shortcut {
        target: hub.to_string_lossy().into_owned(),
        working_dir: working.to_string_lossy().into_owned(),
        icon_index: 0,
        app_id: Some(request.app_id.clone()),
    }
    .write(shortcut)
}

/// Writes the values of Settings > Apps for the release `version` and the Hub at `hub`.
fn write_key(
    request: &InstallRequest,
    manifest: &Manifest,
    version: &str,
    hub: &Path,
    registry: &mut dyn Registry,
) -> Result<()> {
    let files = manifest.groups().iter().flat_map(|e| &e.files);
    let bytes = files.map(|f| f.size).sum();
    for (name, value) in key_values(request, version, bytes, &hub.to_string_lossy()) {
        registry.write_value(&request.places.uninstall_key, name, &value)?;
    }
    Ok(())
}

/// Moves the staged release to its folder under `engines/` in one rename, unless it is there.
fn move_release(root: &Path, version: &str) -> Result<()> {
    let release_dir = RelPath::new("engines")?.child(version)?.on(root);
    let staging = RelPath::new(STAGING)?.child(version)?.on(root);
    if fs::symlink_metadata(&release_dir).is_ok() {
        return Ok(());
    }
    let engines = root.join("engines");
    fs::create_dir_all(&engines).map_err(|e| io_error("create", &engines, &e))?;
    fs::rename(&staging, &release_dir).map_err(|e| io_error("move", &staging, &e))
}

/// Makes the install folder with its sentinel and the derived roots with theirs, recording what
/// was made in `made`.
pub(crate) fn prepare(request: &InstallRequest, target: &Target, made: &mut Made) -> Result<()> {
    let root = &request.places.root;
    if !target.exists {
        fs::create_dir(root).map_err(|error| io_error("create", root, &error))?;
        made.folder(root.clone());
    }
    let install_id = if let Some(sentinel) = &target.sentinel {
        sentinel.install_id.clone()
    } else {
        write_sentinel(root, &request.install_id)?;
        made.file(root.join(SENTINEL_FILE));
        request.install_id.clone()
    };
    for (name, _) in DERIVED {
        let full = root.join(name);
        let adopted = target.adopt.contains(&name);
        if !adopted && fs::symlink_metadata(&full).is_ok() {
            continue;
        }
        if !adopted {
            fs::create_dir(&full).map_err(|error| io_error("create", &full, &error))?;
            made.folder(full.clone());
        }
        write_sentinel(&full, &install_id)?;
        made.file(full.join(SENTINEL_FILE));
    }
    Ok(())
}

/// `installed.atl` after this install: the release added (or its date renewed) and made the
/// default, the Hub at its version, the sources kept.
fn next_state(old: Option<InstalledState>, version: &str, date: &str) -> Result<InstalledState> {
    let mut state = old.unwrap_or(InstalledState {
        releases: Vec::new(),
        default_release: None,
        hub: version.to_owned(),
        sources: Vec::new(),
    });
    match state.releases.iter_mut().find(|r| r.version == version) {
        Some(release) => date.clone_into(&mut release.date),
        None => state.releases.push(InstalledRelease {
            version: version.to_owned(),
            folder: RelPath::new("engines")?.child(version)?,
            date: date.to_owned(),
        }),
    }
    state.default_release = Some(version.to_owned());
    version.clone_into(&mut state.hub);
    Ok(state)
}

/// Section 5 step 7: everything the manifest lists for the release `version` and the Hub exists
/// with its hash, and the shortcut and the key are there. Another release is not this run's: one
/// damaged long ago does not stop an update.
fn verify(
    root: &Path,
    manifest: &Manifest,
    version: &str,
    registry: &dyn Registry,
    shortcut: &Path,
    key: &str,
) -> Result<()> {
    let watch = Watch {
        shortcuts: vec![shortcut.to_path_buf()],
        owned_keys: vec![key.to_owned()],
        shared_keys: Vec::new(),
        pin_folders: Vec::new(),
    };
    let groups = manifest.groups().iter().map(|e| e.group.clone());
    let keep = groups
        .filter(|group| !matches!(group, Group::Release(other) if other != version))
        .fold(Keep::nothing(), Keep::with);
    let findings = scan(root, manifest.kept(&keep).as_ref(), registry, &watch)?;
    let missing = findings.iter().find_map(|finding| match finding {
        Finding::Missing(path) | Finding::Changed(path) => Some(path.clone()),
        Finding::ShortcutMissing(path) => Some(path.display().to_string()),
        Finding::RegistryMissing { key, .. } => Some(key.clone()),
        _ => None,
    });
    match missing {
        Some(name) => {
            let reason = "it is missing or changed after the install";
            Err(err!(
                FILE_CHANGED,
                name = name,
                file = "the install folder",
                reason = reason
            ))
        }
        None => Ok(()),
    }
}
