use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use crate::lock::{now_secs, Owner};
use crate::lock_permits::permit_path;
use crate::step_load::{judge, others_between, own_share, Held, StepWatch, LOAD_MARGIN};
use crate::test_support::Fixture;

/// A guard against a hang only, never a speed claim (loaded builds stretched short guards past,
/// 2026-12-06).
const DEADLINE: Duration = Duration::from_mins(5); // fixed: a hang guard, see above

/// Each record takes the load of its own step's span; a record without a span keeps none.
#[test]
fn each_record_gets_the_load_of_its_own_span() {
    use crate::run_report::{Status, StepRecord, Units};
    let fixture = Fixture::new();
    let mut watch = StepWatch::start(fixture.root().join("lock"), Duration::from_mins(1), false);
    let first = watch.begin();
    let first = watch.end(first);
    let mut late = watch.begin();
    late.start = first.end + 10.0;
    late.end = first.end + 20.0;
    let spans = vec![("fmt".to_string(), first), ("tests".to_string(), late)];
    let record = |name: &str| StepRecord {
        name: name.to_string(),
        status: Status::Passed,
        seconds: 1.0,
        units: Units::default(),
        note: String::new(),
        load: None,
        retried: Vec::new(),
        failed_tests: Vec::new(),
    };
    let mut records = vec![record("fmt"), record("tests"), record("skipped")];
    let looks = [held(15.0 + spans[0].1.end, &[Some(9)])];
    let seen = crate::run_lock::attach_loads(&mut records, &spans, &looks, Some(MINE), 0.5);
    assert!(seen, "another holder inside the second step");
    let fmt = records[0].load.clone().expect("measured");
    assert_eq!((fmt.others, fmt.loaded), (0, false));
    let tests = records[1].load.clone().expect("measured");
    assert_eq!((tests.others, tests.loaded), (1, true));
    assert_eq!(records[2].load, None, "a step that did not run");
    let quiet = crate::run_lock::attach_loads(&mut records[..1], &spans, &looks, Some(MINE), 0.5);
    assert!(!quiet);
}
const MINE: u128 = 5; // fixed: this run's token in the tests

fn held(at: f64, tokens: &[Option<u128>]) -> Held {
    Held {
        at,
        tokens: tokens.to_vec(),
    }
}

#[test]
fn a_holder_seen_inside_a_step_counts_even_between_its_boundaries() {
    let looks = [
        held(0.0, &[Some(MINE)]),
        held(2.0, &[Some(MINE), Some(9)]),
        held(4.0, &[Some(MINE)]),
    ];
    assert_eq!(
        others_between(&looks, 0.0, 4.0, Some(MINE)),
        1,
        "seen in the middle only"
    );
}

#[test]
fn this_runs_own_permit_is_not_another_holder() {
    let looks = [held(1.0, &[Some(MINE)]), held(2.0, &[Some(MINE)])];
    assert_eq!(others_between(&looks, 0.0, 3.0, Some(MINE)), 0);
    assert_eq!(
        others_between(&looks, 0.0, 3.0, None),
        1,
        "without a token of our own every holder is another"
    );
    let unreadable = [held(1.0, &[None])];
    assert_eq!(
        others_between(&unreadable, 0.0, 3.0, Some(MINE)),
        1,
        "an unreadable permit is occupied by someone"
    );
    assert_eq!(
        others_between(&unreadable, 0.0, 3.0, None),
        1,
        "also when this run has no token of its own"
    );
}

#[test]
fn looks_outside_the_step_do_not_count() {
    let looks = [
        held(0.9, &[Some(7)]),
        held(1.0, &[]),
        held(3.0, &[]),
        held(3.1, &[Some(7), Some(8)]),
    ];
    assert_eq!(others_between(&looks, 1.0, 3.0, Some(MINE)), 0);
    assert_eq!(
        others_between(&looks, 1.0, 3.1, Some(MINE)),
        2,
        "the end is inside"
    );
    assert_eq!(
        others_between(&looks, 0.9, 3.0, Some(MINE)),
        1,
        "the start is inside"
    );
}

#[test]
fn the_own_share_is_the_build_jobs_over_the_threads() {
    assert!((own_share(6, 12) - 0.5).abs() < 1e-12);
    assert!((own_share(3, 12) - 0.25).abs() < 1e-12);
    assert!(
        (own_share(24, 12) - 1.0).abs() < 1e-12,
        "never above the machine"
    );
    assert!(
        (own_share(0, 12) - 1.0 / 12.0).abs() < 1e-12,
        "at least one job"
    );
    assert!((own_share(6, 0) - 1.0).abs() < 1e-12, "no threads known");
}

#[test]
fn a_step_is_loaded_when_others_hold_permits_or_the_machine_is_busier_than_its_share() {
    let share = 0.5;
    assert!(!judge(None, 0, share), "unknown and alone is not loaded");
    assert!(judge(None, 1, share), "another holder");
    assert!(!judge(Some(share + LOAD_MARGIN), 0, share), "at the margin");
    assert!(
        judge(Some(share + LOAD_MARGIN + 0.01), 0, share),
        "above it"
    );
    assert!(!judge(Some(0.1), 0, share));
    assert!((LOAD_MARGIN - 0.25).abs() < 1e-12);
}

#[test]
fn the_watch_sees_a_holder_that_comes_and_goes_inside_a_step() {
    let fixture = Fixture::new();
    let base = fixture.root().join("lock");
    let mut watch = StepWatch::start(base.clone(), Duration::from_millis(10), false);
    let span = watch.begin();
    let other = Owner {
        pid: 70,
        started: now_secs(),
        token: 70,
        command: "another build".to_string(),
    };
    fs::write(permit_path(&base, 1), other.render()).unwrap();
    let began = Instant::now();
    let seen = loop {
        let looks = watch.looks();
        if others_between(&looks, span.start, watch.now(), Some(MINE)) == 1 {
            break true;
        }
        if began.elapsed() > DEADLINE {
            break false;
        }
        thread::sleep(Duration::from_millis(2));
    };
    assert!(seen, "the watch looked at the permits while the step ran");
    fs::remove_file(permit_path(&base, 1)).unwrap();
    let polls = watch.looks().len();
    let began = Instant::now();
    while watch.looks().len() < polls + 2 && began.elapsed() < DEADLINE {
        thread::sleep(Duration::from_millis(2));
    }
    let ended = watch.end(span);
    assert_eq!(ended.busy, None, "no CPU sampler in this test");
    assert_eq!(
        others_between(&watch.looks(), ended.start, ended.end, Some(MINE)),
        1,
        "the holder left before the step ended and still counts"
    );
}
