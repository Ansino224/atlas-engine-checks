use std::collections::BTreeSet;
use std::fs;
use std::time::Duration;

use atlas_core::fuzz::mutations;

use crate::lock::{acquire, now_secs, state, Config, Owner, State};
use crate::lock_queue::{
    age_text, holder_facts, live_waiters, mark_long, my_turn, seats, status_line, waiter_path,
    waiter_pid, waiting_message, yielding_note, Priority, Seat, Throttle, Waiter,
};
use crate::locked::status_report;
use crate::test_support::Fixture;

fn holder(started: u64) -> Owner {
    Owner {
        pid: 4242,
        started,
        token: 7,
        command: "cargo test -p atlas-sim".to_string(),
    }
}

fn config(fixture: &Fixture) -> Config {
    Config {
        path: fixture.root().join("lock"),
        wait: Duration::from_millis(300),
        poll: Duration::from_millis(10),
        stale_after: Duration::from_hours(1),
        permits: None,
        started_at: |_| None,
        machine: crate::machine_room::Machine::unlimited(),
    }
}

#[test]
fn waiting_message_names_the_holder_command_and_pid() {
    let message = waiting_message(&holder(1000), 1010, 1);
    assert!(
        message.starts_with("waiting for the Atlas build lock"),
        "{message}"
    );
    assert!(message.contains("cargo test -p atlas-sim"), "{message}");
    assert!(message.contains("4242"), "{message}");
    assert!(!message.contains("queue"), "{message}");
}

#[test]
fn age_text_uses_seconds_minutes_and_hours() {
    assert_eq!(age_text(45), "45 s");
    assert_eq!(age_text(125), "2 min 05 s");
    assert_eq!(age_text(3725), "1 h 02 min");
}

#[test]
fn waiting_message_shows_the_age_and_marks_a_holder_over_twenty_minutes_as_long() {
    let young = waiting_message(&holder(1000), 1125, 1);
    assert!(young.contains("2 min 05 s"), "{young}");
    assert!(!young.contains("long"), "{young}");
    let at_limit = waiting_message(&holder(0), 1200, 1);
    assert!(
        !at_limit.contains("long"),
        "exactly twenty minutes is not over: {at_limit}"
    );
    let old = waiting_message(&holder(0), 1201, 1);
    assert!(old.contains("long"), "{old}");
    assert!(old.contains("20 min 01 s"), "{old}");
}

#[test]
fn waiting_message_shows_the_queue_length_when_two_or_more_wait() {
    assert!(!waiting_message(&holder(0), 5, 1).contains("queue"));
    assert!(waiting_message(&holder(0), 5, 2).contains("queue: 2"));
    assert!(waiting_message(&holder(0), 5, 5).contains("queue: 5"));
}

#[test]
fn a_stale_waiter_whose_pid_is_gone_is_not_counted() {
    let fixture = Fixture::new();
    let lock = fixture.root().join("lock");
    let _a = Waiter::register(&lock, 10).unwrap();
    let _b = Waiter::register(&lock, 11).unwrap();
    let _c = Waiter::register(&lock, 12).unwrap();
    fs::write(fixture.root().join("lock.wait-notanumber"), "x").unwrap();
    fs::write(fixture.root().join("other.wait-13"), "x").unwrap();
    assert_eq!(live_waiters(&lock, &|_| true), 3);
    assert_eq!(live_waiters(&lock, &|pid| pid != 11), 2);
}

#[test]
fn a_waiter_file_is_removed_when_the_waiter_is_dropped() {
    let fixture = Fixture::new();
    let lock = fixture.root().join("lock");
    let waiter = Waiter::register(&lock, 10).unwrap();
    assert!(waiter_path(&lock, 10).exists());
    drop(waiter);
    assert!(!waiter_path(&lock, 10).exists());
}

#[test]
fn waiting_message_is_repeated_at_most_every_thirty_seconds() {
    let mut throttle = Throttle::new(Duration::from_secs(30));
    assert!(
        throttle.due(Duration::ZERO),
        "the first message is always shown"
    );
    assert!(!throttle.due(Duration::from_secs(10)));
    assert!(!throttle.due(Duration::from_millis(29_999)));
    assert!(throttle.due(Duration::from_secs(30)));
    assert!(!throttle.due(Duration::from_secs(45)));
    assert!(throttle.due(Duration::from_mins(1)));
}

#[test]
fn a_waiting_acquire_names_the_holder_once_with_no_queue_for_one_waiter() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    fs::write(&cfg.path, holder(now_secs()).render()).unwrap();
    let mut said = Vec::new();
    let _ = acquire(&cfg, &|_| true, "next", &mut said);
    let said = String::from_utf8(said).unwrap();
    assert_eq!(
        said.matches("waiting for the Atlas build lock").count(),
        1,
        "{said}"
    );
    assert!(
        said.contains("cargo test -p atlas-sim") && said.contains("4242"),
        "{said}"
    );
    assert!(!said.contains("queue"), "one waiter is not a queue: {said}");
    assert_eq!(
        live_waiters(&cfg.path, &|_| true),
        0,
        "the waiter file is removed on exit"
    );
}

#[test]
fn lock_status_shows_the_same_facts() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    let now = now_secs();
    let owner = holder(now - 1300);
    fs::write(&cfg.path, owner.render()).unwrap();
    let _waiter = Waiter::register(&cfg.path, 77).unwrap();
    let report = status_report(&cfg, &|_| true, now, false).unwrap();
    let text = report.lines().join("\n");
    assert!(text.contains(&holder_facts(&owner, now)), "{text}");
    assert!(text.contains("long"), "{text}");
    assert!(text.contains("queue: 1"), "{text}");
    assert!(status_line(&owner, now, 0, false).contains(&holder_facts(&owner, now)));
    assert!(waiting_message(&owner, now, 1).contains(&holder_facts(&owner, now)));
    assert!(status_line(&owner, now, 0, true).contains("(stale)"));
    let free = Fixture::new();
    let free_report = status_report(&config(&free), &|_| true, now, false).unwrap();
    assert!(free_report.lines().join("\n").contains("free"));
}

#[test]
fn mutants_run_marks_its_lock_command_as_long() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    let guard = acquire(
        &cfg,
        &|_| true,
        "atlas-ci mutants --in-diff",
        &mut Vec::new(),
    )
    .unwrap();
    let path = cfg.path.to_string_lossy().to_string();
    let token = guard.owner().token.to_string();
    let get = |name: &str| match name {
        "ATLAS_LOCK_FILE" => Some(path.clone()),
        "ATLAS_LOCK_TOKEN" => Some(token.clone()),
        _ => None,
    };
    assert!(crate::lock_queue::mark_lock_as_long(&get));
    match state(&cfg.path) {
        State::Held(o) => {
            assert!(
                o.command.starts_with("atlas-ci mutants --in-diff"),
                "{}",
                o.command
            );
            assert!(o.command.contains("long mutation run"), "{}", o.command);
        }
        other => panic!("{other:?}"),
    }
    drop(guard);
    assert_eq!(
        state(&cfg.path),
        State::Free,
        "the marked lock is still released"
    );
}

#[test]
fn marking_a_lock_of_another_owner_does_nothing() {
    let fixture = Fixture::new();
    let lock = fixture.root().join("lock");
    let other = holder(now_secs());
    fs::write(&lock, other.render()).unwrap();
    assert!(!mark_long(&lock, Some(8), std::process::id(), "x"));
    assert_eq!(state(&lock), State::Held(other.clone()));
    assert!(mark_long(&lock, Some(7), 1, "(long mutation run)"));
    assert!(matches!(state(&lock), State::Held(o) if o.command.contains("long mutation run")));
}

/// A small deterministic generator for the property test (no dependency).
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13; // fixed: xorshift64 constants
        self.0 ^= self.0 >> 7; // fixed: xorshift64 constants
        self.0 ^= self.0 << 17; // fixed: xorshift64 constants
        self.0 % n
    }
}

#[test]
fn the_queue_length_equals_the_number_of_live_waiters_for_any_joins_and_leaves() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15); // fixed: a seed
    for _ in 0..30 {
        let fixture = Fixture::new();
        let lock = fixture.root().join("lock");
        let mut waiting: Vec<(u32, Waiter)> = Vec::new();
        let mut dead = BTreeSet::new();
        for _ in 0..40 {
            match rng.below(3) {
                0 => {
                    let pid = u32::try_from(rng.below(12)).unwrap() + 100;
                    if !waiting.iter().any(|(p, _)| *p == pid) {
                        waiting.push((pid, Waiter::register(&lock, pid).unwrap()));
                        dead.remove(&pid);
                    }
                }
                1 if !waiting.is_empty() => {
                    let at = usize::try_from(rng.below(waiting.len() as u64)).unwrap();
                    waiting.remove(at);
                }
                _ if !waiting.is_empty() => {
                    let at = usize::try_from(rng.below(waiting.len() as u64)).unwrap();
                    dead.insert(waiting[at].0);
                }
                _ => {}
            }
            let expected = waiting.iter().filter(|(p, _)| !dead.contains(p)).count();
            assert_eq!(live_waiters(&lock, &|pid| !dead.contains(&pid)), expected);
        }
    }
}

#[test]
fn damaged_lock_text_and_waiter_names_never_panic_the_status_or_the_message() {
    let sample = holder(1000).render();
    for bytes in mutations(sample.as_bytes(), 20_000) {
        let text = String::from_utf8_lossy(&bytes).to_string();
        if let Some(owner) = Owner::parse(&text) {
            let _ = waiting_message(&owner, 5, 3);
            let _ = status_line(&owner, u64::MAX, 2, true);
            let _ = holder_facts(&owner, 0);
        }
    }
    for bytes in mutations(b"atlas-build.lock.wait-4242", 20_000) {
        let name = String::from_utf8_lossy(&bytes).to_string();
        let _ = waiter_pid("atlas-build.lock", &name);
    }
    assert!(!age_text(u64::MAX).is_empty());
    for bytes in mutations(seat(1, Priority::Low, 5).render().as_bytes(), 20_000) {
        let _ = Seat::parse(4, &String::from_utf8_lossy(&bytes));
    }
}

fn seat(pid: u32, priority: Priority, ticket: u128) -> Seat {
    Seat {
        pid,
        priority,
        ticket,
        yielding: false,
        command: format!("command {pid}"),
    }
}

#[test]
fn equal_priority_waiters_keep_fifo_order() {
    let fixture = Fixture::new();
    let lock = fixture.root().join("lock");
    // Registered out of pid order: the ticket decides, and a low seat goes after every normal one.
    let _late = Waiter::take_seat(&lock, &seat(30, Priority::Normal, 300));
    let _low = Waiter::take_seat(&lock, &seat(10, Priority::Low, 100));
    let _early = Waiter::take_seat(&lock, &seat(40, Priority::Normal, 200));
    let line: Vec<u32> = seats(&lock, &|_| true).iter().map(|s| s.pid).collect();
    assert_eq!(line, [40, 30, 10]);
    let all = seats(&lock, &|_| true);
    assert!(my_turn(&all, &seat(40, Priority::Normal, 200)));
    assert!(!my_turn(&all, &seat(30, Priority::Normal, 300)));
    assert!(!my_turn(&all, &seat(10, Priority::Low, 100)));
    // Equal tickets fall back to the pid, so the order is total.
    assert!(my_turn(
        &[seat(5, Priority::Normal, 7), seat(6, Priority::Normal, 7)],
        &seat(5, Priority::Normal, 7)
    ));
    assert!(!my_turn(
        &[seat(5, Priority::Normal, 7), seat(6, Priority::Normal, 7)],
        &seat(6, Priority::Normal, 7)
    ));
    // A dead earlier waiter does not block the line.
    let line: Vec<u32> = seats(&lock, &|pid| pid != 40)
        .iter()
        .map(|s| s.pid)
        .collect();
    assert_eq!(line, [30, 10]);
    // A waiter file of the old format (only the pid) is a normal seat at the head of its class.
    fs::write(waiter_path(&lock, 77), "pid=77\n").unwrap();
    let old = seats(&lock, &|_| true);
    assert_eq!(old[0].pid, 77);
    assert_eq!(old[0].priority, Priority::Normal);
}

#[test]
fn a_later_waiter_does_not_barge_past_an_earlier_one_on_a_free_lock() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    let _first = Waiter::take_seat(&cfg.path, &seat(55, Priority::Normal, 1));
    let error = acquire(&cfg, &|_| true, "later", &mut Vec::new()).unwrap_err();
    assert!(error.contains("timed out"), "{error}");
    assert_eq!(state(&cfg.path), State::Free);
}

#[test]
fn stale_lock_takeover_unchanged() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    let dead = Owner {
        pid: 4_000_000,
        ..holder(now_secs())
    };
    fs::write(&cfg.path, dead.render()).unwrap();
    // A yielding nightly's seat (low priority) does not stop a normal waiter from taking over.
    let _nightly = Waiter::take_seat(
        &cfg.path,
        &Seat {
            yielding: true,
            ..seat(12, Priority::Low, 1)
        },
    );
    let mut said = Vec::new();
    let guard = acquire(&cfg, &|pid| pid != 4_000_000, "gate", &mut said).unwrap();
    let said = String::from_utf8(said).unwrap();
    assert!(
        said.contains("taking over a stale Atlas build lock (process 4000000 is gone)"),
        "{said}"
    );
    assert_eq!(guard.owner().command, "gate");
    // The status of a held lock with a yielding seat names the holder, then the queue with the note.
    let note = yielding_note(&cfg.path, &|_| true).unwrap_or_default();
    assert_eq!(note, "yielding: \"command 12\" (pid 12)");
    let report = status_report(&cfg, &|_| true, now_secs(), false).unwrap();
    let text = report.lines().join("\n");
    assert!(text.contains("held by \"gate\""), "{text}");
    assert!(
        text.contains(
            "
queue: 1; yielding: \"command 12\" (pid 12)"
        ),
        "{text}"
    );
}

#[test]
fn a_t2_request_goes_before_queued_t1s() {
    let fixture = Fixture::new();
    let lock = fixture.root().join("lock");
    let t1 = Seat {
        ticket: 1,
        ..Seat::new(101, Priority::Normal, "atlas-ci run --tier t1")
    };
    let nightly = Seat {
        ticket: 0,
        ..Seat::new(103, Priority::Low, "atlas-ci nightly")
    };
    let t2 = Seat {
        ticket: 2,
        ..Seat::new(102, Priority::High, "atlas-ci run --tier t2")
    };
    let _a = Waiter::take_seat(&lock, &t1).unwrap();
    let _b = Waiter::take_seat(&lock, &nightly).unwrap();
    let _c = Waiter::take_seat(&lock, &t2).unwrap();
    let line = seats(&lock, &|_| true);
    let order: Vec<u32> = line.iter().map(|s| s.pid).collect();
    assert_eq!(
        order,
        [102, 101, 103],
        "T2 first, then T1, then the nightly"
    );
    assert!(my_turn(&line, &t2));
    assert!(!my_turn(&line, &t1));
    // The priority survives the waiter file.
    assert_eq!(Seat::parse(102, &t2.render()).priority, Priority::High);
    // A run of T2 or above, or a train's request, asks for the high priority.
    assert_eq!(
        Priority::for_run(crate::tier::Tier::T1, None),
        Priority::Normal
    );
    assert_eq!(
        Priority::for_run(crate::tier::Tier::T2, None),
        Priority::High
    );
    assert_eq!(
        Priority::for_run(crate::tier::Tier::T3, None),
        Priority::High
    );
    assert_eq!(
        Priority::for_run(crate::tier::Tier::T1, Some("high")),
        Priority::High
    );
}
