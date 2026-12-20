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
    // a change under scripts/ selects everything, and atlas-ci runs the hooks' checks
    assert_eq!(t1_step.rule, Rule::Affected(&["atlas-ci"]));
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
