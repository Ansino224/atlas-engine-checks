//! Tests of the loop joins: owned system names, `dt` from the last run, and the simulation clock
//! (pause, time scale and the interpolation fraction).

#![expect(
    clippy::float_cmp,
    reason = "the compared values are small multiples of 1/64, exact in f64"
)]

use std::sync::{Arc, Mutex};

use atlas_math::Seed;

use crate::{SimConfig, Simulation, System, SystemGroup};

const STEP: f64 = 1.0 / 64.0;

fn sim() -> Simulation {
    Simulation::new(SimConfig {
        seed: Seed::new(7),
        rate_hz: 64,
        threads: 1,
    })
    .unwrap()
}

#[test]
fn system_name_accepts_owned_string() {
    let mut s = sim();
    let made_at_run_time = format!("script.{}", 3);
    s.add_group(SystemGroup::new(format!("group.{}", 1)))
        .unwrap();
    s.add(
        System::new(made_at_run_time.clone(), |_| Ok(()))
            .after(String::from("first"))
            .in_group(String::from("group.1")),
    );
    s.add(System::new("first", |_| Ok(())));
    let order: Vec<String> = s
        .schedule()
        .unwrap()
        .order()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(order, ["first", "script.3"]);
    assert!(s.reset_system(&made_at_run_time));
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = Arc::clone(&seen);
    s.step_observed_named(&mut |name, _| log.lock().unwrap().push(name.to_owned()))
        .unwrap();
    assert_eq!(*seen.lock().unwrap(), ["first", "script.3"]);
}

#[test]
fn dt_is_measured_from_last_run_of_the_system() {
    // Budget for one system per tick: the two alternate, each deferred every other tick, so
    // each runs every second tick and must see two steps of time, not one.
    let mut s = sim();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    s.add(
        System::new("heavy", move |ctx| {
            log.lock().unwrap().push((ctx.tick, ctx.dt));
            Ok(())
        })
        .cost(10)
        .priority(1),
    );
    s.add(System::new("light", |_| Ok(())).cost(10));
    s.set_budget(Some(10));
    for _ in 0..5 {
        s.step().unwrap();
    }
    assert_eq!(
        *seen.lock().unwrap(),
        [(0, STEP), (2, 2.0 * STEP), (4, 2.0 * STEP)],
        "a deferred system sees the time since its last run"
    );
}

#[test]
fn a_system_on_time_keeps_its_period_as_dt() {
    let mut s = sim();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    s.add(
        System::new("slow", move |ctx| {
            log.lock().unwrap().push(ctx.dt);
            Ok(())
        })
        .every(4)
        .phase(1),
    );
    for _ in 0..12 {
        s.step().unwrap();
    }
    assert_eq!(*seen.lock().unwrap(), [4.0 * STEP; 3]);
}

#[test]
fn paused_clock_runs_no_fixed_steps() {
    let mut s = sim();
    s.set_paused(true);
    assert!(s.is_paused());
    assert_eq!(s.run_frame(1.0).unwrap(), 0);
    assert_eq!(s.tick(), 0);
    s.step().unwrap();
    assert_eq!(
        s.tick(),
        1,
        "a paused simulation can still be stepped by hand"
    );
    s.set_paused(false);
    assert_eq!(
        s.run_frame(STEP).unwrap(),
        1,
        "time that passed while paused is not owed"
    );
}

#[test]
fn time_scale_scales_fixed_steps() {
    let mut s = sim();
    assert_eq!(s.time_scale(), 1.0);
    s.set_time_scale(0.5).unwrap();
    assert_eq!(s.run_frame(4.0 * STEP).unwrap(), 2);
    s.set_time_scale(2.0).unwrap();
    assert_eq!(s.run_frame(STEP).unwrap(), 2);
    s.set_time_scale(0.0).unwrap();
    assert_eq!(s.run_frame(1.0).unwrap(), 0);
    for bad in [-1.0, f64::NAN, f64::INFINITY] {
        assert!(s.set_time_scale(bad).is_err(), "{bad}");
    }
    assert_eq!(s.time_scale(), 0.0, "a refused scale changes nothing");
}

#[test]
fn alpha_is_fraction_of_next_step() {
    let mut s = sim();
    assert_eq!(s.alpha(), 0.0);
    assert_eq!(s.run_frame(2.5 * STEP).unwrap(), 2);
    assert!((s.alpha() - 0.5).abs() < 1e-12, "{}", s.alpha());
    s.set_time_scale(0.5).unwrap();
    s.run_frame(0.5 * STEP).unwrap();
    assert!((s.alpha() - 0.75).abs() < 1e-12, "{}", s.alpha());
    s.run_frame(100.0).unwrap();
    assert!(
        (0.0..=1.0).contains(&s.alpha()),
        "a stall keeps alpha in [0, 1]"
    );
}

#[test]
fn a_system_back_from_a_pause_sees_one_period() {
    let mut s = sim();
    s.add_group(SystemGroup::new("g")).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    s.add(
        System::new("member", move |ctx| {
            log.lock().unwrap().push(ctx.dt);
            Ok(())
        })
        .in_group("g"),
    );
    s.step().unwrap();
    s.set_group_enabled("g", false);
    for _ in 0..5 {
        s.step().unwrap();
    }
    s.set_group_enabled("g", true);
    s.step().unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        [STEP; 2],
        "the time its group was off is not owed"
    );
}

#[test]
fn a_system_back_from_quarantine_sees_one_period() {
    let mut s = sim();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    s.add(
        System::new("flaky", move |ctx| {
            log.lock().unwrap().push(ctx.dt);
            if ctx.tick == 0 {
                return Err(atlas_core::AtlasError::InvalidArgument("first run".into()));
            }
            Ok(())
        })
        .policy(crate::FailurePolicy::Quarantine),
    );
    for _ in 0..5 {
        s.step().unwrap();
    }
    assert!(s.reset_system("flaky"));
    s.step().unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        [STEP; 2],
        "the time in quarantine is not owed"
    );
}
