//! The engine's own folder (L-install-19): `%LOCALAPPDATA%\Atlas Engine` for the default install
//! and a development build, the install folder for a program that belongs to an install, and the
//! old `%LOCALAPPDATA%\Atlas` only read. Every place is a folder of the test's own.

use std::fs;
use std::path::PathBuf;

use crate::test_support::TempDir;
use crate::{
    engine_home, install_root_of, person_states, Places, OLD_ROOT_NAME, ROOT_NAME, SENTINEL_FILE,
    STATE_DIR,
};

/// An install folder with its sentinel under `dir`, and a program three folders deep in it.
fn installed(dir: &TempDir) -> (PathBuf, PathBuf) {
    let root = dir.path().join("Programs").join("Atlas Engine");
    let exe = root
        .join("engines")
        .join("0.1.0")
        .join("bin")
        .join("atlas-studio.exe");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(root.join(SENTINEL_FILE), "sentinel").unwrap();
    fs::write(&exe, "MZ").unwrap();
    (root, exe)
}

#[test]
fn the_engine_folder_has_a_name_of_its_own() {
    assert_eq!(ROOT_NAME, "Atlas Engine");
    assert_eq!(OLD_ROOT_NAME, "Atlas");
    let var = |name: &str| match name {
        "LOCALAPPDATA" => Some(r"C:\Users\p\AppData\Local".to_owned()),
        "APPDATA" => Some(r"C:\Users\p\AppData\Roaming".to_owned()),
        _ => None,
    };
    let places = Places::from_variables(None, &var).unwrap();
    assert_eq!(
        places.root,
        PathBuf::from(r"C:\Users\p\AppData\Local").join("Atlas Engine")
    );
}

#[test]
fn a_program_of_an_install_finds_its_install_folder() {
    let dir = TempDir::new("home-installed");
    let (root, exe) = installed(&dir);
    assert_eq!(install_root_of(&exe), Some(root.clone()));
    let hub = root.join("hub").join("atlas-hub.exe");
    assert_eq!(install_root_of(&hub), Some(root));
    let loose = dir.path().join("target").join("debug").join("atlas.exe");
    assert_eq!(install_root_of(&loose), None);
}

#[test]
fn an_installed_program_keeps_its_home_in_its_install_and_a_build_in_the_engine_folder() {
    let dir = TempDir::new("home-of");
    let (root, exe) = installed(&dir);
    let local = dir.path().join("Local");
    assert_eq!(engine_home(Some(&local), Some(&exe)), Some(root.clone()));
    assert_eq!(engine_home(None, Some(&exe)), Some(root));
    let build = dir
        .path()
        .join("target")
        .join("debug")
        .join("atlas-studio.exe");
    assert_eq!(
        engine_home(Some(&local), Some(&build)),
        Some(local.join("Atlas Engine"))
    );
    assert_eq!(
        engine_home(Some(&local), None),
        Some(local.join("Atlas Engine"))
    );
    assert_eq!(engine_home(None, Some(&build)), None);
}

#[test]
fn a_running_lock_is_looked_for_in_the_engine_folder_and_in_the_old_one() {
    let local = PathBuf::from("Local");
    assert_eq!(
        person_states(Some(&local)),
        [
            local.join("Atlas Engine").join(STATE_DIR),
            local.join("Atlas").join(STATE_DIR)
        ]
    );
    assert!(person_states(None).is_empty());
}
