//! Behaviour of the recorder with the `enabled` feature (run with `--features enabled`).
#![cfg(feature = "enabled")]

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use atlas_profile::{counter, frame_mark, zone, Capture, EventKind};

const N: u32 = 1_000_000;

/// Only one capture can run per process; tests take turns.
static TURN: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps the thread busy until the monotonic clock the recorder reads has advanced by `ns`: a
/// zone then lasts at least that long, whatever the scheduler does (no sleep, no fixed wait).
fn spin_ns(ns: u64) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_nanos(ns) {
        std::hint::spin_loop();
    }
}

fn zones_named(trace: &atlas_profile::Trace, name: &str) -> Vec<(u64, u64)> {
    trace
        .events()
        .iter()
        .filter(|e| e.name == name)
        .filter_map(|e| match e.kind {
            EventKind::Zone { duration_ns } => Some((e.start_ns, duration_ns)),
            _ => None,
        })
        .collect()
}

#[test]
fn nested_zones_are_recorded_with_their_durations_inside_each_other() {
    let _turn = turn();
    let capture = Capture::start(1024).unwrap();
    {
        zone!("outer");
        spin_ns(200_000);
        {
            zone!("inner");
            spin_ns(300_000);
        }
    }
    let trace = capture.finish();
    let (outer, inner) = (zones_named(&trace, "outer"), zones_named(&trace, "inner"));
    assert_eq!((outer.len(), inner.len()), (1, 1));
    assert!(inner[0].1 >= 300_000, "inner lasted {} ns", inner[0].1);
    assert!(outer[0].1 >= inner[0].1 + 200_000);
    assert!(outer[0].0 <= inner[0].0, "the outer zone starts first");
    assert!(
        inner[0].0 + inner[0].1 <= outer[0].0 + outer[0].1,
        "the inner zone ends inside the outer one"
    );
}

#[test]
fn nothing_is_recorded_outside_a_capture() {
    let _turn = turn();
    {
        zone!("before");
        counter!("before_counter", 1);
        frame_mark!();
    }
    let capture = Capture::start(64).unwrap();
    let trace = capture.finish();
    assert!(trace.events().is_empty(), "{:?}", trace.events());
    {
        zone!("after");
    }
    let again = Capture::start(64).unwrap().finish();
    assert!(again.events().is_empty());
}

#[test]
fn zones_from_several_threads_keep_their_thread_and_their_name() {
    let _turn = turn();
    let capture = Capture::start(1024).unwrap();
    let workers: Vec<_> = (0..3)
        .map(|i| {
            std::thread::Builder::new()
                .name(format!("worker-{i}"))
                .spawn(|| {
                    for _ in 0..5 {
                        zone!("work");
                    }
                })
                .unwrap()
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
    let trace = capture.finish();
    let work: Vec<_> = trace.events().iter().filter(|e| e.name == "work").collect();
    assert_eq!(work.len(), 15);
    let mut threads: Vec<u32> = work.iter().map(|e| e.thread).collect();
    threads.sort_unstable();
    threads.dedup();
    assert_eq!(threads.len(), 3, "three different threads");
    let json = trace.to_chrome_json();
    for i in 0..3 {
        assert!(json.contains(&format!("\"name\":\"worker-{i}\"")), "{json}");
    }
}

#[test]
fn a_full_buffer_drops_and_counts_instead_of_growing() {
    let _turn = turn();
    let capture = Capture::start(10).unwrap();
    for _ in 0..25 {
        zone!("burst");
    }
    let trace = capture.finish();
    assert_eq!(zones_named(&trace, "burst").len(), 10);
    assert_eq!(trace.dropped(), 15);
}

#[test]
fn only_one_capture_runs_at_a_time_and_a_new_one_starts_after_finish() {
    let _turn = turn();
    let first = Capture::start(8).unwrap();
    let error = Capture::start(8).unwrap_err().to_string();
    assert!(error.contains("PROFILE-0002"), "{error}");
    drop(first.finish());
    drop(Capture::start(8).unwrap().finish());
}

#[test]
fn dropping_a_capture_stops_it() {
    let _turn = turn();
    drop(Capture::start(8).unwrap());
    drop(Capture::start(8).unwrap().finish());
}

#[test]
fn counters_and_frame_marks_are_recorded() {
    let _turn = turn();
    let capture = Capture::start(64).unwrap();
    counter!("entities", 100_u32);
    frame_mark!();
    counter!("entities", 250_usize);
    frame_mark!();
    let trace = capture.finish();
    let values: Vec<f64> = trace
        .events()
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Counter { value } if e.name == "entities" => Some(value),
            _ => None,
        })
        .collect();
    assert_eq!(values, [100.0, 250.0]);
    assert_eq!(trace.frames(), 2);
}

#[test]
fn zone_stats_aggregate_by_name_with_the_longest_total_first() {
    let _turn = turn();
    let capture = Capture::start(64).unwrap();
    for _ in 0..3 {
        zone!("quick");
    }
    {
        zone!("slow");
        spin_ns(400_000);
    }
    let stats = capture.finish().zone_stats();
    assert_eq!(stats[0].name, "slow");
    assert_eq!(stats[1].name, "quick");
    assert_eq!((stats[1].count, stats[0].count), (3, 1));
    assert!(stats[0].total_ns >= 400_000 && stats[0].max_ns == stats[0].total_ns);
}

#[test]
fn the_chrome_export_is_well_formed_and_escapes_names() {
    let _turn = turn();
    let capture = Capture::start(64).unwrap();
    {
        zone!("with \"quotes\" and \\ backslash");
    }
    counter!("c", f64::NAN);
    frame_mark!();
    let json = capture.finish().to_chrome_json();
    assert!(json.starts_with("{\"displayTimeUnit\":\"ms\",\"traceEvents\":["));
    assert!(json.ends_with("]}"));
    assert!(
        json.contains("\\\"quotes\\\"") && json.contains("\\\\ backslash"),
        "{json}"
    );
    assert!(
        json.contains("\"ph\":\"X\"")
            && json.contains("\"ph\":\"C\"")
            && json.contains("\"ph\":\"i\"")
    );
    assert!(
        json.contains("\"args\":{\"c\":0}"),
        "a non-finite counter exports as 0: {json}"
    );
    // Braces and brackets balance outside of strings.
    let (mut depth, mut in_string, mut escaped) = (0_i32, false, false);
    for c in json.chars() {
        if in_string {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_string = false,
                _ => {}
            }
        } else {
            match c {
                '"' => in_string = true,
                '{' | '[' => depth += 1,
                '}' | ']' => depth -= 1,
                _ => {}
            }
            assert!(depth >= 0, "unbalanced: {json}");
        }
    }
    assert_eq!(depth, 0, "{json}");
}

/// Prints the cost of a zone; run with `--release --nocapture --ignored`.
#[test]
#[ignore = "a measurement, not a check"]
fn measure_the_cost_of_a_zone() {
    let _turn = turn();
    let started = std::time::Instant::now();
    for _ in 0..N {
        zone!("idle");
    }
    let idle = started.elapsed();
    let capture = Capture::start(N as usize).unwrap();
    let started = std::time::Instant::now();
    for _ in 0..N {
        zone!("recorded");
    }
    let recorded = started.elapsed();
    let trace = capture.finish();
    println!(
        "zone cost: {:.1} ns without a capture, {:.1} ns recording ({} events kept)",
        idle.as_nanos() as f64 / f64::from(N),
        recorded.as_nanos() as f64 / f64::from(N),
        trace.events().len()
    );
}

#[test]
fn zone_tree_nests_per_thread() {
    let _turn = turn();
    let capture = Capture::start(1024).unwrap();
    let worker = std::thread::Builder::new()
        .name("tree-worker".to_owned())
        .spawn(|| {
            zone!("job");
            zone!("job.step", ());
        })
        .unwrap();
    {
        zone!("frame");
        for _ in 0..2 {
            zone!("pass");
            zone!("pass.inner", spin_ns(100_000));
        }
    }
    worker.join().unwrap();
    let trace = capture.finish();
    let tree = trace.zone_tree();
    let rows: Vec<(&str, u16, u64)> = tree
        .iter()
        .map(|n| (n.path.as_str(), n.depth, n.count))
        .collect();
    let main: Vec<_> = rows.iter().filter(|r| r.0.starts_with("frame")).collect();
    assert_eq!(
        main,
        [
            &("frame", 0, 1),
            &("frame/pass", 1, 2),
            &("frame/pass/pass.inner", 2, 2)
        ]
    );
    assert!(rows.contains(&("job", 0, 1)) && rows.contains(&("job/job.step", 1, 1)));
    let threads: Vec<u32> = tree.iter().map(|n| n.thread).collect();
    let frame_thread = tree[tree.iter().position(|n| n.path == "frame").unwrap()].thread;
    let job_thread = tree[tree.iter().position(|n| n.path == "job").unwrap()].thread;
    assert_ne!(frame_thread, job_thread, "one tree per thread: {threads:?}");
    let pass = tree.iter().find(|n| n.path == "frame/pass").unwrap();
    assert!(pass.total_ns >= 200_000 && pass.self_ns < pass.total_ns);
    assert!(trace.breakdown(1).contains("tree-worker"));
}

#[test]
fn a_drain_hands_over_what_was_recorded_and_keeps_recording() {
    let _turn = turn();
    let capture = Capture::start(4).unwrap();
    for _ in 0..6 {
        zone!("first");
    }
    let first = capture.drain();
    assert_eq!(
        (zones_named(&first, "first").len(), first.dropped()),
        (4, 2)
    );
    for _ in 0..3 {
        zone!("second");
    }
    let second = capture.finish();
    assert!(zones_named(&second, "first").is_empty(), "drained once");
    assert_eq!(
        (zones_named(&second, "second").len(), second.dropped()),
        (3, 0)
    );
}
