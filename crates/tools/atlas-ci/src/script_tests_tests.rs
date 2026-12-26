use crate::plan::{Action, Rule};
use crate::script_tests::{files, SCRIPT_TESTS_STEP, T0_FILES};
use crate::steps::STEPS;
use crate::test_support::Fixture;
use crate::tier::Tier;

#[test]
fn every_script_test_file_runs_in_a_tier() {
    // Audit F-013: only test_worktrees_prune.py ran; merge.py, the most consequential script, had
    // tests that nothing ran.
    let fixture = Fixture::new()
        .with("scripts/test_merge.py", "")
        .with("scripts/test_ab.py", "")
        .with("scripts/test_worktrees_prune.py", "")
        .with("scripts/merge.py", "")
        .with("scripts/sub/test_nested.py", "")
        .with("scripts/test_notes.txt", "");
    let t1 = files(fixture.root());
    assert_eq!(t1, ["scripts/test_ab.py", "scripts/test_merge.py"]);
    for t0 in T0_FILES {
        assert!(!t1.iter().any(|f| f == t0), "{t0} runs once, in T0");
    }
    let t0_step = STEPS
        .iter()
        .find(|s| s.name == "worktree script tests")
        .expect("the T0 step");
    assert_eq!(t0_step.tier, Tier::T0);
    let t1_step = STEPS
        .iter()
        .find(|s| s.name == SCRIPT_TESTS_STEP)
        .expect("the T1 step");
    assert_eq!(t1_step.tier, Tier::T1);
    assert!(matches!(t1_step.action, Action::Custom(_)));
    // T1 runs the tests of the changed scripts; a full selection or an atlas-ci change runs all
    assert!(matches!(t1_step.rule, Rule::Scripts));
}

#[test]
fn the_files_of_the_repository_are_found() {
    let found = files(crate::test_support::real_repo().root());
    assert!(
        found.iter().any(|f| f == "scripts/test_merge.py"),
        "{found:?}"
    );
    assert!(found.iter().all(|f| f.starts_with("scripts/test_")
        && std::path::Path::new(f)
            .extension()
            .is_some_and(|e| e == "py")));
}

#[test]
fn a_script_change_selects_only_its_python_tests() {
    let sources: std::collections::BTreeMap<String, String> = [
        (
            "scripts/merge.py",
            "spec('views', 'views.py')\nrun('scripts/res.py')\n",
        ),
        ("scripts/views.py", "import json\n"),
        ("scripts/res.py", ""),
        ("scripts/ab.py", ""),
        ("scripts/tab.py", ""),
        ("scripts/test_merge.py", "load('merge.py')\n"),
        ("scripts/test_views_index.py", "from views import index\n"),
        ("scripts/test_res.py", "load(\"res.py\")\n"),
        ("scripts/test_ab.py", "load('ab.py')\n"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let tests = |changed: &[&str]| {
        let changed: Vec<String> = changed.iter().map(|p| (*p).to_string()).collect();
        crate::script_tests::tests_for(&changed, &sources)
    };
    assert_eq!(tests(&["scripts/merge.py"]), ["scripts/test_merge.py"]);
    assert_eq!(
        tests(&["scripts/views.py"]),
        ["scripts/test_merge.py", "scripts/test_views_index.py"],
        "merge.py loads views.py, so its tests run too"
    );
    assert_eq!(
        tests(&["scripts/res.py"]),
        ["scripts/test_merge.py", "scripts/test_res.py"]
    );
    assert_eq!(
        tests(&["scripts/tab.py"]),
        Vec::<String>::new(),
        "tab.py is not ab.py"
    );
    assert_eq!(tests(&["scripts/test_ab.py"]), ["scripts/test_ab.py"]);
    assert_eq!(
        tests(&["docs/a.md", "crates/x/src/lib.rs"]),
        Vec::<String>::new()
    );
    // The step's rule runs it whenever T1 runs, on the changed scripts; a full selection runs all.
    let step = STEPS.iter().find(|s| s.name == SCRIPT_TESTS_STEP).unwrap();
    assert!(matches!(step.rule, Rule::Scripts));
}
