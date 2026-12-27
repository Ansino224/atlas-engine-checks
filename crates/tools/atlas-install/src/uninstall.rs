//! `atlas uninstall` (INS-5, section 6 of the beta installer design): the plan carried out on the
//! machine, after the running check, with the traces Windows wrote by itself (section 2.5).
//!
//! The order: nothing of Atlas runs (the lock files of [`crate::running`]); the plan's
//! registrations, files (read-only ones too: std removes them on Windows), derived
//! roots and empty folders; the traces of programs that are gone (the shell's name cache values
//! and taskbar pins into the install folder); then, only when nothing failed, the uninstall key,
//! and the manifest, `installed.atl` and the sentinel when every group went (or the manifest and
//! `installed.atl` of the kept groups). A file that cannot be removed stops nothing: it is named
//! in [`Uninstalled::locked`], and the manifest and the uninstall key stay as they were, so the
//! same uninstall run again finishes.
//!
//! [`copy_to_temp`] and [`clean_up_later`] are the temporary copy of step 3 and its clean-up of
//! step 7: a running program cannot remove its own file, so the uninstaller runs from a copy in
//! the temporary folder, which a detached system command removes after it ends.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use atlas_core::{err, Result};

use crate::association::{is_association, is_extension_key, taken_over};
use crate::doc::{bad, read_doc};
use crate::errors::BAD_ROOT;
use crate::installed::{InstalledState, INSTALLED_FILE};
use crate::manifest::{Group, Keep, Manifest, RegKind, Registration, MANIFEST_FILE};
use crate::plan::{plan, tree_size, within, Action, Plan};
use crate::progress::{Meter, Progress};
use crate::running::refuse_running;
use crate::scan::{pins_into, RegValue, Registry, Watch};
use crate::sentinel::{check_root, io_error, new_install_id, path_key, write_atomic};

/// The state folder, under the install folder (section 3): the running locks live in it.
pub const STATE_DIR: &str = "state"; // fixed: the layout of the beta installer, section 3
/// The shell's friendly-name cache (section 2.5).
pub const NAME_CACHE_KEY: &str =
    r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache"; // fixed: section 2.5
/// The taskbar pins' folder under `%APPDATA%` (section 2.5).
pub const TASKBAR_PINS: [&str; 5] = [
    "Microsoft",
    "Internet Explorer",
    "Quick Launch",
    "User Pinned",
    "TaskBar",
]; // fixed: section 2.5
/// The start of the temporary copy's folder name (section 6 step 3).
pub const COPY_PREFIX: &str = "atlas-uninstall-"; // fixed: section 6 step 3

/// What to uninstall.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UninstallRequest {
    /// The install folder.
    pub root: PathBuf,
    /// The groups that stay.
    pub keep: Keep,
    /// The registered project folders: none is ever inside what goes.
    pub projects: Vec<PathBuf>,
    /// The traces of section 2.5: the shared keys (the shell's name cache) and the taskbar pin
    /// folders; the rest of the watch is the scan's.
    pub traces: Watch,
    /// State folders besides the install's own in which a Hub or a Studio may hold its running
    /// lock ([`crate::person_states`]), as [`crate::UpdateRequest::states`].
    pub states: Vec<PathBuf>,
}

/// What an uninstall did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uninstalled {
    /// The plan carried out.
    pub plan: Plan,
    /// What could not be removed, each `<path>: <reason>`. Not empty means not finished: the
    /// manifest and the uninstall key stay, and running the uninstall again finishes it.
    pub locked: Vec<String>,
    /// The traces of section 2.5 removed (registry values and pins).
    pub traces: Vec<String>,
}

impl Uninstalled {
    /// Whether everything the plan names went.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.locked.is_empty()
    }
}

/// The install's manifest.
///
/// # Errors
/// `ATL-INSTALL-0001` when there is none or it is damaged, `0007` when it cannot be read.
pub fn read_manifest(root: &Path) -> Result<Manifest> {
    read_doc(root, MANIFEST_FILE, Manifest::parse)?
        .ok_or_else(|| bad(MANIFEST_FILE, "it is not in the install folder"))
}

/// The plan of `request` (the `--dry-run`): it only reads.
///
/// # Errors
/// What [`check_root`], [`read_manifest`] and [`plan`] refuse.
pub fn uninstall_plan(request: &UninstallRequest) -> Result<Plan> {
    check_root(&request.root)?;
    let manifest = read_manifest(&request.root)?;
    plan(&request.root, &manifest, &request.keep, &request.projects)
}

/// The size in bytes of each group of `manifest` on the machine, for the person to choose from:
/// its files as the manifest records them and everything in its derived folders. `None` when
/// such a folder cannot be read or holds a project, which an uninstall of the group refuses.
#[must_use]
pub fn group_sizes(root: &Path, manifest: &Manifest) -> Vec<(Group, Option<u64>)> {
    let sizes = manifest.groups().iter().map(|entries| {
        let files: u64 = entries.files.iter().map(|file| file.size).sum();
        let present = entries.derived.iter().filter(|f| f.on(root).exists());
        let derived: Option<u64> = present.map(|f| tree_size(root, f).ok()).sum();
        (entries.group.clone(), derived.map(|size| files + size))
    });
    sizes.collect()
}

/// The check of section 6 step 1, made before anything is removed and before an uninstaller's
/// temporary copy starts: the install folder is one, and no Hub or Studio holds a running lock in
/// its state folder or in `request.states`.
///
/// # Errors
/// What [`check_root`] refuses; `ATL-INSTALL-0016` while a Hub or a Studio runs, `0007` when a
/// state folder cannot be read.
pub fn uninstall_check(request: &UninstallRequest) -> Result<()> {
    check_root(&request.root)?;
    let mut states = vec![request.root.join(STATE_DIR)];
    states.extend(request.states.iter().cloned());
    refuse_running(&states, None)
}

/// Uninstalls the groups `request.keep` does not keep (section 6 steps 1, 4, 5 and 6).
///
/// # Errors
/// `ATL-INSTALL-0016` while a Hub or a Studio runs (nothing is removed); what
/// [`uninstall_plan`] refuses; `0007` when the registry cannot be read or the kept groups'
/// files cannot be written. A file that cannot be removed is not an error: see
/// [`Uninstalled::locked`].
pub fn uninstall(request: &UninstallRequest, registry: &mut dyn Registry) -> Result<Uninstalled> {
    uninstall_reporting(request, registry, &mut |_| {})
}

/// [`uninstall`], telling `report` how far it is: the actions of the plan carried out, of all.
///
/// # Errors
/// What [`uninstall`] refuses.
pub fn uninstall_reporting(
    request: &UninstallRequest,
    registry: &mut dyn Registry,
    report: &mut dyn FnMut(Progress),
) -> Result<Uninstalled> {
    uninstall_check(request)?;
    remove_groups(request, registry, report)
}

/// [`uninstall_reporting`] without the running check, which the caller made.
pub(crate) fn remove_groups(
    request: &UninstallRequest,
    registry: &mut dyn Registry,
    report: &mut dyn FnMut(Progress),
) -> Result<Uninstalled> {
    let root = &request.root;
    let plan = uninstall_plan(request)?;
    let mut locked = Vec::new();
    let mut last = Vec::new();
    let mut meter = Meter::new(plan.actions.len() as u64, report);
    for action in &plan.actions {
        match action {
            Action::RemoveRegistration(r) if r.kind == RegKind::UninstallKey => {
                last.push(action);
                continue;
            }
            Action::RemoveInstallFile(_) | Action::RemoveInstallFolder => {
                last.push(action);
                continue;
            }
            Action::RemoveRegistration(r) => remove_registration(r, registry, &mut locked),
            Action::RemoveFile { path, .. } => remove_listed_file(&path.on(root), &mut locked),
            Action::RemoveTree { path, .. } => {
                let full = path.on(root);
                if let Err(error) = fs::remove_dir_all(&full) {
                    if error.kind() != ErrorKind::NotFound {
                        locked.push(format!("{}: {error}", full.display()));
                    }
                }
            }
            Action::RemoveEmptyFolder(path) => remove_empty_folder(&path.on(root), &mut locked),
        }
        meter.add(1);
    }
    let associated = plan.actions.iter().any(
        |action| matches!(action, Action::RemoveRegistration(r) if is_association(&r.location)),
    );
    if associated {
        registry.associations_changed();
    }
    let traces = remove_traces(root, &request.traces, registry, &mut locked)?;
    if locked.is_empty() {
        for action in last {
            match action {
                Action::RemoveRegistration(r) => remove_registration(r, registry, &mut locked),
                Action::RemoveInstallFile(name) => {
                    let path = root.join(name);
                    if let Err(error) = fs::remove_file(&path) {
                        if error.kind() != ErrorKind::NotFound {
                            locked.push(format!("{}: {error}", path.display()));
                        }
                    }
                }
                _ => remove_empty_folder(root, &mut locked),
            }
            meter.add(1);
        }
        if let Some(remaining) = &plan.remaining {
            write_kept(root, remaining, registry)?;
        }
    }
    Ok(Uninstalled {
        plan,
        locked,
        traces,
    })
}

/// Removes one registration; a shortcut or a value already gone is not a failure. A value of the
/// `.atl` key that another program changed stays, and that key goes once nothing is in it.
fn remove_registration(r: &Registration, registry: &mut dyn Registry, locked: &mut Vec<String>) {
    let result = match r.kind {
        RegKind::Shortcut => match fs::remove_file(&r.location) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                locked.push(format!("{}: {error}", r.location));
                return;
            }
            _ => Ok(true),
        },
        RegKind::RegistryValue if taken_over(registry, &r.location, &r.value) => Ok(false),
        RegKind::RegistryValue => registry
            .delete_value(&r.location, &r.value)
            .and_then(|gone| {
                if is_extension_key(&r.location) {
                    registry.delete_empty_key(&r.location)
                } else {
                    Ok(gone)
                }
            }),
        RegKind::RegistryKey | RegKind::UninstallKey => registry.delete_key(&r.location),
    };
    if let Err(error) = result {
        locked.push(format!("{}: {error}", r.location));
    }
}

/// Removes a file the manifest lists. The release's files are read-only (section 5 step 3);
/// std's `remove_file` removes a read-only file on Windows itself (measured 2026-12-11, rustc
/// 1.97, Windows 11 26100: clearing the attribute first changed no test, so it was dropped).
fn remove_listed_file(path: &Path, locked: &mut Vec<String>) {
    if let Err(error) = fs::remove_file(path) {
        if error.kind() != ErrorKind::NotFound {
            locked.push(format!("{}: {error}", path.display()));
        }
    }
}

/// Removes a folder if it is empty. A folder that still holds something is left: what it holds
/// is in the plan's `left` or already named as locked.
fn remove_empty_folder(path: &Path, locked: &mut Vec<String>) {
    if let Err(error) = fs::remove_dir(path) {
        let empty = fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_none());
        if error.kind() != ErrorKind::NotFound && empty {
            locked.push(format!("{}: {error}", path.display()));
        }
    }
}

/// The program a name-cache value names: the value's name up to its last `.exe`, else all of it.
fn program_of(name: &str) -> &Path {
    let end = name
        .to_ascii_lowercase()
        .rfind(".exe")
        .map_or(name.len(), |index| index + 4);
    Path::new(name.get(..end).unwrap_or(name))
}

/// Removes the traces of section 2.5 that name a program inside the install folder that is no
/// longer there: values of the shared keys and taskbar pins. Returns what went.
fn remove_traces(
    root: &Path,
    traces: &Watch,
    registry: &mut dyn Registry,
    locked: &mut Vec<String>,
) -> Result<Vec<String>> {
    let root_key = path_key(&root.to_string_lossy());
    let mut removed = Vec::new();
    for key in &traces.shared_keys {
        for name in registry.value_names(key)?.unwrap_or_default() {
            if !within(&path_key(&name), &root_key) || program_of(&name).exists() {
                continue;
            }
            match registry.delete_value(key, &name) {
                Ok(_) => removed.push(format!("{key} value {name}")),
                Err(error) => locked.push(format!("{key} value {name}: {error}")),
            }
        }
    }
    for (pin, target) in pins_into(root, &traces.pin_folders)? {
        if Path::new(&target).exists() {
            continue;
        }
        match fs::remove_file(&pin) {
            Ok(()) => removed.push(pin.display().to_string()),
            Err(error) => locked.push(format!("{}: {error}", pin.display())),
        }
    }
    Ok(removed)
}

/// Writes the manifest of the kept groups and the `installed.atl` that lists only the kept
/// releases (the default one kept, else the newest kept, else none), which the entry in Settings >
/// Apps then names.
fn write_kept(root: &Path, remaining: &Manifest, registry: &mut dyn Registry) -> Result<()> {
    write_atomic(&root.join(MANIFEST_FILE), &remaining.to_text()?)?;
    let Some(mut state) = read_doc(root, INSTALLED_FILE, InstalledState::parse)? else {
        return Ok(());
    };
    let kept = |version: &String| {
        let group = Group::Release(version.clone());
        remaining.groups().iter().any(|e| e.group == group)
    };
    state.releases.retain(|release| kept(&release.version));
    if !state.default_release.as_ref().is_some_and(kept) {
        state.default_release = state.releases.last().map(|r| r.version.clone());
    }
    write_atomic(&root.join(INSTALLED_FILE), &state.to_text()?)?;
    let mut entries = remaining.groups().iter().flat_map(|e| &e.registrations);
    let entry = entries.find(|r| r.kind == RegKind::UninstallKey);
    if let (Some(entry), Some(default)) = (entry, state.default_release) {
        let version = RegValue::Text(default);
        registry.write_value(&entry.location, "DisplayVersion", &version)?;
    }
    Ok(())
}

/// Copies the program `exe` into a new folder `atlas-uninstall-<random>` under `temp` (the
/// system's temporary folder) and returns the copy's path (section 6 step 3).
///
/// # Errors
/// `ATL-INSTALL-0007` when the folder cannot be made or the program cannot be copied.
pub fn copy_to_temp(exe: &Path, temp: &Path) -> Result<PathBuf> {
    let Some(name) = exe.file_name() else {
        let error = std::io::Error::new(ErrorKind::InvalidInput, "the path names no file");
        return Err(io_error("copy", exe, &error));
    };
    let id = new_install_id();
    let folder = temp.join(format!("{COPY_PREFIX}{}", id.get(..16).unwrap_or(&id)));
    fs::create_dir(&folder).map_err(|error| io_error("create", &folder, &error))?;
    let copy = folder.join(name);
    if let Err(error) = fs::copy(exe, &copy) {
        let _ = fs::remove_dir_all(&folder);
        return Err(io_error("copy", exe, &error));
    }
    Ok(copy)
}

/// Starts the copy `copy` with `args` in `cwd`, without waiting for it: the program that starts
/// it ends next, so the copy can remove its file.
///
/// # Errors
/// `ATL-INSTALL-0007` when the copy cannot start.
pub fn start_copy(copy: &Path, args: &[String], cwd: &Path) -> Result<()> {
    atlas_core::process::command(copy)
        .args(args)
        .current_dir(cwd)
        .spawn()
        .map(drop)
        .map_err(|error| io_error("start", copy, &error))
}

/// Waits, at most `limit`, until the program `exe` that started this copy has ended: its file
/// can then be opened for writing, which Windows refuses while it runs. Its read-only attribute
/// is cleared first (it is a listed file of a release, removed next). Returns whether it ended.
#[expect(
    clippy::permissions_set_readonly_false,
    reason = "on Windows it clears the read-only attribute of a listed file, design section 6 step 4"
)]
#[must_use]
pub fn wait_for_exit(exe: &Path, limit: std::time::Duration) -> bool {
    /// How often the file is tried.
    const EVERY: std::time::Duration = std::time::Duration::from_millis(100); // fixed: well under the time a person waits
    if let Ok(meta) = fs::metadata(exe) {
        let mut permissions = meta.permissions();
        if permissions.readonly() {
            permissions.set_readonly(false);
            let _ = fs::set_permissions(exe, permissions);
        }
    }
    let deadline = std::time::Instant::now() + limit;
    loop {
        match fs::OpenOptions::new().write(true).open(exe) {
            Ok(_) => return true,
            Err(error) if error.kind() == ErrorKind::NotFound => return true,
            Err(_) if std::time::Instant::now() >= deadline => return false,
            Err(_) => std::thread::sleep(EVERY),
        }
    }
}

/// Starts a detached system command that removes `folder` (a temporary copy of
/// [`copy_to_temp`]) once the program running from it has ended: it tries once a second, at most
/// 30 times (section 6 step 7). Nothing of ours runs it: `cmd.exe /d /c` on Windows, `sh -c`
/// elsewhere.
///
/// # Errors
/// `ATL-INSTALL-0005` for a folder that is not a temporary copy (its name does not start with
/// `atlas-uninstall-`, or it holds a quote or a `%`), `0007` when the command cannot start.
pub fn clean_up_later(folder: &Path) -> Result<()> {
    let name = folder.file_name().and_then(|name| name.to_str());
    let text = folder.to_string_lossy();
    let copy = name.is_some_and(|name| name.starts_with(COPY_PREFIX) && name.len() > 16);
    if !copy || text.contains(['"', '%']) || folder.parent().is_none() {
        return Err(err!(
            BAD_ROOT,
            reason = "it is not a temporary copy of the uninstaller"
        ));
    }
    clean_up_command(&text)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|error| io_error("start the clean-up of", folder, &error))
}

/// The clean-up command for `folder` (checked: no quote, no `%`).
#[cfg(windows)]
fn clean_up_command(folder: &str) -> Command {
    use std::os::windows::process::CommandExt as _;
    /// `CREATE_NO_WINDOW`: the command and the `ping` it waits with share a hidden console.
    const NO_WINDOW: u32 = 0x0800_0000; // fixed: the Windows process creation flag
    let script = format!(
        "/d /c for /l %i in (1,1,30) do @(if exist \"{folder}\" (rd /s /q \"{folder}\" 2>nul & \
         if exist \"{folder}\" ping -n 2 127.0.0.1 >nul))"
    );
    let mut command = Command::new("cmd.exe");
    command.raw_arg(script).creation_flags(NO_WINDOW);
    command
}

/// The clean-up command for `folder`.
#[cfg(not(windows))]
fn clean_up_command(folder: &str) -> Command {
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg("i=0; while [ -e \"$1\" ] && [ $i -lt 30 ]; do rm -rf \"$1\"; [ -e \"$1\" ] && sleep 1; i=$((i+1)); done")
        .arg("sh")
        .arg(folder);
    command
}
