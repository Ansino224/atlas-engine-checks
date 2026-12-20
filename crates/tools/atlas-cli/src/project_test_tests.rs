//! `atlas test [folder]`: the scenarios of a project, the reports and the exit codes.

use std::ffi::OsString;

use crate::project_test::{native_invocation, test_native, NativeTest};
use crate::testutil::Scratch;
use crate::{execute, parse_args, Command};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn atlas_test_runs_the_template_example() {
    let scratch = Scratch::new();
    assert_eq!(execute(&args(&["new", "game"]), scratch.path()).code, 0);
    let out = execute(&args(&["test", "game"]), scratch.path());
    assert_eq!(out.code, 0, "{:?} {:?}", out.stdout, out.stderr);
    assert!(
        out.stdout[0].starts_with("ok   example"),
        "{:?}",
        out.stdout
    );
    assert_eq!(
        out.stdout.last().map(String::as_str),
        Some("atlas test: 1 case, 1 passed")
    );

    let out = execute(
        &args(&[
            "test",
            "game",
            "--json",
            "out/r.json",
            "--junit",
            "out/r.xml",
        ]),
        scratch.path(),
    );
    assert_eq!(out.code, 0, "{:?} {:?}", out.stdout, out.stderr);
    let json = scratch.read("out/r.json");
    assert!(
        json.contains("\"file\": \"tests/example.scenario.atl\""),
        "{json}"
    );
    let junit = scratch.read("out/r.xml");
    assert!(junit.contains("<testcase "), "{junit}");
    // The template project still checks: a scenario is a document like any other.
    assert_eq!(execute(&args(&["check", "game"]), scratch.path()).code, 0);
}

#[test]
fn atlas_test_exit_code_is_nonzero_on_failure() {
    let scratch = Scratch::new();
    assert_eq!(execute(&args(&["new", "game"]), scratch.path()).code, 0);
    scratch.write(
        "game/tests/far.scenario.atl",
        "//! atlas scenario 1\n{ steps: [ { id: \"far\", check: { entity: \"ent_environment1\", field: \"position.x\", equals: 5.0 } } ] }\n",
    );
    let out = execute(&args(&["test", "game"]), scratch.path());
    assert_eq!(out.code, 1, "{:?} {:?}", out.stdout, out.stderr);
    assert!(
        out.stdout.iter().any(|l| l.starts_with("FAIL far")),
        "{:?}",
        out.stdout
    );
    assert!(
        out.stdout.iter().any(|l| l.contains("ATL-TEST-0002")),
        "{:?}",
        out.stdout
    );
    // Only the example: passes.
    let out = execute(
        &args(&["test", "game", "--filter", "example"]),
        scratch.path(),
    );
    assert_eq!(out.code, 0, "{:?}", out.stdout);
    // A scenario that does not read: 2.
    scratch.write(
        "game/tests/far.scenario.atl",
        "//! atlas scenario 1\n{ steps: 3 }\n",
    );
    assert_eq!(execute(&args(&["test", "game"]), scratch.path()).code, 2);
    // Not a project: 2.
    let out = execute(&args(&["test", "nowhere"]), scratch.path());
    assert_eq!(out.code, 2, "{:?}", out.stderr);
}

#[test]
fn atlas_test_bless_records_a_golden() {
    let scratch = Scratch::new();
    assert_eq!(execute(&args(&["new", "game"]), scratch.path()).code, 0);
    scratch.write(
        "game/tests/replay.scenario.atl",
        "//! atlas scenario 1\n{ steps: [ { golden: { file: \"tests/replays/still.atl\", ticks: 20, every: 10 } } ] }\n",
    );
    assert_eq!(execute(&args(&["test", "game"]), scratch.path()).code, 1);
    let out = execute(
        &args(&["test", "game", "--bless", "--reason", "first"]),
        scratch.path(),
    );
    assert_eq!(out.code, 0, "{:?}", out.stdout);
    assert!(scratch
        .read("game/tests/replays/still.atl")
        .contains("reason: \"first\""));
    assert_eq!(execute(&args(&["test", "game"]), scratch.path()).code, 0);
}

#[test]
fn atlas_test_reads_its_options() {
    assert!(matches!(
        parse_args(&args(&["test"])).unwrap(),
        Command::ProjectTest { .. }
    ));
    assert!(matches!(
        parse_args(&args(&["test", "--determinism"])).unwrap(),
        Command::Determinism { .. }
    ));
    for bad in [
        &["test", "--json"][..],
        &["test", "--junit", "--bless"],
        &["test", "--filter"],
        &["test", "--reason"],
        &["test", "a", "b"],
        &["test", "--frames", "3"],
    ] {
        assert!(parse_args(&args(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn a_native_project_is_tested_by_cargo() {
    let scratch = Scratch::new();
    scratch.write("game/Cargo.toml", "[package]\n");
    let dir = scratch.path().join("game");
    let run = NativeTest {
        cargo: OsString::from("atlas-test-no-such-cargo"),
        bless: true,
        filter: Some("walk".to_owned()),
        reason: None,
        adapter: atlas_runtime::capture::Adapter::default(),
        images: None,
    };
    let (program, arguments, env) = native_invocation(&run);
    assert_eq!(program, OsString::from("atlas-test-no-such-cargo"));
    assert_eq!(arguments, ["test"]);
    assert!(env.contains(&("ATLAS_TEST_BLESS".into(), "1".into())));
    assert!(env.contains(&("ATLAS_TEST_FILTER".into(), "walk".into())));
    let refusal = test_native(&dir, &run).unwrap_err();
    assert!(refusal.to_string().contains("ATL-RUN-0006"), "{refusal}");
}
