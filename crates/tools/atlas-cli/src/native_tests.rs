//! `atlas run` on a project with its own crate (a `Cargo.toml`) and on a data project, and
//! `atlas new --template native`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::native::{cargo_invocation, run_native, NativeRun, RunOptions};
use crate::testutil::Scratch;
use crate::{execute, parse_args, Command};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// The engine source this crate belongs to (the template points the project at it).
fn engine_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .to_path_buf()
}

fn data_project() -> Scratch {
    let scratch = Scratch::new();
    atlas_project::create_project(scratch.path()).unwrap();
    scratch.write(
        "scenes/main.atl",
        "//! atlas scene 1\n{ entities: [ { id: \"ent_alone\", transform: { position: [1.0, 0.0, 0.0] } } ] }\n",
    );
    scratch
}

#[test]
fn atlas_run_data_project_says_zero_systems() {
    let p = data_project();
    let out = execute(&args(&["run", ".", "--frames", "2"]), p.path());
    assert_eq!(out.code, 0, "{:?} {:?}", out.stdout, out.stderr);
    assert!(
        out.stdout[0].starts_with("atlas run: started ") && out.stdout[0].ends_with(", 0 systems"),
        "{:?}",
        out.stdout
    );
}

#[test]
fn atlas_run_with_cargo_toml_runs_the_project_binary() {
    let p = data_project();
    p.write("Cargo.toml", "[package]\nname = \"x\"\n");
    let five = NativeRun {
        frames: Some(5),
        places: true,
        ..NativeRun::default()
    };
    let (program, list) = cargo_invocation(p.path(), &five, &RunOptions::default());
    assert_eq!(program, OsString::from("cargo"));
    let dir = p.path().as_os_str().to_owned();
    let expected: Vec<OsString> = ["run", "--release", "--"]
        .iter()
        .map(OsString::from)
        .chain([dir, "--frames".into(), "5".into(), "--places".into()])
        .collect();
    assert_eq!(list, expected);
    let control = NativeRun {
        control: true,
        ..NativeRun::default()
    };
    let (_, controlled) = cargo_invocation(p.path(), &control, &RunOptions::default());
    assert_eq!(
        controlled.last(),
        Some(&OsString::from("--control")),
        "{controlled:?}"
    );
    // With a Cargo.toml, `atlas run` takes the native path: with no cargo found it says so
    // instead of running the scene as data.
    let out = run_native(
        p.path(),
        &NativeRun {
            cargo: "atlas-test-no-such-cargo".into(),
            capture: true,
            ..NativeRun::default()
        },
    );
    assert_eq!(out.code, 2, "{out:?}");
    assert!(out.stderr[0].contains("ATL-RUN-0006"), "{out:?}");
    // Through the command line: cargo (or its absence) refuses this crate, and the scene never
    // runs as data.
    let out = execute(&args(&["run", ".", "--frames", "1"]), p.path());
    assert_ne!(out.code, 0, "{out:?}");
    assert!(
        !out.stdout
            .iter()
            .any(|l| l.starts_with("atlas run: started")),
        "{out:?}"
    );
}

#[test]
fn atlas_run_without_cargo_reports_coded_error_with_command() {
    let p = data_project();
    p.write("Cargo.toml", "[package]\nname = \"x\"\n");
    let out = run_native(
        p.path(),
        &NativeRun {
            cargo: "atlas-test-no-such-cargo".into(),
            capture: true,
            ..NativeRun::default()
        },
    );
    assert_eq!(out.code, 2);
    let text = out.stderr.join("\n");
    assert!(text.contains("ATL-RUN-0006"), "{text}");
    assert!(text.contains("cargo run --release --"), "{text}");
    assert!(text.contains(&p.path().display().to_string()), "{text}");
}

#[test]
fn runner_uses_add_propagation_not_manual_propagate() {
    let source = include_str!("run.rs");
    assert!(
        !source.contains("propagate("),
        "the runner places nothing by hand"
    );
    let p = data_project();
    let mut runner = crate::run::load(p.path(), |_| {}).unwrap();
    let order = runner.system_order().unwrap();
    assert_eq!(order, vec![atlas_scene::PROPAGATE_SYSTEM.to_owned()]);
}

#[test]
fn atlas_new_reads_the_template_option() {
    match parse_args(&args(&["new", "p", "--template", "native"])).unwrap() {
        Command::New { folder, native, .. } => {
            assert_eq!(folder, PathBuf::from("p"));
            assert!(native);
        }
        other => panic!("{other:?}"),
    }
    match parse_args(&args(&["new", "p", "--template", "data"])).unwrap() {
        Command::New { native, .. } => assert!(!native),
        other => panic!("{other:?}"),
    }
    for bad in [
        &["new", "p", "--template"][..],
        &["new", "p", "--template", "other"],
        &["new", "p", "--engine"],
        &["new", "--template", "native"],
    ] {
        assert!(parse_args(&args(bad)).is_err(), "{bad:?}");
    }
    let scratch = Scratch::new();
    let engine = engine_root();
    let out = execute(
        &args(&[
            "new",
            "game",
            "--template",
            "native",
            "--engine",
            &engine.to_string_lossy(),
        ]),
        scratch.path(),
    );
    assert_eq!(out.code, 0, "{out:?}");
    assert!(scratch.path().join("game/Cargo.toml").exists());
    assert!(scratch.path().join("game/src/main.rs").exists());
}

/// The tests that run a whole cargo build of a native project are ignored, so no plain
/// `cargo test` runs them, and the `native project build` step of `atlas-ci` (`NATIVE_STEP` in its
/// `steps.rs`) starts them by these names: a renamed one would run nowhere.
#[test]
fn the_nested_builds_are_ignored_under_the_names_their_ci_step_asks_for() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--list", "--ignored", "--format", "terse"])
        .output()
        .unwrap();
    let listed = String::from_utf8_lossy(&output.stdout).into_owned();
    for name in [
        "native_tests::native_project_builds_and_moves_an_entity",
        "export_tests::export_of_a_native_project_says_compiler_needed_and_builds_its_binary",
    ] {
        assert!(
            listed
                .lines()
                .any(|l| l.trim_end() == format!("{name}: test")),
            "{name} in {listed}"
        );
    }
}

/// Whether `cargo` runs on this machine.
fn cargo_available() -> bool {
    std::process::Command::new("cargo")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
#[ignore = "a whole nested cargo build; the CI step `native project build` runs it"]
fn native_project_builds_and_moves_an_entity() {
    if !cargo_available() {
        eprintln!("SKIPPED native_project_builds_and_moves_an_entity: no cargo on this machine");
        return;
    }
    let scratch = Scratch::new();
    let dir = scratch.path().join("native");
    atlas_project::create_native_project(&dir, &engine_root()).unwrap();
    // The engine's own target folder keeps the build of the engine crates between runs.
    let target = engine_root().join("target").join("native-template-test");
    let out = run_native(
        &dir,
        &NativeRun {
            cargo: "cargo".into(),
            capture: true,
            frames: Some(30),
            places: true,
            control: false,
            env: vec![
                ("CARGO_TARGET_DIR".into(), target.into_os_string()),
                ("CARGO_NET_OFFLINE".into(), "true".into()),
            ],
        },
    );
    assert_eq!(out.code, 0, "{:?}\n{}", out.stdout, out.stderr.join("\n"));
    assert!(
        out.stdout
            .iter()
            .any(|l| l.starts_with("atlas run: started ") && l.ends_with(", 1 systems")),
        "{:?}",
        out.stdout
    );
    // 30 ticks of 1/60 s at one metre per second: half a metre along x.
    assert!(
        out.stdout
            .contains(&"atlas run: place ent_mover1 0.5 0 0".to_owned()),
        "{:?}",
        out.stdout
    );
}

#[test]
fn atlas_run_window_flag_is_parsed() {
    let parsed = parse_args(&args(&[
        "run", "p", "--window", "--record", "a.rec", "--frames", "3",
    ]))
    .unwrap();
    match parsed {
        Command::RunProject {
            folder,
            frames,
            options,
            ..
        } => {
            assert_eq!(folder, PathBuf::from("p"));
            assert_eq!(frames, Some(3));
            assert_eq!(
                options,
                RunOptions {
                    window: true,
                    record: Some(PathBuf::from("a.rec")),
                    ..RunOptions::default()
                }
            );
        }
        other => panic!("{other:?}"),
    }
    match parse_args(&args(&["run", "--replay", "b.rec"])).unwrap() {
        Command::RunProject { options, .. } => {
            assert!(!options.window);
            assert_eq!(options.replay, Some(PathBuf::from("b.rec")));
        }
        other => panic!("{other:?}"),
    }
    for bad in [&["run", "--record"][..], &["run", "--replay", "--window"]] {
        assert!(parse_args(&args(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn native_run_passes_window_to_cargo() {
    let dir = Path::new("game");
    let options = RunOptions {
        window: true,
        record: Some(PathBuf::from("/runs/a.rec")),
        replay: Some(PathBuf::from("/runs/b.rec")),
        ..RunOptions::default()
    };
    let run = NativeRun {
        frames: Some(2),
        ..NativeRun::default()
    };
    let (_, list) = cargo_invocation(dir, &run, &options);
    let expected: Vec<OsString> = [
        "run",
        "--release",
        "--",
        "game",
        "--frames",
        "2",
        "--window",
        "--record",
        "/runs/a.rec",
        "--replay",
        "/runs/b.rec",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    assert_eq!(list, expected);
    let (_, plain) = cargo_invocation(dir, &NativeRun::default(), &RunOptions::default());
    assert!(!plain.contains(&OsString::from("--window")), "{plain:?}");
}

#[test]
fn data_run_window_needs_the_feature_with_a_coded_error_when_off() {
    let p = data_project();
    let options = RunOptions {
        window: true,
        ..RunOptions::default()
    };
    let out = crate::cli_run::data_run(p.path(), Some(1), false, &options, false);
    assert_eq!(out.code, 2, "{out:?}");
    assert!(out.stderr[0].contains("ATL-RUN-0007"), "{out:?}");
    assert!(out.stdout.is_empty(), "nothing ran: {out:?}");
    let error = crate::run::window_available(false).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-RUN-0007");
    assert!(crate::run::window_available(true).is_ok());
}

#[test]
fn atlas_run_record_then_replay_gives_the_same_hash() {
    let p = data_project();
    let recorded = execute(
        &args(&["run", ".", "--frames", "5", "--record", "run.rec"]),
        p.path(),
    );
    assert_eq!(recorded.code, 0, "{recorded:?}");
    let text = std::fs::read_to_string(p.path().join("run.rec")).unwrap();
    assert!(!text.is_empty());
    let replayed = execute(
        &args(&["run", ".", "--frames", "5", "--replay", "run.rec"]),
        p.path(),
    );
    assert_eq!(replayed.code, 0, "{replayed:?}");
    let last = |o: &crate::Outcome| o.stdout.last().cloned().unwrap();
    assert!(last(&recorded).starts_with("atlas run: 5 ticks"));
    assert_eq!(last(&recorded), last(&replayed));
    p.write("bad.rec", "not a recording");
    let bad = execute(&args(&["run", ".", "--replay", "bad.rec"]), p.path());
    assert_eq!(bad.code, 1, "{bad:?}");
    assert!(bad.stderr[0].contains("ATL-"), "{bad:?}");
    let missing = execute(&args(&["run", ".", "--replay", "none.rec"]), p.path());
    assert!(
        missing.stderr[0].contains("ATL-PROJECT-0005"),
        "{missing:?}"
    );
}
