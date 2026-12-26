use std::path::PathBuf;

use crate::plan::{decide, Action, Decision, Mode, Plan, Scope};
use crate::plan_tests::{changed, named, runs, strs, FEATURE_LINTS, RUNTIME_LINTS, TEST_BUILD};
use crate::select::Selection;
use crate::steps::STEPS;
use crate::tier::Tier;

/// The crates `--first` names are tested right after the test build, before every slow step, by
/// the build the whole workspace gets: `-p` with features is another build (2026-12-19).
#[test]
fn the_first_crates_are_tested_right_after_the_test_build() {
    let at = |name: &str| STEPS.iter().position(|s| s.name == name).unwrap();
    let first = crate::steps::FIRST_STEP;
    assert_eq!(at(first), at(TEST_BUILD) + 1);
    let args = crate::run::parse_args(&strs(&["--first", "x,y"])).unwrap();
    assert_eq!(args.first, ["x", "y"]);
    assert!(!args.partial(), "it leaves nothing out");
    let Action::Build(commands) = named(first).action else {
        panic!("{first} builds");
    };
    let plan = |first: Vec<String>| Plan {
        tier: Tier::T2,
        scope: Scope::Full,
        target_dir: PathBuf::from("/t"),
        base: None,
        windows: false,
        hosted_ci: false,
        features: Vec::new(),
        first,
    };
    let built = commands(&plan(args.first));
    assert_eq!(built.len(), 1);
    assert_eq!(
        built[0].args,
        ["test", "--locked", "--no-fail-fast", "--workspace", "--lib"]
    );
    assert_eq!(
        built[0].env,
        [(crate::watch::ONLY_VAR.to_string(), "x,y".to_string())]
    );
    assert!(
        commands(&plan(Vec::new())).is_empty(),
        "nothing to test first"
    );
}

/// WF-18: the check of a small package that leaves its T1 to the train: T0, the lints and the
/// tests of what it changed, not of what depends on it.
#[test]
fn a_handoff_runs_the_changed_crates_and_every_clippy_leg_they_touch() {
    let selection = changed(&["atlas-platform"], &["atlas-runtime", "atlas-cli"]);
    let own = Decision::Run(Scope::Packages(vec!["atlas-platform".to_string()]));
    let handoff = |name: &str, s: &Selection| decide(named(name), Tier::T1, s, Mode::Handoff);
    for step in ["clippy (f64)", TEST_BUILD, "tests (f64)", FEATURE_LINTS] {
        assert_eq!(handoff(step, &selection), own, "{step}");
    }
    // A T2 leg too: the window lints are for the window crates.
    assert_eq!(
        handoff("clippy (window feature)", &selection),
        Decision::Run(Scope::Full)
    );
    // The runtime is reached, not changed; the maths crates are neither.
    for step in [RUNTIME_LINTS, "clippy (f32)"] {
        assert!(
            matches!(handoff(step, &selection), Decision::Skip(_)),
            "{step}"
        );
    }
    assert!(matches!(
        handoff(RUNTIME_LINTS, &changed(&["atlas-runtime"], &[])),
        Decision::Run(_)
    ));
    // Every T0 check runs, and nothing else does: the T2 of the train runs the rest.
    let names = runs(Tier::T1, &selection, Mode::Handoff);
    for step in STEPS {
        let expected = step.tier == Tier::T0
            || ["clippy (f64)", TEST_BUILD, "tests (f64)", FEATURE_LINTS].contains(&step.name)
            || step.name == "clippy (window feature)"
            || step.name == crate::script_tests::SCRIPT_TESTS_STEP;
        assert_eq!(names.contains(&step.name), expected, "{}", step.name);
    }
    let args = crate::run::parse_args(&strs(&["--tier", "t1", "--handoff"])).unwrap();
    assert!(args.handoff && !args.partial());
}

#[test]
fn a_handoff_tests_the_changed_crates_with_the_features_of_the_workspace() {
    let plan = Plan {
        tier: Tier::T1,
        scope: Scope::Packages(strs(&["x", "y"])),
        target_dir: PathBuf::from("/t"),
        base: None,
        windows: false,
        hosted_ci: false,
        first: Vec::new(),
        features: strs(&["x/overlay", "xy/other", "y/window"]),
    };
    let build = ["test", "--locked", "-p", "x", "-p", "y", "--no-run"];
    let run = ["test", "--locked", "--no-fail-fast", "-p", "x", "-p", "y"];
    for (step, args) in [(TEST_BUILD, &build), ("tests (f64)", &run)] {
        let Action::Build(commands) = named(step).action else {
            panic!("{step} builds");
        };
        let mut expected = strs(args);
        expected.extend(strs(&["--features", "x/overlay,y/window"]));
        assert_eq!(commands(&plan)[0].args, expected, "{step}");
    }
}

/// 2026-12-19: two T2 runs of half an hour showed one fault each, because cargo stops at the
/// first test program that fails. Every test run of the plan goes on to the last program.
#[test]
fn every_test_run_goes_on_past_a_failed_program() {
    let mut seen = Vec::new();
    for step in STEPS {
        let Action::Build(commands) = step.action else {
            continue;
        };
        let plan = Plan {
            tier: Tier::T2,
            scope: Scope::Full,
            target_dir: PathBuf::from("/t"),
            base: None,
            windows: false,
            hosted_ci: false,
            first: strs(&["x"]),
            features: Vec::new(),
        };
        for cmd in commands(&plan)
            .iter()
            .filter(|c| crate::retry::is_test_run(c))
        {
            let libtest = cmd.args.iter().position(|a| a == "--");
            let cargo = &cmd.args[..libtest.unwrap_or(cmd.args.len())];
            assert!(
                cargo.iter().any(|a| a == "--no-fail-fast"),
                "{}: {:?}",
                step.name,
                cmd.args
            );
            seen.push(step.name);
        }
    }
    for step in [
        "tests (f64)",
        "tests (f32)",
        "tests (window feature)",
        "feature runs (profiling, controllers)",
        "runtime without default features",
        crate::steps::FIRST_STEP,
    ] {
        assert!(seen.contains(&step), "{step} runs tests");
    }
}
