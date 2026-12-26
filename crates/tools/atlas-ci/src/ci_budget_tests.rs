use std::collections::BTreeMap;

use crate::ci_budget::{
    baseline_json, compare, fastest, parse_args, parse_baseline, parse_history, regressed, usable,
    Run, TierBudget, DEFAULT_RUNS, FLOOR_SECONDS, SLACK_PERCENT,
};
use crate::tier::Tier;

fn run(tier: &str, cache: &str, passed: bool, steps: &[(&str, f64)]) -> Run {
    Run {
        tier: tier.to_string(),
        cache: cache.to_string(),
        passed,
        steps: steps.iter().map(|(n, s)| ((*n).to_string(), *s)).collect(),
        work: steps.iter().map(|(_, s)| *s).sum(),
    }
}

fn budget(steps: &[(&str, f64)], total: f64) -> TierBudget {
    TierBudget {
        steps: steps.iter().map(|(n, s)| ((*n).to_string(), *s)).collect(),
        total,
    }
}

#[test]
fn the_limit_needs_both_the_percentage_and_the_floor() {
    // 30 percent of 100 s is 30 s: 131 s is over, 129 s is not
    assert!(regressed(100.0, 131.0, SLACK_PERCENT, FLOOR_SECONDS));
    assert!(!regressed(100.0, 129.0, SLACK_PERCENT, FLOOR_SECONDS));
    // exactly at the limit is not over it
    assert!(!regressed(100.0, 130.0, SLACK_PERCENT, FLOOR_SECONDS));
    // a quick step: 1 s to 2 s is +100 percent but only one second, below the floor
    assert!(!regressed(1.0, 2.0, SLACK_PERCENT, FLOOR_SECONDS));
    assert!(regressed(1.0, 3.5, SLACK_PERCENT, FLOOR_SECONDS));
    // faster is never a regression
    assert!(!regressed(100.0, 10.0, SLACK_PERCENT, FLOOR_SECONDS));
}

#[test]
fn the_history_is_read_and_bad_lines_are_skipped() {
    let text = concat!(
        "{\"tier\": \"t2\", \"cache\": \"warm\", \"passed\": true, \"work_seconds\": 12.5, ",
        "\"steps\": [{\"name\": \"a\", \"status\": \"passed\", \"seconds\": 10.0}, ",
        "{\"name\": \"b\", \"status\": \"skipped\", \"seconds\": 0.0}, ",
        "{\"name\": \"c\", \"status\": \"passed\", \"seconds\": 2}]}\n",
        "not json\n",
        "\n",
        "{\"tier\": \"t1\"}\n",
    );
    let runs = parse_history(text);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].tier, "t2");
    assert!(runs[0].passed);
    assert_eq!(
        runs[0].steps,
        [("a".to_string(), 10.0), ("c".to_string(), 2.0)]
    );
    assert!((runs[0].work - 12.5).abs() < 1e-9);
}

#[test]
fn only_warm_passing_runs_of_the_tier_count_and_the_latest_are_kept() {
    let runs = vec![
        run("t2", "warm", true, &[("a", 1.0)]),
        run("t2", "cold", true, &[("a", 99.0)]),
        run("t2", "warm", false, &[("a", 98.0)]),
        run("t1", "warm", true, &[("a", 97.0)]),
        run("t2", "unknown", true, &[("a", 96.0)]),
        run("t2", "warm", true, &[("a", 2.0)]),
        run("t2", "warm", true, &[("a", 3.0)]),
    ];
    let chosen = usable(&runs, "t2", 2);
    assert_eq!(chosen.len(), 2);
    assert!(close(chosen[0].steps[0].1, 2.0));
    assert!(close(chosen[1].steps[0].1, 3.0));
    assert_eq!(usable(&runs, "t2", 10).len(), 3);
    assert!(usable(&runs, "t0", 3).is_empty());
}

#[test]
fn the_fastest_time_of_each_step_wins_so_one_disturbed_run_is_ignored() {
    let a = run("t2", "warm", true, &[("tests", 60.0), ("clippy", 7.0)]);
    let b = run("t2", "warm", true, &[("tests", 95.0), ("clippy", 6.5)]);
    let c = run("t2", "warm", true, &[("tests", 59.0), ("clippy", 30.0)]);
    let (steps, total) = fastest(&[&a, &b, &c]);
    assert!(close(steps["tests"], 59.0));
    assert!(close(steps["clippy"], 6.5));
    assert!(
        close(total, 67.0),
        "the fastest total, not the sum of the fastest steps"
    );
    assert!(close(fastest(&[]).1, 0.0));
}

#[test]
fn a_regression_names_the_step_and_a_new_step_is_only_a_note() {
    let base = budget(&[("tests", 60.0), ("clippy", 7.0)], 70.0);
    let now: BTreeMap<String, f64> = [
        ("tests".to_string(), 90.0),
        ("clippy".to_string(), 7.5),
        ("brand new".to_string(), 5.0),
    ]
    .into();
    let (regressions, notes) = compare(&base, &now, 105.0, SLACK_PERCENT, FLOOR_SECONDS);
    assert_eq!(regressions.len(), 2, "{regressions:?}");
    assert!(regressions[0].starts_with("tests: 90.0 s against 60.0 s (+50 percent"));
    assert!(regressions[1].starts_with("total:"));
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("brand new") && notes[0].contains("--update"));
}

#[test]
fn nothing_over_the_limit_is_clean() {
    let base = budget(&[("tests", 60.0)], 60.0);
    let now: BTreeMap<String, f64> = [("tests".to_string(), 70.0)].into();
    let (regressions, notes) = compare(&base, &now, 70.0, SLACK_PERCENT, FLOOR_SECONDS);
    assert!(regressions.is_empty() && notes.is_empty());
}

#[test]
fn the_baseline_round_trips() {
    let mut tiers = BTreeMap::new();
    tiers.insert(
        "t2".to_string(),
        budget(&[("a b", 1.34), ("c", 10.0)], 11.3),
    );
    tiers.insert("t1".to_string(), budget(&[("d", 2.0)], 2.0));
    let text = crate::pyjson::dump_pretty(&baseline_json("host/12-threads", &tiers));
    let (machine, back) = parse_baseline(&text).unwrap();
    assert_eq!(machine, "host/12-threads");
    assert_eq!(back.len(), 2);
    assert!(close(back["t2"].steps["a b"], 1.3));
    assert!(close(back["t2"].total, 11.3));
    assert!(parse_baseline("{}").is_err());
    assert!(parse_baseline("nope").is_err());
}

#[test]
fn arguments_parse_with_defaults() {
    let args = parse_args(&[]).unwrap();
    assert_eq!(args.tier, Tier::T2);
    assert_eq!(args.runs, DEFAULT_RUNS);
    assert!(!args.update && !args.force);
    let words: Vec<String> = "--tier t1 --runs 5 --update --force"
        .split(' ')
        .map(str::to_string)
        .collect();
    let args = parse_args(&words).unwrap();
    assert_eq!(
        (args.tier, args.runs, args.update, args.force),
        (Tier::T1, 5, true, true)
    );
    for bad in ["--runs 0", "--runs x", "--tier", "--tier t9", "--wat"] {
        let words: Vec<String> = bad.split(' ').map(str::to_string).collect();
        assert!(parse_args(&words).is_err(), "{bad}");
    }
}

#[test]
fn a_report_written_by_a_run_is_read_back_by_the_gate() {
    use crate::run_report::{RunRecord, Status, StepRecord, Units};
    let record = RunRecord {
        tier: "t2".into(),
        started_unix: 1,
        commit: String::new(),
        lock_wait_secs: 9.0,
        wall_secs: 40.0,
        steps: vec![StepRecord {
            name: "tests (f64)".into(),
            status: Status::Passed,
            seconds: 31.5,
            units: Units {
                first_party: 0,
                third_party: 0,
                observed: true,
                crates: Vec::new(),
            },
            note: String::new(),
            load: None,
            retried: Vec::new(),
            failed_tests: Vec::new(),
        }],
        passed: true,
        selection: vec![],
        selection_miss: false,
        dirty: false,
        tree: String::new(),
        shared_lock: false,
        slow_steps: Vec::new(),
        partial: false,
        branches: Vec::new(),
        compile_cache: None,
    };
    let line = crate::pyjson::dumps(&record.to_json());
    let runs = parse_history(&line);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].cache, "warm");
    assert_eq!(runs[0].steps, [("tests (f64)".to_string(), 31.5)]);
    assert!(
        (runs[0].work - 31.5).abs() < 1e-9,
        "the lock wait is not work"
    );
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}
