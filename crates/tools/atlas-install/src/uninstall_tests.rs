//! Tests of the uninstall (INS-5, section 6 of the beta installer design). Every place is a folder
//! of the test's own (the install folder under a fake `Local`, the Start menu, the taskbar pins,
//! the temporary folder) and the registry is a `MemoryRegistry` under test keys: nothing here
//! touches the person's profile, Start menu, taskbar or uninstall key.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::install_tests::CLASSES;
use crate::running::RunningLock;
use crate::test_support::{put, TempDir, INSTALL_ID};
use crate::{
    clean_up_later, copy_to_temp, install, person_states, read_manifest, scan, uninstall,
    uninstall_check, uninstall_plan, wait_for_exit, Finding, InstallRequest, InstalledState, Keep,
    MemoryRegistry, Places, Registry, Release, UninstallRequest, Uninstalled, Watch, COPY_PREFIX,
    INSTALLED_FILE, RELEASE_FILE, STATE_DIR,
};

const V1: &str = "0.1.0-beta.1";
const V2: &str = "0.1.0-beta.2";
/// The uninstall key the tests record: only ever written into a `MemoryRegistry`.
const KEY: &str = r"HKCU\Software\AtlasEngineTest\Uninstall\AtlasEngine";
/// The shell's name cache, as a test key in memory.
const NAME_CACHE: &str = r"HKCU\Software\AtlasEngineTest\MuiCache";
/// A value of another program in the name cache.
const OTHER_VALUE: &str = r"C:\Other\tool.exe.FriendlyAppName";
/// A guard against a hang only: the clean-up tries for 30 seconds; this deadline never decides a
/// speed claim.
const HANG: Duration = Duration::from_mins(5);

/// A release folder of `version` with its `release.atl`, under `dir`.
fn release_folder(dir: &Path, version: &str) -> PathBuf {
    let folder = dir.join(format!("release-{version}"));
    let mut release = Release {
        version: version.to_owned(),
        channel: "beta".to_owned(),
        date: "2026-12-11".to_owned(),
        files: Vec::new(),
    };
    for (path, text) in [
        ("hub/atlas-hub.exe", "MZ hub"),
        ("atlas.exe", "MZ command line"),
        ("atlas-studio.exe", "MZ studio"),
        ("samples/learn/project.atl", "learn project"),
        ("samples/learn/readme.txt", "learn"),
    ] {
        let bytes = format!("{text} {version}").into_bytes();
        release.files.push(put(&folder, path, &bytes));
    }
    fs::write(folder.join(RELEASE_FILE), release.to_text().unwrap()).unwrap();
    folder
}

/// A machine of the test's own: the install folder, the Start menu and pin folders, a project,
/// a registry in memory with another program's name-cache value.
struct Machine {
    dir: TempDir,
    sources: TempDir,
    root: PathBuf,
    start_menu: PathBuf,
    pins: PathBuf,
    project: PathBuf,
    registry: MemoryRegistry,
}

impl Machine {
    fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let sources = TempDir::new(&format!("{name}-sources"));
        let root = dir.path().join("Local").join("Atlas");
        let start_menu = dir.path().join("Start Menu").join("Programs");
        let pins = dir.path().join("Roaming").join("TaskBar");
        let project = dir.path().join("Projects").join("game");
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        fs::create_dir_all(&start_menu).unwrap();
        put(&project, "project.atl", b"project v1");
        put(&project, "scenes/main.atl", b"scene");
        let mut registry = MemoryRegistry::new();
        registry.set(NAME_CACHE, OTHER_VALUE, "Tool");
        Self {
            dir,
            sources,
            root,
            start_menu,
            pins,
            project,
            registry,
        }
    }

    fn install(&mut self, version: &str) {
        let request = InstallRequest {
            source: release_folder(self.sources.path(), version),
            places: Places {
                root: self.root.clone(),
                start_menu: self.start_menu.clone(),
                uninstall_key: KEY.to_owned(),
                classes_key: CLASSES.to_owned(),
                system_folders: vec![self.dir.path().join("Windows")],
                user_folders: vec![self.dir.path().join("Local")],
            },
            app_id: "AtlasEngine.Hub".to_owned(),
            publisher: "Atlas Engine".to_owned(),
            date: "2026-12-11".to_owned(),
            install_id: INSTALL_ID.to_owned(),
            adopt: false,
            take_association: false,
        };
        install(&request, &mut self.registry).unwrap();
    }

    fn shortcut(&self) -> PathBuf {
        self.start_menu.join("Atlas Hub.lnk")
    }

    fn watch(&self) -> Watch {
        Watch {
            shortcuts: vec![self.shortcut()],
            owned_keys: vec![KEY.to_owned()],
            shared_keys: vec![NAME_CACHE.to_owned()],
            pin_folders: vec![self.pins.clone()],
        }
    }

    fn request(&self, keep: Keep) -> UninstallRequest {
        UninstallRequest {
            root: self.root.clone(),
            keep,
            projects: vec![self.project.clone()],
            traces: self.watch(),
            states: Vec::new(),
        }
    }

    fn uninstall(&mut self, keep: Keep) -> atlas_core::Result<Uninstalled> {
        let request = self.request(keep);
        uninstall(&request, &mut self.registry)
    }

    /// The name-cache value of `program` (a path inside the install folder).
    fn cache_value(&self, program: &str) -> String {
        format!(r"{}.FriendlyAppName", self.root.join(program).display())
    }

    fn scan_after(&self) -> Vec<Finding> {
        let manifest = read_manifest(&self.root).ok();
        scan(&self.root, manifest.as_ref(), &self.registry, &self.watch()).unwrap()
    }
}

/// Every file under `root` with its bytes, relative with `/`.
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if entry.file_type().unwrap().is_dir() {
                stack.push((entry.path(), rel));
            } else {
                found.insert(rel, fs::read(entry.path()).unwrap());
            }
        }
    }
    found
}

fn names(map: &BTreeMap<String, Vec<u8>>) -> BTreeSet<&str> {
    map.keys().map(String::as_str).collect()
}

#[test]
fn full_uninstall_leaves_only_projects() {
    let mut machine = Machine::new("full_uninstall_leaves_only_projects");
    machine.install(V1);
    machine.install(V2);
    // What the Studio writes while it runs, and the lock of one that ended without its clean-up.
    put(&machine.root, "config/preferences.atl", b"prefs");
    put(&machine.root, "state/recent.atl", b"recent");
    put(&machine.root, "state/running/4242.lock", b"projects/game");
    put(&machine.root, "cache/import/a.bin", b"cached");
    put(&machine.root, "logs/studio.log", b"log line");
    let hub_value = machine.cache_value(r"hub\atlas-hub.exe");
    machine.registry.set(NAME_CACHE, &hub_value, "Atlas Hub");
    let projects = files(&machine.dir.path().join("Projects"));
    assert_eq!(projects.len(), 2);

    let done = machine.uninstall(Keep::nothing()).unwrap();
    assert!(done.finished(), "{:?}", done.locked);
    assert_eq!(done.traces, [format!("{NAME_CACHE} value {hub_value}")]);
    assert!(done.plan.left.is_empty(), "{:?}", done.plan.left);

    // Only the projects are left, byte for byte; the install folder is gone.
    let everything = files(machine.dir.path());
    let expected: BTreeMap<String, Vec<u8>> = projects
        .into_iter()
        .map(|(path, bytes)| (format!("Projects/{path}"), bytes))
        .collect();
    assert_eq!(everything, expected);
    assert!(!machine.root.exists());
    assert_eq!(fs::read_dir(&machine.start_menu).unwrap().count(), 0);
    let mut other = MemoryRegistry::new();
    other.set(NAME_CACHE, OTHER_VALUE, "Tool");
    // Two installs and the uninstall changed the `.atl` association.
    for _ in 0..3 {
        other.associations_changed();
    }
    assert_eq!(machine.registry, other);
    assert_eq!(machine.scan_after(), []);
}

/// A sample the person changed is the person's work: it stays, and the plan says so.
#[test]
fn a_changed_sample_is_left() {
    let mut machine = Machine::new("a_changed_sample_is_left");
    machine.install(V1);
    let sample = format!("engines/{V1}/samples/learn/project.atl");
    let full = machine.root.join(&sample);
    fs::remove_file(&full).unwrap();
    let changed = format!("LEARN PROJECT {V1}").into_bytes(); // the same size, other bytes
    fs::write(&full, &changed).unwrap();

    let done = machine.uninstall(Keep::nothing()).unwrap();
    assert_eq!(done.plan.left, [sample]);
    assert_eq!(fs::read(&full).unwrap(), changed);
    assert!(!full.with_file_name("readme.txt").exists());
}

#[test]
fn uninstall_refuses_while_a_studio_runs() {
    let mut machine = Machine::new("uninstall_refuses_while_a_studio_runs");
    machine.install(V1);
    let state = machine.root.join(STATE_DIR);
    let hub = RunningLock::hold_as(&state, 11, "Atlas Hub").unwrap();
    let studio = RunningLock::hold_as(&state, 12, "projects/game").unwrap();
    let before = files(machine.dir.path());
    let registry = machine.registry.clone();

    let error = machine.uninstall(Keep::nothing()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0016");
    let text = error.to_string();
    assert!(text.contains("Atlas Hub, projects/game"), "{text}");
    assert_eq!(files(machine.dir.path()), before, "nothing was removed");
    assert_eq!(machine.registry, registry);

    drop(hub);
    drop(studio);
    let done = machine.uninstall(Keep::nothing()).unwrap();
    assert!(done.finished(), "{:?}", done.locked);
    assert!(!machine.root.exists());
    assert_eq!(machine.scan_after(), []);
}

/// L-install-18: a Hub started from an install in a folder of the person's choosing keeps its
/// lock in the person's own state folder, not under the install.
#[test]
fn uninstall_elsewhere_refuses_while_a_hub_holds_the_persons_state() {
    let mut machine =
        Machine::new("uninstall_elsewhere_refuses_while_a_hub_holds_the_persons_state");
    let local = machine.dir.path().join("Local");
    machine.root = local.join("Programs").join("Atlas Engine");
    fs::create_dir_all(machine.root.parent().unwrap()).unwrap();
    machine.install(V1);
    let states = person_states(Some(&local));
    // A Hub of an old beta, and held by this very process: the uninstall leaves no lock out.
    let hub = RunningLock::hold(&states[1], "Atlas Hub").unwrap();
    let before = files(machine.dir.path());
    let registry = machine.registry.clone();
    let request = UninstallRequest {
        states: states.clone(),
        ..machine.request(Keep::nothing())
    };

    let checked = uninstall_check(&request).unwrap_err();
    assert_eq!(checked.code().to_string(), "ATL-INSTALL-0016");
    let error = uninstall(&request, &mut machine.registry).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0016");
    assert!(error.to_string().contains("Atlas Hub"), "{error}");
    assert_eq!(files(machine.dir.path()), before, "nothing was removed");
    assert_eq!(machine.registry, registry);

    drop(hub);
    uninstall_check(&request).unwrap();
    let done = uninstall(&request, &mut machine.registry).unwrap();
    assert!(done.finished(), "{:?}", done.locked);
    assert!(!machine.root.exists());
}

#[test]
fn kept_settings_and_release_survive() {
    let mut machine = Machine::new("kept_settings_and_release_survive");
    machine.install(V1);
    machine.install(V2);
    put(&machine.root, "config/preferences.atl", b"prefs");
    let keep = Keep::parse(&format!("settings,release/{V1}")).unwrap();
    let done = machine.uninstall(keep).unwrap();
    assert!(done.finished(), "{:?}", done.locked);

    let left = files(&machine.root);
    let expected: BTreeSet<String> = [
        ".atlas-root",
        "install-manifest.atl",
        "installed.atl",
        "config/.atlas-root",
        "config/preferences.atl",
        "state/.atlas-root",
    ]
    .iter()
    .map(|p| (*p).to_owned())
    .chain(
        [
            "release.atl",
            "hub/atlas-hub.exe",
            "atlas.exe",
            "atlas-studio.exe",
            "samples/learn/project.atl",
            "samples/learn/readme.txt",
        ]
        .iter()
        .map(|p| format!("engines/{V1}/{p}")),
    )
    .collect();
    assert_eq!(
        names(&left),
        expected.iter().map(String::as_str).collect::<BTreeSet<_>>()
    );
    assert_eq!(left["config/preferences.atl"], b"prefs");
    assert!(!machine.shortcut().exists());
    assert_eq!(machine.registry.value_names(KEY).unwrap(), None);

    let manifest = read_manifest(&machine.root).unwrap();
    let groups: BTreeSet<String> = manifest.groups().iter().map(|e| e.group.name()).collect();
    assert_eq!(
        groups,
        [format!("release/{V1}"), "settings".to_owned()].into()
    );
    let text = fs::read_to_string(machine.root.join(INSTALLED_FILE)).unwrap();
    let state = InstalledState::parse(INSTALLED_FILE, &text).unwrap();
    let versions: Vec<&str> = state.releases.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(versions, [V1]);
    assert_eq!(state.default_release.as_deref(), Some(V1));
    assert_eq!(machine.scan_after(), []);

    // A second uninstall that keeps nothing removes exactly what stayed.
    let done = machine.uninstall(Keep::nothing()).unwrap();
    assert!(done.finished(), "{:?}", done.locked);
    assert!(!machine.root.exists());
    assert_eq!(machine.scan_after(), []);
}

#[test]
fn hand_placed_file_is_left_byte_identical() {
    let mut machine = Machine::new("hand_placed_file_is_left_byte_identical");
    machine.install(V1);
    put(&machine.root, "hub/notes.txt", b"mine");
    let done = machine.uninstall(Keep::nothing()).unwrap();
    assert!(done.finished(), "{:?}", done.locked);
    assert_eq!(done.plan.left, ["hub/notes.txt"]);
    assert_eq!(
        fs::read(machine.root.join("hub").join("notes.txt")).unwrap(),
        b"mine"
    );
    assert_eq!(names(&files(&machine.root)), ["hub/notes.txt"].into());
    assert_eq!(machine.scan_after(), [Finding::Stray("hub".to_owned())]);
}

#[test]
fn dry_run_removes_nothing() {
    let mut machine = Machine::new("dry_run_removes_nothing");
    machine.install(V1);
    let before = files(machine.dir.path());
    let plan = uninstall_plan(&machine.request(Keep::nothing())).unwrap();
    let text = plan.dry_run_text(&machine.root);
    assert!(text.contains("remove file hub/atlas-hub.exe"), "{text}");
    assert_eq!(files(machine.dir.path()), before);
}

#[test]
fn muicache_values_of_the_root_are_removed() {
    let mut machine = Machine::new("muicache_values_of_the_root_are_removed");
    machine.install(V1);
    machine.install(V2);
    let hub = machine.cache_value(r"hub\atlas-hub.exe");
    let company = hub.replace(".FriendlyAppName", ".ApplicationCompany");
    let studio = machine.cache_value(&format!(r"engines\{V1}\atlas-studio.exe"));
    for value in [&hub, &company, &studio] {
        machine.registry.set(NAME_CACHE, value, "Atlas");
    }
    // An uninstall that keeps a release keeps the values of the programs that stay.
    let keep = Keep::parse(&format!("release/{V1}")).unwrap();
    let done = machine.uninstall(keep).unwrap();
    assert!(done.finished(), "{:?}", done.locked);
    assert_eq!(done.traces.len(), 2, "{:?}", done.traces);
    let mut names = machine.registry.value_names(NAME_CACHE).unwrap().unwrap();
    names.sort();
    let mut expected = vec![OTHER_VALUE.to_owned(), studio.clone()];
    expected.sort();
    assert_eq!(names, expected);

    let done = machine.uninstall(Keep::nothing()).unwrap();
    assert!(done.finished(), "{:?}", done.locked);
    assert_eq!(done.traces, [format!("{NAME_CACHE} value {studio}")]);
    assert_eq!(
        machine.registry.value_names(NAME_CACHE).unwrap().unwrap(),
        [OTHER_VALUE]
    );
    assert_eq!(machine.scan_after(), []);
}

/// Our shortcut writer names a program on a drive (`C:\...`): Windows paths only.
#[cfg(windows)]
#[test]
fn pin_to_the_root_is_removed() {
    let mut machine = Machine::new("pin_to_the_root_is_removed");
    machine.install(V1);
    fs::create_dir_all(&machine.pins).unwrap();
    let pin = |target: &Path| crate::Shortcut {
        target: target.to_string_lossy().into_owned(),
        working_dir: target.parent().unwrap().to_string_lossy().into_owned(),
        icon_index: 0,
        app_id: None,
    };
    let ours = machine.pins.join("Atlas Hub.lnk");
    pin(&machine.root.join("hub").join("atlas-hub.exe"))
        .write(&ours)
        .unwrap();
    let theirs = machine.pins.join("Tool.lnk");
    pin(&machine.dir.path().join("Other").join("tool.exe"))
        .write(&theirs)
        .unwrap();
    // The scan reports every pin into the install folder.
    assert_eq!(machine.scan_after(), [Finding::ShortcutStray(ours.clone())]);

    let done = machine.uninstall(Keep::nothing()).unwrap();
    assert!(done.finished(), "{:?}", done.locked);
    assert_eq!(done.traces, [ours.display().to_string()]);
    assert!(!ours.exists());
    assert!(theirs.exists());
    assert_eq!(machine.scan_after(), []);
}

/// A file another program holds open without sharing its deletion: Windows only.
#[cfg(windows)]
#[test]
fn locked_file_is_named_not_silent() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let mut machine = Machine::new("locked_file_is_named_not_silent");
    machine.install(V1);
    let studio = machine
        .root
        .join("engines")
        .join(V1)
        .join("atlas-studio.exe");
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&studio)
        .unwrap();
    let done = machine.uninstall(Keep::nothing()).unwrap();
    assert!(!done.finished());
    assert_eq!(done.locked.len(), 1, "{:?}", done.locked);
    assert!(
        done.locked[0].contains("atlas-studio.exe"),
        "{:?}",
        done.locked
    );
    // Not finished: the entry in Settings > Apps and the manifest stay for a second run.
    assert!(machine.registry.value_names(KEY).unwrap().is_some());
    assert!(read_manifest(&machine.root).is_ok());
    assert!(studio.exists());

    drop(held);
    let done = machine.uninstall(Keep::nothing()).unwrap();
    assert!(done.finished(), "{:?}", done.locked);
    assert!(!machine.root.exists());
    assert_eq!(machine.scan_after(), []);
}

#[test]
fn temporary_copy_is_removed_after_exit() {
    let dir = TempDir::new("temporary_copy_is_removed_after_exit");
    let exe = dir.path().join("atlas.exe");
    fs::write(&exe, b"MZ the command line").unwrap();
    let temp = dir.path().join("Temp");
    fs::create_dir_all(&temp).unwrap();
    let copy = copy_to_temp(&exe, &temp).unwrap();
    let folder = copy.parent().unwrap().to_path_buf();
    assert_eq!(folder.parent(), Some(temp.as_path()));
    let name = folder.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with(COPY_PREFIX), "{name}");
    assert_eq!(fs::read(&copy).unwrap(), b"MZ the command line");

    // Only a temporary copy is ever cleaned.
    let other = temp.join("keep-me");
    fs::create_dir_all(&other).unwrap();
    let error = clean_up_later(&other).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0005");

    // The copy is still running (Windows: its file is open without sharing its deletion) when
    // the clean-up starts; it ends, and the folder goes.
    #[cfg(windows)]
    let running = {
        use std::os::windows::fs::OpenOptionsExt as _;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&copy)
            .unwrap()
    };
    clean_up_later(&folder).unwrap();
    #[cfg(windows)]
    drop(running);
    let deadline = Instant::now() + HANG;
    while folder.exists() {
        assert!(Instant::now() < deadline, "the copy was never removed");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(other.is_dir());
    assert!(exe.is_file());
}

#[test]
fn copy_waits_for_the_program_that_started_it() {
    let dir = TempDir::new("copy_waits_for_the_program_that_started_it");
    // An installed program is read-only; the wait clears that and finds it free.
    let exe = dir.path().join("atlas.exe");
    fs::write(&exe, b"MZ").unwrap();
    let mut permissions = fs::metadata(&exe).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&exe, permissions).unwrap();
    assert!(wait_for_exit(&exe, Duration::ZERO));
    assert!(!fs::metadata(&exe).unwrap().permissions().readonly());
    // A program already gone has ended.
    assert!(wait_for_exit(&dir.path().join("gone.exe"), Duration::ZERO));
    // Windows: a file held without sharing stands for the running program; the wait gives up.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&exe)
            .unwrap();
        assert!(!wait_for_exit(&exe, Duration::from_millis(200)));
        drop(held);
        assert!(wait_for_exit(&exe, Duration::ZERO));
    }
}
