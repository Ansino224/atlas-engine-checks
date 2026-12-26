//! Tests of the install (INS-4, section 5 of the beta installer design). Every place an install
//! writes is a folder of the test's own (the install folder, the Start menu folder) and the
//! registry is a `MemoryRegistry` under a test key: nothing here touches the machine's Start menu,
//! its uninstall key or the person's `%LOCALAPPDATA%`.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use crate::install::{run, Step};
use crate::test_support::{put, rel, TempDir, INSTALL_ID};
use crate::{
    date_of, install, new_install_id, plan, scan, Action, Group, InstallRequest, Installed,
    InstalledState, Keep, Manifest, MemoryRegistry, Places, RegKind, RegValue, Registry, RelPath,
    Release, Sentinel, Watch, ZipWriter, INSTALLED_FILE, MANIFEST_FILE, RELEASE_FILE,
    SENTINEL_FILE,
};

pub(crate) const V1: &str = "0.1.0-beta.1";
const V2: &str = "0.1.0-beta.2";
/// The uninstall key the tests record: only ever written into a `MemoryRegistry`.
pub(crate) const KEY: &str = r"HKCU\Software\AtlasEngineTest\Uninstall\AtlasEngine";
/// The person's classes of the tests, as [`KEY`].
pub(crate) const CLASSES: &str = r"HKCU\Software\AtlasEngineTest\Classes";
const LINK: &str = "Atlas Hub.lnk";
const DERIVED: [&str; 5] = ["cache", "logs", "update", "config", "state"];

/// The files of the release `version`, the Hub's copy among them (section 8 step 3).
fn release_files(version: &str) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        (
            "hub/atlas-hub.exe",
            format!("MZ hub {version}").into_bytes(),
        ),
        (
            "atlas.exe",
            format!("MZ command line {version}").into_bytes(),
        ),
        (
            "atlas-studio.exe",
            format!("MZ studio {version}").into_bytes(),
        ),
        ("samples/learn/readme.txt", b"learn".to_vec()),
        // the real payload holds sample projects (L-install-16)
        ("samples/learn/project.atl", b"learn project".to_vec()),
    ]
}

fn release_of(version: &str) -> Release {
    Release {
        version: version.to_owned(),
        channel: "beta".to_owned(),
        date: "2026-12-07".to_owned(),
        files: Vec::new(),
    }
}

/// The release folder of `version` with its `release.atl`, under `dir`.
pub(crate) fn release_folder(dir: &Path, version: &str) -> PathBuf {
    let folder = dir.join(format!("release-{version}"));
    let mut release = release_of(version);
    for (path, bytes) in release_files(version) {
        release.files.push(put(&folder, path, &bytes));
    }
    fs::write(folder.join(RELEASE_FILE), release.to_text().unwrap()).unwrap();
    folder
}

/// The payload zip of `version`, written from a release folder of its own.
pub(crate) fn payload(dir: &Path, version: &str) -> PathBuf {
    let folder = dir.join(format!("payload-src-{version}"));
    for (path, bytes) in release_files(version) {
        put(&folder, path, &bytes);
    }
    let zip_path = dir.join(format!("atlas-{version}.zip"));
    let mut zip = ZipWriter::new("payload", File::create(&zip_path).unwrap());
    let paths: Vec<RelPath> = release_files(version)
        .iter()
        .map(|(path, _)| rel(path))
        .collect();
    crate::write_payload(&mut zip, &folder, release_of(version), &paths).unwrap();
    zip.finish().unwrap();
    zip_path
}

/// A machine of the test's own: the install folder under a fake `Local`, a Start menu folder and
/// a registry in memory.
pub(crate) struct Machine {
    pub(crate) dir: TempDir,
    pub(crate) root: PathBuf,
    pub(crate) start_menu: PathBuf,
    pub(crate) registry: MemoryRegistry,
}

impl Machine {
    pub(crate) fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let root = dir.path().join("Local").join("Atlas");
        let start_menu = dir.path().join("Start Menu").join("Programs");
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        fs::create_dir_all(&start_menu).unwrap();
        Self {
            dir,
            root,
            start_menu,
            registry: MemoryRegistry::new(),
        }
    }

    pub(crate) fn places(&self) -> Places {
        Places {
            root: self.root.clone(),
            start_menu: self.start_menu.clone(),
            uninstall_key: KEY.to_owned(),
            classes_key: CLASSES.to_owned(),
            system_folders: vec![self.dir.path().join("Windows")],
            user_folders: vec![self.dir.path().join("Local")],
        }
    }

    pub(crate) fn request(&self, source: &Path) -> InstallRequest {
        InstallRequest {
            source: source.to_path_buf(),
            places: self.places(),
            app_id: "AtlasEngine.Hub".to_owned(),
            publisher: "Atlas Engine".to_owned(),
            date: "2026-12-07".to_owned(),
            install_id: INSTALL_ID.to_owned(),
            adopt: false,
            take_association: false,
        }
    }

    pub(crate) fn install(&mut self, source: &Path) -> atlas_core::Result<Installed> {
        let request = self.request(source);
        install(&request, &mut self.registry)
    }

    fn shortcut(&self) -> PathBuf {
        self.start_menu.join(LINK)
    }

    pub(crate) fn watch(&self) -> Watch {
        Watch {
            shortcuts: vec![self.shortcut()],
            owned_keys: vec![KEY.to_owned(), format!(r"{CLASSES}\AtlasEngine.Document")],
            shared_keys: Vec::new(),
            pin_folders: Vec::new(),
        }
    }

    pub(crate) fn manifest(&self) -> Manifest {
        let text = fs::read_to_string(self.root.join(MANIFEST_FILE)).unwrap();
        Manifest::parse(MANIFEST_FILE, &text).unwrap()
    }

    pub(crate) fn installed(&self) -> InstalledState {
        let text = fs::read_to_string(self.root.join(INSTALLED_FILE)).unwrap();
        InstalledState::parse(INSTALLED_FILE, &text).unwrap()
    }
}

/// Every file and folder under `root`, relative with `/`.
fn walk(root: &Path) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut files, mut folders) = (BTreeSet::new(), BTreeSet::new());
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if entry.file_type().unwrap().is_dir() {
                folders.insert(rel.clone());
                stack.push((entry.path(), rel));
            } else {
                files.insert(rel);
            }
        }
    }
    (files, folders)
}

/// The machine holds exactly what the manifest says: its files and folders and the install's own
/// files under the root, one shortcut in the Start menu folder, the uninstall key and the `.atl`
/// association in the registry, and the scan finds nothing.
pub(crate) fn assert_exact(machine: &Machine) {
    let manifest = machine.manifest();
    let mut files: BTreeSet<String> = [SENTINEL_FILE, MANIFEST_FILE, INSTALLED_FILE]
        .map(str::to_owned)
        .into();
    let mut folders = BTreeSet::new();
    for entries in manifest.groups() {
        files.extend(entries.files.iter().map(|f| f.path.as_str().to_owned()));
        folders.extend(entries.folders.iter().map(|f| f.as_str().to_owned()));
        for derived in &entries.derived {
            folders.insert(derived.as_str().to_owned());
            files.insert(format!("{}/{SENTINEL_FILE}", derived.as_str()));
        }
    }
    let derived: BTreeSet<String> = manifest
        .groups()
        .iter()
        .flat_map(|e| &e.derived)
        .map(|d| d.as_str().to_owned())
        .collect();
    assert_eq!(derived, DERIVED.map(str::to_owned).into());
    // What a derived root holds (an adopted cache, the Studio's state) is its own, not listed.
    let inside = |path: &String| {
        derived.iter().any(|d| {
            path.strip_prefix(d.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
                .is_some_and(|rest| rest != SENTINEL_FILE)
        })
    };
    let (mut on_disk, mut dirs) = walk(&machine.root);
    on_disk.retain(|path| !inside(path));
    dirs.retain(|path| !inside(path));
    assert_eq!(on_disk, files);
    assert_eq!(dirs, folders);
    let (links, _) = walk(&machine.start_menu);
    assert_eq!(links, [LINK.to_owned()].into());
    let mut others = machine.registry.clone();
    assert!(
        others.delete_key(KEY).unwrap(),
        "the uninstall key is there"
    );
    for key in [".atl", "AtlasEngine.Document"] {
        let key = format!(r"{CLASSES}\{key}");
        assert!(others.delete_key(&key).unwrap(), "{key} is there");
    }
    assert!(others.is_empty(), "and nothing else: {others:?}");
    let findings = scan(
        &machine.root,
        Some(&manifest),
        &machine.registry,
        &machine.watch(),
    )
    .unwrap();
    assert_eq!(findings, []);
}

/// Carries out a full uninstall plan as INS-5 will (the read-only flag cleared first).
#[expect(
    clippy::permissions_set_readonly_false,
    reason = "on Windows it clears the read-only attribute, as the uninstall does"
)]
fn uninstall_all(machine: &mut Machine) {
    let manifest = machine.manifest();
    let plan = plan(&machine.root, &manifest, &Keep::nothing(), &[]).unwrap();
    let root = machine.root.clone();
    let writable = |path: &Path| {
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions).unwrap();
    };
    for action in &plan.actions {
        match action {
            Action::RemoveRegistration(registration) => match registration.kind {
                RegKind::Shortcut => fs::remove_file(&registration.location).unwrap(),
                RegKind::RegistryValue => {
                    machine
                        .registry
                        .delete_value(&registration.location, &registration.value)
                        .unwrap();
                    let _ = machine.registry.delete_empty_key(&registration.location);
                }
                RegKind::RegistryKey | RegKind::UninstallKey => {
                    machine.registry.delete_key(&registration.location).unwrap();
                }
            },
            Action::RemoveFile { path, .. } => {
                writable(&path.on(&root));
                fs::remove_file(path.on(&root)).unwrap();
            }
            Action::RemoveTree { path, .. } => fs::remove_dir_all(path.on(&root)).unwrap(),
            Action::RemoveEmptyFolder(path) => fs::remove_dir(path.on(&root)).unwrap(),
            Action::RemoveInstallFile(name) => fs::remove_file(root.join(name)).unwrap(),
            Action::RemoveInstallFolder => fs::remove_dir(&root).unwrap(),
        }
    }
}

#[cfg(windows)]
#[test]
fn install_leaves_exactly_the_manifest() {
    let mut machine = Machine::new("exactly-the-manifest");
    let zip = payload(machine.dir.path(), V1);
    let installed = machine.install(&zip).unwrap();
    assert_eq!(installed.version, V1);
    assert_eq!(installed.manifest, machine.manifest());
    assert_exact(&machine);
    let groups: Vec<Group> = machine
        .manifest()
        .groups()
        .iter()
        .map(|e| e.group.clone())
        .collect();
    assert_eq!(
        groups,
        [
            Group::Release(V1.to_owned()),
            Group::Hub,
            Group::Caches,
            Group::Settings
        ]
    );
    let shortcut = crate::Shortcut::read(&machine.shortcut()).unwrap();
    let hub = machine.root.join("hub").join("atlas-hub.exe");
    assert_eq!(shortcut.target, hub.to_string_lossy());
    assert_eq!(
        shortcut.working_dir,
        machine.root.join("hub").to_string_lossy()
    );
    assert_eq!(shortcut.icon_index, 0);
    assert_eq!(shortcut.app_id.as_deref(), Some("AtlasEngine.Hub"));
    assert_eq!(fs::read(&hub).unwrap(), release_files(V1)[0].1);

    // INS-1's plan, carried out, leaves nothing behind.
    uninstall_all(&mut machine);
    let watch = machine.watch();
    let left = scan(&machine.root, None, &machine.registry, &watch).unwrap();
    assert_eq!(left, []);
    assert!(!machine.root.exists());
    assert!(machine.registry.is_empty());
    assert_eq!(walk(&machine.start_menu).0, BTreeSet::new());
}

#[test]
fn release_folder_is_read_whole_before_anything_is_written() {
    let mut machine = Machine::new("folder-checked");
    let folder = release_folder(machine.dir.path(), V1);
    fs::write(folder.join("notes.txt"), b"not in the release").unwrap();
    let error = machine.install(&folder).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0009", "{error}");
    fs::remove_file(folder.join("notes.txt")).unwrap();
    fs::write(folder.join("atlas.exe"), b"MZ").unwrap();
    let error = machine.install(&folder).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0010", "{error}");
    fs::remove_file(folder.join("atlas.exe")).unwrap();
    let error = machine.install(&folder).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0010", "{error}");
    assert!(!machine.root.exists());
    // A release without the Hub's copy is not one the install takes.
    let mut release = release_of(V2);
    release
        .files
        .push(put(&machine.dir.path().join("no-hub"), "atlas.exe", b"MZ"));
    fs::write(
        machine.dir.path().join("no-hub").join(RELEASE_FILE),
        release.to_text().unwrap(),
    )
    .unwrap();
    let error = machine
        .install(&machine.dir.path().join("no-hub"))
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0001", "{error}");
    assert!(!machine.root.exists());
}

#[test]
fn bad_file_installs_nothing() {
    let mut machine = Machine::new("bad-file");
    // A release folder whose release.atl records another hash for one file.
    let folder = release_folder(machine.dir.path(), V1);
    fs::write(folder.join("atlas.exe"), b"MZ command line 0.1.0-beta.X").unwrap();
    let error = machine.install(&folder).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0010", "{error}");
    assert!(!machine.root.exists(), "the folder it made is gone again");
    // A payload zip with one byte changed in a file's data.
    let zip = payload(machine.dir.path(), V1);
    let mut bytes = fs::read(&zip).unwrap();
    let at = bytes.windows(9).position(|w| w == b"MZ studio").unwrap();
    bytes[at + 3] ^= 0x20;
    fs::write(&zip, bytes).unwrap();
    let error = machine.install(&zip).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0010", "{error}");
    assert!(!machine.root.exists());
    assert!(machine.registry.is_empty());
    assert_eq!(walk(&machine.start_menu).0, BTreeSet::new());
}

#[cfg(windows)]
#[test]
fn bad_file_leaves_the_install_before_it() {
    let mut machine = Machine::new("bad-after-good");
    machine.install(&payload(machine.dir.path(), V1)).unwrap();
    let before = walk(&machine.root);
    let manifest = fs::read(machine.root.join(MANIFEST_FILE)).unwrap();
    let registry = machine.registry.clone();
    let folder = release_folder(machine.dir.path(), V2);
    fs::write(folder.join("atlas-studio.exe"), b"MZ studio 0.1.0-beta.X").unwrap();
    let error = machine.install(&folder).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0010", "{error}");
    assert_eq!(walk(&machine.root), before);
    assert_eq!(
        fs::read(machine.root.join(MANIFEST_FILE)).unwrap(),
        manifest
    );
    assert_eq!(machine.registry, registry);
    assert_exact(&machine);
}

#[cfg(windows)]
#[test]
fn killed_install_finishes_or_undoes() {
    for step in Step::ALL {
        for second in [false, true] {
            let mut machine = Machine::new("killed");
            if second {
                machine.install(&payload(machine.dir.path(), V1)).unwrap();
            }
            let version = if second { V2 } else { V1 };
            let zip = payload(machine.dir.path(), version);
            let request = machine.request(&zip);
            let stopped = run(&request, &mut machine.registry, Some(step), &mut |_| {}).unwrap();
            assert!(stopped.is_none(), "{step:?} stops the run");
            let installed = machine.install(&zip).unwrap();
            assert_eq!(installed.version, version, "{step:?}");
            assert_exact(&machine);
            let state = machine.installed();
            assert_eq!(state.default_release.as_deref(), Some(version), "{step:?}");
            assert_eq!(state.releases.len(), if second { 2 } else { 1 }, "{step:?}");
        }
    }
}

#[test]
fn root_with_a_project_is_refused() {
    let mut machine = Machine::new("project-root");
    let zip = payload(machine.dir.path(), V1);
    fs::create_dir_all(&machine.root).unwrap();
    fs::write(machine.root.join("project.atl"), "x").unwrap();
    let error = machine.install(&zip).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0004", "{error}");
    assert_eq!(walk(&machine.root).0, ["project.atl".to_owned()].into());
    assert!(machine.registry.is_empty());
}

#[test]
fn unsafe_roots_are_refused() {
    let machine = Machine::new("unsafe-roots");
    let zip = payload(machine.dir.path(), V1);
    let local = machine.dir.path().join("Local");
    let windows = machine.dir.path().join("Windows");
    fs::create_dir_all(windows.join("System32")).unwrap();
    let stray = machine.dir.path().join("stray");
    fs::create_dir_all(&stray).unwrap();
    fs::write(stray.join("notes.txt"), "mine").unwrap();
    let roots = [
        PathBuf::from("/"),
        windows.clone(),
        windows.join("System32").join("Atlas"),
        local.clone(),
        machine.dir.path().to_path_buf(),
        stray.clone(),
    ];
    for root in roots {
        let mut request = machine.request(&zip);
        request.places.root = root.clone();
        let mut registry = MemoryRegistry::new();
        let error = install(&request, &mut registry).unwrap_err();
        assert_eq!(
            error.code().to_string(),
            "ATL-INSTALL-0005",
            "{root:?}: {error}"
        );
        assert!(registry.is_empty());
    }
    assert_eq!(walk(&stray).0, ["notes.txt".to_owned()].into());
    assert!(!windows.join("System32").join("Atlas").exists());
    // A new folder above one of the person's own (named, not yet made) is refused by that rule.
    let above = machine.dir.path().join("Above");
    let mut request = machine.request(&zip);
    request.places.root = above.clone();
    request.places.user_folders = vec![above.join("Profile")];
    let error = install(&request, &mut MemoryRegistry::new()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0005", "{error}");
    assert!(error.to_string().contains("own folders"), "{error}");
    assert!(!above.exists());
}

/// A registry that accepts every write and keeps none: the install's last check catches it.
struct Forgetful(MemoryRegistry);

impl Registry for Forgetful {
    fn value_names(&self, key: &str) -> atlas_core::Result<Option<Vec<String>>> {
        self.0.value_names(key)
    }
    fn value(&self, key: &str, name: &str) -> atlas_core::Result<Option<RegValue>> {
        self.0.value(key, name)
    }
    fn write_value(&mut self, _: &str, _: &str, _: &RegValue) -> atlas_core::Result<()> {
        Ok(())
    }
    fn delete_value(&mut self, key: &str, name: &str) -> atlas_core::Result<bool> {
        self.0.delete_value(key, name)
    }
    fn delete_key(&mut self, key: &str) -> atlas_core::Result<bool> {
        self.0.delete_key(key)
    }
    fn delete_empty_key(&mut self, key: &str) -> atlas_core::Result<bool> {
        self.0.delete_empty_key(key)
    }
    fn machine_class(&self, extension: &str) -> atlas_core::Result<Option<String>> {
        self.0.machine_class(extension)
    }
    fn associations_changed(&mut self) {
        self.0.associations_changed();
    }
}

#[cfg(windows)]
#[test]
fn an_install_the_machine_does_not_hold_is_refused_at_the_end() {
    let machine = Machine::new("forgetful");
    let request = machine.request(&payload(machine.dir.path(), V1));
    let error = install(&request, &mut Forgetful(MemoryRegistry::new())).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0010", "{error}");
    assert!(error.to_string().contains("AtlasEngineTest"), "{error}");
}

#[cfg(windows)]
#[test]
fn release_folder_is_read_only() {
    let mut machine = Machine::new("read-only");
    machine.install(&payload(machine.dir.path(), V1)).unwrap();
    let release = machine.root.join("engines").join(V1);
    let (files, _) = walk(&release);
    assert_eq!(files.len(), release_files(V1).len() + 1);
    for file in files {
        let path = rel(&file).on(&release);
        assert!(
            fs::metadata(&path).unwrap().permissions().readonly(),
            "{file} is read-only"
        );
    }
    let hub = machine.root.join("hub").join("atlas-hub.exe");
    assert!(
        !fs::metadata(hub).unwrap().permissions().readonly(),
        "the Hub's copy is replaced by an update"
    );
}

#[cfg(windows)]
#[test]
fn uninstall_key_has_the_documented_values() {
    let mut machine = Machine::new("uninstall-key");
    let installed = machine.install(&payload(machine.dir.path(), V1)).unwrap();
    let root = machine.root.to_string_lossy().into_owned();
    let hub = machine.root.join("hub").join("atlas-hub.exe");
    let hub = hub.to_string_lossy();
    let bytes: u64 = installed
        .manifest
        .groups()
        .iter()
        .flat_map(|e| &e.files)
        .map(|f| f.size)
        .sum();
    let text = |s: &str| Some(RegValue::Text(s.to_owned()));
    let expected = [
        ("DisplayName", text("Atlas Engine")),
        ("DisplayVersion", text(V1)),
        ("Publisher", text("Atlas Engine")),
        ("DisplayIcon", text(&hub)),
        ("InstallLocation", text(&root)),
        ("InstallDate", text("20261207")),
        (
            "EstimatedSize",
            Some(RegValue::Number(
                u32::try_from(bytes.div_ceil(1024)).unwrap(),
            )),
        ),
        ("UninstallString", text(&format!("\"{hub}\" --uninstall"))),
        (
            "QuietUninstallString",
            text(&format!("\"{hub}\" --uninstall --yes")),
        ),
        ("NoModify", Some(RegValue::Number(1))),
        ("NoRepair", Some(RegValue::Number(1))),
    ];
    let mut names: Vec<String> = expected.iter().map(|(n, _)| (*n).to_owned()).collect();
    names.sort();
    assert_eq!(machine.registry.value_names(KEY).unwrap(), Some(names));
    for (name, value) in expected {
        assert_eq!(machine.registry.value(KEY, name).unwrap(), value, "{name}");
    }
    let hub_group = installed
        .manifest
        .groups()
        .iter()
        .find(|e| e.group == Group::Hub)
        .unwrap();
    let kinds: Vec<(RegKind, &str)> = hub_group
        .registrations
        .iter()
        .filter(|r| !r.location.starts_with(CLASSES))
        .map(|r| (r.kind, r.location.as_str()))
        .collect();
    let link = machine.shortcut();
    assert_eq!(
        kinds,
        [
            (RegKind::Shortcut, &*link.to_string_lossy()),
            (RegKind::UninstallKey, KEY)
        ]
    );
}

#[cfg(windows)]
#[test]
fn second_release_installs_beside() {
    let mut machine = Machine::new("beside");
    machine.install(&payload(machine.dir.path(), V1)).unwrap();
    let first = fs::read(machine.root.join("engines").join(V1).join("atlas.exe")).unwrap();
    machine
        .install(&release_folder(machine.dir.path(), V2))
        .unwrap();
    assert_exact(&machine);
    assert_eq!(
        fs::read(machine.root.join("engines").join(V1).join("atlas.exe")).unwrap(),
        first
    );
    let state = machine.installed();
    let versions: Vec<&str> = state.releases.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(versions, [V1, V2]);
    assert_eq!(state.default_release.as_deref(), Some(V2));
    assert_eq!(state.hub, V2);
    assert_eq!(
        fs::read(machine.root.join("hub").join("atlas-hub.exe")).unwrap(),
        release_files(V2)[0].1
    );
    assert_eq!(
        machine.registry.value(KEY, "DisplayVersion").unwrap(),
        Some(RegValue::Text(V2.to_owned()))
    );
    let groups: Vec<Group> = machine
        .manifest()
        .groups()
        .iter()
        .map(|e| e.group.clone())
        .collect();
    assert_eq!(
        groups,
        [
            Group::Release(V1.to_owned()),
            Group::Release(V2.to_owned()),
            Group::Hub,
            Group::Caches,
            Group::Settings
        ]
    );
}

#[cfg(windows)]
#[test]
#[expect(
    clippy::permissions_set_readonly_false,
    reason = "on Windows it clears the read-only attribute to change an installed file by hand"
)]
fn same_release_again_is_checked_not_rewritten() {
    let mut machine = Machine::new("again");
    let zip = payload(machine.dir.path(), V1);
    let first = machine.install(&zip).unwrap();
    let again = machine.install(&zip).unwrap();
    assert_eq!(again.manifest, first.manifest);
    assert_exact(&machine);
    // A byte changed by hand in the installed release: the release is never rewritten in place.
    let file = machine.root.join("engines").join(V1).join("atlas.exe");
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(false);
    fs::set_permissions(&file, permissions).unwrap();
    fs::write(&file, b"MZ command line 0.1.0-beta.X").unwrap();
    let error = machine.install(&zip).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0015", "{error}");
}

#[cfg(windows)]
#[test]
fn folders_of_a_development_build_are_adopted_only_when_asked() {
    let mut machine = Machine::new("adopt");
    let zip = payload(machine.dir.path(), V1);
    put(&machine.root, "cache/build/a.bin", b"cached");
    put(&machine.root, "state/recent.atl", b"recent");
    let before = walk(&machine.root);
    let error = machine.install(&zip).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0014", "{error}");
    assert!(error.to_string().contains("cache"), "{error}");
    assert_eq!(
        walk(&machine.root),
        before,
        "nothing written before the answer"
    );
    assert!(machine.registry.is_empty());

    let mut request = machine.request(&zip);
    request.adopt = true;
    let installed = install(&request, &mut machine.registry).unwrap();
    assert_eq!(installed.adopted, ["cache", "state"]);
    assert_exact(&machine);
    for folder in ["cache", "state"] {
        let full = machine.root.join(folder);
        let sentinel = Sentinel::read(&full).unwrap().unwrap();
        assert_eq!(sentinel.install_id, INSTALL_ID);
        assert!(sentinel.written_for(&full));
    }
    assert_eq!(
        fs::read(machine.root.join("cache/build/a.bin")).unwrap(),
        b"cached"
    );
    let plan = plan(&machine.root, &machine.manifest(), &Keep::nothing(), &[]).unwrap();
    let trees: Vec<&str> = plan
        .actions
        .iter()
        .filter_map(|a| match a {
            Action::RemoveTree { path, .. } => Some(path.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(trees, ["cache", "logs", "update", "config", "state"]);
}

#[test]
fn a_folder_with_a_project_is_never_adopted() {
    let mut machine = Machine::new("adopt-project");
    let zip = payload(machine.dir.path(), V1);
    put(&machine.root, "state/game/project.atl", b"x");
    let mut request = machine.request(&zip);
    request.adopt = true;
    let error = install(&request, &mut machine.registry).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0004", "{error}");
    assert!(Sentinel::read(&machine.root.join("state"))
        .unwrap()
        .is_none());
    assert!(Sentinel::read(&machine.root).unwrap().is_none());
}

#[test]
fn dates_and_ids() {
    assert_eq!(date_of(0), "1970-01-01");
    assert_eq!(date_of(951_782_400), "2000-02-29");
    assert_eq!(date_of(1_796_687_999), "2026-12-07");
    let (a, b) = (new_install_id(), new_install_id());
    assert_ne!(a, b);
    for id in [a, b] {
        assert!(Sentinel::new(&id, Path::new("C:/Atlas")).is_ok(), "{id}");
    }
}
