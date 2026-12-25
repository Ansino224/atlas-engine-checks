//! The hosted check of a package (WF-30): what `run --commands` prints for `scripts/hosted.py`.

use crate::plan::{Mode, Step};
use crate::plan_tests::{changed, full, packages, strs};
use crate::select::Selection;
use crate::steps::STEPS;
use crate::tier::Tier;

/// The hosted check of `selection` over a small package graph.
fn hosted_check(selection: &Selection, mode: Mode, features: &[&str]) -> crate::plan::Hosted {
    let pkg = |name: &str, deps: &[&str]| crate::layers::Package {
        name: name.to_string(),
        deps: deps
            .iter()
            .map(|n| crate::layers::Dep {
                name: (*n).to_string(),
                kind: None,
            })
            .collect(),
        ..crate::layers::Package::default()
    };
    let packages = [
        pkg("app", &["atlas-runtime"]),
        pkg("x", &["atlas-math"]),
        pkg("atlas-math", &[]),
        pkg("atlas-rhi", &[]),
        pkg("atlas-runtime", &["atlas-rhi"]),
        pkg("atlas-ci", &["x"]),
        pkg("atlas-ci-core", &[]),
    ];
    let steps: Vec<&Step> = STEPS.iter().collect();
    let decided = crate::run::decisions(&steps, Tier::T1, selection, mode);
    crate::plan::hosted(&decided, &packages, &strs(features))
}

/// WF-30: the commands of the selected packages, for a machine that has only the public copy.
#[test]
fn the_plan_prints_the_commands_of_the_selected_packages() {
    let check = hosted_check(
        &packages(&["x", "atlas-ci", "atlas-runtime"]),
        Mode::Normal,
        &[],
    );
    let line = |leg: &str| {
        let found = check.legs.iter().find(|(name, _)| name == leg);
        found.unwrap_or_else(|| panic!("no {leg}")).1.as_str()
    };
    assert_eq!(
        line("clippy (f64)"),
        "cargo clippy --locked -p atlas-ci -p atlas-runtime -p x --all-targets -- -D warnings"
    );
    // The tests of the CI tool read the private repository.
    assert!(line("tests (f64)")
        .starts_with("cargo test --locked --no-fail-fast -p atlas-runtime -p x -- --skip "));
    let left: Vec<&str> = check.left.iter().map(|(name, _)| name.as_str()).collect();
    for expected in [
        "tests of atlas-ci",
        "tests on a graphics card",
        "script tests",
    ] {
        assert!(left.contains(&expected), "{expected}: {left:?}");
    }
    let card = &check.left[left.iter().position(|n| n.contains("graphics")).unwrap()].1;
    assert!(
        card.contains("atlas-runtime") && !card.contains(" x"),
        "{card}"
    );
    // A change of the CI tool alone tests nothing there, never cargo's default packages.
    let own = hosted_check(&packages(&["atlas-ci"]), Mode::Normal, &[]);
    assert!(own.legs.iter().all(|(_, c)| !c.contains("cargo test")));
    // A document reaches no package: nothing to run.
    assert!(hosted_check(&packages(&[]), Mode::Normal, &[])
        .legs
        .is_empty());
    // A handoff keeps the features of the workspace.
    let small = hosted_check(
        &changed(&["x"], &["atlas-runtime"]),
        Mode::Handoff,
        &["x/on"],
    );
    let tests = small.legs.last().unwrap();
    assert!(
        tests.1.contains("-p x --features x/on -- --skip"),
        "{}",
        tests.1
    );
}

#[test]
fn the_type_check_comes_first() {
    let some = hosted_check(&packages(&["x"]), Mode::Normal, &[]);
    assert_eq!(
        some.legs[0],
        (
            "type check".to_string(),
            "cargo check --locked -p x --all-targets".to_string()
        )
    );
    assert_eq!(
        some.legs.iter().filter(|(n, _)| n == "type check").count(),
        1
    );
    // No leg only builds, and none starts a program, the nested builds included.
    let all = hosted_check(&full(), Mode::Normal, &[]);
    assert!(all.legs[0].1.contains("--workspace"));
    for (name, command) in &all.legs {
        assert!(
            !command.contains("--no-run") && !command.contains("--ignored"),
            "{name}"
        );
        assert!(command.contains("cargo "), "{name}: {command}");
    }
    let native = &all
        .legs
        .iter()
        .find(|(n, _)| n.starts_with("tier "))
        .unwrap()
        .1;
    assert!(native.starts_with("RUSTFLAGS='-C target-cpu=native' cargo test "));
    assert!(
        native.contains("'target"),
        "a path of this machine: {native}"
    );
}

#[test]
fn a_base_crate_change_plans_every_dependant() {
    let all = hosted_check(
        &changed(&["atlas-rhi"], &["atlas-runtime", "x"]),
        Mode::Normal,
        &[],
    );
    for (name, command) in all.legs.iter().filter(|(n, _)| n.ends_with("(f64)")) {
        assert!(
            command.contains("-p atlas-rhi -p atlas-runtime -p x "),
            "{name}: {command}"
        );
    }
    let whole = hosted_check(&full(), Mode::Normal, &[]);
    let tests = &whole
        .legs
        .iter()
        .find(|(n, _)| n == "tests (f64)")
        .unwrap()
        .1;
    assert!(tests.contains("--workspace --exclude atlas-ci --exclude atlas-ci-core -- "));
    let draws = &whole
        .left
        .iter()
        .find(|(n, _)| n.contains("graphics"))
        .unwrap()
        .1;
    assert!(
        draws.ends_with(": app, atlas-rhi, atlas-runtime"),
        "{draws}"
    );
}

/// The full hosted run and the check of a package leave out the same tests.
#[test]
fn the_hosted_check_skips_what_the_full_hosted_run_skips() {
    let page = crate::test_support::real_repo().path("scripts/public/ci.yml");
    let page = std::fs::read_to_string(page).unwrap();
    let after = |word: &str| -> Vec<&str> {
        let mut words = page.split_whitespace();
        std::iter::from_fn(|| words.find(|w| *w == word).and_then(|_| words.next())).collect()
    };
    assert_eq!(after("--skip"), crate::plan::HOSTED_SKIPS);
    assert!(
        crate::run::parse_args(&strs(&["--handoff", "--commands"]))
            .unwrap()
            .commands
    );
}
