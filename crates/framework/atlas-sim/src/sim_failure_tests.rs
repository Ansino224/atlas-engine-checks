//! Tests of `sim`: failure policies and the breaker.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use atlas_core::{AtlasError, Result};

use super::tests::sim;
use super::Simulation;
use crate::{FailurePolicy, System};

fn counter() -> (Arc<AtomicU32>, Arc<AtomicU32>) {
    let c = Arc::new(AtomicU32::new(0));
    (Arc::clone(&c), c)
}

fn failing(name: &'static str, policy: FailurePolicy) -> (System, Arc<AtomicU32>) {
    let (inside, outside) = counter();
    let system = System::new(name, move |ctx| -> Result<()> {
        inside.fetch_add(1, Ordering::Relaxed);
        ctx.commands.spawn((1_u8,));
        Err(AtlasError::Internal("boom".into()))
    })
    .policy(policy);
    (system, outside)
}

fn codes(s: &Simulation) -> Vec<String> {
    s.diagnostics
        .recent()
        .iter()
        .map(|d| d.code.to_string())
        .collect()
}

#[test]
fn skip_reports_the_failure_and_keeps_the_tick_going() {
    let mut s = sim();
    let (bad, bad_runs) = failing("bad", FailurePolicy::Skip);
    let (good, good_runs) = counter();
    s.add(bad);
    s.add(System::new("good", move |_| {
        good.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }));
    for _ in 0..3 {
        s.step().unwrap();
    }
    assert_eq!(bad_runs.load(Ordering::Relaxed), 3);
    assert_eq!(good_runs.load(Ordering::Relaxed), 3);
    let recent = s.diagnostics.recent();
    assert_eq!(recent.len(), 1, "repeated failures are merged");
    assert_eq!(recent[0].code.to_string(), "ATL-SIM-0001");
    assert_eq!(recent[0].count, 3);
    assert_eq!(recent[0].subject.as_deref(), Some("system:bad"));
    assert!(recent[0].causes.iter().any(|c| c.contains("boom")));
    assert_eq!(s.world.len(), 0, "commands of a failed run are discarded");
}

#[test]
fn a_panicking_system_is_contained_and_reported_as_a_bug() {
    let mut s = sim();
    s.add(
        System::new("explosive", |_| -> Result<()> { panic!("kaboom {}", 7) })
            .policy(FailurePolicy::Skip),
    );
    s.step().unwrap();
    s.step().unwrap();
    let recent = s.diagnostics.recent();
    assert_eq!(recent[0].code.to_string(), "ATL-SIM-0002");
    assert!(
        recent[0].message.contains("kaboom 7"),
        "{}",
        recent[0].message
    );
    assert_eq!(s.tick(), 2);
}

#[test]
fn fail_fast_returns_the_original_error() {
    let mut s = sim();
    let (bad, _) = failing("bad", FailurePolicy::FailFast);
    s.add(bad);
    let error = s.step().unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-CORE-0007");
    s.add(
        System::new("p", |_| -> Result<()> { panic!("x") })
            .policy(FailurePolicy::FailFast)
            .priority(5),
    );
    assert_eq!(s.step().unwrap_err().code().to_string(), "ATL-SIM-0002");
}

#[test]
fn retry_runs_again_in_the_same_tick_and_notes_it() {
    let mut s = sim();
    let (inside, attempts) = counter();
    s.add(
        System::new("flaky", move |ctx| {
            if inside.fetch_add(1, Ordering::Relaxed) < 2 {
                ctx.commands.spawn((0_u8,));
                return Err(AtlasError::Internal("not yet".into()));
            }
            ctx.commands.spawn((1_u8,));
            Ok(())
        })
        .policy(FailurePolicy::Retry { max: 2 }),
    );
    s.step().unwrap();
    assert_eq!(attempts.load(Ordering::Relaxed), 3);
    assert_eq!(
        s.world.len(),
        1,
        "only the successful attempt applies its commands"
    );
    assert!(
        codes(&s).contains(&"ATL-SIM-0005".to_string()),
        "{:?}",
        codes(&s)
    );
}

#[test]
fn retry_that_never_succeeds_is_skipped_and_reported() {
    let mut s = sim();
    let (bad, runs) = failing("bad", FailurePolicy::Retry { max: 2 });
    s.add(bad);
    s.step().unwrap();
    assert_eq!(runs.load(Ordering::Relaxed), 3);
    assert_eq!(codes(&s), ["ATL-SIM-0001"]);
}

#[test]
fn quarantine_suspends_the_system_until_reset() {
    let mut s = sim();
    let (bad, runs) = failing("bad", FailurePolicy::Quarantine);
    s.add(bad);
    s.step().unwrap();
    s.step().unwrap();
    assert_eq!(runs.load(Ordering::Relaxed), 1);
    assert_eq!(s.quarantined(), ["bad"]);
    assert!(codes(&s).contains(&"ATL-SIM-0003".to_string()));
    assert!(s.reset_system("bad"));
    s.step().unwrap();
    assert_eq!(runs.load(Ordering::Relaxed), 2);
    assert!(!s.reset_system("nope"));
}

#[test]
fn degrade_switches_to_the_fallback_in_the_same_tick() {
    let mut s = sim();
    let (primary, primary_runs) = failing("smart", FailurePolicy::Degrade);
    let (fallback_runs, seen) = counter();
    s.add(primary.fallback(move |_| {
        fallback_runs.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }));
    s.step().unwrap();
    s.step().unwrap();
    s.step().unwrap();
    assert_eq!(primary_runs.load(Ordering::Relaxed), 1);
    assert_eq!(
        seen.load(Ordering::Relaxed),
        3,
        "the fallback also covers the tick that failed"
    );
    assert_eq!(codes(&s).iter().filter(|c| *c == "ATL-SIM-0004").count(), 1);
}

#[test]
fn the_breaker_quarantines_a_system_that_keeps_failing() {
    let mut s = sim();
    let (bad, runs) = failing("bad", FailurePolicy::Skip);
    s.add(bad.breaker(3, 10));
    for _ in 0..6 {
        s.step().unwrap();
    }
    assert_eq!(runs.load(Ordering::Relaxed), 3);
    assert_eq!(s.quarantined(), ["bad"]);
}

#[test]
fn failures_spread_beyond_the_window_do_not_trip_the_breaker() {
    let mut s = sim();
    let (inside, runs) = counter();
    s.add(
        System::new("rare", move |_| -> Result<()> {
            inside.fetch_add(1, Ordering::Relaxed);
            Err(AtlasError::Internal("boom".into()))
        })
        .every(5)
        .policy(FailurePolicy::Skip)
        .breaker(3, 8),
    );
    for _ in 0..16 {
        s.step().unwrap();
    }
    assert_eq!(runs.load(Ordering::Relaxed), 4);
    assert!(s.quarantined().is_empty());
}

#[test]
fn the_default_policy_applies_to_systems_without_their_own() {
    let mut s = sim();
    s.set_default_policy(FailurePolicy::Quarantine);
    let (inside, runs) = counter();
    s.add(System::new("bad", move |_| -> Result<()> {
        inside.fetch_add(1, Ordering::Relaxed);
        Err(AtlasError::Internal("boom".into()))
    }));
    s.step().unwrap();
    s.step().unwrap();
    assert_eq!(runs.load(Ordering::Relaxed), 1);
}

#[test]
fn a_step_that_failed_keeps_the_next_one_right() {
    let mut s = sim();
    let ran = Arc::new(std::sync::Mutex::new(Vec::new()));
    for name in ["a", "bad", "c", "d"] {
        let ran = Arc::clone(&ran);
        let system = System::new(name, move |ctx| {
            let mut ran = ran.lock().unwrap();
            ran.push((name, ctx.tick));
            if ran.len() == 2 {
                return Err(AtlasError::Internal("boom".into()));
            }
            Ok(())
        });
        let system = system.policy(FailurePolicy::FailFast);
        s.add(if name == "d" { system.every(2) } else { system });
    }
    assert!(s.step().is_err());
    assert_eq!(*ran.lock().unwrap(), [("a", 0), ("bad", 0)]);
    ran.lock().unwrap().push(("again", 0));
    s.step().unwrap();
    s.step().unwrap();
    let all = [
        [("again", 0), ("a", 0), ("bad", 0), ("c", 0), ("d", 0)].as_slice(),
        &[("a", 1), ("bad", 1), ("c", 1)],
    ];
    assert_eq!(ran.lock().unwrap()[2..], all.concat());
}
