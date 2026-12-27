//! Parallel systems: systems that declare their access run at the same time when nothing
//! conflicts, see the world as it was at the start of their stage, and give the same result as
//! running them one after the other.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atlas_core::AtlasError;
use atlas_math::Seed;

use crate::{FailurePolicy, SimConfig, Simulation, System};

/// How long a system waits to see the other one start before the test calls it hung: a guard
/// against a hang only, never a speed claim (loaded builds stretched short guards, 2026-12-06).
const HANG: Duration = Duration::from_mins(5);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pos(f64);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Vel(f64);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hp(u64);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tag(u64);

fn sim_with(threads: usize) -> Simulation {
    let mut s = Simulation::new(SimConfig {
        seed: Seed::new(3),
        rate_hz: 64,
        threads,
    })
    .unwrap();
    s.world
        .spawn_batch((0..500).map(|i| (Pos(f64::from(i)), Vel(0.5))))
        .unwrap();
    s.world
        .spawn_batch((0..300).map(|_| (Hp(1000), Pos(0.0))))
        .unwrap();
    s
}

fn state(s: &mut Simulation) -> Vec<u64> {
    let mut out = Vec::new();
    s.world
        .for_each::<(&Pos,)>(|e, (p,)| {
            out.push((u64::from(e.index()) * 1_000_003) ^ p.0.to_bits());
        })
        .unwrap();
    s.world
        .for_each::<(&Hp,)>(|e, (h,)| {
            out.push((u64::from(e.index()) * 7) ^ h.0);
        })
        .unwrap();
    out.sort_unstable();
    out
}

fn add_motion(s: &mut Simulation, parallel: bool) {
    if parallel {
        s.add(
            System::parallel("move", |ctx| {
                ctx.world
                    .for_each::<(&mut Pos, &Vel)>(|_, (p, v)| p.0 += v.0)
            })
            .reads::<Vel>()
            .writes::<Pos>(),
        );
        s.add(
            System::parallel("decay", |ctx| {
                let tick = ctx.tick;
                ctx.world.for_each::<(&mut Hp,)>(move |_, (h,)| {
                    h.0 = h.0.wrapping_mul(31).wrapping_add(tick);
                })
            })
            .writes::<Hp>(),
        );
    } else {
        s.add(System::new("move", |ctx| {
            ctx.world
                .for_each::<(&mut Pos, &Vel)>(|_, (p, v)| p.0 += v.0)
        }));
        s.add(System::new("decay", |ctx| {
            let tick = ctx.tick;
            ctx.world.for_each::<(&mut Hp,)>(move |_, (h,)| {
                h.0 = h.0.wrapping_mul(31).wrapping_add(tick);
            })
        }));
    }
}

#[test]
fn systems_with_disjoint_access_really_run_at_the_same_time() {
    let mut s = sim_with(4);
    let flags = Arc::new([AtomicBool::new(false), AtomicBool::new(false)]);
    let saw_each_other = Arc::new(AtomicUsize::new(0));
    for (mine, theirs, name) in [(0_usize, 1_usize, "a"), (1, 0, "b")] {
        let (flags, saw) = (Arc::clone(&flags), Arc::clone(&saw_each_other));
        let system = System::parallel(name, move |_| {
            flags[mine].store(true, Ordering::SeqCst);
            let deadline = Instant::now() + HANG;
            while !flags[theirs].load(Ordering::SeqCst) && Instant::now() < deadline {
                std::thread::yield_now();
            }
            if flags[theirs].load(Ordering::SeqCst) {
                saw.fetch_add(1, Ordering::SeqCst);
            }
            Ok(())
        });
        s.add(if mine == 0 {
            system.writes::<Pos>()
        } else {
            system.writes::<Hp>()
        });
    }
    s.step().unwrap();
    assert_eq!(
        saw_each_other.load(Ordering::SeqCst),
        2,
        "each system saw the other running while it ran"
    );
}

#[test]
fn the_result_is_the_one_of_running_the_same_systems_one_after_the_other() {
    let run = |parallel: bool, threads: usize| {
        let mut s = sim_with(threads);
        add_motion(&mut s, parallel);
        for _ in 0..20 {
            s.step().unwrap();
        }
        state(&mut s)
    };
    let reference = run(false, 1);
    for threads in [1, 2, 4, 8] {
        assert_eq!(run(true, threads), reference, "{threads} threads");
    }
}

#[test]
fn systems_that_conflict_never_overlap() {
    let mut s = sim_with(4);
    let active = Arc::new(AtomicUsize::new(0));
    let worst = Arc::new(AtomicUsize::new(0));
    for name in ["first", "second", "third"] {
        let (active, worst) = (Arc::clone(&active), Arc::clone(&worst));
        s.add(
            System::parallel(name, move |ctx| {
                let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                worst.fetch_max(now, Ordering::SeqCst);
                ctx.world.for_each::<(&mut Pos,)>(|_, (p,)| p.0 += 1.0)?;
                // Stay inside the system for a while so an overlap would be seen; a count of
                // yields, not a time, so a loaded machine changes nothing but the speed.
                for _ in 0..2_000 {
                    std::thread::yield_now();
                }
                active.fetch_sub(1, Ordering::SeqCst);
                Ok(())
            })
            .writes::<Pos>(),
        );
    }
    for _ in 0..3 {
        s.step().unwrap();
    }
    assert_eq!(
        worst.load(Ordering::SeqCst),
        1,
        "writers of one component take turns"
    );
}

#[test]
fn an_undeclared_access_is_an_error_and_the_policy_handles_it() {
    let mut s = sim_with(2);
    s.add(
        System::parallel("sneaky", |ctx| {
            // Declared as a reader of `Vel`, it tries to write `Pos`.
            ctx.world.for_each::<(&mut Pos,)>(|_, (p,)| p.0 = -1.0)
        })
        .reads::<Vel>(),
    );
    add_motion(&mut s, true);
    s.step().unwrap();
    let message = s
        .diagnostics
        .recent()
        .into_iter()
        .map(|d| d.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        message.contains("ATL-SIM-") && message.contains("sneaky"),
        "{message}"
    );
    assert!(
        message.contains("ATL-ECS-0006") || message.contains("did not declare"),
        "{message}"
    );
    let mut untouched = true;
    s.world
        .for_each::<(&Pos,)>(|_, (p,)| untouched &= p.0 >= 0.0)
        .unwrap();
    assert!(untouched, "the refused write changed nothing");
}

#[test]
fn a_stage_sees_the_world_as_it_was_at_its_start_and_the_next_stage_sees_the_commands() {
    let mut s = sim_with(4);
    let seen_by_reader = Arc::new(Mutex::new(Vec::new()));
    s.add(
        System::parallel("spawner", |ctx| {
            ctx.commands.spawn((Tag(ctx.tick),));
            Ok(())
        })
        .writes::<Hp>(),
    );
    let log = Arc::clone(&seen_by_reader);
    s.add(
        System::parallel("same_stage_reader", move |ctx| {
            let mut tags = 0;
            ctx.world.for_each::<(&Tag,)>(|_, _| tags += 1)?;
            log.lock().unwrap().push(("same", ctx.tick, tags));
            Ok(())
        })
        .reads::<Tag>(),
    );
    let log = Arc::clone(&seen_by_reader);
    s.add(
        System::parallel("later_reader", move |ctx| {
            let mut tags = 0;
            ctx.world.for_each::<(&Tag,)>(|_, _| tags += 1)?;
            log.lock().unwrap().push(("later", ctx.tick, tags));
            Ok(())
        })
        .reads::<Tag>()
        .after("spawner"),
    );
    s.step().unwrap();
    s.step().unwrap();
    let log = seen_by_reader.lock().unwrap().clone();
    let count = |who: &str, tick: u64| log.iter().find(|e| e.0 == who && e.1 == tick).unwrap().2;
    // `spawner` writes Hp and `same_stage_reader` reads Tag: no conflict, same stage.
    assert_eq!(
        count("same", 0),
        0,
        "does not see what spawner makes in its own stage"
    );
    assert_eq!(count("same", 1), 1, "sees it on the next tick");
    // `later_reader` is ordered after `spawner`, so it is in a later stage.
    assert_eq!(
        count("later", 0),
        1,
        "a later stage sees the commands of the earlier one"
    );
}

#[test]
fn a_budget_defers_parallel_systems_exactly_as_it_defers_sequential_ones() {
    let order = |parallel: bool| {
        let mut s = sim_with(4);
        s.set_budget(Some(2));
        let log = Arc::new(Mutex::new(Vec::new()));
        for (name, component) in [("a", 0), ("b", 1), ("c", 2)] {
            let l = Arc::clone(&log);
            let make = |p: bool| {
                let l = Arc::clone(&l);
                if p {
                    System::parallel(name, move |ctx| {
                        l.lock().unwrap().push(format!("{name}@{}", ctx.tick));
                        Ok(())
                    })
                } else {
                    System::new(name, move |ctx| {
                        l.lock().unwrap().push(format!("{name}@{}", ctx.tick));
                        Ok(())
                    })
                }
            };
            let system = make(parallel).cost(1);
            s.add(match component {
                0 => system.writes::<Pos>(),
                1 => system.writes::<Hp>(),
                _ => system.writes::<Vel>(),
            });
        }
        for _ in 0..3 {
            s.step().unwrap();
        }
        let mut seen = log.lock().unwrap().clone();
        // The order inside a tick may differ between threads; the set per tick may not.
        seen.sort();
        seen
    };
    assert_eq!(order(true), order(false));
}

#[test]
fn a_failing_parallel_system_is_handled_by_its_policy_and_the_others_are_kept() {
    let mut s = sim_with(4);
    add_motion(&mut s, true);
    s.add(
        System::parallel("bad", |ctx| {
            ctx.commands.spawn((Tag(99),));
            Err(AtlasError::InvalidArgument("it broke".into()))
        })
        .writes::<Tag>()
        .policy(FailurePolicy::Skip),
    );
    s.step().unwrap();
    let mut tags = 0;
    s.world.for_each::<(&Tag,)>(|_, _| tags += 1).unwrap();
    assert_eq!(tags, 0, "the commands of a failed run are discarded");
    let moved = {
        let mut x = 0.0;
        s.world
            .for_each::<(&Pos, &Vel)>(|_, (p, _)| x += p.0)
            .unwrap();
        x
    };
    assert!(moved > 0.0, "the other systems of the stage still ran");

    let mut strict = sim_with(2);
    strict.add(
        System::parallel("fatal", |_| Err(AtlasError::InvalidArgument("stop".into())))
            .writes::<Tag>()
            .policy(FailurePolicy::FailFast),
    );
    add_motion(&mut strict, true);
    let error = strict.step().unwrap_err().to_string();
    assert!(error.contains("stop"), "{error}");
}

#[test]
fn a_parallel_system_is_retried_on_its_own_and_a_panic_is_contained() {
    let mut s = sim_with(4);
    let attempts = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&attempts);
    s.add(
        System::parallel("flaky", move |ctx| {
            if counter.fetch_add(1, Ordering::SeqCst) < 2 {
                return Err(AtlasError::InvalidArgument("not yet".into()));
            }
            ctx.world.for_each::<(&mut Hp,)>(|_, (h,)| h.0 += 1)
        })
        .writes::<Hp>()
        .policy(FailurePolicy::Retry { max: 3 }),
    );
    add_motion(&mut s, true);
    s.step().unwrap();
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        3,
        "two failures, then success"
    );

    let mut p = sim_with(4);
    p.add(System::parallel("bomb", |_| panic!("boom")).writes::<Tag>());
    add_motion(&mut p, true);
    p.step().unwrap();
    let report = p
        .diagnostics
        .recent()
        .into_iter()
        .map(|d| d.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        report.contains("boom") || report.contains("panicked"),
        "{report}"
    );
}

#[test]
fn the_observer_sees_every_parallel_system_in_order_with_its_commands_applied() {
    let mut s = sim_with(4);
    s.add(
        System::parallel("a", |ctx| {
            ctx.commands.spawn((Tag(1),));
            Ok(())
        })
        .writes::<Pos>(),
    );
    s.add(
        System::parallel("b", |ctx| {
            ctx.commands.spawn((Tag(2),));
            Ok(())
        })
        .writes::<Hp>(),
    );
    let mut counts = Vec::new();
    s.step_observed(&mut |name, world| {
        let mut tags = 0;
        for entity in world.iter_entities() {
            if world.get::<Tag>(entity).is_some() {
                tags += 1;
            }
        }
        counts.push((name, tags));
    })
    .unwrap();
    assert_eq!(counts, [("a", 1), ("b", 2)]);
}

#[test]
fn the_schedule_says_which_stage_each_system_is_in() {
    let mut s = sim_with(2);
    add_motion(&mut s, true);
    s.add(System::new("blind", |_| Ok(())));
    s.add(System::parallel("mover_again", |_| Ok(())).writes::<Pos>());
    let schedule = s.schedule().unwrap().clone();
    // move and decay do not conflict: one stage. blind touches everything: its own stage.
    assert_eq!(schedule.stage_of(0), schedule.stage_of(1));
    assert_ne!(schedule.stage_of(2), schedule.stage_of(0));
    assert!(schedule.stage_of(3) > schedule.stage_of(2));
    assert_eq!(schedule.stage_of(99), usize::MAX, "no such system");
}

#[test]
fn a_parallel_system_that_degraded_runs_its_exclusive_fallback_alone_from_then_on() {
    let mut s = sim_with(4);
    let primary_runs = Arc::new(AtomicU64::new(0));
    let fallback_runs = Arc::new(AtomicU64::new(0));
    let (p, f) = (Arc::clone(&primary_runs), Arc::clone(&fallback_runs));
    s.add(
        System::parallel("fragile", move |_| {
            p.fetch_add(1, Ordering::SeqCst);
            Err(AtlasError::InvalidArgument("broken".into()))
        })
        .writes::<Tag>()
        .policy(FailurePolicy::Degrade)
        .fallback(move |ctx| {
            f.fetch_add(1, Ordering::SeqCst);
            ctx.resources.insert(7_u32);
            Ok(())
        }),
    );
    add_motion(&mut s, true);
    for _ in 0..4 {
        s.step().unwrap();
    }
    assert_eq!(
        primary_runs.load(Ordering::SeqCst),
        1,
        "it failed once and never ran again"
    );
    assert_eq!(
        fallback_runs.load(Ordering::SeqCst),
        4,
        "the fallback ran in the failing tick and in every one after"
    );
    assert_eq!(
        s.resources.get::<u32>(),
        Some(&7),
        "the fallback has the resources a parallel body lacks"
    );
}

#[test]
fn access_declared_by_type_identifier_is_the_one_declared_by_type() {
    use std::any::TypeId;
    let mut s = sim_with(2);
    s.add(System::new("by type", |_| Ok(())).writes::<Pos>());
    let by_id = System::new("by id", |_| Ok(()))
        .reads_id(TypeId::of::<Pos>(), "Pos")
        .writes_id(TypeId::of::<Hp>(), "Hp");
    s.add(by_id);
    s.add(System::new("other", |_| Ok(())).reads::<Vel>());
    s.add(System::new("hp", |_| Ok(())).reads::<Hp>());
    let schedule = s.schedule().unwrap();
    let stages: Vec<usize> = (0..4).map(|i| schedule.stage_of(i)).collect();
    assert_eq!(stages, [0, 1, 0, 2]);
    let pairs: Vec<_> = schedule
        .ambiguities()
        .iter()
        .map(|a| (a.first.to_string(), a.second.to_string()))
        .collect();
    let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    assert_eq!(pairs, [pair("by type", "by id"), pair("by id", "hp")]);
}

#[test]
fn a_system_that_keeps_its_place_conflicts_without_being_ambiguous() {
    let build = |first: bool, second: bool| {
        let mut s = sim_with(2);
        for (name, placed) in [("a", first), ("b", second)] {
            let system = System::new(name, |_| Ok(())).writes::<Pos>();
            s.add(if placed {
                system.keeps_its_place()
            } else {
                system
            });
        }
        let schedule = s.schedule().unwrap();
        let stages = [schedule.stage_of(0), schedule.stage_of(1)];
        (schedule.ambiguities().len(), stages)
    };
    assert_eq!(build(false, false), (1, [0, 1]));
    for (first, second) in [(true, false), (false, true), (true, true)] {
        assert_eq!(build(first, second), (0, [0, 1]), "still not in one stage");
    }
}

#[test]
fn a_stage_after_one_that_stopped_leaves_out_what_was_not_applied() {
    for panics in [false, true] {
        for threads in [1, 4] {
            let mut s = sim_with(threads);
            // The first of the stage stops the second step; what the other one asked for in that
            // step is never applied.
            let mut steps = 0;
            let first = System::parallel("first", move |ctx| {
                steps += 1;
                match steps {
                    2 if panics => panic!("stops"),
                    2 => Err(AtlasError::InvalidArgument("stops".into())),
                    _ => ctx.world.for_each::<(&mut Hp,)>(|_, (h,)| h.0 += 1),
                }
            });
            let first = first.writes::<Hp>().policy(FailurePolicy::FailFast);
            s.add(first.priority(1));
            let mut runs = 0;
            let spawns = System::parallel("spawns", move |ctx| {
                runs += 1;
                ctx.commands.spawn((Tag(runs),));
                ctx.world.for_each::<(&mut Vel,)>(|_, (v,)| v.0 += 1.0)
            });
            s.add(spawns.writes::<Vel>());
            assert_eq!(s.schedule().unwrap().stages().len(), 1);
            s.step().unwrap();
            assert!(s.step().is_err());
            assert_eq!(s.tick(), 1, "the clock did not move");
            s.step().unwrap();
            let mut tags = Vec::new();
            s.world
                .for_each::<(&Tag,)>(|_, (tag,)| tags.push(tag.0))
                .unwrap();
            assert_eq!(tags, [1, 3], "{threads} threads, a panic: {panics}");
            let mut speeds = Vec::new();
            s.world
                .for_each::<(&Vel,)>(|_, (v,)| speeds.push(v.0))
                .unwrap();
            assert_eq!(speeds, vec![3.5; 500], "it ran three times on every row");
        }
    }
}

/// A system given to a second simulation goes on with what its function holds, and so do its
/// order, its policy and its fallback, however many simulations it was given to.
#[test]
fn a_shared_system_runs_the_same_function_in_every_simulation() {
    let calls = Arc::new(AtomicU64::new(0));
    let (n, f) = (Arc::clone(&calls), Arc::clone(&calls));
    let mut held = 0;
    let mut kept = [
        System::parallel("reads", move |_| {
            n.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .writes::<Tag>()
        .after("counts"),
        System::new("counts", move |ctx| {
            held += 1;
            ctx.resources.insert(held);
            assert_ne!(held, 3, "broken");
            Ok(())
        })
        .every(2)
        .policy(FailurePolicy::Degrade)
        .fallback(move |_| {
            f.fetch_add(100, Ordering::SeqCst);
            Ok(())
        }),
    ];
    for round in 1..=3_i32 {
        let mut s = sim_with(2);
        for system in &mut kept {
            s.add(system.share());
        }
        s.step().unwrap();
        s.step().unwrap();
        assert_eq!(s.resources.get::<i32>(), Some(&round), "{round}");
        let order: Vec<_> = s.schedule().unwrap().order().to_vec();
        assert_eq!(order, ["counts", "reads"]);
        assert_eq!(s.quarantined(), [""; 0]);
    }
    // Two ticks of `reads` a round, and the fallback in the one where `counts` failed.
    assert_eq!(calls.load(Ordering::SeqCst), 106);
}
