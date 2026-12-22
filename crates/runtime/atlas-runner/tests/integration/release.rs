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
use std::process::Command;

use atlas_cli::export::{export_project_with, Engine};
use atlas_cli::{pe, pe_resources, shipped};
use atlas_project::{BuildProfile, ExportTarget, Preset};

use crate::export::{copy_dir, Temp, GAME};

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
    built_for(shipped::host(), name, fresh)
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
        // The project of the test has no id (RR-26).
        !report
            .notes()
            .iter()
            .any(|n| n.starts_with("warning") && !n.contains("has no id")),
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

/// A game plays the products of its pack, so the importers of source files (models, pictures,
/// sounds) are not in what it ships (L-runner-04). Their names are in any program that links them.
#[test]
#[ignore = "builds the release runner (fat LTO): the T3 step runs it"]
fn exported_runner_links_no_importer() {
    let bytes = built(false);
    let has = |text: &str| bytes.windows(text.len()).any(|w| w == text.as_bytes());
    let linked: Vec<String> = atlas_import::ImporterSet::standard()
        .iter()
        .map(|importer| importer.id().to_owned())
        .filter(|id| has(id))
        .collect();
    assert_eq!(linked, Vec::<String>::new());
    assert!(has("the load panicked: "), "the search finds what is there");
}

/// The ticks the x86 game and the x64 run are compared at.
const X86_TICKS: u32 = 600;

/// `samples/third-person` exported to windows-x86 (EXP-K): an x86 game with the game's identity,
/// that loads no library the x64 runner does not, runs on this machine and gives the state hash
/// of the x64 run at tick 600. The x86 runner is built once into `target/shipped`, beside the x64
/// one (each target has its own folder there).
#[test]
#[ignore = "builds the x86 release runner (fat LTO): the T3 step runs it"]
fn an_x86_export_gives_the_hash_of_x64() {
    let x86 = shipped::target(ExportTarget::WindowsX86).unwrap();
    let target = engine_root().join("target").join("shipped");
    let mut command = shipped::release_runner(&engine_root(), &target, &places(), x86);
    assert!(command.status().unwrap().success(), "{command:?}");
    let temp = Temp::new("x86_hash");
    let x64_runner = PathBuf::from(env!("CARGO_BIN_EXE_atlas-runner"));
    let engine_runner = temp.path("release/atlas-runner.exe");
    let x86_runner = temp.path("release").join(shipped::runner_place(x86));
    std::fs::create_dir_all(x86_runner.parent().unwrap()).unwrap();
    std::fs::copy(&x64_runner, &engine_runner).unwrap();
    std::fs::copy(shipped::release_runner_path(&target, x86), &x86_runner).unwrap();
    let sample = engine_root().join("samples/third-person");
    let dir = temp.path("sample");
    copy_dir(&sample, &dir);
    let engine = Engine {
        places: places(),
        ..Engine::new(engine_runner, temp.path("cache"))
    };
    let preset = Preset {
        target: ExportTarget::WindowsX86,
        ..temp.preset("dist")
    };
    let report = export_project_with(&dir, &preset, &engine).unwrap();
    assert_eq!(report.profile, Some(BuildProfile::Release));
    assert_eq!(report.faults, Vec::<String>::new());
    let game = temp.path("dist/third-person.exe");
    let bytes = std::fs::read(&game).unwrap();
    let read = pe::read(&bytes).unwrap();
    assert_eq!(read.machine, x86.machine);
    let x64 = pe::read(&std::fs::read(&x64_runner).unwrap()).unwrap();
    for library in &read.libraries {
        assert!(
            x64.libraries
                .iter()
                .any(|l| l.eq_ignore_ascii_case(library)),
            "{library} is not loaded by the x64 runner: {:?}",
            x64.libraries
        );
    }
    let kinds: Vec<_> = pe_resources::read(&bytes)
        .unwrap()
        .into_iter()
        .map(|r| r.kind)
        .collect();
    for kind in [3, 14, 16, 24] {
        assert!(kinds.contains(&pe_resources::Id::Number(kind)), "{kind}");
    }

    let mut run = atlas_runtime::run_project(&dir, |_| {}).unwrap();
    for _ in 0..X86_TICKS {
        run.step().unwrap();
    }
    let expected = run.report().unwrap().hash.to_string();
    let user = temp.path("user");
    std::fs::create_dir_all(&user).unwrap();
    let frames = X86_TICKS.to_string();
    let output = Command::new(&game)
        .args(["--headless", "--frames", &frames, "--result"])
        .current_dir(&user)
        .env("APPDATA", &user)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let line = format!("atlas runner: {X86_TICKS} ticks, result {expected}");
    assert!(stdout.lines().any(|l| l == line), "{line}\n{stdout}");
}

/// The release runner of `machine` built into `target/<name>` of the engine; `fresh` builds in a
/// new folder, takes nothing from the compile cache and removes the folder.
fn built_for(machine: &shipped::Target, name: &str, fresh: bool) -> Vec<u8> {
    let target = engine_root().join("target").join(name);
    let mut command = shipped::release_runner(&engine_root(), &target, &places(), machine);
    if fresh {
        let _ = std::fs::remove_dir_all(&target);
        command.env("RUSTC_WRAPPER", "");
    }
    assert!(command.status().unwrap().success(), "{command:?}");
    let bytes = std::fs::read(shipped::release_runner_path(&target, machine)).unwrap();
    if fresh {
        let _ = std::fs::remove_dir_all(&target);
    }
    bytes
}

/// `samples/third-person` exported to windows-arm64 (EXP-L), checked in its file because an arm64
/// program does not run here: the arm64 machine number, no library the x64 runner does not load,
/// no folder of this machine, the game's identity, and a report that says it was not run.
#[test]
#[ignore = "builds the arm64 release runner (fat LTO): the T3 step runs it"]
fn an_arm64_release_export_is_fit_to_ship() {
    let arm64 = shipped::target(ExportTarget::WindowsArm64).unwrap();
    let runner = built_for(arm64, "shipped", false);
    let temp = Temp::new("arm64_export");
    let x64_runner = PathBuf::from(env!("CARGO_BIN_EXE_atlas-runner"));
    let engine_runner = temp.path("release/atlas-runner.exe");
    let arm64_runner = temp.path("release").join(shipped::runner_place(arm64));
    std::fs::create_dir_all(arm64_runner.parent().unwrap()).unwrap();
    std::fs::copy(&x64_runner, &engine_runner).unwrap();
    std::fs::write(&arm64_runner, runner).unwrap();
    let dir = temp.path("sample");
    copy_dir(&engine_root().join("samples/third-person"), &dir);
    let engine = Engine {
        places: places(),
        ..Engine::new(engine_runner, temp.path("cache"))
    };
    let preset = Preset {
        target: ExportTarget::WindowsArm64,
        ..temp.preset("dist")
    };
    let report = export_project_with(&dir, &preset, &engine).unwrap();
    assert_eq!(report.profile, Some(BuildProfile::Release));
    assert_eq!(report.faults, Vec::<String>::new());
    assert!(
        report
            .notes()
            .iter()
            .any(|n| n.contains("windows-arm64") && n.contains("not run")),
        "{:?}",
        report.notes()
    );
    let bytes = std::fs::read(temp.path("dist/third-person.exe")).unwrap();
    let read = pe::read(&bytes).unwrap();
    assert_eq!(read.machine, 0xaa64);
    assert_eq!(read.machine, arm64.machine);
    let x64 = pe::read(&std::fs::read(&x64_runner).unwrap()).unwrap();
    for library in &read.libraries {
        assert!(
            x64.libraries
                .iter()
                .any(|l| l.eq_ignore_ascii_case(library)),
            "{library} is not loaded by the x64 runner: {:?}",
            x64.libraries
        );
    }
    let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
    let root = engine_root();
    assert_eq!(
        shipped::faults(&bytes, &[root.as_path(), home.as_path()]),
        Vec::<String>::new()
    );
    let kinds: Vec<_> = pe_resources::read(&bytes)
        .unwrap()
        .into_iter()
        .map(|r| r.kind)
        .collect();
    for kind in [3, 14, 16, 24] {
        assert!(kinds.contains(&pe_resources::Id::Number(kind)), "{kind}");
    }
}

/// Two builds of the arm64 runner, the second without the compile cache, are the same bytes.
#[test]
#[ignore = "builds the arm64 release runner twice (fat LTO): the T3 step runs it"]
fn two_arm64_runners_are_byte_equal() {
    let arm64 = shipped::target(ExportTarget::WindowsArm64).unwrap();
    let first = built_for(arm64, "shipped", false);
    let second = built_for(arm64, "shipped-again", true);
    assert!(
        first == second,
        "{} and {} bytes differ",
        first.len(),
        second.len()
    );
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
