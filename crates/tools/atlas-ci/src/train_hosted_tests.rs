//! The hosted side of the merge train: what a hosted check of a branch is worth (WF-30), and a batch
//! checked on GitHub's machines before its one T2 (WF-31).

use crate::select::Workspace;
use crate::test_support::Fixture;
use crate::train::{
    batch_limit, blame_line, hosted_refusal, plan_groups, run_group, taken_hosted, Cause,
    FailedTest, Host,
};
use crate::train_host::{parse_args, RealHost};
use crate::train_tests::{cand, paths, pkg, Fake};

const IN_X: &str = "crates/framework/x/src/lib.rs";
const IN_Y: &str = "crates/framework/y/src/lib.rs";
const IN_USER: &str = "crates/runtime/y-user/src/lib.rs";

/// A host with `--hosted` whose machines fail each test (its package and name) once the branch
/// before it is merged.
fn hosted(faults: &[(&str, &str, &str)]) -> Fake {
    let fault = |(branch, package, test): &(&str, &str, &str)| {
        let test = FailedTest {
            package: (*package).to_string(),
            test: (*test).to_string(),
            unstable: false,
        };
        ((*branch).to_string(), test)
    };
    let mut host = Fake::new(None);
    host.hosted = Some(faults.iter().map(fault).collect());
    host
}

#[test]
fn a_red_hosted_batch_starts_no_t2() {
    let (a, b) = (cand("agent/a", &[IN_X]), cand("agent/b", &[IN_X]));
    // No branch reaches the package that failed: the fault is of `main` or of the machine.
    let mut host = hosted(&[("agent/a", "other", "t")]);
    let result = run_group(&mut host, &[&a, &b]).unwrap();
    assert_eq!(host.count("gate"), 0, "{:?}", host.calls);
    assert_eq!(host.calls.last().map(String::as_str), Some("stop"));
    assert!(result.landed.is_empty() && host.count("land") == 0);
    let blame = result.blame.expect("a line even without a culprit");
    assert_eq!((blame.branch, blame.cause), (None, Cause::Unstable));
    assert_eq!(blame.test, "other::t");
    // The one branch of a train is dropped with it: nothing is left to test.
    let mut host = hosted(&[("agent/a", "x", "t")]);
    let result = run_group(&mut host, &[&a]).unwrap();
    assert_eq!((host.count("gate"), host.count("land")), (0, 0));
    assert_eq!(host.count("stop"), 1);
    assert_eq!(result.dropped, ["agent/a"]);
}

#[test]
fn a_hosted_batch_takes_twenty_branches() {
    let named: Vec<_> = (0..21)
        .map(|i| cand(&format!("agent/{i}"), &[IN_X]))
        .collect();
    let all: Vec<_> = named.iter().collect();
    let groups = plan_groups(&all, batch_limit(true));
    assert_eq!(groups.iter().map(Vec::len).collect::<Vec<_>>(), [20, 1]);
    let mut host = hosted(&[]);
    let result = run_group(&mut host, &groups[0]).unwrap();
    assert_eq!(result.landed.len(), 20);
    assert_eq!((result.hosted, result.gates), (1, 1));
    let order = |word: &str| host.calls.iter().position(|c| c.starts_with(word));
    assert!(order("dry-check") < order("hosted") && order("hosted") < order("gate"));
}

#[test]
fn a_local_train_still_takes_four() {
    let named: Vec<_> = (0..6)
        .map(|i| cand(&format!("agent/{i}"), &[IN_X]))
        .collect();
    let all: Vec<_> = named.iter().collect();
    let args = |words: &[&str]| parse_args(&paths(words)).unwrap();
    assert!(args(&["--hosted", "agent/a"]).hosted);
    let limit = batch_limit(args(&["agent/a"]).hosted);
    let groups = plan_groups(&all, limit);
    assert_eq!(groups.iter().map(Vec::len).collect::<Vec<_>>(), [4, 2]);
    // Without the option nothing leaves this machine.
    let mut host = Fake::new(None);
    let result = run_group(&mut host, &groups[0]).unwrap();
    assert_eq!((result.hosted, host.count("hosted")), (0, 0));
}

#[test]
fn the_branch_a_hosted_test_names_is_dropped_and_the_rest_checked_again() {
    let (a, b, c) = (
        cand("agent/a", &[IN_X]),
        cand("agent/b", &[IN_Y]),
        cand("agent/c", &[IN_USER]),
    );
    let mut host = hosted(&[("agent/a", "x", "one"), ("agent/a", "x", "two")]);
    let result = run_group(&mut host, &[&a, &b, &c]).unwrap();
    assert_eq!(result.landed, ["agent/b", "agent/c"]);
    assert_eq!(result.dropped, ["agent/a"]);
    assert_eq!((result.hosted, result.gates, result.probes), (2, 1, 0));
    let checks = host.calls.iter().filter(|c| c.starts_with("hosted"));
    assert_eq!(
        checks.collect::<Vec<_>>(),
        ["hosted agent/a,agent/b,agent/c", "hosted agent/b,agent/c"]
    );
    let line = "culprit: agent/a, step tests (f64), test x::one, cause real";
    assert_eq!(blame_line(&result.blame.unwrap()), line);
    assert!(result.lines.iter().any(|l| l == line), "{:?}", result.lines);
    // Two tests of two packages name two branches: one run shows both.
    let mut host = hosted(&[("agent/a", "x", "one"), ("agent/b", "y", "two")]);
    let result = run_group(&mut host, &[&a, &b, &c]).unwrap();
    assert_eq!(result.dropped, ["agent/a", "agent/b"]);
    assert_eq!(result.landed, ["agent/c"]);
    assert_eq!((result.hosted, result.gates), (2, 1));
}

#[test]
fn a_base_crate_still_travels_alone() {
    let a = cand("agent/a", &[IN_X]);
    let core = cand("agent/core", &["crates/core/atlas-core/src/lib.rs"]);
    let b = cand("agent/b", &[IN_Y]);
    let groups = plan_groups(&[&a, &core, &b], batch_limit(true));
    let names: Vec<Vec<&str>> = groups
        .iter()
        .map(|g| g.iter().map(|c| c.branch.as_str()).collect())
        .collect();
    assert_eq!(names, [vec!["agent/a", "agent/b"], vec!["agent/core"]]);
}

/// y-user is reached by the branch that changes it and by the one that changes y: the failed step
/// runs here on the merges, as for a red T2.
#[test]
fn a_hosted_test_two_branches_reach_is_bisected_here() {
    let (a, b, c) = (
        cand("agent/a", &[IN_X]),
        cand("agent/b", &[IN_Y]),
        cand("agent/c", &[IN_USER]),
    );
    let mut host = Fake::new(Some("agent/b"));
    host.hosted = hosted(&[("agent/b", "y-user", "adds")]).hosted;
    let result = run_group(&mut host, &[&a, &b, &c]).unwrap();
    assert_eq!(result.dropped, ["agent/b"]);
    assert_eq!(result.landed, ["agent/a", "agent/c"]);
    assert!(result.probes > 0 && result.gates == 1);
    // Green here on the same tree: it fails only there, and nobody is blamed for it.
    let mut host = hosted(&[("agent/b", "y-user", "adds")]);
    let result = run_group(&mut host, &[&a, &b, &c]).unwrap();
    let blame = result.blame.unwrap();
    assert_eq!((blame.branch, blame.cause), (None, Cause::Unstable));
    assert_eq!((result.probes, result.gates), (1, 0));
}

#[test]
fn what_is_left_after_a_red_check_here_is_checked_hosted_too() {
    let (a, b) = (cand("agent/a", &[IN_X]), cand("agent/b", &[IN_Y]));
    let mut host = Fake::dry(&["agent/b"], "clippy (f64)");
    host.hosted = Some(Vec::new());
    let result = run_group(&mut host, &[&a, &b]).unwrap();
    assert_eq!(result.landed, ["agent/a"]);
    assert_eq!((host.count("hosted"), host.count("gate")), (1, 1));
    // Pages alone reach no package: there is nothing to run there.
    let page = cand("agent/p", &["docs/a.md"]);
    let mut host = hosted(&[]);
    let result = run_group(&mut host, &[&page]).unwrap();
    assert_eq!((result.hosted, result.gates), (0, 1));
}

/// The real host starts `scripts/hosted.py` and reads the report it leaves, never an older one.
#[test]
fn the_report_of_a_hosted_run_is_the_verdict() {
    let script = r#"
import os, sys
assert sys.argv[1:] == ["HEAD", "--name", "train"], sys.argv
if not os.path.exists("refused.txt"):
    os.makedirs("target/hosted/train", exist_ok=True)
    with open("target/hosted/train/report.json", "w") as f:
        f.write('{"passed": false, "steps": [{"name": "tests (f64)", "status": "failed", "note": "n", "failed_tests": ["x::t"]}]}')
sys.exit(1)
"#;
    let dir = Fixture::git_copy("train-hosted", &[("scripts/hosted.py", script)], None);
    let mut host = RealHost::for_tests(dir.root());
    let names = ["agent/a".to_string()];
    assert_eq!(host.hosted(&names).unwrap(), None, "not asked for");
    host.hosted = true;
    let read = host.hosted(&names).unwrap().unwrap();
    assert!(!read.passed);
    assert_eq!(read.tests[0].full_name(), "x::t");
    dir.write("refused.txt", b"");
    let none = host.hosted(&names).unwrap().unwrap();
    assert_eq!((none.passed, none.cause()), (false, Cause::Tooling));
}

#[test]
fn a_hosted_check_without_a_green_t0_is_refused() {
    let none = || Err("no green T1 or handoff of its head".to_string());
    let take = |t0, refusal| taken_hosted(none(), Some("abc1234"), t0, refusal);
    let why = take(None, None).unwrap_err();
    assert!(why.contains("T0") && why.contains("abc1234"), "{why}");
    assert!(take(Some("abc1234"), None)
        .unwrap()
        .contains("hosted check passed"));
    let why = take(Some("abc1234"), Some("size M")).unwrap_err();
    assert!(why.contains("size M"), "{why}");
    // Without a hosted check, or with a T1 of its own, nothing changes.
    assert_eq!(taken_hosted(none(), None, Some("abc1234"), None), none());
    let own = Ok("T1 passed at abc1234".to_string());
    assert_eq!(taken_hosted(own.clone(), Some("abc1234"), None, None), own);
    // The tests of the CI tool do not run there.
    let ws = Workspace::from_packages(&[
        pkg("x", "crates/framework/x", &[]),
        pkg("atlas-ci", "crates/tools/atlas-ci", &[]),
    ]);
    assert_eq!(
        hosted_refusal(&paths(&["crates/framework/x/src/lib.rs"]), &ws),
        None
    );
    let own = paths(&["crates/tools/atlas-ci/src/run.rs"]);
    assert!(hosted_refusal(&own, &ws).unwrap().contains("atlas-ci"));
}

/// The rows `scripts/hosted.py` writes are read by the rules of the history.
#[test]
fn a_hosted_green_of_another_commit_is_refused() {
    use crate::train_host::evidence;
    let head = "0123456789abcdef0123456789abcdef01234567";
    let row = |commit: &str| {
        format!(
            r#"{{"tier": "t1", "commit": "{commit}", "tree": "aa", "passed": true, "run": "7"}}"#
        )
    };
    assert_eq!(
        evidence(&row(head), "t1", head, "bb").as_deref(),
        Some(head)
    );
    assert_eq!(evidence(&row(head), "handoff", head, "bb"), None);
    let other = row(&head.replace('0', "9"));
    assert_eq!(evidence(&other, "t1", head, "bb"), None);
}
