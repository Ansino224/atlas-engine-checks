use crate::run_report::{count_line, RunRecord, Status, StepRecord, Units};
use crate::step_budget::{is_clean, parse_history, slow_steps, FLOOR_SECONDS, SLACK_PERCENT};
use crate::step_load::StepLoad;

fn compiled(names: &[&str]) -> Units {
    let mut units = Units {
        observed: true,
        ..Units::default()
    };
    for name in names {
        count_line(
            &format!("   Compiling {name} v0.1.0 (C:\\repo\\crates\\{name})"),
            &mut units,
        );
    }
    units
}

fn step(name: &str, seconds: f64, units: Units) -> StepRecord {
    StepRecord {
        name: name.to_string(),
        status: Status::Passed,
        seconds,
        units,
        note: String::new(),
        load: None,
        retried: Vec::new(),
        failed_tests: Vec::new(),
    }
}

fn run(commit: &str, steps: Vec<StepRecord>) -> RunRecord {
    RunRecord {
        tier: "t2".to_string(),
        started_unix: 1,
        commit: commit.to_string(),
        lock_wait_secs: 0.0,
        wall_secs: 100.0,
        steps,
        passed: true,
        selection: Vec::new(),
        selection_miss: false,
        dirty: false,
        tree: String::new(),
        shared_lock: false,
        slow_steps: Vec::new(),
        partial: false,
        branches: Vec::new(),
        compile_cache: None,
    }
}

fn history(runs: &[RunRecord]) -> String {
    runs.iter()
        .map(|r| crate::pyjson::dumps(&r.to_json()))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_slower_step_without_more_compiling_is_named() {
    let base = run(
        "aaa1111",
        vec![
            step("tests (f64)", 60.0, compiled(&["atlas-core"])),
            step("clippy", 30.0, compiled(&[])),
        ],
    );
    let past = parse_history(&history(&[base]));
    // 25 percent and 10 seconds slower, same crates compiled: named.
    let slow = run(
        "bbb2222",
        vec![
            step("tests (f64)", 80.0, compiled(&["atlas-core"])),
            step("clippy", 30.0, compiled(&[])),
        ],
    );
    let named = slow_steps(&slow, &past);
    assert_eq!(named.len(), 1, "{named:?}");
    assert!(named[0].contains("tests (f64)"), "{named:?}");
    assert!(named[0].contains("aaa1111"), "{named:?}");
    assert!(named[0].contains("80.0"), "{named:?}");
    assert!(named[0].contains("60.0"), "{named:?}");
    // More than 25 percent but under the 10-second floor: noise, not named.
    let quick = run(
        "bbb2222",
        vec![step("clippy", 30.0 + FLOOR_SECONDS - 0.5, compiled(&[]))],
    );
    assert!(slow_steps(&quick, &past).is_empty());
    // More than 10 seconds but at most 25 percent: not named (exactly at the slack is not over).
    let within = run(
        "bbb2222",
        vec![step(
            "tests (f64)",
            60.0 * (1.0 + SLACK_PERCENT / 100.0),
            compiled(&["atlas-core"]),
        )],
    );
    assert!(slow_steps(&within, &past).is_empty());
    // Slower because it compiled more crates: explained, not named.
    let rebuilt = run(
        "bbb2222",
        vec![step(
            "tests (f64)",
            90.0,
            compiled(&["atlas-core", "atlas-math"]),
        )],
    );
    assert!(slow_steps(&rebuilt, &past).is_empty());
    // A run that is not clean itself is never judged.
    let mut waited = slow.clone();
    waited.lock_wait_secs = 120.0;
    assert!(slow_steps(&waited, &past).is_empty());
    let mut shared = slow.clone();
    shared.shared_lock = true;
    assert!(slow_steps(&shared, &past).is_empty());
    // Another tier or selection has no baseline here.
    let mut other_tier = slow.clone();
    other_tier.tier = "t1".to_string();
    assert!(slow_steps(&other_tier, &past).is_empty());
    let mut other_selection = slow;
    other_selection.selection = vec!["atlas-core: changed".to_string()];
    assert!(slow_steps(&other_selection, &past).is_empty());
}

#[test]
fn a_loaded_run_never_moves_the_baseline() {
    let clean = run(
        "aaa1111",
        vec![step("tests (f64)", 60.0, compiled(&["atlas-core"]))],
    );
    assert!(is_clean(&clean));
    let mut waited = run(
        "ccc3333",
        vec![step("tests (f64)", 200.0, compiled(&["atlas-core"]))],
    );
    waited.lock_wait_secs = 300.0;
    let mut shared = run(
        "ddd4444",
        vec![step("tests (f64)", 150.0, compiled(&["atlas-core"]))],
    );
    shared.shared_lock = true;
    let mut cold = run(
        "eee5555",
        vec![step("tests (f64)", 100.0, {
            let mut units = compiled(&["atlas-core"]);
            count_line("   Compiling serde v1.0.200", &mut units);
            units
        })],
    );
    cold.passed = true;
    let mut failed = run(
        "fff6666",
        vec![step("tests (f64)", 100.0, compiled(&["atlas-core"]))],
    );
    failed.passed = false;
    assert_eq!(cold.cache_state(), "cold");
    for loaded in [&waited, &shared, &cold, &failed] {
        assert!(!is_clean(loaded), "{:?}", loaded.commit);
    }
    // The loaded runs came after the clean one: the baseline is still the clean one.
    let past = parse_history(&history(&[clean, waited, shared, cold, failed]));
    let now = run(
        "bbb2222",
        vec![step("tests (f64)", 90.0, compiled(&["atlas-core"]))],
    );
    let named = slow_steps(&now, &past);
    assert_eq!(named.len(), 1, "{named:?}");
    assert!(named[0].contains("aaa1111"), "{named:?}");
    // A line written before the lock was watched (no `shared_lock`) is never a baseline.
    let old = r#"{"tier": "t2", "commit": "old0000", "passed": true, "cache": "warm", "lock_wait_seconds": 0.0, "selection": [], "steps": [{"name": "tests (f64)", "status": "passed", "seconds": 10.0, "compiled_first_party": 1, "compiled_third_party": 0}]}"#;
    assert!(slow_steps(&now, &parse_history(old)).is_empty());
}

#[test]
fn compiled_crates_are_recorded_per_step() {
    // The probe marks a step observed when cargo prints progress for it.
    let mut units = Units {
        observed: true,
        ..Units::default()
    };
    for line in [
        "   Compiling serde v1.0.200",
        "   Compiling atlas-math v0.1.0 (C:\\repo\\crates\\core\\atlas-math)",
        "    Checking atlas-core v0.1.0 (/repo/crates/core/atlas-core)",
        "    Finished `dev` profile in 3.2s",
    ] {
        count_line(line, &mut units);
    }
    assert_eq!(units.crates, ["serde", "atlas-math", "atlas-core"]);
    let record = run(
        "aaa1111",
        vec![
            step("build", 5.0, units),
            step("quiet", 1.0, Units::default()),
        ],
    );
    let json = record.to_json();
    let Some(atlas_mcp::Json::Array(steps)) = json.get("steps") else {
        panic!("no steps");
    };
    let names = |i: usize| match steps[i].get("compiled") {
        Some(atlas_mcp::Json::Array(names)) => Some(
            names
                .iter()
                .map(|n| match n {
                    atlas_mcp::Json::Str(s) => s.clone(),
                    _ => String::new(),
                })
                .collect::<Vec<_>>(),
        ),
        _ => None,
    };
    assert_eq!(
        names(0).as_deref(),
        Some(&["serde", "atlas-math", "atlas-core"].map(String::from)[..])
    );
    // A step that printed no cargo progress says nothing, not "none".
    assert_eq!(names(1), None);
    // The history keeps the count per step for the comparison.
    let past = parse_history(&crate::pyjson::dumps(&json));
    assert_eq!(past[0].steps[0].compiled, 3);
}

#[test]
fn the_report_and_last_show_the_named_steps() {
    let mut record = run("bbb2222", vec![step("tests (f64)", 80.0, compiled(&[]))]);
    record.slow_steps = vec!["slow step 'tests (f64)': 80.0 s".to_string()];
    let text = crate::pyjson::dump_pretty(&record.to_json());
    let report = crate::last::verdict(&text, &crate::last::Options::default(), &|| {
        Ok(String::new())
    });
    assert!(
        report
            .lines()
            .iter()
            .any(|l| l.contains("slow step 'tests (f64)'")),
        "{:?}",
        report.lines()
    );
}

#[test]
fn a_run_reads_the_history_of_its_target_folder_and_prints_the_warning() {
    let dir = crate::test_support::Fixture::new();
    let target = dir.root().join("target");
    let base = run("aaa1111", vec![step("tests (f64)", 60.0, compiled(&[]))]);
    crate::run_report::append_history(&target.join("ci").join("history.jsonl"), &base).unwrap();
    let mut now = run("bbb2222", vec![step("tests (f64)", 80.0, compiled(&[]))]);
    let mut out = Vec::new();
    crate::step_budget::note(&target, &mut now, &mut out);
    assert_eq!(now.slow_steps.len(), 1);
    let printed = String::from_utf8(out).unwrap();
    assert!(
        printed.starts_with("warning: slow step 'tests (f64)'"),
        "{printed}"
    );
    // No history yet: nothing to compare with, nothing named.
    let mut first = run("ccc3333", vec![step("tests (f64)", 80.0, compiled(&[]))]);
    crate::step_budget::note(&dir.root().join("empty"), &mut first, &mut Vec::new());
    assert!(first.slow_steps.is_empty());
}

#[test]
fn the_newest_clean_run_is_the_baseline() {
    let older = run("aaa1111", vec![step("tests (f64)", 30.0, compiled(&[]))]);
    let newer = run("ccc3333", vec![step("tests (f64)", 60.0, compiled(&[]))]);
    let past = parse_history(&history(&[older, newer]));
    let now = run("bbb2222", vec![step("tests (f64)", 80.0, compiled(&[]))]);
    let named = slow_steps(&now, &past);
    assert_eq!(named.len(), 1, "{named:?}");
    assert!(named[0].contains("ccc3333"), "{named:?}");
}

fn loaded(mut step: StepRecord, loaded: bool) -> StepRecord {
    step.load = Some(StepLoad {
        busy: Some(if loaded { 0.9 } else { 0.4 }),
        others: 0,
        loaded,
    });
    step
}

#[test]
fn a_loaded_step_is_never_named_slow() {
    let base = run("aaa1111", vec![step("tests (f64)", 60.0, compiled(&[]))]);
    let past = parse_history(&history(&[base]));
    let busy = run(
        "bbb2222",
        vec![loaded(step("tests (f64)", 80.0, compiled(&[])), true)],
    );
    assert!(slow_steps(&busy, &past).is_empty(), "the machine was busy");
    let quiet = run(
        "bbb2222",
        vec![loaded(step("tests (f64)", 80.0, compiled(&[])), false)],
    );
    assert_eq!(
        slow_steps(&quiet, &past).len(),
        1,
        "a measured quiet step is judged"
    );
}

#[test]
fn a_loaded_step_of_a_past_run_is_no_baseline() {
    let quiet = run("aaa1111", vec![step("tests (f64)", 60.0, compiled(&[]))]);
    let busy = run(
        "ccc3333",
        vec![loaded(step("tests (f64)", 20.0, compiled(&[])), true)],
    );
    let past = parse_history(&history(&[quiet, busy]));
    assert!(past[1].steps[0].loaded, "the history keeps the load");
    assert!(!past[0].steps[0].loaded);
    let now = run("bbb2222", vec![step("tests (f64)", 80.0, compiled(&[]))]);
    let named = slow_steps(&now, &past);
    assert_eq!(named.len(), 1, "{named:?}");
    assert!(
        named[0].contains("aaa1111"),
        "the quiet run is the baseline: {named:?}"
    );
}
