//! Where the build cache is (L-install-19): in the install folder for a program of an install, so
//! that an uninstall removes it and the leftover scan sees it; in `%LOCALAPPDATA%\Atlas Engine`
//! for a development build. Every place is a folder of the test's own.

use std::ffi::OsString;
use std::fs;

use atlas_install::SENTINEL_FILE;

use crate::cache_place::cache_base_of;
use crate::testutil::Scratch;

fn local(key: &str) -> Option<OsString> {
    (key == "LOCALAPPDATA").then(|| OsString::from("L"))
}

#[test]
fn an_installed_program_keeps_its_cache_in_its_install() {
    let scratch = Scratch::new();
    let root = scratch.path().join("Programs").join("Atlas Engine");
    let exe = root.join("engines").join("0.1.0").join("atlas.exe");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(root.join(SENTINEL_FILE), "sentinel").unwrap();
    assert_eq!(
        cache_base_of(Some(&exe), local).unwrap(),
        root.join("cache")
    );

    let build = scratch
        .path()
        .join("target")
        .join("debug")
        .join("atlas.exe");
    let base = cache_base_of(Some(&build), local).unwrap();
    assert_eq!(
        base,
        std::path::Path::new("L").join("Atlas Engine").join("cache")
    );
}
