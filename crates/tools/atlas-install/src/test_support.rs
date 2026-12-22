//! Test helpers: a temporary folder of each test's own, a fixture install (two releases, the
//! Hub with its shortcut and uninstall key, derived caches, settings) and a simulated uninstall
//! that carries out a plan on the fixture.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{
    Action, FileEntry, Group, GroupEntries, InstalledRelease, InstalledState, Manifest,
    MemoryRegistry, Plan, RegKind, Registration, RelPath, Sentinel, Watch, INSTALLED_FILE,
    MANIFEST_FILE, SENTINEL_FILE,
};

/// The fixture's install id.
pub(crate) const INSTALL_ID: &str = "0123456789abcdef0123456789abcdef";
/// The uninstall key of section 5.
pub(crate) const UNINSTALL_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\AtlasEngine";
/// The shell's name cache of section 2.5.
pub(crate) const MUI_CACHE: &str =
    r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";

/// A folder of the test's own under the system's temporary folder, removed when dropped.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        let base = std::env::temp_dir().join("atlas-install-tests");
        fs::create_dir_all(&base).unwrap();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let mut attempt = 0u32;
        loop {
            let path = base.join(format!("{name}-{}-{nanos}-{attempt}", std::process::id()));
            if fs::create_dir(&path).is_ok() {
                return Self(path);
            }
            attempt += 1;
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Writes `bytes` to `root/rel`, creating the folders, and returns its manifest entry.
pub(crate) fn put(root: &Path, rel: &str, bytes: &[u8]) -> FileEntry {
    let path = RelPath::new(rel).unwrap();
    let full = path.on(root);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(&full, bytes).unwrap();
    FileEntry {
        path,
        size: bytes.len() as u64,
        sha256: atlas_history::sha256(bytes),
    }
}

/// A checked relative path.
pub(crate) fn rel(text: &str) -> RelPath {
    RelPath::new(text).unwrap()
}

/// A fixture install.
pub(crate) struct Fixture {
    pub(crate) dir: TempDir,
    pub(crate) root: PathBuf,
    pub(crate) shortcut: PathBuf,
    pub(crate) manifest: Manifest,
    pub(crate) registry: MemoryRegistry,
    pub(crate) watch: Watch,
}

fn derived(root: &Path, entries: &mut GroupEntries, folder: &str, content: &[(&str, &[u8])]) {
    let path = rel(folder);
    let full = path.on(root);
    fs::create_dir_all(&full).unwrap();
    let sentinel = Sentinel::new(INSTALL_ID, &full).unwrap();
    fs::write(full.join(SENTINEL_FILE), sentinel.to_text().unwrap()).unwrap();
    for (name, bytes) in content {
        let file = path.on(root).join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }
    entries.derived.push(path);
}

fn release(root: &Path, version: &str) -> GroupEntries {
    let mut entries = GroupEntries::new(Group::Release(version.to_owned()));
    let base = format!("engines/{version}");
    entries.folders.push(rel("engines"));
    entries.folders.push(rel(&base));
    entries.folders.push(rel(&format!("{base}/bin")));
    entries.files.push(put(
        root,
        &format!("{base}/release.atl"),
        version.as_bytes(),
    ));
    entries.files.push(put(
        root,
        &format!("{base}/bin/atlas.exe"),
        b"MZ the command line",
    ));
    entries.files.push(put(
        root,
        &format!("{base}/bin/atlas-studio.exe"),
        b"MZ the studio",
    ));
    entries
}

/// Builds the fixture install in a new temporary folder.
pub(crate) fn fixture(name: &str) -> Fixture {
    let dir = TempDir::new(name);
    let root = dir.path().join("Atlas");
    let start_menu = dir.path().join("Start Menu").join("Programs");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&start_menu).unwrap();
    let sentinel = Sentinel::new(INSTALL_ID, &root).unwrap();
    fs::write(root.join(SENTINEL_FILE), sentinel.to_text().unwrap()).unwrap();

    let mut hub = GroupEntries::new(Group::Hub);
    hub.folders.push(rel("hub"));
    hub.files
        .push(put(&root, "hub/atlas-hub.exe", b"MZ the hub of atlas"));
    let shortcut = start_menu.join("Atlas Hub.lnk");
    fs::write(&shortcut, b"L shortcut").unwrap();
    let shortcut_text = shortcut.to_string_lossy().into_owned();
    hub.registrations
        .push(Registration::new(RegKind::Shortcut, &shortcut_text, "").unwrap());
    hub.registrations
        .push(Registration::new(RegKind::UninstallKey, UNINSTALL_KEY, "").unwrap());
    let mut registry = MemoryRegistry::new();
    registry.set(UNINSTALL_KEY, "DisplayName", "Atlas Engine");
    registry.set(UNINSTALL_KEY, "DisplayVersion", "0.1.0-beta.2");
    registry.create_key(MUI_CACHE);
    registry.set(MUI_CACHE, r"C:\Other\tool.exe.FriendlyAppName", "Tool");

    let mut caches = GroupEntries::new(Group::Caches);
    derived(&root, &mut caches, "cache", &[("build/a.bin", b"cached")]);
    derived(&root, &mut caches, "logs", &[("studio.log", b"log line")]);
    derived(&root, &mut caches, "update", &[]);

    let mut settings = GroupEntries::new(Group::Settings);
    settings.folders.push(rel("config"));
    settings.folders.push(rel("state"));
    settings
        .files
        .push(put(&root, "config/preferences.atl", b"prefs"));
    settings
        .files
        .push(put(&root, "state/recent.atl", b"recent"));

    let manifest = Manifest::new(vec![
        release(&root, "0.1.0-beta.1"),
        release(&root, "0.1.0-beta.2"),
        hub,
        caches,
        settings,
    ])
    .unwrap();
    fs::write(root.join(MANIFEST_FILE), manifest.to_text().unwrap()).unwrap();
    let installed = InstalledState {
        releases: ["0.1.0-beta.1", "0.1.0-beta.2"]
            .iter()
            .map(|version| InstalledRelease {
                version: (*version).to_owned(),
                folder: rel(&format!("engines/{version}")),
                date: "2026-12-06".to_owned(),
            })
            .collect(),
        default_release: Some("0.1.0-beta.2".to_owned()),
        hub: "0.1.0-beta.2".to_owned(),
        sources: Vec::new(),
    };
    fs::write(root.join(INSTALLED_FILE), installed.to_text().unwrap()).unwrap();
    let watch = Watch {
        shortcuts: vec![shortcut.clone()],
        owned_keys: vec![UNINSTALL_KEY.to_owned()],
        shared_keys: vec![MUI_CACHE.to_owned()],
        pin_folders: Vec::new(),
    };
    Fixture {
        dir,
        root,
        shortcut,
        manifest,
        registry,
        watch,
    }
}

/// Carries out `plan` on the fixture's disk and registry, as INS-5's uninstall will, and
/// rewrites the manifest when groups stay.
pub(crate) fn simulate(fixture: &mut Fixture, plan: &Plan) {
    let root = fixture.root.clone();
    for action in &plan.actions {
        match action {
            Action::RemoveRegistration(registration) => match registration.kind {
                RegKind::Shortcut => fs::remove_file(&registration.location).unwrap(),
                RegKind::RegistryValue => fixture
                    .registry
                    .remove_value(&registration.location, &registration.value),
                RegKind::RegistryKey | RegKind::UninstallKey => {
                    fixture.registry.remove_key(&registration.location);
                }
            },
            Action::RemoveFile { path, .. } => fs::remove_file(path.on(&root)).unwrap(),
            Action::RemoveTree { path, .. } => fs::remove_dir_all(path.on(&root)).unwrap(),
            Action::RemoveEmptyFolder(path) => {
                let _ = fs::remove_dir(path.on(&root));
            }
            Action::RemoveInstallFile(name) => fs::remove_file(root.join(name)).unwrap(),
            Action::RemoveInstallFolder => {
                let _ = fs::remove_dir(&root);
            }
        }
    }
    if let Some(remaining) = &plan.remaining {
        fs::write(root.join(MANIFEST_FILE), remaining.to_text().unwrap()).unwrap();
        fixture.manifest = remaining.clone();
    }
}
