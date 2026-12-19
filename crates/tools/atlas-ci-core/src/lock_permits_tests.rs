use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::lock::{acquire, acquire_as, now_secs, state, Config, Owner, State};
use crate::lock_permits::{
    base_of, count_path, find_token, parse_count, permit_count, permit_path, write_count, Presence,
};
use crate::lock_queue::{seats, yield_turn, Priority, Seat, Waiter};
use crate::locked::{holder_env, status_report};
use crate::test_support::{wait_until, Fixture, DEADLINE};

fn config(fixture: &Fixture, wait: Duration) -> Config {
    Config {
        path: fixture.root().join("lock"),
        wait,
        poll: Duration::from_millis(5),
        stale_after: Duration::from_hours(1),
        permits: None,
        started_at: |_| None,
        machine: crate::machine_room::Machine::unlimited(),
    }
}

fn short(fixture: &Fixture) -> Config {
    config(fixture, Duration::from_millis(300))
}

fn record(pid: u32, token: u128, command: &str) -> Owner {
    Owner {
        pid,
        started: now_secs(),
        token,
        command: command.to_string(),
    }
}

fn holder_of(path: &Path) -> Option<u32> {
    match state(path) {
        State::Held(owner) => Some(owner.pid),
        _ => None,
    }
}

#[test]
fn permits_file_missing_means_one() {
    let fixture = Fixture::new();
    let base = fixture.root().join("lock");
    assert_eq!(permit_count(&base, None), 1, "no count file");
    assert_eq!(count_path(&base), fixture.root().join("lock.permits"));
    for (text, count) in [
        ("3\n", 3),
        ("  2 ", 2),
        ("x", 1),
        ("0", 1),
        ("5", 1),
        ("", 1),
        ("4", 4),
        ("1", 1),
    ] {
        fs::write(count_path(&base), text).unwrap();
        assert_eq!(permit_count(&base, None), count, "file '{text}'");
    }
    fs::write(count_path(&base), "3").unwrap();
    assert_eq!(permit_count(&base, Some(2)), 2, "the environment wins");
    assert_eq!(parse_count("4"), Some(4));
    assert_eq!(parse_count("5"), None);
    assert_eq!(parse_count("0"), None);
    let env = Config::from_env(&|name| (name == "ATLAS_LOCK_PERMITS").then(|| "2".into())).unwrap();
    assert_eq!(env.permits, Some(2));
    let bad = Config::from_env(&|name| (name == "ATLAS_LOCK_PERMITS").then(|| "9".into())).unwrap();
    assert_eq!(
        bad.permits, None,
        "an unusable override leaves the file in charge"
    );
    // `atlas-ci lock --permits N` writes the file; N outside 1 to 4 is refused.
    write_count(&base, 2).unwrap();
    assert_eq!(fs::read_to_string(count_path(&base)).unwrap().trim(), "2");
    assert!(write_count(&base, 0).is_err());
    assert!(write_count(&base, 5).is_err());
    assert_eq!(permit_count(&base, None), 2);
}

#[test]
fn permit_files_are_named_after_the_lock() {
    let base = PathBuf::from("/t/atlas-build.lock");
    assert_eq!(permit_path(&base, 0), base);
    assert_eq!(
        permit_path(&base, 1),
        PathBuf::from("/t/atlas-build.lock.p1")
    );
    assert_eq!(
        permit_path(&base, 3),
        PathBuf::from("/t/atlas-build.lock.p3")
    );
    assert_eq!(base_of(&permit_path(&base, 2)), base);
    assert_eq!(base_of(&base), base);
    assert_eq!(base_of(&PathBuf::from("/t/x.px")), PathBuf::from("/t/x.px"));
}

#[test]
fn one_permit_behaves_as_before() {
    let fixture = Fixture::new();
    let cfg = short(&fixture);
    let guard = acquire(&cfg, &|_| true, "first", &mut Vec::new()).unwrap();
    assert_eq!(
        guard.path(),
        cfg.path.as_path(),
        "permit 0 is the lock file"
    );
    let error = acquire(&cfg, &|_| true, "second", &mut Vec::new()).unwrap_err();
    assert!(error.contains("timed out"), "{error}");
    assert!(!permit_path(&cfg.path, 1).exists(), "no second permit");
    drop(guard);
    assert_eq!(state(&cfg.path), State::Free);
}

#[test]
fn two_permits_let_two_builds_run() {
    let fixture = Fixture::new();
    let cfg = short(&fixture);
    write_count(&cfg.path, 2).unwrap();
    let first = acquire(&cfg, &|_| true, "first", &mut Vec::new()).unwrap();
    let second = acquire(&cfg, &|_| true, "second", &mut Vec::new()).unwrap();
    assert_eq!(first.path(), cfg.path.as_path());
    assert_eq!(second.path(), permit_path(&cfg.path, 1).as_path());
    assert!(matches!(state(&cfg.path), State::Held(o) if o.command == "first"));
    assert!(matches!(state(&permit_path(&cfg.path, 1)), State::Held(o) if o.command == "second"));
    drop(second);
    assert_eq!(state(&permit_path(&cfg.path, 1)), State::Free);
    assert!(
        matches!(state(&cfg.path), State::Held(_)),
        "the other permit stays"
    );
}

#[test]
fn a_third_build_waits_for_a_permit() {
    let fixture = Fixture::new();
    let cfg = short(&fixture);
    write_count(&cfg.path, 2).unwrap();
    let first = acquire(&cfg, &|_| true, "first", &mut Vec::new()).unwrap();
    let second = acquire(&cfg, &|_| true, "second", &mut Vec::new()).unwrap();
    let mut said = Vec::new();
    let error = acquire(&cfg, &|_| true, "third", &mut said).unwrap_err();
    assert!(error.contains("timed out"), "{error}");
    assert!(String::from_utf8(said)
        .unwrap()
        .contains("waiting for the Atlas build lock"));
    assert!(
        !permit_path(&cfg.path, 2).exists(),
        "never a permit above the count"
    );
    drop(first);
    let third = acquire(&cfg, &|_| true, "third", &mut Vec::new()).unwrap();
    assert_eq!(third.path(), cfg.path.as_path(), "the lowest free permit");
    drop(second);
    // A permit held above a lowered count still occupies the machine.
    write_count(&cfg.path, 1).unwrap();
    fs::write(permit_path(&cfg.path, 2), record(7, 7, "old").render()).unwrap();
    drop(third);
    assert!(acquire(&cfg, &|_| true, "fourth", &mut Vec::new()).is_err());
}

#[test]
fn queue_order_holds_with_permits() {
    let fixture = Fixture::new();
    let cfg = short(&fixture);
    write_count(&cfg.path, 2).unwrap();
    fs::write(&cfg.path, record(70, 70, "holder").render()).unwrap();
    // One permit free and one normal seat ahead: this waiter must not take it.
    let ahead = Seat {
        ticket: 1,
        ..Seat::new(55, Priority::Normal, "earlier")
    };
    let seat = Waiter::take_seat(&cfg.path, &ahead).unwrap();
    assert!(acquire(&cfg, &|_| true, "later", &mut Vec::new()).is_err());
    assert_eq!(state(&permit_path(&cfg.path, 1)), State::Free);
    // Two permits free and one seat ahead: the waiter goes, on the lowest free permit.
    fs::remove_file(&cfg.path).unwrap();
    let guard = acquire(&cfg, &|_| true, "later", &mut Vec::new()).unwrap();
    assert_eq!(guard.path(), cfg.path.as_path());
    drop(guard);
    drop(seat);
    // A low-priority seat is behind a normal waiter, never ahead of it.
    fs::write(&cfg.path, record(70, 70, "holder").render()).unwrap();
    let low = Seat {
        ticket: 1,
        ..Seat::new(56, Priority::Low, "nightly")
    };
    let _low = Waiter::take_seat(&cfg.path, &low).unwrap();
    let guard = acquire(&cfg, &|_| true, "normal", &mut Vec::new()).unwrap();
    assert_eq!(guard.path(), permit_path(&cfg.path, 1).as_path());
}

#[test]
fn stale_permit_is_taken_over() {
    let fixture = Fixture::new();
    let cfg = short(&fixture);
    write_count(&cfg.path, 2).unwrap();
    let live = record(70, 70, "live");
    fs::write(&cfg.path, live.render()).unwrap();
    fs::write(
        permit_path(&cfg.path, 1),
        record(4_000_000, 8, "dead").render(),
    )
    .unwrap();
    let mut said = Vec::new();
    let guard = acquire(&cfg, &|pid| pid != 4_000_000, "next", &mut said).unwrap();
    let said = String::from_utf8(said).unwrap();
    assert!(said.contains("process 4000000 is gone"), "{said}");
    assert_eq!(guard.path(), permit_path(&cfg.path, 1).as_path());
    assert_eq!(state(&cfg.path), State::Held(live), "the live permit stays");
}

#[test]
fn children_get_the_permit_file() {
    let fixture = Fixture::new();
    let cfg = short(&fixture);
    write_count(&cfg.path, 2).unwrap();
    fs::write(&cfg.path, record(70, 70, "other").render()).unwrap();
    let guard = acquire(&cfg, &|_| true, "mine", &mut Vec::new()).unwrap();
    let env = holder_env(&guard);
    let get = |name: &str| {
        env.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.clone())
    };
    assert_eq!(get("ATLAS_LOCK_HELD").as_deref(), Some("1"));
    assert_eq!(
        get("ATLAS_LOCK_TOKEN"),
        Some(guard.owner().token.to_string())
    );
    let file = get("ATLAS_LOCK_FILE").map(PathBuf::from);
    assert_eq!(file, Some(permit_path(&cfg.path, 1)));
    // A child reading that file finds the queue and the permits of the same lock.
    let child =
        Config::from_env(&|name| (name == "ATLAS_LOCK_FILE").then(|| get(name)).flatten()).unwrap();
    assert_eq!(base_of(&child.path), cfg.path);
    assert_eq!(
        find_token(&base_of(&child.path), guard.owner().token).map(|(p, _)| p),
        Some(permit_path(&cfg.path, 1))
    );
}

#[test]
fn nightly_yields_its_own_permit() {
    const NIGHTLY: u32 = 500; // fixed: a fake process id (the `locked` parent)
    const NIGHTLY_SELF: u32 = 501; // fixed: the nightly's own fake process id
    const GATE: u32 = 600; // fixed: a fake process id
    const TOKEN: u128 = 9; // fixed: the token the parent hands the nightly
    let fixture = Fixture::new();
    let cfg = config(&fixture, DEADLINE);
    write_count(&cfg.path, 2).unwrap();
    let other = record(70, 70, "another build");
    let nightly = record(NIGHTLY, TOKEN, "atlas-ci locked -- atlas-ci nightly");
    fs::write(&cfg.path, other.render()).unwrap();
    fs::write(permit_path(&cfg.path, 1), nightly.render()).unwrap();
    // The nightly's child knows its permit file, as `atlas-ci locked` hands it down.
    let child_cfg = Config {
        path: permit_path(&cfg.path, 1),
        ..cfg.clone()
    };
    let (held_tx, held_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let gate_cfg = cfg.clone();
    let gate = thread::spawn(move || {
        let guard = acquire_as(
            &gate_cfg,
            &|_| true,
            record(GATE, 1, "atlas-ci run"),
            Priority::Normal,
            &mut Vec::new(),
        );
        assert!(guard.is_ok(), "{guard:?}");
        let _ = held_tx.send(guard.as_ref().map(|g| g.path().to_path_buf()).ok());
        let _ = release_rx.recv();
        drop(guard);
    });
    wait_until("the gate to queue", &|| {
        seats(&cfg.path, &|_| true).iter().any(|s| s.pid == GATE)
    });
    let yield_cfg = child_cfg.clone();
    let yielder = thread::spawn(move || {
        yield_turn(
            &yield_cfg,
            &|_| true,
            TOKEN,
            NIGHTLY_SELF,
            "atlas-ci nightly",
            &mut Vec::new(),
        )
    });
    let gate_path = held_rx.recv_timeout(DEADLINE).unwrap();
    assert_eq!(
        gate_path,
        Some(permit_path(&cfg.path, 1)),
        "the nightly's permit"
    );
    assert_eq!(
        state(&cfg.path),
        State::Held(other.clone()),
        "never the other build's"
    );
    let _ = release_tx.send(());
    gate.join().unwrap();
    assert_eq!(yielder.join().unwrap(), Ok(true));
    assert_eq!(state(&cfg.path), State::Held(other));
    assert_eq!(holder_of(&permit_path(&cfg.path, 1)), Some(NIGHTLY));
    // With a free permit the waiter needs no yield.
    fs::remove_file(&cfg.path).unwrap();
    let _waiter = Waiter::register(&cfg.path, GATE + 1).unwrap();
    let kept = yield_turn(
        &child_cfg,
        &|_| true,
        TOKEN,
        NIGHTLY_SELF,
        "atlas-ci nightly",
        &mut Vec::new(),
    );
    assert_eq!(kept, Ok(false));
}

#[test]
fn lock_status_lists_every_permit_and_the_count() {
    let fixture = Fixture::new();
    let cfg = short(&fixture);
    write_count(&cfg.path, 2).unwrap();
    fs::write(
        permit_path(&cfg.path, 1),
        record(70, 70, "second build").render(),
    )
    .unwrap();
    let _waiter = Waiter::register(&cfg.path, 77).unwrap();
    let report = status_report(&cfg, &|_| true, now_secs(), false).unwrap();
    let text = report.lines().join("\n");
    assert!(text.contains("permits: 2"), "{text}");
    assert!(text.contains("permit 0: free"), "{text}");
    assert!(
        text.contains("permit 1: held by \"second build\" (pid 70)"),
        "{text}"
    );
    assert!(text.contains("queue: 1"), "{text}");
}

#[test]
fn the_lowest_free_permit_is_below_the_count() {
    let fixture = Fixture::new();
    let base = fixture.root().join("lock");
    fs::write(&base, record(70, 70, "holder").render()).unwrap();
    let slots = crate::lock_permits::permits(&base);
    assert_eq!(crate::lock_permits::lowest_free(&slots, 1), None);
    assert_eq!(crate::lock_permits::lowest_free(&slots, 2), Some(1));
    assert_eq!(crate::lock_permits::free_count(&slots, 1), 0);
    assert_eq!(crate::lock_permits::free_count(&slots, 3), 2);
}

#[test]
fn another_holder_of_a_permit_is_seen_and_our_own_is_not() {
    let fixture = Fixture::new();
    let base = fixture.root().join("lock");
    fs::write(&base, record(70, 70, "this run").render()).unwrap();
    let slots = crate::lock_permits::permits(&base);
    assert_eq!(crate::lock_permits::others_holding(&slots, Some(70)), 0);
    assert_eq!(crate::lock_permits::others_holding(&slots, None), 1);
    fs::write(
        permit_path(&base, 1),
        record(80, 80, "other build").render(),
    )
    .unwrap();
    let slots = crate::lock_permits::permits(&base);
    assert_eq!(crate::lock_permits::others_holding(&slots, Some(70)), 1);
    fs::write(permit_path(&base, 2), "not a record").unwrap();
    let slots = crate::lock_permits::permits(&base);
    assert_eq!(crate::lock_permits::others_holding(&slots, Some(70)), 2);
}

#[test]
fn a_waiting_request_holds_no_permit() {
    let fixture = Fixture::new();
    let mut cfg = short(&fixture);
    // Room for two builds by threads, but no memory for a second one beside the first.
    cfg.machine = crate::machine_room::Machine {
        threads: 12,
        jobs: 6,
        build_bytes: 1,
        reserve_bytes: 0,
        free_memory: || Some(0),
    };
    write_count(&cfg.path, 2).unwrap();
    let first = acquire(&cfg, &|_| true, "atlas-ci run --tier t2", &mut Vec::new()).unwrap();
    let mut said = Vec::new();
    let error = acquire(&cfg, &|_| true, "atlas-ci run --tier t1", &mut said).unwrap_err();
    let said = String::from_utf8(said).unwrap();
    assert!(said.contains("waiting for memory"), "{said}");
    assert_eq!(
        state(&permit_path(&cfg.path, 1)),
        State::Free,
        "a request held back by the machine never takes the free permit"
    );
    // The timeout names who holds the lock and what it runs.
    assert!(error.contains("timed out"), "{error}");
    assert!(error.contains("\"atlas-ci run --tier t2\""), "{error}");
    assert!(
        error.contains(&format!("pid {}", std::process::id())),
        "{error}"
    );
    drop(first);
}

#[test]
fn the_default_wait_is_one_hour() {
    let cfg = Config::from_env(&|_| None).unwrap();
    assert_eq!(cfg.wait, Duration::from_hours(1));
}

/// The owner says where they are (`atlas-ci lock --owner away|here`); nothing guesses it. Two
/// builds at once finish 1.7 times the work of one after another, a third adds nothing
/// (measured 2026-12-19).
#[test]
fn the_owner_switch_gives_two_permits_away_and_one_here() {
    let fixture = Fixture::new();
    let base = fixture.root().join("lock");
    for (word, count) in [("away", 2), ("here", 1)] {
        let presence = Presence::parse(word).unwrap();
        presence.write(&base).unwrap();
        assert_eq!(permit_count(&base, None), count, "{word}");
        assert_eq!(presence.permits(), count);
    }
    for bad in ["", "Away", "2", "home"] {
        let message = Presence::parse(bad).unwrap_err();
        assert!(message.contains("away or here"), "{message}");
    }
}
