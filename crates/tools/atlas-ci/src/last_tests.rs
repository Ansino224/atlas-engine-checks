use atlas_core::fuzz::mutations;

use crate::last::{history_summary, parse_args, run, verdict, verdict_with_tree, Options};
use crate::run_report::{RunRecord, Status, StepRecord, Units};
use crate::step_load::StepLoad;
use crate::test_support::Fixture;

const HEAD: &str = "bbbbbbb1234567890abcdef1234567890abcdef0";

fn step(name: &str, status: Status) -> StepRecord {
    StepRecord {
        name: name.to_string(),
        status,
        seconds: 1.0,
        units: Units::default(),
        note: String::new(),
        load: None,
        retried: Vec::new(),
        failed_tests: Vec::new(),
    }
}

fn record(commit: &str, tier: &str, failed: &[&str], dirty: bool) -> RunRecord {
    let mut steps = vec![step("fmt", Status::Passed)];
    steps.extend(failed.iter().map(|name| step(name, Status::Failed)));
    RunRecord {
        tier: tier.to_string(),
        started_unix: 1,
        commit: commit.to_string(),
        lock_wait_secs: 0.0,
        wall_secs: 42.4,
        steps,
        passed: failed.is_empty(),
        selection: Vec::new(),
        selection_miss: false,
        dirty,
        tree: String::new(),
        shared_lock: false,
        slow_steps: Vec::new(),
        partial: false,
        branches: Vec::new(),
        compile_cache: None,
    }
}

fn text(commit: &str, tier: &str, failed: &[&str], dirty: bool) -> String {
    crate::pyjson::dump_pretty(&record(commit, tier, failed, dirty).to_json())
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the signature of the head callback"
)]
fn head() -> Result<String, String> {
    Ok(HEAD.to_string())
}

fn plain() -> Options {
    Options::default()
}

fn with_head() -> Options {
    Options {
        head: true,
        ..Options::default()
    }
}

#[test]
fn last_prints_the_verdict_of_a_passed_report() {
    let report = verdict(&text("aaaaaaa", "t2", &[], false), &plain(), &head);
    assert_eq!(report.lines(), ["aaaaaaa t2 PASSED 42s"]);
    assert_eq!(report.exit_code(), 0);
}

#[test]
fn last_prints_each_failed_step() {
    let report = verdict(
        &text("aaaaaaa", "t1", &["clippy", "tests"], false),
        &plain(),
        &head,
    );
    assert_eq!(
        report.lines(),
        ["aaaaaaa t1 FAILED 42s", "failed: clippy", "failed: tests"]
    );
    assert_eq!(report.exit_code(), 1);
}

#[test]
fn last_exits_two_without_a_report() {
    let fixture = Fixture::new();
    let missing = fixture.root().join("none.json");
    let args = vec![
        "--report".to_string(),
        missing.to_string_lossy().to_string(),
    ];
    let report = run(&fixture.repo(), &args).unwrap();
    assert_eq!(report.exit_code(), 2);
    assert!(
        report.lines()[0].starts_with("error: "),
        "{:?}",
        report.lines()
    );
}

#[test]
fn last_exits_two_on_a_damaged_report() {
    for damaged in [
        "",
        "not json",
        "[]",
        "{\"tier\": \"t2\"}",
        "{\"tier\": \"t2\", \"commit\": \"a\", \"passed\": \"yes\", \"wall_seconds\": 1.0}",
    ] {
        let report = verdict(damaged, &plain(), &head);
        assert_eq!(report.exit_code(), 2, "{damaged}");
        assert!(report.lines()[0].starts_with("error: "), "{damaged}");
    }
}

#[test]
fn last_head_exits_three_when_the_commit_differs() {
    let report = verdict(&text("aaaaaaa", "t2", &[], false), &with_head(), &head);
    assert_eq!(report.exit_code(), 3);
    assert_eq!(
        report.lines().last().unwrap(),
        "last run was for aaaaaaa, HEAD is bbbbbbb"
    );
}

#[test]
fn last_head_accepts_a_matching_commit() {
    let report = verdict(&text("bbbbbbb", "t2", &[], false), &with_head(), &head);
    assert_eq!(report.exit_code(), 0, "{:?}", report.lines());
    assert_eq!(report.lines(), ["bbbbbbb t2 PASSED 42s"]);
}

#[test]
fn last_head_never_matches_an_empty_commit_or_a_longer_one() {
    for commit in ["", "bbbbbbb1234567890abcdef1234567890abcdef0ff"] {
        let report = verdict(&text(commit, "t2", &[], false), &with_head(), &head);
        assert_eq!(report.exit_code(), 3, "{commit}");
    }
}

#[test]
fn last_head_reports_a_failed_run_for_head_as_one() {
    let report = verdict(
        &text("bbbbbbb", "t2", &["tests"], false),
        &with_head(),
        &head,
    );
    assert_eq!(report.exit_code(), 1);
}

#[test]
fn last_head_treats_a_dirty_report_as_stale() {
    let report = verdict(&text("bbbbbbb", "t2", &[], true), &with_head(), &head);
    assert_eq!(report.exit_code(), 3);
    assert!(report.lines().last().unwrap().contains("uncommitted"));
    // without --head a dirty report is still just a verdict
    assert_eq!(
        verdict(&text("bbbbbbb", "t2", &[], true), &plain(), &head).exit_code(),
        0
    );
}

/// Version 7 added the compile cache; the reports and history rows of version 6 stay readable.
#[test]
fn a_report_of_version_6_is_still_a_verdict() {
    let new = text("aaaaaaa", "t2", &["clippy"], false);
    let old: String = new
        .replace("\"report_version\": 7", "\"report_version\": 6")
        .lines()
        .filter(|line| !line.contains("\"compile_cache\""))
        .collect::<Vec<_>>()
        .join("\n");
    assert_ne!(old.lines().count(), new.lines().count());
    let read = |text: &str| verdict(text, &plain(), &head).lines().to_vec();
    assert_eq!(read(&old), ["aaaaaaa t2 FAILED 42s", "failed: clippy"]);
    assert_eq!(read(&old), read(&new));
}

#[test]
fn the_report_still_reads_without_the_new_field() {
    let old = "{\"commit\": \"bbbbbbb\", \"passed\": true, \"tier\": \"t2\", \"wall_seconds\": 7.0, \"steps\": []}";
    let report = verdict(old, &with_head(), &head);
    assert_eq!(report.exit_code(), 0, "{:?}", report.lines());
}

#[test]
fn a_new_report_carries_the_dirty_flag_and_a_format_version() {
    let json = text("bbbbbbb", "t2", &[], true);
    assert!(json.contains("\"dirty\": true"), "{json}");
    assert!(json.contains("\"report_version\": 7"), "{json}");
}

#[test]
fn last_with_a_tier_requires_that_tier() {
    let wanted = Options {
        head: true,
        tier: Some("t2".to_string()),
        report: None,
        history: None,
    };
    let report = verdict(&text("bbbbbbb", "t1", &[], false), &wanted, &head);
    assert_eq!(report.exit_code(), 3);
    assert_eq!(
        report.lines().last().unwrap(),
        "last run was tier t1, wanted t2"
    );
    assert_eq!(
        verdict(&text("bbbbbbb", "t2", &[], false), &wanted, &head).exit_code(),
        0
    );
    // a stricter tier does not satisfy a request for another one
    assert_eq!(
        verdict(&text("bbbbbbb", "t3", &[], false), &wanted, &head).exit_code(),
        3
    );
}

#[test]
fn head_that_git_cannot_tell_is_a_problem_with_the_command() {
    let report = verdict(&text("bbbbbbb", "t2", &[], false), &with_head(), &|| {
        Err("cannot run git".to_string())
    });
    assert_eq!(report.exit_code(), 2);
}

#[test]
fn arguments_parse() {
    let words = |t: &str| -> Vec<String> { t.split_whitespace().map(str::to_string).collect() };
    assert_eq!(parse_args(&[]).unwrap(), Options::default());
    let options = parse_args(&words("--head --tier t2 --report r.json")).unwrap();
    assert!(options.head);
    assert_eq!(options.tier.as_deref(), Some("t2"));
    assert_eq!(options.report.as_deref(), Some("r.json"));
    assert!(parse_args(&words("--tier")).is_err());
    assert!(parse_args(&words("--report")).is_err());
    assert!(parse_args(&words("--wat")).is_err());
}

#[test]
fn damaged_report_text_never_panics_last() {
    let valid = text("bbbbbbb", "t2", &["tests"], true);
    for bytes in mutations(valid.as_bytes(), 5_000) {
        let damaged = String::from_utf8_lossy(&bytes).to_string();
        for options in [plain(), with_head()] {
            let report = verdict(&damaged, &options, &head);
            assert!(report.exit_code() <= 3);
        }
    }
}

#[test]
fn a_partial_run_is_never_a_tier_verdict() {
    let mut partial = record(&HEAD[..7], "t2", &[], false);
    partial.partial = true;
    let json = crate::pyjson::dump_pretty(&partial.to_json());
    // plain `last` shows it, and says it is partial
    let shown = verdict(&json, &plain(), &head);
    assert_eq!(
        shown.lines()[0],
        "bbbbbbb t2 PASSED 42s (partial: --only or --skip)"
    );
    assert_eq!(shown.exit_code(), 0);
    // asked as the verdict of a tier or of HEAD, it answers "not about that" (3), never 0
    let t2 = Options {
        tier: Some("t2".into()),
        ..Options::default()
    };
    let both = Options {
        head: true,
        tier: Some("t2".into()),
        report: None,
        history: None,
    };
    for options in [t2, with_head(), both] {
        let report = verdict(&json, &options, &head);
        assert_eq!(report.exit_code(), 3, "{options:?}: {:?}", report.lines());
        assert!(
            report.lines().iter().any(|l| l.contains("partial run")),
            "{:?}",
            report.lines()
        );
    }
    // the same report as a full run is the verdict
    partial.partial = false;
    let full = crate::pyjson::dump_pretty(&partial.to_json());
    assert_eq!(verdict(&full, &with_head(), &head).exit_code(), 0);
}

#[test]
fn the_retried_tests_of_a_report_are_printed() {
    use crate::quarantine::Class;
    use crate::retry::Retried;
    let mut failed = record("aaaaaaa", "t1", &["tests (f64)"], false);
    failed.steps[1].retried = vec![Retried {
        test: "a::flaky".into(),
        class: Class::Unstable,
    }];
    let json = crate::pyjson::dump_pretty(&failed.to_json());
    let report = verdict(&json, &plain(), &head);
    assert!(
        report
            .lines()
            .iter()
            .any(|l| l == "retried: a::flaky unstable (tests (f64))"),
        "{:?}",
        report.lines()
    );
    assert_eq!(report.exit_code(), 1);
}

fn text_with_tree(commit: &str, dirty: bool, tree: &str) -> String {
    let mut record = record(commit, "t2", &[], dirty);
    record.tree = tree.to_string();
    crate::pyjson::dump_pretty(&record.to_json())
}

#[test]
fn a_run_on_the_staged_tree_answers_for_the_commit_made_from_it() {
    let options =
        parse_args(&["--head".to_string(), "--tier".to_string(), "t2".to_string()]).unwrap();
    let head = || Ok("ffff000000000000".to_string());
    // Taken before the commit: another commit hash and a dirty flag, but the very tree of HEAD.
    let report = verdict_with_tree(
        &text_with_tree("abc1234", true, "treeaaaa"),
        &options,
        &head,
        &|| Some("treeaaaa".to_string()),
    );
    assert_eq!(report.exit_code(), 0, "{:?}", report.lines());
}

#[test]
fn another_tree_or_no_tree_stays_stale() {
    let options = parse_args(&["--head".to_string()]).unwrap();
    let head = || Ok("ffff000000000000".to_string());
    for (tree, head_tree) in [
        ("treeaaaa", Some("treebbbb".to_string())),
        ("", Some(String::new())),
        ("", Some("treeaaaa".to_string())),
        ("treeaaaa", None),
    ] {
        let report = verdict_with_tree(
            &text_with_tree("abc1234", true, tree),
            &options,
            &head,
            &|| head_tree.clone(),
        );
        assert_eq!(report.exit_code(), 3, "{tree:?} {head_tree:?}");
    }
}

#[test]
fn a_failed_run_on_the_tree_of_head_is_a_failure_not_a_pass() {
    let options = parse_args(&["--head".to_string()]).unwrap();
    let mut record = record("abc1234", "t2", &["tests (f64)"], true);
    record.tree = "treeaaaa".to_string();
    let text = crate::pyjson::dump_pretty(&record.to_json());
    let report = verdict_with_tree(
        &text,
        &options,
        &|| Ok("ffff000000000000".to_string()),
        &|| Some("treeaaaa".to_string()),
    );
    assert_eq!(report.exit_code(), 1);
}

/// Now, in the history tests: ten days after the epoch.
const NOW: u64 = 864_000;

/// A run of `work` seconds that started `days_ago` days before [`NOW`], on a machine that was
/// `loaded` or not while its step worked.
fn past(tier: &str, work: f64, days_ago: u64, loaded: bool) -> RunRecord {
    let mut run = record("aaaaaaa", tier, &[], false);
    run.started_unix = NOW - days_ago * 86_400;
    run.selection = vec!["full: a reason".to_string()];
    run.lock_wait_secs = 100.0;
    run.wall_secs = work + 100.0;
    run.steps[0].seconds = work;
    run.steps[0].load = Some(StepLoad {
        busy: Some(if loaded { 0.9 } else { 0.3 }),
        others: 0,
        loaded,
    });
    run
}

fn summary(runs: &[RunRecord]) -> Vec<String> {
    let lines: Vec<String> = runs
        .iter()
        .map(|run| crate::pyjson::dumps(&run.to_json()))
        .collect();
    history_summary(&lines.join("\n"), NOW, 7)
}

#[test]
fn history_summary_counts_full_runs_per_tier() {
    // Work time without the wait for the lock; the median of an even count is the middle.
    let lines = summary(&[
        past("t2", 600.0, 6, false),
        past("t2", 500.0, 1, false),
        past("t1", 300.0, 1, false),
        past("t2", 800.0, 7, false),
        past("t2", 620.0, 2, false),
        past("t2", 50.0, 8, false),
    ]);
    assert_eq!(
        lines,
        [
            "t0: no full run",
            "t1: 1 full run, 0 loaded; unloaded: fastest 300 s, median 300 s, slowest 300 s",
            "t2: 4 full runs, 0 loaded; unloaded: fastest 500 s, median 610 s, slowest 800 s",
            "t3: no full run",
        ]
    );
}

#[test]
fn history_summary_marks_loaded_runs() {
    let mut unknown = past("t2", 100.0, 1, false);
    unknown.steps[0].load = None;
    let runs = [
        past("t2", 500.0, 1, false),
        past("t2", 2000.0, 1, true),
        unknown.clone(),
    ];
    assert_eq!(
        summary(&runs)[2],
        "t2: 3 full runs, 2 loaded; unloaded: fastest 500 s, median 500 s, slowest 500 s"
    );
    // A run that does not say what load it had is never judged either.
    assert_eq!(
        summary(&[unknown])[2],
        "t2: 1 full run, 1 loaded; no unloaded run"
    );
}

#[test]
fn history_summary_ignores_partial_runs() {
    let mut partial = past("t2", 10.0, 1, false);
    partial.partial = true;
    let mut failed = past("t2", 20.0, 1, false);
    failed.passed = false;
    let mut some_packages = past("t1", 30.0, 1, false);
    some_packages.selection = vec!["atlas-ci: changed".to_string()];
    let mut nothing = past("t1", 1.0, 1, false);
    nothing.selection.clear();
    let mut lines = summary(&[partial, failed, some_packages, nothing]);
    lines.push(history_summary("not json\n{}\n[]", NOW, 7)[2].clone());
    assert!(
        lines.iter().all(|l| l.ends_with(": no full run")),
        "{lines:?}"
    );
    assert_eq!(lines.len(), 5);
}

#[test]
fn the_history_option_takes_days_and_nothing_else() {
    let words = crate::test_support::words;
    assert_eq!(parse_args(&words("--history 7")).unwrap().history, Some(7));
    for bad in [
        "--history",
        "--history week",
        "--history 7 --head",
        "--tier t2 --history 7",
    ] {
        assert!(parse_args(&words(bad)).is_err(), "{bad}");
    }
}
