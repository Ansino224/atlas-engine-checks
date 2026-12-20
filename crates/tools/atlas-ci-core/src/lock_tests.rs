use std::fs;
use std::time::{Duration, SystemTime};

use crate::lock::{
    acquire, now_secs, process_alive, process_start_time, staleness, state, Config, Owner, Stale,
    State,
};
use crate::test_support::Fixture;

fn owner(pid: u32, started: u64) -> Owner {
    Owner {
        pid,
        started,
        token: 7,
        command: "cargo test -p a=b".to_string(),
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

fn messages(buffer: &[u8]) -> String {
    String::from_utf8(buffer.to_vec()).unwrap()
}

#[test]
fn an_owner_survives_a_round_trip_with_equals_signs_in_the_command() {
    let o = owner(42, 1000);
    assert_eq!(Owner::parse(&o.render()), Some(o));
}

#[test]
fn a_record_with_a_missing_or_bad_field_is_not_an_owner() {
    assert_eq!(Owner::parse(""), None);
    assert_eq!(Owner::parse("pid=1\nstarted=2\n"), None);
    assert_eq!(Owner::parse("pid=x\nstarted=2\ntoken=3\n"), None);
    assert_eq!(Owner::parse("garbage"), None);
}

#[test]
fn a_dead_process_makes_the_lock_stale() {
    let limit = Duration::from_secs(100);
    assert_eq!(
        staleness(&owner(5, 1000), 1001, limit, &|_| false, &|_| None),
        Some(Stale::ProcessGone(5))
    );
}

#[test]
fn age_makes_the_lock_stale_only_above_the_limit() {
    let limit = Duration::from_secs(100);
    let o = owner(5, 1000);
    assert_eq!(staleness(&o, 1100, limit, &|_| true, &|_| None), None);
    assert_eq!(
        staleness(&o, 1101, limit, &|_| true, &|_| None),
        Some(Stale::TooOld)
    );
    assert_eq!(
        staleness(&o, 500, limit, &|_| true, &|_| None),
        None,
        "a clock that went back is not stale"
    );
}

#[test]
fn the_configuration_has_defaults_and_reads_fractional_minutes() {
    let none = Config::from_env(&|_| None).unwrap();
    assert_eq!(none.wait, Duration::from_hours(1));
    assert_eq!(none.stale_after, Duration::from_hours(24));
    assert!(none.path.ends_with("atlas-build.lock"));
    let set = Config::from_env(&|name| match name {
        "ATLAS_LOCK_WAIT_MINUTES" => Some("0.5".to_string()),
        "ATLAS_LOCK_STALE_MINUTES" => Some("10".to_string()),
        "ATLAS_LOCK_FILE" => Some("/x/lock".to_string()),
        _ => None,
    })
    .unwrap();
    assert_eq!(set.wait, Duration::from_secs(30));
    assert_eq!(set.stale_after, Duration::from_mins(10));
    assert_eq!(set.path.to_string_lossy(), "/x/lock");
}

#[test]
fn a_bad_number_of_minutes_is_an_error() {
    let bad = Config::from_env(&|name| (name == "ATLAS_LOCK_WAIT_MINUTES").then(|| "soon".into()));
    assert!(bad.unwrap_err().contains("ATLAS_LOCK_WAIT_MINUTES"));
    let negative =
        Config::from_env(&|name| (name == "ATLAS_LOCK_STALE_MINUTES").then(|| "-1".into()));
    assert!(negative.is_err());
}

#[test]
fn a_free_lock_is_taken_written_and_released_on_drop() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    let mut said = Vec::new();
    let guard = acquire(&cfg, &|_| true, "my command", &mut said).unwrap();
    assert!(said.is_empty());
    match state(&cfg.path) {
        State::Held(o) => {
            assert_eq!(o.pid, std::process::id());
            assert_eq!(o.command, "my command");
            assert_eq!(&o, guard.owner());
        }
        other => panic!("{other:?}"),
    }
    drop(guard);
    assert_eq!(state(&cfg.path), State::Free);
}

#[test]
fn dropping_a_guard_leaves_a_lock_that_someone_else_took_over() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    let guard = acquire(&cfg, &|_| true, "first", &mut Vec::new()).unwrap();
    let other = owner(99, now_secs());
    fs::write(&cfg.path, other.render()).unwrap();
    drop(guard);
    assert_eq!(state(&cfg.path), State::Held(other));
}

#[test]
fn a_lock_of_a_dead_process_is_taken_over_without_waiting() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    fs::write(&cfg.path, owner(4_000_000, now_secs()).render()).unwrap();
    let mut said = Vec::new();
    let guard = acquire(&cfg, &|pid| pid != 4_000_000, "next", &mut said).unwrap();
    let said = messages(&said);
    assert!(
        said.contains("stale") && said.contains("process 4000000 is gone"),
        "{said}"
    );
    assert!(!said.contains("waiting"));
    assert_eq!(guard.owner().command, "next");
}

#[test]
fn a_lock_older_than_the_limit_is_taken_over_even_if_the_process_lives() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    fs::write(
        &cfg.path,
        owner(std::process::id(), now_secs() - 7200).render(),
    )
    .unwrap();
    let mut said = Vec::new();
    acquire(&cfg, &|_| true, "next", &mut said).unwrap();
    assert!(messages(&said).contains("older than 60 minutes"));
}

#[test]
fn a_live_fresh_lock_is_waited_for_once_and_times_out() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    let holder = owner(std::process::id(), now_secs());
    fs::write(&cfg.path, holder.render()).unwrap();
    let mut said = Vec::new();
    let began = std::time::Instant::now();
    let error = acquire(&cfg, &|_| true, "next", &mut said).unwrap_err();
    assert!(began.elapsed() >= cfg.wait);
    assert!(
        error.starts_with("timed out after 0 min waiting for the Atlas build lock: held by \"cargo test -p a=b\" (pid "),
        "{error}"
    );
    let said = messages(&said);
    assert_eq!(
        said.matches("waiting for the Atlas build lock").count(),
        1,
        "{said}"
    );
    assert_eq!(
        state(&cfg.path),
        State::Held(holder),
        "the holder keeps its lock"
    );
}

#[test]
fn a_young_unreadable_file_is_a_write_in_progress_and_an_old_one_is_stale() {
    let fixture = Fixture::new();
    let cfg = config(&fixture);
    fs::write(&cfg.path, "pid=").unwrap();
    assert!(
        acquire(&cfg, &|_| true, "x", &mut Vec::new()).is_err(),
        "young file: wait"
    );
    let file = fs::OpenOptions::new().write(true).open(&cfg.path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_mins(10))
        .unwrap();
    drop(file);
    let mut said = Vec::new();
    acquire(&cfg, &|_| true, "x", &mut said).unwrap();
    assert!(messages(&said).contains("unreadable"));
}

#[test]
fn the_current_process_is_alive_and_an_impossible_pid_is_not() {
    assert!(process_alive(std::process::id()));
    assert!(!process_alive(u32::MAX - 1));
}

/// After a reboot a lock record named the pid of a dead `atlas-ci run`, and another program had
/// that pid: the record looked alive for 2.5 hours (2026-11-30). A process that started after the
/// record was written cannot own it.
#[test]
fn a_pid_reused_by_a_later_process_makes_the_lock_stale() {
    let limit = Duration::from_secs(100_000);
    let o = owner(5, 1000);
    assert_eq!(
        staleness(&o, 1001, limit, &|_| true, &|_| Some(1060)),
        Some(Stale::PidReused(5))
    );
    // The boundary: a start up to 2 s after the record is clock rounding, 3 s is another process.
    assert_eq!(staleness(&o, 1001, limit, &|_| true, &|_| Some(1002)), None);
    assert_eq!(
        staleness(&o, 1001, limit, &|_| true, &|_| Some(1003)),
        Some(Stale::PidReused(5))
    );
    // The owner started before it wrote the record; an unknown start time changes nothing.
    assert_eq!(staleness(&o, 1001, limit, &|_| true, &|_| Some(990)), None);
    assert_eq!(staleness(&o, 1001, limit, &|_| true, &|_| None), None);
    // A dead process is reported as gone, whatever the start time says.
    assert_eq!(
        staleness(&o, 1001, limit, &|_| false, &|_| Some(1060)),
        Some(Stale::ProcessGone(5))
    );
}

#[test]
fn a_lock_whose_pid_now_belongs_to_a_later_process_is_taken_over_without_waiting() {
    let fixture = Fixture::new();
    let mut cfg = config(&fixture);
    cfg.started_at = |_| Some(u64::MAX);
    fs::write(&cfg.path, owner(4_000_001, now_secs() - 60).render()).unwrap();
    let mut said = Vec::new();
    let guard = acquire(&cfg, &|_| true, "next", &mut said).unwrap();
    let said = messages(&said);
    assert!(
        said.contains("stale") && said.contains("process 4000001 started after the lock"),
        "{said}"
    );
    assert!(!said.contains("waiting"));
    assert_eq!(guard.owner().command, "next");
}

#[test]
fn the_start_time_of_this_process_is_known_and_not_in_the_future() {
    let started = process_start_time(std::process::id()).expect("a start time for this process");
    assert!(started <= now_secs() + 2, "{started}");
    assert!(
        started + 86_400 > now_secs(),
        "a test process is younger than a day"
    );
    assert_eq!(process_start_time(u32::MAX - 1), None);
}

#[test]
fn a_waiter_asks_whether_a_holder_lives_at_most_once_per_liveness_period() {
    // Audit F-005: every 250 ms poll asked `tasklist` about each holder (about 29 000 process
    // starts in a two-hour wait); the holders now share the waiters' two-second throttle.
    let fixture = Fixture::new();
    let mut cfg = config(&fixture);
    cfg.wait = Duration::from_millis(400);
    cfg.poll = Duration::from_millis(5);
    let holder = owner(4242, now_secs());
    fs::write(
        crate::lock_permits::permit_path(&cfg.path, 0),
        holder.render(),
    )
    .unwrap();
    let asked = std::cell::Cell::new(0u32);
    let alive = |_: u32| {
        asked.set(asked.get() + 1);
        true
    };
    let mut buffer = Vec::new();
    assert!(
        acquire(&cfg, &alive, "t", &mut buffer).is_err(),
        "the holder lives"
    );
    assert!(
        asked.get() <= 2,
        "{} liveness questions in 400 ms",
        asked.get()
    );
}
