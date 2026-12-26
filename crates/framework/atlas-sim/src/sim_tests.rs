//! Tests of `sim`.

use std::sync::{Arc, Mutex};

use atlas_math::Seed;

use super::{SimConfig, Simulation};
use crate::{Name, System};

pub(super) fn sim() -> Simulation {
    Simulation::new(SimConfig {
        seed: Seed::new(7),
        rate_hz: 64,
        threads: 2,
    })
    .unwrap()
}

fn log() -> Arc<Mutex<Vec<String>>> {
    Arc::new(Mutex::new(Vec::new()))
}

#[test]
fn a_system_runs_every_tick_by_default() {
    let mut s = sim();
    let log = log();
    let l = Arc::clone(&log);
    s.add(System::new("a", move |ctx| {
        l.lock().unwrap().push(format!("a@{}", ctx.tick));
        Ok(())
    }));
    for _ in 0..3 {
        s.step().unwrap();
    }
    assert_eq!(*log.lock().unwrap(), ["a@0", "a@1", "a@2"]);
    assert_eq!(s.tick(), 3);
    assert_eq!(s.world.tick(), 3, "the world clock follows the simulation");
}

#[test]
fn every_and_phase_select_the_ticks() {
    let mut s = sim();
    let log = log();
    let l = Arc::clone(&log);
    s.add(
        System::new("slow", move |ctx| {
            l.lock().unwrap().push(ctx.tick.to_string());
            Ok(())
        })
        .every(4)
        .phase(1),
    );
    for _ in 0..8 {
        s.step().unwrap();
    }
    assert_eq!(*log.lock().unwrap(), ["3", "7"]);
}

#[test]
fn a_zero_period_is_treated_as_one() {
    let mut s = sim();
    let log = log();
    let l = Arc::clone(&log);
    s.add(
        System::new("a", move |_| {
            l.lock().unwrap().push("x".into());
            Ok(())
        })
        .every(0),
    );
    s.step().unwrap();
    s.step().unwrap();
    assert_eq!(log.lock().unwrap().len(), 2);
}

#[test]
fn dt_is_the_base_step_times_the_period() {
    let mut s = sim();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let v = Arc::clone(&seen);
    s.add(
        System::new("a", move |ctx| {
            v.lock().unwrap().push(ctx.dt);
            Ok(())
        })
        .every(4),
    );
    s.step().unwrap();
    let dt = seen.lock().unwrap()[0];
    assert!((dt - 4.0 / 64.0).abs() < 1e-12, "{dt}");
}

#[test]
fn priority_orders_systems_and_ties_follow_registration() {
    let mut s = sim();
    let log = log();
    for (name, priority) in [("first", 0), ("urgent", 10), ("second", 0), ("late", -5)] {
        let l = Arc::clone(&log);
        s.add(
            System::new(name, move |_| {
                l.lock().unwrap().push(name.into());
                Ok(())
            })
            .priority(priority),
        );
    }
    s.step().unwrap();
    assert_eq!(*log.lock().unwrap(), ["urgent", "first", "second", "late"]);
}

#[test]
fn commands_are_applied_after_each_system() {
    let mut s = sim();
    let seen = Arc::new(Mutex::new(Vec::new()));
    s.add(
        System::new("spawner", |ctx| {
            ctx.commands.spawn((7_u32,));
            Ok(())
        })
        .priority(1),
    );
    let v = Arc::clone(&seen);
    s.add(System::new("reader", move |ctx| {
        let mut count = 0;
        ctx.world.for_each::<(&u32,)>(|_, _| count += 1)?;
        v.lock().unwrap().push(count);
        Ok(())
    }));
    s.step().unwrap();
    s.step().unwrap();
    assert_eq!(*seen.lock().unwrap(), [1, 2]);
}

#[test]
fn the_observer_sees_the_world_after_each_system_in_run_order() {
    let mut s = sim();
    s.add(
        System::new("spawner", |ctx| {
            ctx.commands.spawn((7_u32,));
            Ok(())
        })
        .priority(1),
    );
    s.add(System::new("idle", |_| Ok(())).every(2));
    let mut seen = Vec::new();
    for _ in 0..3 {
        s.step_observed(&mut |name, world| seen.push((name, world.len())))
            .unwrap();
    }
    assert_eq!(
        seen,
        [
            ("spawner", 1),
            ("idle", 1),
            ("spawner", 2),
            ("spawner", 3),
            ("idle", 3),
        ],
        "commands are already applied when the observer runs; skipped systems are not reported"
    );
    assert_eq!(s.tick(), 3);
}

#[test]
fn stepping_with_an_observer_changes_nothing_in_the_simulation() {
    let (mut plain, mut observed) = (sim(), sim());
    for s in [&mut plain, &mut observed] {
        s.add(System::new("spawner", |ctx| {
            ctx.commands.spawn((ctx.rng.next_u32(),));
            Ok(())
        }));
    }
    for _ in 0..5 {
        plain.step().unwrap();
        observed.step_observed(&mut |_, _| {}).unwrap();
    }
    let read = |s: &mut Simulation| {
        let mut values = Vec::new();
        s.world
            .for_each::<(&u32,)>(|_, (v,)| values.push(*v))
            .unwrap();
        values
    };
    assert_eq!(read(&mut plain), read(&mut observed));
}

pub(super) struct Position;
pub(super) struct Velocity;

fn order_of(s: &mut Simulation, steps: u32) -> Vec<Name> {
    for _ in 0..steps {
        s.step().unwrap();
    }
    s.schedule().unwrap().order().to_vec()
}

pub(super) fn logged(name: &'static str, log: &Arc<Mutex<Vec<&'static str>>>) -> System {
    let l = Arc::clone(log);
    System::new(name, move |_| {
        l.lock().unwrap().push(name);
        Ok(())
    })
}

#[test]
fn without_constraints_the_order_is_priority_then_registration() {
    let mut s = sim();
    let log = Arc::new(Mutex::new(Vec::new()));
    s.add(logged("first", &log));
    s.add(logged("urgent", &log).priority(10));
    s.add(logged("second", &log));
    assert_eq!(order_of(&mut s, 1), ["urgent", "first", "second"]);
    assert_eq!(*log.lock().unwrap(), ["urgent", "first", "second"]);
}

#[test]
fn before_and_after_beat_registration_order_and_priority() {
    let mut s = sim();
    let log = Arc::new(Mutex::new(Vec::new()));
    s.add(logged("render", &log).priority(100).after("physics"));
    s.add(logged("physics", &log).after("input"));
    s.add(logged("input", &log));
    s.add(logged("audio", &log).before("input"));
    s.step().unwrap();
    // `render` has the top priority but must wait for physics, which waits for input.
    assert_eq!(
        *log.lock().unwrap(),
        ["audio", "input", "physics", "render"]
    );
}

#[test]
fn among_the_systems_that_are_ready_priority_then_registration_decides() {
    let mut s = sim();
    let log = Arc::new(Mutex::new(Vec::new()));
    s.add(logged("low", &log).priority(-1));
    s.add(logged("a", &log));
    s.add(logged("gate", &log).before("a"));
    s.add(logged("high", &log).priority(5));
    s.step().unwrap();
    assert_eq!(*log.lock().unwrap(), ["high", "gate", "a", "low"]);
}

#[test]
fn a_cycle_and_an_unknown_name_are_coded_errors_that_stop_the_step() {
    let mut cyclic = sim();
    cyclic.add(System::new("a", |_| Ok(())).after("b"));
    cyclic.add(System::new("b", |_| Ok(())).after("a"));
    let error = cyclic.step().unwrap_err().to_string();
    assert!(
        error.contains("SIM-0008") && error.contains('a') && error.contains('b'),
        "{error}"
    );
    assert_eq!(cyclic.tick(), 0, "nothing ran");

    let mut typo = sim();
    typo.add(System::new("a", |_| Ok(())).after("phyiscs"));
    let error = typo.schedule().unwrap_err().to_string();
    assert!(
        error.contains("SIM-0007") && error.contains("phyiscs"),
        "{error}"
    );
}

#[test]
fn a_weak_constraint_against_a_missing_system_is_ignored() {
    let mut s = sim();
    let log = Arc::new(Mutex::new(Vec::new()));
    s.add(logged("render", &log).after_weak("particles"));
    s.add(logged("physics", &log).before_weak("sound"));
    s.step().unwrap();
    assert_eq!(*log.lock().unwrap(), ["render", "physics"]);
}

#[test]
fn a_weak_constraint_orders_like_a_strong_one_when_the_system_exists() {
    let mut s = sim();
    let log = Arc::new(Mutex::new(Vec::new()));
    s.add(logged("render", &log).after_weak("particles"));
    s.add(logged("sound", &log));
    s.add(logged("particles", &log).after_weak("sound"));
    s.add(logged("input", &log).before_weak("sound"));
    s.step().unwrap();
    assert_eq!(
        *log.lock().unwrap(),
        ["input", "sound", "particles", "render"]
    );
}

#[test]
fn weak_constraints_still_form_a_cycle_when_both_systems_exist() {
    let mut s = sim();
    s.add(System::new("a", |_| Ok(())).after_weak("b"));
    s.add(System::new("b", |_| Ok(())).after_weak("a"));
    assert!(s.schedule().unwrap_err().to_string().contains("SIM-0008"));
}

#[test]
fn a_strong_constraint_against_a_missing_system_is_still_an_error() {
    let mut s = sim();
    s.add(
        System::new("a", |_| Ok(()))
            .after_weak("ghost")
            .before("ghost"),
    );
    assert!(s.schedule().unwrap_err().to_string().contains("SIM-0007"));
}

#[test]
fn two_systems_that_conflict_with_no_order_between_them_are_reported_once() {
    let mut s = sim();
    s.add(System::new("mover", |_| Ok(())).writes::<Position>());
    s.add(System::new("drawer", |_| Ok(())).reads::<Position>());
    s.add(System::new("other", |_| Ok(())).writes::<Velocity>());
    let ambiguities = s.schedule().unwrap().ambiguities().to_vec();
    assert_eq!(ambiguities.len(), 1);
    assert_eq!(
        (
            ambiguities[0].first.as_ref(),
            ambiguities[0].second.as_ref()
        ),
        ("mover", "drawer")
    );
    assert_eq!(ambiguities[0].data.len(), 1);
    assert!(ambiguities[0].data[0].contains("Position"));
    s.step().unwrap();
    s.step().unwrap();
    let reports: Vec<_> = s
        .diagnostics
        .recent()
        .into_iter()
        .filter(|d| d.code.to_string() == "ATL-SIM-0009")
        .collect();
    assert_eq!(reports.len(), 1);
    assert_eq!(
        reports[0].count, 1,
        "reported when the schedule is built, not every tick"
    );
}

#[test]
fn a_conflict_is_found_whichever_of_the_two_was_registered_first() {
    let mut reader_first = sim();
    reader_first.add(System::new("reader", |_| Ok(())).reads::<Position>());
    reader_first.add(System::new("writer", |_| Ok(())).writes::<Position>());
    let found = reader_first.schedule().unwrap().ambiguities().to_vec();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].first.as_ref(), found[0].second.as_ref()),
        ("reader", "writer")
    );
    let mut writers = sim();
    writers.add(System::new("w1", |_| Ok(())).writes::<Position>());
    writers.add(System::new("w2", |_| Ok(())).writes::<Position>());
    assert_eq!(
        writers.schedule().unwrap().ambiguities().len(),
        1,
        "two writers conflict"
    );
}

#[test]
fn ordering_resolves_a_conflict_directly_or_through_a_chain() {
    let both_write = |first: System, second: System| {
        let mut s = sim();
        s.add(first);
        s.add(second);
        s
    };
    let writer = |name| System::new(name, |_| Ok(())).writes::<Position>();
    let mut direct = both_write(writer("a"), writer("b").after("a"));
    assert!(direct.schedule().unwrap().ambiguities().is_empty());
    let mut chained = sim();
    chained.add(writer("a"));
    chained.add(System::new("mid", |_| Ok(())).after("a"));
    chained.add(writer("b").after("mid"));
    assert!(
        chained.schedule().unwrap().ambiguities().is_empty(),
        "a -> mid -> b orders a and b"
    );
    let mut read_read = sim();
    read_read.add(System::new("r1", |_| Ok(())).reads::<Position>());
    read_read.add(System::new("r2", |_| Ok(())).reads::<Position>());
    assert!(
        read_read.schedule().unwrap().ambiguities().is_empty(),
        "two readers never conflict"
    );
    let mut undeclared = sim();
    undeclared.add(System::new("x", |_| Ok(())));
    undeclared.add(writer("y"));
    assert!(
        undeclared.schedule().unwrap().ambiguities().is_empty(),
        "undeclared access is not judged"
    );
}

/// Marks an entity an observer has seen.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen(u64);

#[test]
fn observers_run_once_per_event_at_the_end_of_each_tick() {
    let mut s = sim();
    let log = log();
    let (first, second) = (Arc::clone(&log), Arc::clone(&log));
    s.world.on_add::<u32>(
        "first",
        atlas_ecs::Access::new().reads::<u32>(),
        move |ctx, e| {
            first
                .lock()
                .unwrap()
                .push(format!("first {}@{}", e.index(), ctx.tick()));
            let tick = ctx.tick();
            ctx.commands().insert(e, Seen(tick));
            Ok(())
        },
    );
    s.world
        .on_add::<u32>("second", atlas_ecs::Access::new(), move |ctx, e| {
            second
                .lock()
                .unwrap()
                .push(format!("second {}@{}", e.index(), ctx.tick()));
            Ok(())
        });
    s.add(System::new("spawner", |ctx| {
        if ctx.tick < 2 {
            ctx.commands.spawn((7_u32,));
        }
        Ok(())
    }));
    for _ in 0..3 {
        s.step().unwrap();
    }
    assert_eq!(
        *log.lock().unwrap(),
        ["first 0@0", "second 0@0", "first 1@1", "second 1@1"],
        "once per add, in registration order, in the tick of the add"
    );
    assert_eq!(s.world.pending_observer_events(), 0);
    let mut seen = Vec::new();
    s.world
        .for_each::<(&Seen,)>(|_, (marked,)| seen.push(marked.0))
        .unwrap();
    seen.sort_unstable();
    assert_eq!(seen, [0, 1], "the observers' commands are applied");
}

#[test]
fn an_observer_error_fails_the_step_and_the_other_observers_still_run() {
    let mut s = sim();
    let log = log();
    let l = Arc::clone(&log);
    s.world
        .on_add::<u32>("broken", atlas_ecs::Access::new(), |_, _| {
            Err(atlas_core::AtlasError::InvalidArgument("observer".into()))
        });
    s.world
        .on_add::<u32>("fine", atlas_ecs::Access::new(), move |_, e| {
            l.lock().unwrap().push(e.index().to_string());
            Ok(())
        });
    s.add(System::new("spawner", |ctx| {
        ctx.commands.spawn((7_u32,));
        Ok(())
    }));
    assert!(s.step().is_err());
    assert_eq!(*log.lock().unwrap(), ["0"]);
}

#[test]
fn the_default_simulation_leaves_room_for_the_main_and_render_threads() {
    let machine = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = crate::SimConfig::default().threads;
    assert_eq!(threads, atlas_jobs::workers_for(machine));
}
