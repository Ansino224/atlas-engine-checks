//! The release runner as it ships (EXP-A): exported, it loads no VC++ runtime library,
//! names no folder of the builder's machine, and two builds of one tree are the same bytes.
//!
//! Each needs the fat-LTO build of the runner, minutes, so they are ignored and the step
//! "release size of the runners" of `atlas-ci` (T3, the phase close) runs them. The first two
//! share the build in `target/shipped`.

#![expect(
    clippy::unwrap_used,
    reason = "a test may unwrap and fail with a message"
)]

use std::path::{Path, PathBuf};

use atlas_cli::export::{export_project_with, Engine};
use atlas_cli::{pe, shipped};
use atlas_project::{BuildProfile, Preset};

use crate::export::{Temp, GAME};

fn engine_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .to_path_buf()
}

fn places() -> shipped::Places {
    shipped::process_places()
}

/// The release runner built into `target/shipped` of the engine; `fresh` builds in a new folder
/// and takes nothing from the compile cache.
fn built(fresh: bool) -> Vec<u8> {
    let name = if fresh { "shipped-again" } else { "shipped" };
    let target = engine_root().join("target").join(name);
    let mut command = shipped::release_runner(&engine_root(), &target, &places());
    if fresh {
        let _ = std::fs::remove_dir_all(&target);
        command.env("RUSTC_WRAPPER", "");
    }
    assert!(command.status().unwrap().success(), "{command:?}");
    let bytes = std::fs::read(shipped::release_runner_path(&target)).unwrap();
    if fresh {
        let _ = std::fs::remove_dir_all(&target);
    }
    bytes
}

/// The executable of an export with the release runner.
fn exported(temp: &Temp) -> Vec<u8> {
    let runner = temp.path("release/atlas-runner.exe");
    std::fs::create_dir_all(temp.path("release")).unwrap();
    std::fs::write(&runner, built(false)).unwrap();
    let engine = Engine {
        places: places(),
        ..Engine::new(runner, temp.path("cache"))
    };
    let preset = Preset {
        out: Some(temp.path("dist").to_string_lossy().into_owned()),
        ..Preset::default()
    };
    let report = export_project_with(&temp.project(), &preset, &engine).unwrap();
    assert_eq!(report.profile, Some(BuildProfile::Release));
    assert!(
        !report.notes().iter().any(|n| n.starts_with("warning")),
        "{:?}",
        report.notes()
    );
    std::fs::read(temp.path(&format!("dist/{GAME}.exe"))).unwrap()
}

#[test]
#[ignore = "builds the release runner (fat LTO): the T3 step runs it"]
fn exported_runner_imports_no_vcruntime() {
    let temp = Temp::new("no_vcruntime");
    let bytes = exported(&temp);
    let libraries = pe::read(&bytes).unwrap().libraries;
    assert!(
        libraries
            .iter()
            .any(|l| l.eq_ignore_ascii_case("KERNEL32.dll")),
        "{libraries:?}"
    );
    for library in &libraries {
        let name = library.to_ascii_lowercase();
        for runtime in ["vcruntime", "msvcp", "api-ms-win-crt", "ucrtbase"] {
            assert!(!name.starts_with(runtime), "{libraries:?}");
        }
    }
}

#[test]
#[ignore = "builds the release runner (fat LTO): the T3 step runs it"]
fn exported_runner_has_no_user_path() {
    let temp = Temp::new("no_user_path");
    let bytes = exported(&temp);
    let root = engine_root();
    let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
    let mut paths = vec![root.as_path(), home.as_path()];
    let places = places();
    paths.extend(places.cargo.as_deref());
    paths.extend(places.rustup.as_deref());
    assert_eq!(shipped::faults(&bytes, &paths), Vec::<String>::new());
    // Not through the search of the export alone.
    let text = String::from_utf8_lossy(&bytes).to_lowercase();
    for part in ["\\users\\", "/users/", "\\.cargo\\", "\\.rustup\\"] {
        assert!(!text.contains(part), "{part}");
    }
}

#[test]
#[ignore = "builds the release runner twice (fat LTO): the T3 step runs it"]
fn two_release_runners_are_byte_equal() {
    let first = built(false);
    let second = built(true);
    let places: Vec<String> = (0..first.len().min(second.len()))
        .filter(|i| first[*i] != second[*i])
        .take(64)
        .map(|i| format!("{i:#x}"))
        .collect();
    assert!(
        first == second,
        "{} and {} bytes differ at {places:?}",
        first.len(),
        second.len()
    );
}
