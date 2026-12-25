use std::collections::BTreeMap;

use crate::plan::{decide, Decision, Mode, Scope};
use crate::plan_tests::{changed, named, TEST_BUILD};
use crate::script_tests::SCRIPT_TESTS_STEP;
use crate::select::Selection;
use crate::steps::STEPS;
use crate::tier::Tier;

const TESTS: [&str; 2] = [TEST_BUILD, "tests (f64)"];
const CI: [&str; 3] = ["atlas-ci", "atlas-ci-checks", "atlas-ci-core"];

fn scope(step: &str, tier: Tier, selection: &Selection, mode: Mode) -> Scope {
    match decide(named(step), tier, selection, mode) {
        Decision::Run(scope) => scope,
        Decision::Skip(why) => panic!("{step}: {why}"),
    }
}

/// WF-24: a change to `atlas-save` reaches the CI crates, which are linted and not tested.
fn reached() -> Selection {
    changed(&["atlas-save"], &["atlas-ci", "atlas-ci-core", "atlas-mcp"])
}

#[test]
fn an_engine_change_still_lints_the_ci_crates() {
    let lint = scope("clippy (f64)", Tier::T1, &reached(), Mode::Normal);
    assert_eq!(lint.restrict(&CI), ["atlas-ci", "atlas-ci-core"]);
    let cross = scope(
        "cross-compilation aarch64-pc-windows-msvc",
        Tier::T2,
        &reached(),
        Mode::Normal,
    );
    assert_eq!(cross.restrict(&CI).len(), 2, "a type check, not a test");
}

/// Every step after the lints has the scope of the test build, or cargo compiles twice.
#[test]
fn every_test_step_leaves_the_ci_crates_to_t2() {
    let engine = ["atlas-save", "atlas-explain", "atlas-cli", "atlas-render"];
    let selection = changed(&engine, &["atlas-ci", "atlas-ci-core"]);
    let mut seen = 0;
    for step in STEPS.iter().filter(|s| s.tier == Tier::T1) {
        let Decision::Run(Scope::Packages(names)) =
            decide(step, Tier::T1, &selection, Mode::Normal)
        else {
            continue;
        };
        if crate::steps::is_lint(step) || step.name == SCRIPT_TESTS_STEP {
            continue;
        }
        seen += 1;
        assert_eq!(names.len(), engine.len(), "{}: {names:?}", step.name);
    }
    assert!(seen >= 5, "{seen} steps");
}

#[test]
fn a_ci_crate_with_its_own_reason_is_tested() {
    let own = |why: &str| {
        let set = [("atlas-ci", why), ("atlas-save", "changed (x)")];
        let set: BTreeMap<_, _> = set.map(|(n, w)| (n.to_string(), w.to_string())).into();
        Selection::Packages(set)
    };
    for step in TESTS {
        let read = own("reads docs/x.md (declared extra input of its tests)");
        let read = scope(step, Tier::T1, &read, Mode::Normal);
        assert_eq!(read.restrict(&CI), ["atlas-ci"], "{step}");
        let full = Selection::Full(vec!["the CI code itself".to_string()]);
        assert_eq!(scope(step, Tier::T1, &full, Mode::Normal), Scope::Full);
    }
}

#[test]
fn t2_tests_every_crate() {
    for step in TESTS {
        for tier in [Tier::T2, Tier::T3] {
            assert_eq!(scope(step, tier, &reached(), Mode::Normal), Scope::Full);
        }
    }
}

/// The two halves of a selection audit are the workspace: the second tests what the first left.
#[test]
fn an_audit_tests_the_ci_crates_in_its_second_half() {
    for step in TESTS {
        let first = scope(step, Tier::T3, &reached(), Mode::Selected);
        let rest = scope(step, Tier::T3, &reached(), Mode::Rest);
        assert_eq!(first.restrict(&CI), Vec::<&str>::new());
        assert_eq!(rest.restrict(&CI), CI);
        assert_eq!(rest.restrict(&["atlas-save", "atlas-mcp"]).len(), 0);
    }
    let lint = scope("clippy (f64)", Tier::T3, &reached(), Mode::Rest);
    assert_eq!(lint.restrict(&CI), ["atlas-ci-checks"], "linted once");
}

/// The Python tests are the CI's own too: all of them run when the CI changed, else those of the
/// changed scripts.
#[test]
fn an_engine_change_runs_only_the_tests_of_the_changed_scripts() {
    let narrow = scope(SCRIPT_TESTS_STEP, Tier::T1, &reached(), Mode::Normal);
    assert_eq!(narrow, Scope::Packages(Vec::new()));
    let base = changed(&["atlas-scene"], &["atlas-ci"]);
    let all = scope(SCRIPT_TESTS_STEP, Tier::T1, &base, Mode::Normal);
    assert_eq!(all, Scope::Full);
}

#[test]
fn the_base_crates_are_those_of_the_train() {
    assert_eq!(crate::select::BASE_CRATES, crate::train::BASE_CRATES);
}
