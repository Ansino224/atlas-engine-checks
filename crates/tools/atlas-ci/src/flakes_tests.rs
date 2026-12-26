use crate::flakes::{listing, record, FILE};
use crate::quarantine::Class;
use crate::retry::Retried;
use crate::run_report::{RunRecord, Status, StepRecord, Units};
use crate::test_support::Fixture;

fn step(retried: Vec<Retried>, failed_tests: Vec<String>) -> StepRecord {
    StepRecord {
        name: "tests (f64)".to_string(),
        status: Status::Failed,
        seconds: 1.0,
        units: Units::default(),
        note: String::new(),
        load: None,
        retried,
        failed_tests,
    }
}

fn run(commit: &str, steps: Vec<StepRecord>) -> RunRecord {
    RunRecord {
        tier: "t2".to_string(),
        started_unix: 1_800_000_000,
        commit: commit.to_string(),
        lock_wait_secs: 0.0,
        wall_secs: 1.0,
        steps,
        passed: false,
        selection: Vec::new(),
        selection_miss: false,
        dirty: false,
        tree: String::new(),
        shared_lock: false,
        slow_steps: Vec::new(),
        partial: false,
        branches: vec!["agent/a".to_string()],
        compile_cache: None,
    }
}

fn retried(test: &str, class: Class) -> Retried {
    Retried {
        test: test.to_string(),
        class,
    }
}

#[test]
fn a_test_that_went_red_then_green_is_recorded_and_listed() {
    let fixture = Fixture::new();
    let target = fixture.root();
    let first = run(
        "aaaa1111",
        vec![step(
            vec![
                retried("lock::waits", Class::Unstable),
                retried("sum::adds", Class::Real),
            ],
            vec![
                "atlas-ci::lock::waits".to_string(),
                "atlas-sim::sum::adds".to_string(),
            ],
        )],
    );
    assert_eq!(record(target, &first).unwrap(), 1, "only the unstable one");
    let second = run(
        "bbbb2222",
        vec![step(
            vec![retried("lock::waits", Class::Unstable)],
            vec!["atlas-ci::lock::waits".to_string()],
        )],
    );
    assert_eq!(record(target, &second).unwrap(), 1);
    assert_eq!(record(target, &run("cccc3333", Vec::new())).unwrap(), 0);
    let text = std::fs::read_to_string(target.join(FILE)).unwrap();
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(
        text.contains("\"test\": \"atlas-ci::lock::waits\""),
        "{text}"
    );
    assert!(text.contains("\"branches\": [\"agent/a\"]"), "{text}");
    let lines = listing(&text);
    assert_eq!(
        lines,
        ["2  atlas-ci::lock::waits  (tests (f64); last bbbb2222)"],
        "one line per test, counted, newest commit"
    );
    assert!(listing("").is_empty());
    assert!(listing("not json\n").is_empty(), "a bad line is skipped");
}
