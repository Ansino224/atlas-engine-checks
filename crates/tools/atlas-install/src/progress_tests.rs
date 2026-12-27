//! Tests of what the setup and uninstall windows need of the library (INS-7): a one-file setup is
//! a source like its payload, the progress of an install and an uninstall, the folders an install
//! would adopt, the size of each uninstall group, and the places of a machine from its variables.
//! Every place is a folder of the test's own and the registry is in memory.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use crate::install_tests::{assert_exact, payload, release_folder, Machine, KEY, V1};
use crate::test_support::fixture;
use crate::{
    folders_to_adopt, group_sizes, install_reporting, read_release, uninstall_reporting,
    write_setup, Group, Keep, Places, Progress, UninstallRequest, Watch, NAME_CACHE_KEY,
};

/// The one-file setup of `version`: a stub program, the payload and the trailer.
fn setup(dir: &Path, version: &str) -> PathBuf {
    let zip = payload(dir, version);
    let path = dir.join(format!("AtlasSetup-{version}.exe"));
    let mut out = File::create(&path).unwrap();
    write_setup(
        &mut &b"MZ setup program"[..],
        &mut File::open(zip).unwrap(),
        &mut out,
        &path,
    )
    .unwrap();
    path
}

/// The reports never go back, and end with everything done.
fn assert_whole(reports: &[Progress]) -> u64 {
    assert!(!reports.is_empty());
    for pair in reports.windows(2) {
        assert!(pair[0].done <= pair[1].done, "{pair:?}");
        assert_eq!(pair[0].total, pair[1].total);
    }
    let last = reports[reports.len() - 1];
    assert!(last.total > 0);
    assert_eq!(last.done, last.total);
    last.total
}

#[test]
fn a_setup_installs_as_its_payload_does() {
    let mut machine = Machine::new("a_setup_installs_as_its_payload_does");
    let source = setup(machine.dir.path(), V1);
    let release = read_release(&source).unwrap();
    assert_eq!(release.version, V1);
    let mut reports = Vec::new();
    let request = machine.request(&source);
    install_reporting(&request, &mut machine.registry, &mut |p| reports.push(p)).unwrap();
    assert_exact(&machine);
    // The payload is read once to check it, then each of its files is written.
    let bytes: u64 = release.files.iter().map(|file| file.size).sum();
    let zip = fs::metadata(machine.dir.path().join(format!("atlas-{V1}.zip"))).unwrap();
    assert_eq!(assert_whole(&reports), zip.len() + bytes);
}

#[test]
fn a_damaged_setup_installs_nothing() {
    let mut machine = Machine::new("a_damaged_setup_installs_nothing");
    let source = setup(machine.dir.path(), V1);
    let mut bytes = fs::read(&source).unwrap();
    // A byte of the first file's data, after the program and the entry's header.
    let at = bytes
        .windows(6)
        .position(|part| part == b"MZ hub")
        .expect("the hub's data");
    bytes[at + 3] ^= 1;
    fs::write(&source, bytes).unwrap();
    let error = machine.install(&source).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0010");
    assert!(!machine.root.exists());
    assert_eq!(fs::read_dir(&machine.start_menu).unwrap().count(), 0);
}

#[test]
fn a_folder_release_reports_its_bytes() {
    let mut machine = Machine::new("a_folder_release_reports_its_bytes");
    let source = release_folder(machine.dir.path(), V1);
    let bytes: u64 = read_release(&source)
        .unwrap()
        .files
        .iter()
        .map(|f| f.size)
        .sum();
    for _ in 0..2 {
        // The second run finds the release there and still ends whole.
        let mut reports = Vec::new();
        let request = machine.request(&source);
        install_reporting(&request, &mut machine.registry, &mut |p| reports.push(p)).unwrap();
        assert_eq!(assert_whole(&reports), bytes);
    }
}

#[test]
fn folders_to_adopt_are_named_and_nothing_is_written() {
    let machine = Machine::new("folders_to_adopt_are_named");
    assert!(folders_to_adopt(&machine.places()).unwrap().is_empty());
    fs::create_dir_all(machine.root.join("state")).unwrap();
    fs::create_dir_all(machine.root.join("cache")).unwrap();
    let folders = folders_to_adopt(&machine.places()).unwrap();
    assert_eq!(folders, ["cache", "state"]);
    assert_eq!(fs::read_dir(&machine.root).unwrap().count(), 2);
    fs::write(machine.root.join("state").join("project.atl"), "x").unwrap();
    let refused = folders_to_adopt(&machine.places()).unwrap_err();
    assert_eq!(refused.code().to_string(), "ATL-INSTALL-0004");
}

#[test]
fn group_sizes_are_what_each_group_holds() {
    let f = fixture("group_sizes");
    let sizes = group_sizes(&f.root, &f.manifest);
    let of = |group: Group| {
        let found = sizes.iter().find(|(g, _)| *g == group).expect("the group");
        found.1
    };
    assert_eq!(sizes.len(), 5);
    let release = "0.1.0-beta.1".len() + "MZ the command line".len() + "MZ the studio".len();
    assert_eq!(
        of(Group::Release("0.1.0-beta.1".into())),
        Some(release as u64)
    );
    assert_eq!(of(Group::Hub), Some("MZ the hub of atlas".len() as u64));
    assert_eq!(of(Group::Settings), Some("prefsrecent".len() as u64));
    let caches = of(Group::Caches).expect("a size");
    assert!(caches > ("cached".len() + "log line".len()) as u64);
    // A project in a cache: its group has no size, and the plan refuses it when it is chosen.
    fs::write(f.root.join("cache").join("project.atl"), "x").unwrap();
    let sizes = group_sizes(&f.root, &f.manifest);
    assert!(sizes.contains(&(Group::Caches, None)));
}

#[test]
fn an_uninstall_reports_each_step() {
    let mut f = fixture("an_uninstall_reports_each_step");
    let request = UninstallRequest {
        root: f.root.clone(),
        keep: Keep::nothing().with(Group::Settings),
        projects: Vec::new(),
        traces: f.watch.clone(),
        states: Vec::new(),
    };
    let mut reports = Vec::new();
    let done = uninstall_reporting(&request, &mut f.registry, &mut |p| reports.push(p)).unwrap();
    assert!(done.finished());
    assert_eq!(assert_whole(&reports), done.plan.actions.len() as u64);
    assert!(f.root.join("config").join("preferences.atl").is_file());
}

#[test]
fn places_come_from_the_variables() {
    let var = |name: &str| {
        let value = match name {
            "LOCALAPPDATA" => "local",
            "APPDATA" => "roaming",
            "USERPROFILE" => "person",
            "SystemRoot" => "windows",
            "ProgramFiles" => "",
            _ => return None,
        };
        Some(value.to_owned())
    };
    let places = Places::from_variables(None, &var).unwrap();
    assert_eq!(places.root, Path::new("local").join("Atlas Engine"));
    let menu: PathBuf = ["roaming", "Microsoft", "Windows", "Start Menu", "Programs"]
        .iter()
        .collect();
    assert_eq!(places.start_menu, menu);
    assert_eq!(places.system_folders, [PathBuf::from("windows")]);
    let own = ["person", "local", "roaming"].map(PathBuf::from);
    assert_eq!(places.user_folders, own);
    assert_ne!(places.uninstall_key, KEY);

    let watch = Watch::of(&places, Path::new("roaming"));
    assert_eq!(watch.shortcuts, [menu.join("Atlas Hub.lnk")]);
    assert_eq!(
        watch.owned_keys,
        [
            &*places.uninstall_key,
            r"HKCU\Software\Classes\AtlasEngine.Document"
        ]
    );
    assert_eq!(watch.shared_keys, [NAME_CACHE_KEY]);
    assert!(watch.pin_folders[0].starts_with("roaming"));
    assert!(watch.pin_folders[0].ends_with("TaskBar"));

    let chosen = Places::from_variables(Some(PathBuf::from("other")), &var).unwrap();
    assert_eq!(chosen.root, Path::new("other"));
    for (missing, root) in [
        ("APPDATA", Some(PathBuf::from("x"))),
        ("LOCALAPPDATA", None),
    ] {
        let var = |name: &str| var(name).filter(|_| name != missing);
        let error = Places::from_variables(root, &var).unwrap_err();
        assert!(error.to_string().contains(missing), "{error}");
    }
}
