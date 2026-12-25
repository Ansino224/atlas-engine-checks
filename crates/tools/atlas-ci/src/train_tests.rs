use crate::layers::{Dep, Package};
use crate::select::Workspace;
use crate::test_support::{git, Fixture};
use crate::tier::Tier;
use crate::train::{
    blame_line, find_culprit, handoff_refusal, hosted_refusal, never_batch_reason, plan_groups,
    run_group, size_of, taken_hosted, taken_on, Candidate, Cause, FailedTest, Host, Probe, Verdict,
    CRITICAL_CRATES,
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

/// A host that merges in memory: the tree is red from the moment every branch of `bad` is
/// merged. The dry check sees the fault when `dry` is set, else only the T2 does.
struct Fake {
    bad: Vec<String>,
    dry: bool,
    /// The branches `main` holds: only `land` moves it.
    main: Vec<String>,
    merged: Vec<String>,
    calls: Vec<String>,
    probes: Vec<(String, Probe)>,
    red: Verdict,
    flaky_gates: usize,
    /// The crates each T2 was asked to test first.
    first: Vec<Vec<String>>,
}

impl Fake {
    fn new(bad: Option<&str>) -> Self {
        Self {
            bad: bad.map(str::to_string).into_iter().collect(),
            dry: false,
            main: Vec::new(),
            merged: Vec::new(),
            calls: Vec::new(),
            probes: Vec::new(),
            red: red_in("y-user", "uses_y::adds"),
            flaky_gates: 0,
            first: Vec::new(),
        }
    }

    /// A host whose dry check fails `step` once every branch of `bad` is merged.
    fn dry(bad: &[&str], step: &str) -> Self {
        Self {
            bad: bad.iter().map(|b| (*b).to_string()).collect(),
            dry: true,
            red: Verdict {
                passed: false,
                step: step.to_string(),
                note: format!("failed: {step}"),
                tests: Vec::new(),
            },
            ..Self::new(None)
        }
    }

    fn red_with(&self, merged: &[String]) -> bool {
        !self.bad.is_empty() && self.bad.iter().all(|bad| merged.contains(bad))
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

    fn dry_check(&mut self, branches: &[String]) -> Result<Verdict, String> {
        self.calls.push(format!("dry-check {}", branches.join(",")));
        Ok(if self.dry && self.red_with(&self.merged) {
            self.red.clone()
        } else {
            green()
        })
    }

    fn gate(&mut self, branches: &[String], first: &[String]) -> Result<Verdict, String> {
        self.calls.push(format!("gate {}", branches.join(",")));
        self.first.push(first.to_vec());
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
        self.main.extend(self.merged.iter().cloned());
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
            "dry-check agent/a,agent/b",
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

/// The calls of a run between two words, for the order of the checks.
fn at(host: &Fake, call: &str) -> Option<usize> {
    host.calls.iter().position(|c| c == call)
}

#[test]
fn a_red_dry_check_never_starts_the_t2() {
    let a = cand("agent/a", &["crates/framework/x/src/lib.rs"]);
    let mut host = Fake::dry(&["agent/a"], "clippy (f64)");
    let result = run_group(&mut host, &[&a]).unwrap();
    assert_eq!(
        host.calls,
        [
            "start",
            "merge agent/a",
            "regenerate",
            "dry-check agent/a",
            "stop"
        ]
    );
    assert_eq!((result.dry_checks, result.gates, result.probes), (1, 0, 0));
    assert!(result.landed.is_empty());
    assert!(
        result
            .lines
            .iter()
            .any(|l| l == "dry check failed: agent/a (step clippy (f64): failed: clippy (f64))"),
        "{:?}",
        result.lines
    );
}

#[test]
fn the_dry_check_names_the_branch_whose_merge_broke_it() {
    let a = cand("agent/a", &["crates/framework/x/src/lib.rs"]);
    let b = cand("agent/b", &["crates/framework/y/src/lib.rs"]);
    let c = cand("agent/c", &["crates/runtime/y-user/src/lib.rs"]);
    let mut host = Fake::dry(&["agent/b"], "clippy (window feature)");
    let result = run_group(&mut host, &[&a, &b, &c]).unwrap();
    let blame = result.blame.clone().expect("a culprit");
    assert_eq!(
        blame_line(&blame),
        "culprit: agent/b, step clippy (window feature), test none, cause real"
    );
    // The probes ran the failed step of the dry check, never a T2.
    assert!(host
        .probes
        .iter()
        .all(|(_, p)| p.step == "clippy (window feature)" && p.tier == Tier::T2));
    // The rest is checked again before the one T2, and lands.
    assert_eq!(result.landed, ["agent/a", "agent/c"]);
    assert_eq!((result.dry_checks, result.gates), (2, 1));
    assert!(at(&host, "gate agent/a,agent/b,agent/c").is_none());
    assert!(at(&host, "dry-check agent/a,agent/c") < at(&host, "gate agent/a,agent/c"));
}

/// Each of two branches is green alone; together they do not compile (both add a field to one
/// struct and build it whole). The later merge is the first red one.
#[test]
fn two_branches_adding_one_field_fail_the_dry_check() {
    let a = cand("agent/a", &["crates/framework/y/src/lib.rs"]);
    let b = cand("agent/b", &["crates/framework/x/src/lib.rs"]);
    let c = cand("agent/c", &["crates/runtime/y-user/src/lib.rs"]);
    let mut host = Fake::dry(&["agent/a", "agent/c"], "clippy (f64)");
    let result = run_group(&mut host, &[&a, &b, &c]).unwrap();
    assert_eq!(
        result.blame.and_then(|b| b.branch).as_deref(),
        Some("agent/c")
    );
    assert_eq!(result.landed, ["agent/a", "agent/b"]);
    assert_eq!(result.gates, 1, "the T2 of the rest only");
    // What compiles every target of every package is in the dry check.
    let step = crate::steps::STEPS
        .iter()
        .find(|s| s.name == "clippy (f64)")
        .unwrap();
    assert!(crate::steps::in_dry_check(step));
}

/// `views.py check` (the T0 step `docs index and progress`) fails on an id defined twice,
/// limitation ids included (`scripts/test_views_index.py`).
#[test]
fn two_branches_with_one_limitation_id_fail_the_dry_check() {
    const INDEX: &str = "docs index and progress";
    let a = cand("agent/a", &["docs/limitations/x.md"]);
    let b = cand("agent/b", &["docs/limitations/y.md"]);
    let mut host = Fake::dry(&["agent/a", "agent/b"], INDEX);
    let result = run_group(&mut host, &[&a, &b]).unwrap();
    assert_eq!(
        result.blame.and_then(|b| b.branch).as_deref(),
        Some("agent/b")
    );
    assert_eq!(host.probes[0].1.tier, Tier::T0);
    let step = crate::steps::STEPS
        .iter()
        .find(|s| s.name == INDEX)
        .unwrap();
    assert!(crate::steps::in_dry_check(step));
    // A merge commit of the bisection holds the index of `main`: the probe of a step that reads
    // the generated files writes them first, or every merge would be red.
    assert!(crate::train_host::reads_generated(INDEX));
    assert!(crate::train_host::reads_generated("error registry"));
    assert!(!crate::train_host::reads_generated("clippy (f64)"));
}

#[test]
fn the_dry_check_leaves_main_untouched() {
    let a = cand("agent/a", &["crates/framework/x/src/lib.rs"]);
    let b = cand("agent/b", &["crates/framework/y/src/lib.rs"]);
    let mut host = Fake::dry(&["agent/b"], "clippy (f64)");
    run_group(&mut host, &[&b]).unwrap();
    assert!(host.main.is_empty(), "{:?}", host.main);
    run_group(&mut host, &[&a, &b]).unwrap();
    assert_eq!(host.main, ["agent/a"], "only what a green T2 tested");
    // The real host: main stays where it was whatever the train commits, and is checked out again.
    let dir = Fixture::git_copy("train-main", &[("a.txt", "1\n")], None);
    let root = dir.root();
    let main = git(root, &["rev-parse", "main"]);
    let mut real = crate::train_host::RealHost::for_tests(root);
    real.start().unwrap();
    dir.write("a.txt", b"2\n");
    git(root, &["commit", "-q", "-am", "a merge of the train"]);
    assert_ne!(git(root, &["rev-parse", "HEAD"]), main);
    real.stop().unwrap();
    assert_eq!(git(root, &["rev-parse", "main"]), main);
    assert_eq!(git(root, &["rev-parse", "HEAD"]), main);
}

/// A probe writes the generated files of an old merge again and then puts them back. The main
/// checkout is shared, so a file that was there before the probe stays as it was.
#[test]
fn a_probe_puts_back_only_what_it_wrote() {
    let dir = Fixture::git_copy("train-back", &[("a.txt", "1\n"), ("b.txt", "1\n")], None);
    let host = crate::train_host::RealHost::for_tests(dir.root());
    dir.write("b.txt", b"somebody's edit\n");
    dir.write("note.txt", b"somebody's file\n");
    let before = host.edited().unwrap();
    dir.write("a.txt", b"2\n");
    dir.write("docs/page.md", b"generated\n");
    host.put_back(&before).unwrap();
    assert_eq!(host.edited().unwrap(), before);
    let read = |name: &str| std::fs::read_to_string(dir.root().join(name)).unwrap();
    assert_eq!(read("a.txt").trim(), "1");
    assert_eq!(read("b.txt").trim(), "somebody's edit");
    assert_eq!(read("note.txt").trim(), "somebody's file");
    assert!(!dir.root().join("docs/page.md").exists());
}

/// L-ci-61: every branch with a line in `Cargo.lock` ran alone, 5 trains for 6 branches on
/// 2026-12-19. A root change that the selection places on packages shares a train: the dry check
/// builds the merged lock with `--locked` before the T2, and the suspects are those packages.
#[test]
fn a_root_change_placed_on_packages_shares_a_train() {
    let changed: Vec<String> = ["Cargo.toml", "Cargo.lock", "crates/framework/y/src/lib.rs"]
        .iter()
        .map(|p| (*p).to_string())
        .collect();
    let placed = Ok([("y".to_string(), "its closure differs".to_string())]
        .into_iter()
        .collect());
    let with = |root: Option<&crate::select::RootNarrow>, changed: &[String]| {
        Candidate::with_root("agent/b", changed.to_vec(), &ws(), &[], root)
    };
    let shares = with(Some(&placed), &changed);
    assert_eq!(shares.never_batch, None);
    assert!(shares.suspect_for(Some("y-user")) && !shares.suspect_for(Some("x")));
    let a = cand("agent/a", &["crates/framework/x/src/lib.rs"]);
    assert_eq!(plan_groups(&[&a, &shares]).len(), 1);
    // A profile, a lint table or an unread lock reaches every build: alone, as before.
    let unplaced = Err("[profile.dev] changed".to_string());
    for root in [Some(&unplaced), None] {
        let why = with(root, &changed).never_batch.unwrap_or_default();
        assert!(why.contains("Cargo.toml"), "{why}");
    }
    // The other never-batch files keep their rule beside a placed lock.
    let mut toolchain = changed.clone();
    toolchain.push(".cargo/config.toml".to_string());
    assert!(with(Some(&placed), &toolchain).never_batch.is_some());
    let mut base = changed;
    base.push("crates/core/atlas-core/src/lib.rs".to_string());
    assert!(with(Some(&placed), &base).never_batch.is_some());
}

/// 2026-12-19: one branch added a run resource, another the list every resource must be in, and
/// the T2 said so after 28 minutes. The tests of a crate two branches changed run first.
#[test]
fn the_crates_two_branches_changed_are_tested_first() {
    let in_x = "crates/framework/x/src/lib.rs";
    let in_y = "crates/framework/y/src/lib.rs";
    let (a, b, c) = (
        cand("agent/a", &[in_x, in_y]),
        cand("agent/b", &[in_x]),
        cand("agent/c", &[in_y]),
    );
    let mut host = Fake::new(Some("agent/c"));
    let result = run_group(&mut host, &[&a, &b, &c]).unwrap();
    assert_eq!(result.landed, ["agent/a", "agent/b"]);
    assert_eq!(
        host.first,
        [
            vec!["x".to_string(), "y".to_string()],
            vec!["x".to_string()]
        ],
        "worked out again for the train without the culprit"
    );
    // y-user only depends on y: reaching a crate is not changing it.
    let user = cand("agent/u", &["crates/runtime/y-user/src/lib.rs"]);
    let mut host = Fake::new(None);
    run_group(&mut host, &[&b, &c, &user]).unwrap();
    assert_eq!(host.first, [Vec::<String>::new()]);
}

fn paths(changed: &[&str]) -> Vec<String> {
    changed.iter().map(|p| (*p).to_string()).collect()
}

/// WF-18: only an S package may leave its T1 to the train.
#[test]
fn the_train_refuses_a_handoff_of_an_m_package() {
    let rows = r#"
[[package]]
id = "SM-1"
size = "S"
[[package]]
id = "MD-2"
title = "size S in a title is no size"
size = "M"
[[package]]
id = "NO-3"
[[essential]]
size = "S"
"#;
    let notes = |ids: &[&str]| -> String {
        ids.iter().fold(String::new(), |text, id| {
            text + "[[package]]\nid = \"" + id + "\"\nstate = \"done\"\n"
        })
    };
    // The notes name the packages of a branch; without them the branch's name does.
    assert_eq!(
        size_of("agent/x", Some(&notes(&["SM-1"])), rows).as_deref(),
        Some("S")
    );
    assert_eq!(size_of("agent/md-2", None, rows).as_deref(), Some("M"));
    assert_eq!(
        size_of("agent/sm-1", Some(&notes(&["SM-1", "MD-2"])), rows).as_deref(),
        Some("M"),
        "every package of the branch must be small"
    );
    for unknown in [
        size_of("agent/x", None, rows),
        size_of("agent/no-3", None, rows),
        size_of("agent/sm-1", Some(&notes(&["SM-1", "ZZ-9"])), rows),
    ] {
        assert_eq!(unknown, None, "a size nobody wrote is not small");
    }
    let own = paths(&["crates/framework/x/src/lib.rs"]);
    assert_eq!(handoff_refusal(&own, Some("S"), &ws()), None);
    for size in [Some("M"), Some("S or M each"), None] {
        let why = handoff_refusal(&own, size, &ws()).unwrap();
        assert!(why.contains("size"), "{why}");
    }
    // Refused, it needs a T1; with one, the handoff does not matter.
    let why = taken_on(None, Some("abc1234"), Some("size M")).unwrap_err();
    assert!(why.contains("T1") && why.contains("size M"), "{why}");
    assert_eq!(
        taken_on(None, Some("abc1234"), None).unwrap(),
        "handoff passed at abc1234"
    );
    assert_eq!(
        taken_on(Some("def5678"), None, Some("size M")).unwrap(),
        "T1 passed at def5678"
    );
    assert!(taken_on(None, None, None).is_err());
}

#[test]
fn the_train_refuses_a_handoff_that_touches_a_critical_crate() {
    let ws = Workspace::from_packages(&[
        pkg("atlas-core", "crates/core/atlas-core", &[]),
        pkg("atlas-vm", "crates/script/atlas-vm", &[]),
        pkg("x", "crates/framework/x", &[]),
        pkg("atlas-ci", "crates/tools/atlas-ci", &[]),
    ]);
    for (path, word) in [
        ("crates/script/atlas-vm/src/lib.rs", "atlas-vm"),
        ("crates/core/atlas-core/src/lib.rs", "atlas-core"),
        ("crates/tools/atlas-ci/src/run.rs", "atlas-ci"),
        ("Cargo.lock", "Cargo.lock"),
        ("Cargo.toml", "Cargo.toml"),
        (".cargo/config.toml", ".cargo"),
    ] {
        let why = handoff_refusal(&paths(&["docs/a.md", path]), Some("S"), &ws).unwrap_or_default();
        assert!(why.contains(word), "{path}: '{why}'");
    }
    // The list of the worker brief, section 5.
    let brief = crate::test_support::real_repo().path("docs/plans/worker-brief.md");
    let brief = std::fs::read_to_string(brief).unwrap();
    let line = brief
        .lines()
        .find(|l| l.contains("**Critical-logic crates**"))
        .unwrap();
    for name in CRITICAL_CRATES {
        assert!(line.contains(&format!("`{name}`")), "{name} in the brief");
    }
}

#[test]
fn a_handoff_of_another_commit_is_refused() {
    use crate::train_host::evidence;
    let row = |tier: &str, commit: &str, more: &str| {
        format!(
            r#"{{"tier": "{tier}", "passed": true, "commit": "{commit}", "dirty": false, "tree": ""{more}}}"#
        )
    };
    let head = "0123456789abcdef0123456789abcdef01234567";
    let good = row("handoff", "01234567", "");
    assert_eq!(
        evidence(&good, "handoff", head, "t").as_deref(),
        Some("01234567")
    );
    assert_eq!(evidence(&good, "t1", head, "t"), None, "no T1");
    let t1 = row("t1", "01234567", "");
    assert_eq!(evidence(&t1, "handoff", head, "t"), None);
    for other in [
        row("handoff", "fedcba98", ""),
        row("handoff", "01234567", r#", "partial": true"#),
        good.replace(r#""passed": true"#, r#""passed": false"#),
        good.replace(r#""dirty": false"#, r#""dirty": true"#),
    ] {
        assert_eq!(evidence(&other, "handoff", head, "t"), None, "{other}");
    }
}

/// A handoff only changes what a branch is taken on: its merge is checked, bisected and dropped
/// like any other.
#[test]
fn a_handoff_branch_is_blamed_like_any_other() {
    let a = cand("agent/a", &["crates/framework/x/src/lib.rs"]);
    let small = cand("agent/sm-1", &["crates/framework/y/src/lib.rs"]);
    assert_eq!(handoff_refusal(&small.changed, Some("S"), &ws()), None);
    let mut host = Fake::new(Some("agent/sm-1"));
    let result = run_group(&mut host, &[&a, &small]).unwrap();
    assert_eq!(
        result.blame.and_then(|b| b.branch).as_deref(),
        Some("agent/sm-1"),
        "what the handoff did not run (the tests of y-user) the T2 did"
    );
    assert_eq!(result.landed, ["agent/a"]);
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
