use crate::run_report::{
    append_history, count_line, write_report, RunRecord, Status, StepRecord, Units,
};
use crate::test_support::Fixture;

fn counted(lines: &[&str]) -> Units {
    let mut units = Units::default();
    for line in lines {
        count_line(line, &mut units);
    }
    units
}

#[test]
fn workspace_crates_and_registry_crates_are_counted_apart() {
    let units = counted(&[
        "   Compiling serde v1.0.200",
        "   Compiling atlas-math v0.1.0 (C:\\repo\\crates\\core\\atlas-math)",
        "    Checking atlas-core v0.1.0 (/repo/crates/core/atlas-core)",
        "    Checking wgpu v22.0.0",
        "    Finished `dev` profile in 3.2s",
        "     Running unittests src/lib.rs (target/debug/deps/x-1)",
    ]);
    assert_eq!(units.first_party, 2);
    assert_eq!(units.third_party, 2);
}

#[test]
fn colour_codes_do_not_hide_a_line() {
    let units = counted(&["\u{1b}[1m\u{1b}[92m   Compiling\u{1b}[0m foo v1.0.0"]);
    assert_eq!(units.third_party, 1);
}

#[test]
fn a_line_that_only_mentions_compiling_is_not_a_unit() {
    let units = counted(&["note: Compiling is slow", "warning: unused (variable)"]);
    assert_eq!(units, Units::default());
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
    }
}

fn seen(first: u32, third: u32) -> Units {
    Units {
        first_party: first,
        third_party: third,
        observed: true,
        crates: Vec::new(),
    }
}

fn record(steps: Vec<StepRecord>) -> RunRecord {
    RunRecord {
        tier: "t2".to_string(),
        started_unix: 1_700_000_000,
        commit: "abc1234".to_string(),
        lock_wait_secs: 2.5,
        wall_secs: 30.0,
        steps,
        passed: true,
        selection: vec![],
        selection_miss: false,
        dirty: false,
        tree: String::new(),
        shared_lock: false,
        slow_steps: Vec::new(),
        partial: false,
    }
}

#[test]
fn the_cache_state_comes_from_what_was_compiled() {
    assert_eq!(record(vec![]).cache_state(), "unknown");
    let quiet = step("a", 1.0, Units::default());
    assert_eq!(record(vec![quiet.clone()]).cache_state(), "unknown");
    let warm = step("b", 1.0, seen(0, 0));
    assert_eq!(
        record(vec![quiet.clone(), warm.clone()]).cache_state(),
        "warm"
    );
    let partial = step("c", 1.0, seen(3, 0));
    assert_eq!(record(vec![warm.clone(), partial]).cache_state(), "partial");
    let cold = step("d", 1.0, seen(3, 1));
    assert_eq!(record(vec![warm, cold]).cache_state(), "cold");
}

#[test]
fn the_lock_wait_is_not_part_of_the_work() {
    let run = record(vec![step("a", 4.0, seen(0, 0)), step("b", 6.0, seen(0, 0))]);
    assert!((run.work_secs() - 10.0).abs() < 1e-9);
    let json = crate::pyjson::dumps(&run.to_json());
    assert!(json.contains("\"lock_wait_seconds\": 2.5"), "{json}");
    assert!(json.contains("\"work_seconds\": 10.0"), "{json}");
    assert!(json.contains("\"wall_seconds\": 30.0"), "{json}");
}

#[test]
fn an_unobserved_step_reports_null_not_zero() {
    let run = record(vec![step("quiet", 1.0, Units::default())]);
    let json = crate::pyjson::dumps(&run.to_json());
    assert!(json.contains("\"compiled_first_party\": null"), "{json}");
    assert!(json.contains("\"cache\": \"unknown\""), "{json}");
}

#[test]
fn each_step_records_the_load_it_ran_under() {
    let mut busy = step("tests (f64)", 10.0, Units::default());
    busy.load = Some(crate::step_load::StepLoad {
        busy: Some(0.8124),
        others: 1,
        loaded: true,
    });
    let mut unknown = step("format", 1.0, Units::default());
    unknown.load = Some(crate::step_load::StepLoad {
        busy: None,
        others: 0,
        loaded: false,
    });
    let json = crate::pyjson::dumps(&record(vec![busy, unknown]).to_json());
    assert!(json.contains("\"machine_busy\": 0.812"), "{json}");
    assert!(json.contains("\"others_holding\": 1"), "{json}");
    assert!(json.contains("\"loaded\": true"), "{json}");
    assert!(json.contains("\"machine_busy\": null"), "{json}");
    assert!(json.contains("\"loaded\": false"), "{json}");
    assert!(json.contains("\"report_version\": 5"), "{json}");
    let unmeasured =
        crate::pyjson::dumps(&record(vec![step("old", 1.0, Units::default())]).to_json());
    assert!(!unmeasured.contains("machine_busy"), "{unmeasured}");
}

#[test]
fn a_skipped_step_carries_its_reason() {
    let mut skipped = step("format", 0.0, Units::default());
    skipped.status = Status::Skipped;
    skipped.note = "tier t0".to_string();
    let json = crate::pyjson::dumps(&record(vec![skipped]).to_json());
    assert!(json.contains("\"status\": \"skipped\""), "{json}");
    assert!(json.contains("\"note\": \"tier t0\""), "{json}");
}

#[test]
fn the_report_is_written_and_the_history_grows_by_one_line_per_run() {
    let dir = Fixture::new();
    let report = dir.root().join("target/ci/report.json");
    let history = dir.root().join("target/ci/history.jsonl");
    let run = record(vec![step("a", 1.0, seen(1, 0))]);
    write_report(&report, &run).unwrap();
    append_history(&history, &run).unwrap();
    append_history(&history, &run).unwrap();
    let text = std::fs::read_to_string(&report).unwrap();
    assert!(text.starts_with("{\n"));
    assert!(text.ends_with("}\n"));
    let parsed = atlas_mcp::parse(&text).unwrap();
    assert!(matches!(parsed.get("tier"), Some(atlas_mcp::Json::Str(t)) if t == "t2"));
    let lines = std::fs::read_to_string(&history).unwrap();
    assert_eq!(lines.lines().count(), 2);
    assert!(lines.lines().all(|l| atlas_mcp::parse(l).is_ok()));
}
