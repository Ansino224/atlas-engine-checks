//! Tests of the sentinel, the install-folder checks and the atomic write.

use std::fs;
use std::path::Path;

use proptest::prelude::*;

use crate::test_support::{TempDir, INSTALL_ID};
use crate::{check_root, write_atomic, Sentinel, PROJECT_MANIFEST, SENTINEL_FILE};

fn code<T: std::fmt::Debug>(result: atlas_core::Result<T>) -> String {
    match result {
        Ok(value) => format!("ok {value:?}"),
        Err(error) => error.code().to_string(),
    }
}

fn root_with_sentinel(dir: &TempDir) -> std::path::PathBuf {
    let root = dir.path().join("Atlas");
    fs::create_dir_all(&root).unwrap();
    let sentinel = Sentinel::new(INSTALL_ID, &root).unwrap();
    fs::write(root.join(SENTINEL_FILE), sentinel.to_text().unwrap()).unwrap();
    root
}

#[test]
fn sentinel_round_trips() {
    let sentinel = Sentinel::new(INSTALL_ID, Path::new(r"C:\Users\a\AppData\Local\Atlas")).unwrap();
    let text = sentinel.to_text().unwrap();
    assert!(text.starts_with("//! atlas install_root 1"));
    assert_eq!(Sentinel::parse(SENTINEL_FILE, &text).unwrap(), sentinel);
    for bad in [
        "",
        "0123",
        &"G".repeat(32),
        &"A".repeat(32),
        &"0".repeat(33),
    ] {
        assert_eq!(
            code(Sentinel::new(bad, Path::new("x"))),
            "ATL-INSTALL-0001",
            "{bad:?}"
        );
    }
}

#[test]
fn sentinel_knows_its_folder() {
    let dir = TempDir::new("sentinel_knows_its_folder");
    let root = root_with_sentinel(&dir);
    let sentinel = Sentinel::read(&root).unwrap().unwrap();
    assert!(sentinel.written_for(&root));
    assert!(!sentinel.written_for(&dir.path().join("Other")));
    assert!(!sentinel.written_for(dir.path()));
    assert_eq!(Sentinel::read(dir.path()).unwrap(), None);
}

#[test]
fn root_without_sentinel_is_refused() {
    let dir = TempDir::new("root_without_sentinel_is_refused");
    let root = dir.path().join("Atlas");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("file.txt"), b"x").unwrap();
    assert_eq!(code(check_root(&root)), "ATL-INSTALL-0003");
    assert_eq!(
        code(check_root(&dir.path().join("missing"))),
        "ATL-INSTALL-0003"
    );
}

#[test]
fn drive_root_is_refused() {
    assert_eq!(code(check_root(Path::new("/"))), "ATL-INSTALL-0005");
    if cfg!(windows) {
        assert_eq!(code(check_root(Path::new(r"C:\"))), "ATL-INSTALL-0005");
    }
}

#[test]
fn root_with_a_project_is_refused() {
    let dir = TempDir::new("root_with_a_project_is_refused");
    let root = root_with_sentinel(&dir);
    assert!(check_root(&root).is_ok());
    fs::write(root.join(PROJECT_MANIFEST), b"x").unwrap();
    assert_eq!(code(check_root(&root)), "ATL-INSTALL-0004");
}

#[test]
fn sentinel_copied_from_another_folder_is_refused() {
    let dir = TempDir::new("sentinel_copied_from_another_folder_is_refused");
    let root = root_with_sentinel(&dir);
    let copy = dir.path().join("Copy");
    fs::create_dir_all(&copy).unwrap();
    fs::copy(root.join(SENTINEL_FILE), copy.join(SENTINEL_FILE)).unwrap();
    assert_eq!(code(check_root(&copy)), "ATL-INSTALL-0005");
    let broken = dir.path().join("Broken");
    fs::create_dir_all(&broken).unwrap();
    fs::write(broken.join(SENTINEL_FILE), b"not a sentinel").unwrap();
    assert!(check_root(&broken).is_err());
}

#[test]
fn project_manifest_name_matches_atlas_project() {
    assert_eq!(PROJECT_MANIFEST, atlas_project::MANIFEST_FILE);
}

#[test]
fn write_atomic_replaces_the_file() {
    let dir = TempDir::new("write_atomic_replaces_the_file");
    let path = dir.path().join("installed.atl");
    write_atomic(&path, "first").unwrap();
    write_atomic(&path, "second").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "second");
    let names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 1, "no temporary file stays: {names:?}");
    assert_eq!(
        code(write_atomic(&dir.path().join("missing").join("x"), "y")),
        "ATL-INSTALL-0007"
    );
}

#[test]
fn old_install_root_fixtures_load() {
    let text = include_str!("../tests/fixtures/formats/install_root/v1/.atlas-root");
    let sentinel = Sentinel::parse(SENTINEL_FILE, text).unwrap();
    assert_eq!(sentinel.install_id, INSTALL_ID);
    assert_eq!(sentinel.root, r"C:\Users\someone\AppData\Local\Atlas");
}

proptest! {
    /// Fuzz-lite: any text reads as a sentinel or fails with a coded error.
    #[test]
    fn random_sentinel_text_never_panics(text in ".{0,200}") {
        let _ = Sentinel::parse(SENTINEL_FILE, &text);
        let _ = Sentinel::parse(SENTINEL_FILE, &format!("//! atlas install_root 1\n{text}"));
    }
}
