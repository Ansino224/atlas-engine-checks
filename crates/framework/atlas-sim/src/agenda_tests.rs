//! Discrete-event mode: the agenda of events, the clock that jumps to the next tick with work,
//! and the systems that run only on ticks with due events.

use std::sync::{Arc, Mutex};

use atlas_math::Seed;

use crate::{Event, SimConfig, Simulation, System, SystemGroup};

fn sim_with(threads: usize) -> Simulation {
    Simulation::new(SimConfig {
        seed: Seed::new(11),
        rate_hz: 64,
        threads,
    })
    .unwrap()
}

fn sim() -> Simulation {
    sim_with(2)
}

fn ev(kind: u32, data: u64) -> Event {
    Event {
        kind,
        entity: None,
        data,
    }
}

type Log = Arc<Mutex<Vec<String>>>;

fn log() -> Log {
    Arc::new(Mutex::new(Vec::new()))
}

/// An event system that writes `name@tick:kinds` on every run.
fn recorder(name: &'static str, log: &Log) -> System {
    let l = Arc::clone(log);
    System::new(name, move |ctx| {
        let kinds: Vec<String> = ctx.events().iter().map(|e| e.kind.to_string()).collect();
        l.lock()
            .unwrap()
            .push(format!("{name}@{}:{}", ctx.tick, kinds.join(",")));
        Ok(())
    })
    .on_events()
}

#[test]
fn step_to_next_event_jumps_the_clock_and_runs_only_event_systems() {
    let mut s = sim();
    let log = log();
    s.add(recorder("handler", &log));
    s.schedule_event(1_000_000, ev(1, 0)).unwrap();
    s.schedule_event(5, ev(2, 0)).unwrap();
    assert_eq!(s.next_event(), Some(5));

    // A plain step on a tick with no due event does not run the event system.
    s.step().unwrap();
    assert!(log.lock().unwrap().is_empty());
    assert_eq!(s.tick(), 1);

    assert_eq!(s.step_to_next_event().unwrap(), Some(5));
    assert_eq!(s.tick(), 6);
    assert_eq!(s.world.tick(), 2, "the world clock moves by one per step");
    assert_eq!(s.next_event(), Some(1_000_000));

    // A million empty ticks cost one step.
    assert_eq!(s.step_to_next_event().unwrap(), Some(1_000_000));
    assert_eq!(s.tick(), 1_000_001);
    assert_eq!(s.world.tick(), 3);
    assert_eq!(*log.lock().unwrap(), ["handler@5:2", "handler@1000000:1"]);

    assert_eq!(s.next_event(), None);
    assert_eq!(s.step_to_next_event().unwrap(), None);
    assert_eq!(s.tick(), 1_000_001, "nothing to do: the clock stays");
}

#[test]
fn same_tick_events_dispatch_in_kind_entity_data_order_whatever_the_scheduling_order() {
    let run = |reverse: bool| {
        let mut s = sim();
        let first = s.world.spawn((1_u8,)).unwrap();
        let second = s.world.spawn((2_u8,)).unwrap();
        let mut events = vec![
            ev(2, 5),
            Event {
                kind: 1,
                entity: Some(second),
                data: 0,
            },
            Event {
                kind: 1,
                entity: Some(first),
                data: 9,
            },
            ev(1, 3),
            Event {
                kind: 1,
                entity: Some(first),
                data: 4,
            },
            Event {
                kind: 1,
                entity: Some(first),
                data: 4,
            },
        ];
        if reverse {
            events.reverse();
        }
        for event in &events {
            s.schedule_event(3, *event).unwrap();
        }
        let seen: Arc<Mutex<Vec<Vec<Event>>>> = Arc::new(Mutex::new(Vec::new()));
        for name in ["a", "b"] {
            let seen = Arc::clone(&seen);
            let system = System::new(name, move |ctx| {
                seen.lock().unwrap().push(ctx.events().to_vec());
                Ok(())
            })
            .on_events();
            s.add(if name == "b" {
                system.after("a")
            } else {
                system
            });
        }
        let hash = s.agenda_hash();
        assert_eq!(s.step_to_next_event().unwrap(), Some(3));
        let seen = seen.lock().unwrap().clone();
        (seen, hash, first, second)
    };
    let (forward, forward_hash, first, second) = run(false);
    let (backward, backward_hash, _, _) = run(true);
    let expected = vec![
        ev(1, 3),
        Event {
            kind: 1,
            entity: Some(first),
            data: 4,
        },
        Event {
            kind: 1,
            entity: Some(first),
            data: 4,
        },
        Event {
            kind: 1,
            entity: Some(first),
            data: 9,
        },
        Event {
            kind: 1,
            entity: Some(second),
            data: 0,
        },
        ev(2, 5),
    ];
    assert_eq!(
        forward,
        [expected.clone(), expected.clone()],
        "every system sees the same slice"
    );
    assert_eq!(backward, forward);
    assert_eq!(
        forward_hash, backward_hash,
        "the hash follows the dispatch order"
    );
}

/// The trace of a run where parallel systems schedule events from their generator.
fn parallel_trace(threads: usize) -> (Vec<String>, u64) {
    #[derive(Clone, Copy)]
    struct Left(u64);
    #[derive(Clone, Copy)]
    struct Right(u64);
    let mut s = sim_with(threads);
    s.world
        .spawn_batch((0..64).map(|i| (Left(i), Right(i))))
        .unwrap();
    for (name, kind) in [("left", 10_u32), ("right", 20_u32)] {
        let system = System::parallel(name, move |ctx| {
            let due = ctx.events().len() as u64;
            let wait = 1 + u64::from(ctx.rng.next_u32() % 3);
            let data = u64::from(ctx.rng.next_u32()) ^ due;
            ctx.schedule_in(
                wait,
                Event {
                    kind,
                    entity: None,
                    data,
                },
            );
            ctx.schedule_in(
                wait,
                Event {
                    kind,
                    entity: None,
                    data,
                },
            );
            if kind == 10 {
                ctx.world.for_each::<(&mut Left,)>(|_, (l,)| l.0 += due)
            } else {
                ctx.world.for_each::<(&mut Right,)>(|_, (r,)| r.0 += due)
            }
        })
        .on_events();
        s.add(if kind == 10 {
            system.writes::<Left>()
        } else {
            system.writes::<Right>()
        });
    }
    let trace = Arc::new(Mutex::new(Vec::new()));
    let t = Arc::clone(&trace);
    s.add(
        System::new("trace", move |ctx| {
            let events: Vec<String> = ctx
                .events()
                .iter()
                .map(|e| format!("{}:{}", e.kind, e.data))
                .collect();
            t.lock()
                .unwrap()
                .push(format!("{}=[{}]", ctx.tick, events.join(" ")));
            Ok(())
        })
        .on_events()
        .after("left")
        .after("right"),
    );
    s.schedule_event(0, ev(1, 0)).unwrap();
    let steps = s.run_until(300).unwrap();
    assert!(
        steps > 50,
        "the events kept the simulation going: {steps} steps"
    );
    let trace = trace.lock().unwrap().clone();
    (trace, s.agenda_hash())
}

#[test]
fn events_scheduled_by_parallel_systems_give_the_same_trace_on_1_2_4_8_threads() {
    let one = parallel_trace(1);
    for threads in [2, 4, 8] {
        assert_eq!(parallel_trace(threads), one, "{threads} threads");
    }
}

#[test]
fn a_periodic_system_bounds_the_jump() {
    let mut s = sim();
    let log = log();
    s.add(recorder("handler", &log));
    let l = Arc::clone(&log);
    s.add(
        System::new("periodic", move |ctx| {
            l.lock().unwrap().push(format!("periodic@{}", ctx.tick));
            Ok(())
        })
        .every(10)
        .phase(3),
    );
    s.schedule_event(20, ev(4, 0)).unwrap();
    let mut targets = Vec::new();
    for _ in 0..4 {
        targets.push(s.step_to_next_event().unwrap());
    }
    assert_eq!(targets, [Some(7), Some(17), Some(20), Some(27)]);
    assert_eq!(
        *log.lock().unwrap(),
        ["periodic@7", "periodic@17", "handler@20:4", "periodic@27"]
    );
}

#[test]
fn a_period_one_system_keeps_the_clock_fixed_step() {
    let mut s = sim();
    let log = log();
    let l = Arc::clone(&log);
    s.add(System::new("every", move |ctx| {
        l.lock().unwrap().push(ctx.tick.to_string());
        Ok(())
    }));
    s.schedule_event(1000, ev(1, 0)).unwrap();
    assert_eq!(s.run_until(4).unwrap(), 5);
    assert_eq!(s.tick(), 5);
    assert_eq!(s.world.tick(), 5);
    assert_eq!(*log.lock().unwrap(), ["0", "1", "2", "3", "4"]);
}

#[test]
fn a_deferred_or_disabled_system_moves_the_bound() {
    let mut s = sim();
    s.add_group(SystemGroup::new("off")).unwrap();
    s.add(System::new("muted", |_| Ok(())).in_group("off"));
    s.add(System::new("slow", |_| Ok(())).every(50));
    s.set_group_enabled("off", false);
    // Tick 0 is due for both; the muted one is in a disabled group, so 50 is the next.
    assert_eq!(s.step_to_next_event().unwrap(), Some(0));
    assert_eq!(s.step_to_next_event().unwrap(), Some(50));
    s.set_group_enabled("off", true);
    assert_eq!(s.step_to_next_event().unwrap(), Some(51));

    // A system deferred by the budget is due on the next tick.
    let mut s = sim();
    s.set_budget(Some(1));
    s.add(System::new("first", |_| Ok(())).every(100).cost(1));
    s.add(System::new("second", |_| Ok(())).every(100).cost(1));
    assert_eq!(s.step_to_next_event().unwrap(), Some(0));
    assert_eq!(s.stats().deferred, 1);
    assert_eq!(s.step_to_next_event().unwrap(), Some(1));
    assert_eq!(s.step_to_next_event().unwrap(), Some(100));
}

#[test]
fn scheduling_in_the_past_is_atl_sim_0014() {
    let mut s = sim();
    for _ in 0..3 {
        s.step().unwrap();
    }
    let text = s.schedule_event(2, ev(1, 0)).unwrap_err().to_string();
    assert!(text.contains("ATL-SIM-0014"), "{text}");
    assert!(text.contains('2') && text.contains('3'), "{text}");
    assert_eq!(s.next_event(), None, "a refused event is not kept");
    s.schedule_event(3, ev(1, 0)).unwrap();
    assert_eq!(s.next_event(), Some(3), "the current tick is not the past");
}

#[test]
fn dt_after_a_jump_is_the_simulated_time_since_the_last_run() {
    let mut s = sim();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let d = Arc::clone(&seen);
    s.add(
        System::new("handler", move |ctx| {
            d.lock().unwrap().push(ctx.dt);
            Ok(())
        })
        .on_events(),
    );
    s.schedule_event(4, ev(1, 0)).unwrap();
    s.schedule_event(104, ev(1, 0)).unwrap();
    assert_eq!(s.run_until(u64::MAX).unwrap(), 2);
    let step = s.step_seconds();
    assert_eq!(*seen.lock().unwrap(), [step, step * 100.0]);
}

#[test]
fn an_empty_agenda_returns_none_and_runs_nothing() {
    let mut s = sim();
    assert_eq!(s.step_to_next_event().unwrap(), None);
    let log = log();
    s.add(recorder("handler", &log));
    assert_eq!(s.next_event(), None);
    assert_eq!(s.step_to_next_event().unwrap(), None);
    assert_eq!(s.run_until(1_000).unwrap(), 0);
    assert_eq!(s.tick(), 0);
    assert_eq!(s.world.tick(), 0);
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn a_turn_based_loop_steps_one_turn_per_event() {
    // fixed: the kind of a turn event in this test
    const TURN: u32 = 7;
    let mut s = sim();
    s.set_paused(true);
    let log = log();
    let l = Arc::clone(&log);
    s.add(
        System::new("turn", move |ctx| {
            for event in ctx.events() {
                l.lock()
                    .unwrap()
                    .push(format!("turn {} at {}", event.data, ctx.tick));
            }
            Ok(())
        })
        .on_events(),
    );
    assert_eq!(
        s.run_frame(10.0).unwrap(),
        0,
        "paused: the frame runs nothing"
    );
    for turn in 0..3 {
        let now = s.tick();
        s.schedule_event(now, ev(TURN, turn)).unwrap();
        assert_eq!(s.step_to_next_event().unwrap(), Some(now));
        assert_eq!(
            s.step_to_next_event().unwrap(),
            None,
            "waits for the next turn"
        );
    }
    assert_eq!(
        *log.lock().unwrap(),
        ["turn 0 at 0", "turn 1 at 1", "turn 2 at 2"]
    );
}

#[test]
fn schedule_in_zero_is_the_next_tick_and_reactions_chain() {
    let mut s = sim();
    let log = log();
    s.add(recorder("handler", &log));
    s.add(
        System::new("react", |ctx| {
            if ctx.events().iter().any(|e| e.kind == 1) {
                ctx.schedule_in(0, ev(2, 0));
                ctx.schedule_in(40, ev(3, 0));
            }
            Ok(())
        })
        .on_events(),
    );
    s.schedule_event(10, ev(1, 0)).unwrap();
    assert_eq!(s.run_until(u64::MAX).unwrap(), 3);
    assert_eq!(
        *log.lock().unwrap(),
        ["handler@10:1", "handler@11:2", "handler@50:3"]
    );
}

#[test]
fn run_until_stops_at_the_last_tick() {
    let mut s = sim();
    let log = log();
    s.add(recorder("handler", &log));
    for at in [5, 9, 10, 11] {
        s.schedule_event(at, ev(1, at)).unwrap();
    }
    assert_eq!(s.run_until(10).unwrap(), 3);
    assert_eq!(s.next_event(), Some(11));
    assert_eq!(s.tick(), 11);
}

#[test]
fn a_failed_run_drops_the_events_it_scheduled() {
    let mut s = sim();
    s.add(
        System::new("fails", |ctx| {
            ctx.schedule_in(1, ev(9, 0));
            Err(atlas_core::AtlasError::InvalidArgument("no".into()))
        })
        .on_events(),
    );
    s.schedule_event(0, ev(1, 0)).unwrap();
    assert_eq!(s.step_to_next_event().unwrap(), Some(0));
    assert_eq!(s.next_event(), None);
}

#[test]
fn the_agenda_hash_changes_with_the_tick_and_the_content() {
    let hash_of = |events: &[(u64, Event)]| {
        let mut s = sim();
        for (at, event) in events {
            s.schedule_event(*at, *event).unwrap();
        }
        s.agenda_hash()
    };
    let base = hash_of(&[(1, ev(1, 2))]);
    assert_eq!(base, hash_of(&[(1, ev(1, 2))]));
    assert_ne!(base, hash_of(&[]));
    assert_ne!(base, hash_of(&[(2, ev(1, 2))]));
    assert_ne!(base, hash_of(&[(1, ev(2, 2))]));
    assert_ne!(base, hash_of(&[(1, ev(1, 3))]));
    assert_ne!(base, hash_of(&[(1, ev(1, 2)), (1, ev(1, 2))]));
    let mut s = sim();
    let entity = s.world.spawn((0_u8,)).unwrap();
    let with_entity = Event {
        kind: 1,
        entity: Some(entity),
        data: 2,
    };
    s.schedule_event(1, with_entity).unwrap();
    assert_ne!(base, s.agenda_hash());
}

#[test]
fn an_event_system_is_never_deferred_by_the_budget() {
    let mut s = sim();
    let log = log();
    s.set_budget(Some(1));
    s.add(System::new("busy", |_| Ok(())).cost(1).priority(10));
    s.add(recorder("handler", &log).cost(5));
    s.schedule_event(0, ev(1, 0)).unwrap();
    s.step().unwrap();
    assert_eq!(*log.lock().unwrap(), ["handler@0:1"]);
    assert_eq!(s.stats().deferred, 0);
}

#[test]
fn a_failed_step_keeps_the_events_of_its_tick() {
    let mut s = sim();
    let log = log();
    let mut tries = 0;
    s.add(
        System::new("flaky", move |_| {
            tries += 1;
            if tries == 1 {
                Err(atlas_core::AtlasError::InvalidArgument("first".into()))
            } else {
                Ok(())
            }
        })
        .policy(crate::FailurePolicy::FailFast)
        .on_events()
        .priority(1),
    );
    s.add(recorder("handler", &log));
    s.schedule_event(0, ev(5, 0)).unwrap();
    assert!(s.step().is_err());
    assert_eq!(s.tick(), 0, "the clock did not move");
    s.schedule_event(0, ev(3, 0)).unwrap();
    s.step().unwrap();
    assert_eq!(*log.lock().unwrap(), ["handler@0:3,5"]);
    s.step().unwrap();
    assert_eq!(*log.lock().unwrap(), ["handler@0:3,5"], "consumed once");
}

#[test]
fn a_parallel_event_system_sees_the_due_events_whatever_the_budget() {
    let mut s = sim();
    s.set_budget(Some(1));
    s.add(System::new("busy", |_| Ok(())).cost(1).priority(10));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events = Arc::clone(&seen);
    s.add(
        System::parallel("handler", move |ctx| {
            events.lock().unwrap().extend_from_slice(ctx.events());
            Ok(())
        })
        .on_events()
        .cost(5),
    );
    s.schedule_event(0, ev(2, 8)).unwrap();
    s.schedule_event(0, ev(1, 9)).unwrap();
    s.step().unwrap();
    assert_eq!(*seen.lock().unwrap(), [ev(1, 9), ev(2, 8)]);
    assert_eq!(s.stats().deferred, 0);
}

#[test]
fn a_quarantined_system_does_not_bound_the_jump() {
    let mut s = sim();
    s.add(
        System::new("broken", |_| {
            Err(atlas_core::AtlasError::InvalidArgument("no".into()))
        })
        .policy(crate::FailurePolicy::Quarantine),
    );
    s.schedule_event(40, ev(1, 0)).unwrap();
    assert_eq!(s.step_to_next_event().unwrap(), Some(0));
    assert_eq!(s.quarantined(), ["broken"]);
    assert_eq!(s.step_to_next_event().unwrap(), Some(40));
}

#[test]
fn due_events_come_in_the_same_order_and_later_ones_stay() {
    let mut agenda = crate::agenda::Agenda::default();
    for (at, event) in [
        (7, ev(1, 1)),
        (5, ev(3, 0)),
        (6, ev(2, 0)),
        (5, ev(1, 9)),
        (4, ev(9, 9)),
        (5, ev(1, 2)),
        (6, ev(1, 0)),
    ] {
        agenda.schedule(at, event);
    }
    let mut out = vec![ev(8, 8)];
    agenda.take_due(3, &mut out);
    assert_eq!(out, [ev(8, 8)], "none is due, and what was there stays");
    out.clear();
    // By tick first, then by the event.
    let due = [ev(9, 9), ev(1, 2), ev(1, 9), ev(3, 0), ev(1, 0), ev(2, 0)];
    agenda.take_due(6, &mut out);
    assert_eq!(out, due);
    out.clear();
    assert_eq!(agenda.waiting(), [(7, ev(1, 1))]);
    agenda.take_due(u64::MAX, &mut out);
    assert_eq!(out, [ev(1, 1)]);
    assert_eq!(agenda.next(), None);
}
