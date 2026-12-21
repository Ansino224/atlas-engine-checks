use std::time::Duration;

use crate::lock::{acquire, Config};
use crate::lock_permits::{permit_path, write_count};
use crate::locked::status_report;
use crate::machine_room::{
    gb, granted, memory_short, parse_meminfo, parse_windows_free, Machine, DEFAULT_BUILD_GB,
    DEFAULT_JOBS,
};
use crate::test_support::Fixture;

const GIB: u64 = 1 << 30; // fixed: bytes in a gigabyte

fn machine(threads: usize, jobs: usize, free: fn() -> Option<u64>) -> Machine {
    Machine {
        threads,
        jobs,
        build_bytes: 6 * GIB,
        reserve_bytes: 2 * GIB,
        free_memory: free,
    }
}

/// A lock in the fixture's own folder (never the real lock file).
fn config(fixture: &Fixture, machine: Machine) -> Config {
    Config {
        path: fixture.root().join("lock"),
        wait: Duration::from_millis(300),
        poll: Duration::from_millis(5),
        stale_after: Duration::from_hours(1),
        permits: None,
        started_at: |_| None,
        machine,
    }
}

#[test]
fn the_threads_give_room_for_threads_over_jobs_builds() {
    assert_eq!(machine(12, 6, || None).thread_permits(), 2);
    assert_eq!(machine(12, 4, || None).thread_permits(), 3);
    assert_eq!(machine(12, 5, || None).thread_permits(), 2, "rounded down");
    assert_eq!(machine(4, 6, || None).thread_permits(), 1, "at least one");
    assert_eq!(
        machine(12, 0, || None).thread_permits(),
        12,
        "no jobs is one"
    );
    assert_eq!(machine(12, 12, || None).thread_permits(), 1);
}

#[test]
fn the_owner_count_caps_what_the_machine_grants() {
    let room_for_two = machine(12, 6, || None);
    assert_eq!(granted(1, &room_for_two), 1, "the owner's 1 stays 1");
    assert_eq!(granted(2, &room_for_two), 2);
    assert_eq!(granted(4, &room_for_two), 2, "the threads lower 4 to 2");
    assert_eq!(granted(3, &machine(12, 3, || None)), 3);
    assert_eq!(granted(0, &room_for_two), 1, "never zero");
}

#[test]
fn memory_is_short_only_below_what_a_build_needs() {
    let needed = 8 * GIB;
    assert_eq!(memory_short(Some(needed), needed), None, "exactly enough");
    assert_eq!(memory_short(Some(needed + 1), needed), None);
    let reason = memory_short(Some(needed - 1), needed).expect("one byte short");
    assert!(reason.contains("free memory 8.0 GB"), "{reason}");
    assert!(reason.contains("needs 8.0 GB"), "{reason}");
    assert_eq!(memory_short(None, needed), None, "unknown never blocks");
    assert_eq!(gb(3 * GIB / 2), "1.5 GB");
}

#[test]
fn a_build_needs_its_peak_and_the_reserve() {
    let m = machine(12, 6, || Some(7 * GIB));
    assert_eq!(m.needed_bytes(), 8 * GIB);
    assert!(m.memory_short().is_some(), "7 GB free is short of 8");
    assert_eq!(machine(12, 6, || Some(8 * GIB)).memory_short(), None);
}

#[test]
fn free_memory_is_read_from_meminfo_and_from_the_windows_query() {
    let meminfo =
        "MemTotal:       32000000 kB\nMemFree:         1000000 kB\nMemAvailable:    9000000 kB\n";
    assert_eq!(parse_meminfo(meminfo), Some(9_000_000 * 1024));
    assert_eq!(parse_meminfo("MemTotal: 1 kB\n"), None, "no MemAvailable");
    assert_eq!(parse_meminfo("MemAvailable: x kB\n"), None);
    assert_eq!(parse_meminfo("MemAvailable: 5 MB\n"), None, "unknown unit");
    assert_eq!(parse_windows_free("11117888\r\n"), Some(11_117_888 * 1024));
    assert_eq!(parse_windows_free(""), None);
    assert_eq!(parse_windows_free("Access denied"), None);
}

#[test]
fn the_machine_comes_from_the_build_jobs_and_the_build_estimate() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (*v).to_string())
        }
    };
    let plain = Machine::from_env(&env(&[])).unwrap();
    assert_eq!(plain.jobs, DEFAULT_JOBS);
    assert_eq!(plain.build_bytes, (DEFAULT_BUILD_GB * GIB as f64) as u64);
    assert_eq!(plain.reserve_bytes, 2 * GIB);
    assert!(plain.threads >= 1);
    let set = Machine::from_env(&env(&[
        ("CARGO_BUILD_JOBS", "3"),
        ("ATLAS_LOCK_BUILD_GB", "2.5"),
    ]))
    .unwrap();
    assert_eq!(set.jobs, 3);
    assert_eq!(set.build_bytes, 5 * GIB / 2);
    assert_eq!(
        Machine::from_env(&env(&[("CARGO_BUILD_JOBS", "0")]))
            .unwrap()
            .jobs,
        DEFAULT_JOBS,
        "zero jobs is not a setting"
    );
    for bad in ["x", "-1", "0", "inf", "5000"] {
        let pairs: &'static [(&'static str, &'static str)] = match bad {
            "x" => &[("ATLAS_LOCK_BUILD_GB", "x")],
            "-1" => &[("ATLAS_LOCK_BUILD_GB", "-1")],
            "0" => &[("ATLAS_LOCK_BUILD_GB", "0")],
            "inf" => &[("ATLAS_LOCK_BUILD_GB", "inf")],
            _ => &[("ATLAS_LOCK_BUILD_GB", "5000")],
        };
        let error = Machine::from_env(&env(pairs)).unwrap_err();
        assert!(error.contains("ATLAS_LOCK_BUILD_GB"), "{bad}: {error}");
    }
    let config =
        Config::from_env(&|name| (name == "CARGO_BUILD_JOBS").then(|| "4".to_string())).unwrap();
    assert_eq!(config.machine.jobs, 4, "the lock reads the machine");
}

#[test]
fn the_first_build_starts_whatever_the_free_memory() {
    let fixture = Fixture::new();
    let cfg = config(&fixture, machine(12, 6, || Some(GIB)));
    write_count(&cfg.path, 2).unwrap();
    let guard = acquire(&cfg, &|_| true, "first", &mut Vec::new());
    assert!(guard.is_ok(), "{guard:?}");
}

#[test]
fn a_second_build_waits_while_free_memory_is_short_and_says_why() {
    let fixture = Fixture::new();
    let cfg = config(&fixture, machine(12, 6, || Some(3 * GIB)));
    write_count(&cfg.path, 2).unwrap();
    let _first = acquire(&cfg, &|_| true, "first", &mut Vec::new()).unwrap();
    let mut said = Vec::new();
    let error = acquire(&cfg, &|_| true, "second", &mut said).unwrap_err();
    assert!(error.contains("timed out"), "{error}");
    let said = String::from_utf8(said).unwrap();
    assert!(said.contains("free memory 3.0 GB"), "{said}");
    assert!(said.contains("needs 8.0 GB"), "{said}");
    assert!(
        !permit_path(&cfg.path, 1).exists(),
        "no second permit taken"
    );
}

#[test]
fn a_second_build_starts_when_free_memory_is_enough() {
    let fixture = Fixture::new();
    let cfg = config(&fixture, machine(12, 6, || Some(8 * GIB)));
    write_count(&cfg.path, 2).unwrap();
    let _first = acquire(&cfg, &|_| true, "first", &mut Vec::new()).unwrap();
    let second = acquire(&cfg, &|_| true, "second", &mut Vec::new()).unwrap();
    assert_eq!(second.path(), permit_path(&cfg.path, 1).as_path());
}

#[test]
fn the_threads_lower_the_owner_count() {
    let fixture = Fixture::new();
    let cfg = config(&fixture, machine(12, 6, || None));
    write_count(&cfg.path, 4).unwrap();
    let _first = acquire(&cfg, &|_| true, "first", &mut Vec::new()).unwrap();
    let _second = acquire(&cfg, &|_| true, "second", &mut Vec::new()).unwrap();
    let error = acquire(&cfg, &|_| true, "third", &mut Vec::new()).unwrap_err();
    assert!(error.contains("timed out"), "{error}");
    assert!(
        !permit_path(&cfg.path, 2).exists(),
        "12 threads, 6 jobs: two builds"
    );
}

#[test]
fn the_lock_status_names_the_room_of_the_machine() {
    let fixture = Fixture::new();
    let cfg = config(&fixture, machine(12, 6, || Some(9 * GIB)));
    write_count(&cfg.path, 4).unwrap();
    let report = status_report(&cfg, &|_| true, 0, false).unwrap();
    let text = report.lines().join("\n");
    assert!(
        text.contains("permits: 2 (owner 4, threads 12 / 6 jobs)"),
        "{text}"
    );
    assert!(
        text.contains("free memory 9.0 GB, a build beside another needs 8.0 GB"),
        "{text}"
    );
}
