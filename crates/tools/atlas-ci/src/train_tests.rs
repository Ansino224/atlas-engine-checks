use crate::layers::{Dep, Package};
use crate::select::Workspace;
use crate::tier::Tier;
use crate::train::{
    blame_line, find_culprit, never_batch_reason, plan_groups, run_group, Candidate, Cause,
    FailedTest, Host, Probe, Verdict,
};

fn pkg(name: &str, dir: &str, deps: &[&str]) -> Package {
    Package {
        name: name.to_string(),
        manifest: format!("{dir}/Cargo.toml"),
        deps: deps
            .iter()
            .map(|n| Dep {
                name: (*n).to_string(),
                kind: None,
            })
            .collect(),
        ..Package::default()
    }
}

/// x and y are leaves of their own; y-user depends on y; atlas-core is a base crate.
fn ws() -> Workspace {
    Workspace::from_packages(&[
        pkg("atlas-core", "crates/core/atlas-core", &[]),
        pkg("x", "crates/framework/x", &["atlas-core"]),
        pkg("y", "crates/framework/y", &["atlas-core"]),
        pkg("y-user", "crates/runtime/y-user", &["y"]),
        pkg("atlas-ci", "crates/tools/atlas-ci", &[]),
    ])
}

fn cand(branch: &str, changed: &[&str]) -> Candidate {
    let changed: Vec<String> = changed.iter().map(|p| (*p).to_string()).collect();
    Candidate::new(branch, changed, &ws(), &[])
}

fn green() -> Verdict {
    Verdict {
        passed: true,
        ..Verdict::default()
    }
}

fn red_in(package: &str, test: &str) -> Verdict {
    Verdict {
        passed: false,
        step: "tests (f64)".to_string(),
        note: "cargo test failed (1 real, 0 unstable on a rerun)".to_string(),
        tests: vec![FailedTest {
            package: package.to_string(),
            test: test.to_string(),
            unstable: false,
        }],
    }
}

/// A host that merges in memory: the tree is red from the moment `bad` is merged.
struct Fake {
    bad: Option<String>,
    merged: Vec<String>,
    calls: Vec<String>,
    probes: Vec<(String, Probe)>,
    red: Verdict,
    flaky_gates: usize,
}

impl Fake {
    fn new(bad: Option<&str>) -> Self {
        Self {
            bad: bad.map(str::to_string),
            merged: Vec::new(),
            calls: Vec::new(),
            probes: Vec::new(),
            red: red_in("y-user", "uses_y::adds"),
            flaky_gates: 0,
        }
    }

    fn red_with(&self, merged: &[String]) -> bool {
        self.bad
            .as_ref()
            .is_some_and(|bad| merged.iter().any(|m| m == bad))
    }

    fn count(&self, word: &str) -> usize {
        self.calls.iter().filter(|c| c.starts_with(word)).count()
    }
}

impl Host for Fake {
    fn start(&mut self) -> Result<(), String> {
        self.merged.clear();
        self.calls.push("start".to_string());
        Ok(())
    }

    fn merge(&mut self, branch: &str) -> Result<String, String> {
        self.merged.push(branch.to_string());
        self.calls.push(format!("merge {branch}"));
        Ok(format!("m{}", self.merged.len()))
    }

    fn regenerate(&mut self) -> Result<(), String> {
        self.calls.push("regenerate".to_string());
        Ok(())
    }

    fn gate(&mut self, branches: &[String]) -> Result<Verdict, String> {
        self.calls.push(format!("gate {}", branches.join(",")));
        if self.flaky_gates > 0 {
            self.flaky_gates -= 1;
            return Ok(self.red.clone());
        }
        Ok(if self.red_with(&self.merged) {
            self.red.clone()
        } else {
            green()
        })
    }

    fn probe(&mut self, commit: &str, probe: &Probe) -> Result<Verdict, String> {
        self.calls.push(format!("probe {commit}"));
        self.probes.push((commit.to_string(), probe.clone()));
        let upto: usize = commit.trim_start_matches('m').parse().unwrap();
        Ok(if self.red_with(&self.merged[..upto]) {
            self.red.clone()
        } else {
            green()
        })
    }

    fn land(&mut self) -> Result<(), String> {
        self.calls.push("land".to_string());
        Ok(())
    }

    fn stop(&mut self) -> Result<(), String> {
        self.calls.push("stop".to_string());
        Ok(())
    }
}

#[test]
fn a_train_of_two_green_branches_merges_both_with_one_t2() {
    let a = cand("agent/a", &["crates/framework/x/src/lib.rs"]);
    let b = cand("agent/b", &["docs/modules/y.md"]);
    let mut host = Fake::new(None);
    let result = run_group(&mut host, &[&a, &b]).unwrap();
    assert_eq!(
        host.calls,
        [
            "start",
            "merge agent/a",
            "merge agent/b",
            "regenerate",
            "gate agent/a,agent/b",
            "land"
        ]
    );
    assert_eq!(result.landed, ["agent/a", "agent/b"]);
    assert!(result.blame.is_none());
    assert_eq!((result.gates, result.probes), (1, 0));
}

#[test]
fn a_red_train_names_the_branch_whose_crate_owns_the_failing_test() {
    let a = cand("agent/a", &["crates/framework/x/src/lib.rs"]);
    let b = cand("agent/b", &["crates/framework/y/src/lib.rs"]);
    let c = cand("agent/c", &["docs/modules/x.md"]);
    let mut host = Fake::new(Some("agent/b"));
    let result = run_group(&mut host, &[&a, &b, &c]).unwrap();
    let blame = result.blame.clone().expect("a culprit");
    assert_eq!(blame.branch.as_deref(), Some("agent/b"));
    assert_eq!(blame.step, "tests (f64)");
    assert_eq!(blame.test, "y-user::uses_y::adds");
    assert_eq!(blame.cause, Cause::Real);
    assert_eq!(
        blame_line(&blame),
        "culprit: agent/b, step tests (f64), test y-user::uses_y::adds, cause real"
    );
    assert!(result.lines.iter().any(|l| l == &blame_line(&blame)));
    // y-user depends on y only: b is the one suspect, and two probes confirm it (m1 green, m2 red).
    assert_eq!(result.suspects, ["agent/b"]);
    assert_eq!(result.probes, 2);
    // The rest goes on: a and c merged again without b, one more T2, landed.
    assert_eq!(result.landed, ["agent/a", "agent/c"]);
    assert_eq!(result.gates, 2);
    assert_eq!(host.count("land"), 1);
    assert_eq!(host.calls.last().map(String::as_str), Some("land"));
}

#[test]
fn a_probe_reruns_only_the_failed_step() {
    let a = cand("agent/a", &["crates/framework/y/src/lib.rs"]);
    let b = cand("agent/b", &["crates/framework/x/src/lib.rs"]);
    let c = cand("agent/c", &["crates/runtime/y-user/src/lib.rs"]);
    let mut host = Fake::new(Some("agent/c"));
    run_group(&mut host, &[&a, &b, &c]).unwrap();
    assert!(!host.probes.is_empty());
    for (commit, probe) in &host.probes {
        assert_eq!(probe.step, "tests (f64)", "{commit}");
        assert_eq!(
            probe.tier,
            Tier::T1,
            "the step's own tier, so its selection applies"
        );
        assert_eq!(probe.base, "main", "{commit}");
        assert!(
            commit.starts_with('m'),
            "a first-parent merge commit: {commit}"
        );
    }
    // The bisection itself: the first red merge, with the suspects tried first.
    assert_eq!(find_culprit(4, &[3], &mut |k| Ok(k < 3)).unwrap(), (3, 2));
    let mut asked = Vec::new();
    let found = find_culprit(4, &[], &mut |k| {
        asked.push(k);
        Ok(k < 2)
    });
    assert_eq!(found.unwrap().0, 2);
    assert!(
        asked.len() <= 2,
        "binary search over four merges: {asked:?}"
    );
    assert_eq!(find_culprit(1, &[], &mut |_| Ok(true)).unwrap(), (1, 0));
}

#[test]
fn a_never_batch_branch_runs_alone() {
    let ws = ws();
    for (path, word) in [
        ("Cargo.toml", "Cargo.toml"),
        ("Cargo.lock", "Cargo.lock"),
        (".cargo/config.toml", ".cargo"),
        ("crates/tools/atlas-ci/src/run.rs", "atlas-ci"),
        ("crates/core/atlas-core/src/lib.rs", "atlas-core"),
    ] {
        let why = never_batch_reason(&[path.to_string()], &ws).unwrap_or_default();
        assert!(why.contains(word), "{path}: '{why}'");
    }
    assert_eq!(
        never_batch_reason(&["crates/framework/x/src/lib.rs".to_string()], &ws),
        None
    );
    let ca = cand("agent/a", &["crates/framework/x/src/lib.rs"]);
    let cb = cand("agent/b", &["Cargo.lock", "crates/framework/y/src/lib.rs"]);
    let cc = cand("agent/c", &["crates/framework/y/src/lib.rs"]);
    let cd = cand("agent/d", &["docs/a.md"]);
    let ce = cand("agent/e", &["docs/b.md"]);
    let cf = cand("agent/f", &["docs/c.md"]);
    let groups = plan_groups(&[&ca, &cb, &cc, &cd, &ce, &cf]);
    let names: Vec<Vec<&str>> = groups
        .iter()
        .map(|g| g.iter().map(|c| c.branch.as_str()).collect())
        .collect();
    assert_eq!(
        names,
        [
            vec!["agent/a", "agent/c", "agent/d", "agent/e"],
            vec!["agent/f"],
            vec!["agent/b"]
        ],
        "at most four in a train; a never-batch branch alone"
    );
    // A train of one never probes: a red T2 names its branch at once.
    let mut host = Fake::new(Some("agent/b"));
    let result = run_group(&mut host, &[&cb]).unwrap();
    assert_eq!(
        result.blame.and_then(|b| b.branch).as_deref(),
        Some("agent/b")
    );
    assert_eq!((result.gates, result.probes), (1, 0));
    assert_eq!(host.count("land"), 0);
}

#[test]
fn an_unstable_red_reruns_the_step_and_blames_nobody() {
    let a = cand("agent/a", &["crates/framework/x/src/lib.rs"]);
    let b = cand("agent/b", &["crates/framework/y/src/lib.rs"]);
    let mut host = Fake::new(None);
    host.red.tests[0].unstable = true;
    host.flaky_gates = 1;
    let result = run_group(&mut host, &[&a, &b]).unwrap();
    let blame = result.blame.expect("a blame line even without a culprit");
    assert_eq!(blame.branch, None);
    assert_eq!(blame.cause, Cause::Unstable);
    assert!(result.landed.is_empty(), "red stays red: nothing lands");
    assert_eq!(result.probes, 1, "one rerun of the step at the head");
    assert_eq!(host.probes[0].0, "m2");
    assert_eq!(host.count("land"), 0);
}

#[test]
fn the_cause_class_comes_from_the_report() {
    let tooling = Verdict {
        passed: false,
        step: "environment".to_string(),
        ..Verdict::default()
    };
    assert_eq!(tooling.cause(), Cause::Tooling);
    let no_step = Verdict {
        passed: false,
        ..Verdict::default()
    };
    assert_eq!(
        no_step.cause(),
        Cause::Tooling,
        "a red run without a failed step"
    );
    let budget = Verdict {
        passed: false,
        step: "tests (f64)".to_string(),
        note: "the step ran over its time budget".to_string(),
        ..Verdict::default()
    };
    assert_eq!(budget.cause(), Cause::Budget);
    assert_eq!(red_in("y", "t").cause(), Cause::Real);
    let clippy = Verdict {
        passed: false,
        step: "clippy (f64)".to_string(),
        note: "cargo clippy failed".to_string(),
        tests: Vec::new(),
    };
    assert_eq!(clippy.cause(), Cause::Real);
    let report = r#"{"passed": false, "steps": [
        {"name": "format", "status": "passed"},
        {"name": "tests (f64)", "status": "failed", "note": "cargo test failed",
         "failed_tests": ["y-user::uses_y::adds", "y::b"],
         "retried": [{"test": "uses_y::adds", "class": "real"}, {"test": "b", "class": "unstable"}]}
    ]}"#;
    let read = Verdict::from_report(report).unwrap();
    assert!(!read.passed);
    assert_eq!(read.step, "tests (f64)");
    assert_eq!(read.tests.len(), 2);
    assert_eq!(read.tests[0].package, "y-user");
    assert!(!read.tests[0].unstable);
    assert!(read.tests[1].unstable);
    assert_eq!(
        read.cause(),
        Cause::Real,
        "one real failure beside an unstable one is real"
    );
    let lock = Verdict {
        passed: false,
        step: "tests (f64)".to_string(),
        note: "timed out after 60 min waiting for the Atlas build lock: held by ...".to_string(),
        ..Verdict::default()
    };
    assert_eq!(
        lock.cause(),
        Cause::Tooling,
        "a lock timeout is tooling, not budget"
    );
}
