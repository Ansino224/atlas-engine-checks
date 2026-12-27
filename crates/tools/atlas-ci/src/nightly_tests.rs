use std::fs;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::lock::{acquire_as, now_secs, state, Config, Owner, State};
use crate::lock_queue::{seats, yield_turn, yielding_note, Priority, Waiter};
use crate::nightly::{run_legs, Entry, Leg, LEGS};
use crate::test_support::{wait_until, Fixture, DEADLINE};

const THREE: &[Entry] = &[
    Entry {
        heading: "one",
        name: "first",
        leg: Leg::Command("x", &[]),
    },
    Entry {
        heading: "two",
        name: "second",
        leg: Leg::Command("y", &[]),
    },
    Entry {
        heading: "three",
        name: "third",
        leg: Leg::Command("z", &[]),
    },
];

fn run(passes: [bool; 3]) -> (bool, Vec<String>, String) {
    let mut ran = Vec::new();
    let mut out = Vec::new();
    let mut gaps = 0;
    let report = run_legs(
        THREE,
        &mut |entry, out| {
            ran.push(entry.name.to_string());
            let _ = writeln!(out, "output of {}", entry.name);
            passes[ran.len() - 1]
        },
        &mut |_| {
            gaps += 1;
            true
        },
        &mut out,
    );
    assert_eq!(
        gaps, 2,
        "the lock is yielded between legs, not after the last"
    );
    (report.failed(), ran, String::from_utf8(out).unwrap())
}

#[test]
fn all_legs_passing_ends_with_nightly_passed() {
    let (failed, ran, out) = run([true, true, true]);
    assert!(!failed);
    assert_eq!(ran, ["first", "second", "third"]);
    assert!(out.starts_with("== one ==\noutput of first\n== two ==\n"));
    assert!(out.ends_with("nightly passed\n"));
}

#[test]
fn a_failing_leg_does_not_stop_the_others_and_is_named() {
    let (failed, ran, out) = run([false, true, false]);
    assert!(failed);
    assert_eq!(ran.len(), 3, "every leg runs");
    assert!(out.ends_with("nightly FAILED: first, third\n"));
    assert!(!out.contains("nightly passed"));
}

#[test]
fn the_real_legs_are_the_three_of_the_script_in_order() {
    let names: Vec<_> = LEGS.iter().map(|e| (e.heading, e.name)).collect();
    assert_eq!(
        names,
        [
            ("benchmarks", "bench"),
            ("build time", "build-time"),
            ("coverage", "coverage")
        ]
    );
    assert!(matches!(
        LEGS[2].leg,
        Leg::Command("coverage", ["--floor", "85"])
    ));
}

// The build lock between the legs. Process ids are fake (the liveness test says every one is
// alive), so a nightly and a merge gate can be two threads of this test.

const NIGHTLY_PID: u32 = 500; // fixed: a fake process id (the `locked` parent)
const NIGHTLY_SELF: u32 = 501; // fixed: the nightly's own fake process id
const GATE_PID: u32 = 600; // fixed: a fake process id
const TOKEN: u128 = 9; // fixed: the token the parent hands the nightly

fn config(fixture: &Fixture) -> Config {
    Config {
        path: fixture.root().join("lock"),
        wait: DEADLINE,
        poll: Duration::from_millis(5),
        stale_after: Duration::from_hours(1),
        permits: None,
        started_at: |_| None,
        machine: crate::machine_room::Machine::unlimited(),
    }
}

fn nightly_record() -> Owner {
    Owner {
        pid: NIGHTLY_PID,
        started: now_secs(),
        token: TOKEN,
        command: "atlas-ci locked -- atlas-ci nightly".to_string(),
    }
}

fn gate_record() -> Owner {
    Owner {
        pid: GATE_PID,
        started: now_secs(),
        token: 1,
        command: "atlas-ci run".to_string(),
    }
}

fn gate_queued(cfg: &Config) -> bool {
    seats(&cfg.path, &|_| true)
        .iter()
        .any(|s| s.pid == GATE_PID)
}

fn holder_pid(cfg: &Config) -> Option<u32> {
    match state(&cfg.path) {
        State::Held(owner) => Some(owner.pid),
        _ => None,
    }
}

fn nightly_yield(cfg: &Config) -> Result<bool, String> {
    yield_turn(
        cfg,
        &|_| true,
        TOKEN,
        NIGHTLY_SELF,
        "atlas-ci nightly",
        &mut Vec::new(),
    )
}

/// A merge gate that queues for the lock, says when it holds it, and releases on `release`.
fn spawn_gate(
    cfg: &Config,
    held: mpsc::Sender<()>,
    release: mpsc::Receiver<()>,
) -> thread::JoinHandle<()> {
    let cfg = cfg.clone();
    thread::spawn(move || {
        let guard = acquire_as(
            &cfg,
            &|_| true,
            gate_record(),
            Priority::Normal,
            &mut Vec::new(),
        );
        assert!(guard.is_ok(), "the gate gets the lock: {guard:?}");
        let _ = held.send(());
        let _ = release.recv();
        drop(guard);
    })
}

#[test]
fn nightly_yields_to_waiting_merge_gate() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    fs::write(&cfg.path, nightly_record().render()).unwrap();
    let (held_tx, held_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate = spawn_gate(&cfg, held_tx, release_rx);
    wait_until("the gate to queue", &|| gate_queued(&cfg));
    let yield_cfg = cfg.clone();
    let nightly = thread::spawn(move || nightly_yield(&yield_cfg));
    held_rx
        .recv_timeout(DEADLINE)
        .expect("the gate takes the lock while the nightly yields");
    assert_eq!(holder_pid(&cfg), Some(GATE_PID));
    wait_until("the nightly's yielding seat", &|| {
        yielding_note(&cfg.path, &|_| true).is_some()
    });
    let note = yielding_note(&cfg.path, &|_| true).unwrap_or_default();
    assert!(
        note.contains("atlas-ci nightly") && note.contains("501"),
        "{note}"
    );
    let _ = release_tx.send(());
    gate.join().unwrap();
    assert_eq!(nightly.join().unwrap(), Ok(true));
}

#[test]
fn nightly_keeps_the_lock_without_a_higher_waiter() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    let record = nightly_record();
    fs::write(&cfg.path, record.render()).unwrap();
    assert_eq!(nightly_yield(&cfg), Ok(false));
    assert_eq!(state(&cfg.path), State::Held(record.clone()));
    // Another long run waiting at low priority is no reason to yield.
    let low = crate::lock_queue::Seat::new(GATE_PID + 1, Priority::Low, "atlas-ci nightly");
    let low_seat = Waiter::take_seat(&cfg.path, &low).unwrap();
    assert_eq!(nightly_yield(&cfg), Ok(false));
    assert_eq!(state(&cfg.path), State::Held(record.clone()));
    drop(low_seat);
    // A lock of another token is never yielded, even with a waiter.
    let _waiter = Waiter::register(&cfg.path, GATE_PID).unwrap();
    let mut said = Vec::new();
    let other = yield_turn(
        &cfg,
        &|_| true,
        TOKEN + 1,
        NIGHTLY_SELF,
        "atlas-ci nightly",
        &mut said,
    );
    assert_eq!(other, Ok(false));
    assert_eq!(state(&cfg.path), State::Held(record));
    assert!(said.is_empty());
}

type Gate = (thread::JoinHandle<()>, thread::JoinHandle<()>);

#[test]
fn merge_gate_waits_at_most_one_nightly_step() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    fs::write(&cfg.path, nightly_record().render()).unwrap();
    let events = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut gate: Option<Gate> = None;
    let mut out = Vec::new();
    let report = run_legs(
        THREE,
        &mut |entry, _| {
            events.lock().unwrap().push(entry.name.to_string());
            if entry.name == "first" {
                // A merge gate starts waiting while the first leg runs.
                let (held_tx, held_rx) = mpsc::channel();
                let (release_tx, release_rx) = mpsc::channel();
                let handle = spawn_gate(&cfg, held_tx, release_rx);
                let log = Arc::clone(&events);
                let watcher = thread::spawn(move || {
                    if held_rx.recv_timeout(DEADLINE).is_ok() {
                        log.lock().unwrap().push("gate".to_string());
                    }
                    let _ = release_tx.send(());
                });
                gate = Some((handle, watcher));
                wait_until("the gate to queue", &|| gate_queued(&cfg));
            }
            true
        },
        &mut |_| nightly_yield(&cfg).is_ok(),
        &mut out,
    );
    if let Some((handle, watcher)) = gate {
        handle.join().unwrap();
        watcher.join().unwrap();
    }
    assert!(!report.failed());
    assert_eq!(
        *events.lock().unwrap(),
        ["first", "gate", "second", "third"]
    );
}

#[test]
fn nightly_reacquires_after_gate_and_continues() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    let record = nightly_record();
    fs::write(&cfg.path, record.render()).unwrap();
    let (held_tx, held_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate = spawn_gate(&cfg, held_tx, release_rx);
    wait_until("the gate to queue", &|| gate_queued(&cfg));
    let yield_cfg = cfg.clone();
    let nightly = thread::spawn(move || nightly_yield(&yield_cfg));
    held_rx.recv_timeout(DEADLINE).unwrap();
    let _ = release_tx.send(());
    gate.join().unwrap();
    assert_eq!(nightly.join().unwrap(), Ok(true));
    // The record is the one the parent wrote, so the parent's guard still releases it.
    assert_eq!(state(&cfg.path), State::Held(record));
    assert!(
        seats(&cfg.path, &|_| true).is_empty(),
        "no seat is left behind"
    );
    assert_eq!(yielding_note(&cfg.path, &|_| true), None);
}

#[test]
fn a_lock_lost_while_yielding_stops_the_remaining_legs() {
    let mut ran = Vec::new();
    let mut out = Vec::new();
    let report = run_legs(
        THREE,
        &mut |entry, _| {
            ran.push(entry.name);
            true
        },
        &mut |_| false,
        &mut out,
    );
    let out = String::from_utf8(out).unwrap();
    assert!(report.failed());
    assert_eq!(ran, ["first"]);
    assert!(out.ends_with("nightly FAILED: lock\n"), "{out}");
}
