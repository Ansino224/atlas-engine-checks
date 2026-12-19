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

/// What the systems of [`clocked`] saw, one line a run.
type Seen = Arc<Mutex<Vec<String>>>;

/// A simulation with four systems that note what they see: `each` every tick (it schedules an
/// event of kind 1 for 7 ticks later every fifth tick), `third` every third tick, `sliced` in
/// three slices, `costly` of cost 2 (a budget of 3 defers some of them), and `handler`, which runs on
/// the ticks with events.
fn clocked(seen: &Seen) -> Simulation {
    let mut s = sim();
    s.set_budget(Some(3));
    let note = |name: &'static str, seen: &Seen| {
        let seen = Arc::clone(seen);
        move |ctx: &mut crate::SimContext<'_>| {
            let events: Vec<String> = ctx
                .events()
                .iter()
                .map(|e| format!("{}:{}", e.kind, e.data))
                .collect();
            let line = format!(
                "{name}@{} dt={} slice={} rng={} events=[{}]",
                ctx.tick,
                ctx.dt,
                ctx.slice_index,
                ctx.rng.next_u32(),
                events.join(",")
            );
            seen.lock().unwrap().push(line);
            if name == "each" && ctx.tick.is_multiple_of(5) {
                let event = crate::Event {
                    kind: 1,
                    entity: None,
                    data: ctx.tick,
                };
                ctx.schedule_in(7, event);
            }
            Ok(())
        }
    };
    s.add(System::new("each", note("each", seen)).cost(1));
    s.add(System::new("third", note("third", seen)).every(3).cost(1));
    s.add(
        System::new("sliced", note("sliced", seen))
            .sliced(3)
            .cost(1),
    );
    s.add(System::new("costly", note("costly", seen)).cost(2));
    s.add(System::new("handler", note("handler", seen)).on_events());
    s
}

/// The lines of `ticks` more ticks.
fn lines(s: &mut Simulation, seen: &Seen, ticks: u32) -> Vec<String> {
    seen.lock().unwrap().clear();
    for _ in 0..ticks {
        s.step().unwrap();
    }
    std::mem::take(&mut *seen.lock().unwrap())
}

#[test]
fn the_clock_goes_on_after_a_restore_as_the_run_that_kept_it() {
    let seen: Seen = Arc::default();
    let mut s = clocked(&seen);
    let _ = lines(&mut s, &seen, 23);
    let clock = s.clock();
    assert_eq!(clock.tick, 23);
    assert!(!clock.events.is_empty(), "events wait");
    let whole = lines(&mut s, &seen, 40);
    // The run in progress, 17 ticks further, and a new simulation give the same.
    let _ = lines(&mut s, &seen, 17);
    s.restore_clock(&clock).unwrap();
    assert_eq!(s.clock(), clock);
    assert_eq!(lines(&mut s, &seen, 40), whole, "the run in progress");
    let other: Seen = Arc::default();
    let mut fresh = clocked(&other);
    fresh.restore_clock(&clock).unwrap();
    assert_eq!(lines(&mut fresh, &other, 40), whole, "a new simulation");
}

#[test]
fn a_clock_holds_the_tick_the_events_and_each_system() {
    let seen: Seen = Arc::default();
    let mut s = clocked(&seen);
    let _ = lines(&mut s, &seen, 6);
    let event = |at: u64, data: u64| {
        let event = crate::Event {
            kind: 1,
            entity: None,
            data,
        };
        (at, event)
    };
    let system = |name: &str, runs: u64, last_run: Option<u64>, deferred_since: Option<u64>| {
        crate::SystemClock {
            name: name.to_owned(),
            runs,
            last_run,
            deferred_since,
        }
    };
    assert_eq!(
        s.clock(),
        crate::Clock {
            tick: 6,
            events: vec![event(7, 0), event(12, 5)],
            systems: vec![
                system("each", 6, Some(5), None),
                system("third", 2, Some(4), None),
                system("sliced", 3, Some(4), Some(5)),
                system("costly", 3, Some(5), None),
                system("handler", 0, None, None),
            ],
        }
    );
}

#[test]
fn a_system_the_clock_does_not_name_starts_afresh() {
    let seen: Seen = Arc::default();
    let mut s = clocked(&seen);
    let _ = lines(&mut s, &seen, 4);
    let mut clock = s.clock();
    clock.systems.retain(|system| system.name != "sliced");
    clock.systems.push(crate::SystemClock {
        name: "gone".to_owned(),
        runs: 9,
        last_run: Some(3),
        deferred_since: None,
    });
    let _ = lines(&mut s, &seen, 5);
    s.restore_clock(&clock).unwrap();
    let after = s.clock();
    let sliced = after.systems.iter().find(|x| x.name == "sliced").unwrap();
    assert_eq!(
        (sliced.runs, sliced.last_run, sliced.deferred_since),
        (0, None, None)
    );
    assert!(after.systems.iter().all(|x| x.name != "gone"));
    let first = lines(&mut s, &seen, 1);
    let sliced = first.iter().find(|l| l.starts_with("sliced@")).unwrap();
    assert!(sliced.contains(&format!("dt={STEP} slice=0 ")), "{sliced}");
}

#[test]
fn a_clock_that_cannot_be_refuses_and_changes_nothing() {
    let seen: Seen = Arc::default();
    let mut s = clocked(&seen);
    let _ = lines(&mut s, &seen, 9);
    let before = s.clock();
    let late = |change: &dyn Fn(&mut crate::Clock)| {
        let mut clock = before.clone();
        change(&mut clock);
        clock
    };
    let refused = [
        // An event before the tick of the clock: it would never fire.
        late(&|c| c.events[0].0 = c.tick - 1),
        // A system that ran at or after the tick of the clock.
        late(&|c| c.systems[0].last_run = Some(c.tick)),
        late(&|c| c.systems[2].deferred_since = Some(c.tick)),
    ];
    for clock in &refused {
        assert!(s.restore_clock(clock).is_err(), "{clock:?}");
        assert_eq!(s.clock(), before, "nothing changed");
    }
    // At the bounds: an event due on the tick of the clock, a deferral since the tick before.
    let edge = late(&|c| {
        c.events[0].0 = c.tick;
        c.systems[2].deferred_since = Some(c.tick - 1);
    });
    s.restore_clock(&edge).unwrap();
    assert_eq!(s.clock(), edge);
}

#[test]
fn two_systems_with_one_name_keep_their_own_places() {
    let mut s = sim();
    s.add(System::new("twin", |_| Ok(())));
    s.add(System::new("twin", |_| Ok(())).every(2));
    for _ in 0..5 {
        s.step().unwrap();
    }
    let clock = s.clock();
    let runs: Vec<u64> = clock.systems.iter().map(|x| x.runs).collect();
    assert_eq!(runs, [5, 3]);
    let mut fresh = sim();
    fresh.add(System::new("twin", |_| Ok(())));
    fresh.add(System::new("twin", |_| Ok(())).every(2));
    fresh.restore_clock(&clock).unwrap();
    assert_eq!(fresh.clock(), clock);
}
