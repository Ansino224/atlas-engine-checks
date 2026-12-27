//! Tests of `sim`: stages, the schedule hash, randomness, the configuration, slices and the budget.

use std::sync::{Arc, Mutex};

use atlas_math::Seed;

use super::tests::{logged, sim, Position, Velocity};
use super::{SimConfig, Simulation};
use crate::{Name, System};

fn stages_of(systems: Vec<System>) -> Vec<Vec<Name>> {
    let mut s = sim();
    for system in systems {
        s.add(system);
    }
    s.schedule().unwrap().stages().to_vec()
}

#[test]
fn systems_with_disjoint_access_share_a_stage_and_readers_share_with_readers() {
    let stages = stages_of(vec![
        System::new("move", |_| Ok(())).writes::<Position>(),
        System::new("spin", |_| Ok(())).writes::<Velocity>(),
        System::new("look", |_| Ok(())).reads::<f32>(),
        System::new("look2", |_| Ok(())).reads::<f32>(),
    ]);
    assert_eq!(stages, [["move", "spin", "look", "look2"]]);
}

#[test]
fn a_conflict_or_an_ordering_puts_the_later_system_in_a_later_stage() {
    let conflict = stages_of(vec![
        System::new("w", |_| Ok(())).writes::<Position>(),
        System::new("r", |_| Ok(())).reads::<Position>(),
        System::new("other", |_| Ok(())).writes::<Velocity>(),
    ]);
    assert_eq!(conflict, [vec!["w", "other"], vec!["r"]]);
    let ordered = stages_of(vec![
        System::new("a", |_| Ok(())).writes::<Position>(),
        System::new("b", |_| Ok(())).writes::<Velocity>().after("a"),
    ]);
    assert_eq!(
        ordered,
        [["a"], ["b"]],
        "an order is kept even without a conflict"
    );
    let chain = stages_of(vec![
        System::new("a", |_| Ok(())).writes::<Position>(),
        System::new("mid", |_| Ok(()))
            .writes::<Velocity>()
            .after("a"),
        System::new("c", |_| Ok(())).writes::<f32>().after("mid"),
    ]);
    assert_eq!(chain, [["a"], ["mid"], ["c"]]);
}

#[test]
fn a_system_goes_after_the_deepest_system_it_must_follow_not_the_last_one() {
    let stages = stages_of(vec![
        System::new("a", |_| Ok(())).writes::<Position>(),
        System::new("b", |_| Ok(())).writes::<Position>(),
        System::new("c", |_| Ok(())).writes::<Velocity>(),
        System::new("d", |_| Ok(()))
            .reads::<Position>()
            .reads::<Velocity>(),
    ]);
    assert_eq!(stages, [vec!["a", "c"], vec!["b"], vec!["d"]]);
}

#[test]
fn a_system_with_no_declared_access_runs_alone() {
    let stages = stages_of(vec![
        System::new("x", |_| Ok(())).writes::<Position>(),
        System::new("blind", |_| Ok(())),
        System::new("y", |_| Ok(())).writes::<Velocity>(),
    ]);
    assert_eq!(stages, [vec!["x"], vec!["blind"], vec!["y"]]);
}

#[test]
fn every_conflicting_or_ordered_pair_lands_in_increasing_stages() {
    let mut s = sim();
    for (name, access) in [("a", 0), ("b", 1), ("c", 0), ("d", 2), ("e", 1), ("f", 0)] {
        let system = System::new(name, |_| Ok(()));
        s.add(match access {
            0 => system.writes::<Position>(),
            1 => system.reads::<Position>().writes::<Velocity>(),
            _ => system.reads::<Velocity>(),
        });
    }
    let schedule = s.schedule().unwrap();
    let stage_of = |name: &str| {
        schedule
            .stages()
            .iter()
            .position(|stage| stage.iter().any(|n| n == name))
            .unwrap()
    };
    let order = schedule.order().to_vec();
    for (i, first) in order.iter().enumerate() {
        for second in &order[i + 1..] {
            let conflict = schedule.ambiguities().iter().any(|a| {
                (&a.first, &a.second) == (first, second) || (&a.first, &a.second) == (second, first)
            });
            if conflict {
                assert!(
                    stage_of(first) < stage_of(second),
                    "{first} before {second}"
                );
            }
        }
    }
    let flat: usize = schedule.stages().iter().map(Vec::len).sum();
    assert_eq!(flat, 6, "every system is in exactly one stage");
}

#[test]
fn strict_mode_turns_an_ambiguity_into_an_error() {
    let mut s = sim();
    s.set_strict_schedule(true);
    s.add(System::new("a", |_| Ok(())).writes::<Position>());
    s.add(System::new("b", |_| Ok(())).writes::<Position>());
    let error = s.step().unwrap_err().to_string();
    assert!(error.contains("SIM-0010"), "{error}");
    s.set_strict_schedule(false);
    s.step().unwrap();
}

#[test]
fn perturbing_the_pool_changes_how_the_work_is_scheduled_and_nothing_else() {
    use atlas_jobs::Perturbation;
    let mut s = sim();
    let threads = s.jobs().threads();
    assert_eq!(s.jobs().perturbation(), Perturbation::None);
    s.perturb(Perturbation::Reverse).unwrap();
    assert_eq!(s.jobs().perturbation(), Perturbation::Reverse);
    assert_eq!(s.jobs().threads(), threads, "the thread count is kept");
    // A system that sums with the pool gives the same number whatever the perturbation.
    let sum_with = |p: Perturbation| {
        let mut s = sim();
        s.perturb(p).unwrap();
        let total = Arc::new(Mutex::new(0_u64));
        let out = Arc::clone(&total);
        s.add(System::new("sum", move |ctx| {
            let part = ctx.jobs.parallel_reduce(
                1000,
                16,
                0_u64,
                |range| range.map(|i| i as u64).sum::<u64>(),
                |a, b| a.wrapping_mul(31).wrapping_add(b),
            );
            *out.lock().unwrap() = part;
            Ok(())
        }));
        s.step().unwrap();
        let value = *total.lock().unwrap();
        value
    };
    let plain = sum_with(Perturbation::None);
    assert_eq!(sum_with(Perturbation::Reverse), plain);
    assert_eq!(sum_with(Perturbation::Delays(3)), plain);
}

#[test]
fn the_schedule_hash_changes_with_the_order_and_not_with_the_threads() {
    let build = |threads: usize, swapped: bool| {
        let mut s = Simulation::new(SimConfig {
            seed: Seed::new(1),
            rate_hz: 64,
            threads,
        })
        .unwrap();
        let (a, b) = (System::new("a", |_| Ok(())), System::new("b", |_| Ok(())));
        if swapped {
            s.add(b);
            s.add(a);
        } else {
            s.add(a);
            s.add(b);
        }
        s
    };
    let mut reference = build(1, false);
    let hash = reference.schedule().unwrap().hash();
    assert_ne!(hash, 0);
    assert_eq!(build(4, false).schedule().unwrap().hash(), hash);
    assert_ne!(build(1, true).schedule().unwrap().hash(), hash);
    let mut constrained = build(1, false);
    constrained.add(System::new("c", |_| Ok(())));
    assert_ne!(
        constrained.schedule().unwrap().hash(),
        hash,
        "a new system changes it"
    );
}

#[test]
fn adding_a_system_after_stepping_rebuilds_the_schedule() {
    let mut s = sim();
    let log = Arc::new(Mutex::new(Vec::new()));
    s.add(logged("a", &log));
    s.step().unwrap();
    s.add(logged("b", &log).before("a"));
    s.step().unwrap();
    assert_eq!(*log.lock().unwrap(), ["a", "b", "a"]);
}

fn rolls(extra_system: bool, threads: usize) -> Vec<u32> {
    let mut s = Simulation::new(SimConfig {
        seed: Seed::new(99),
        rate_hz: 64,
        threads,
    })
    .unwrap();
    let out = Arc::new(Mutex::new(Vec::new()));
    let o = Arc::clone(&out);
    s.add(System::new("dice", move |ctx| {
        o.lock().unwrap().push(ctx.rng.next_u32());
        Ok(())
    }));
    if extra_system {
        s.add(System::new("noise", |ctx| {
            let _ = ctx.rng.next_u32();
            Ok(())
        }));
    }
    for _ in 0..5 {
        s.step().unwrap();
    }
    let rolled = out.lock().unwrap().clone();
    rolled
}

#[test]
fn randomness_depends_on_seed_system_and_tick_only() {
    let base = rolls(false, 1);
    assert_eq!(base.len(), 5);
    assert!(
        base.windows(2).all(|w| w[0] != w[1]),
        "each tick has its own stream"
    );
    assert_eq!(base, rolls(false, 4), "thread count does not matter");
    assert_eq!(
        base,
        rolls(true, 1),
        "other systems do not disturb this one"
    );
}

#[test]
fn run_frame_advances_the_fixed_steps_that_fit() {
    let mut s = sim();
    let steps = s.run_frame(3.0 / 64.0).unwrap();
    assert_eq!(steps, 3);
    assert_eq!(s.tick(), 3);
}

#[test]
fn rejects_an_invalid_configuration() {
    let bad_rate = SimConfig {
        seed: Seed::new(1),
        rate_hz: 0,
        threads: 1,
    };
    assert!(Simulation::new(bad_rate).is_err());
    let bad_threads = SimConfig {
        seed: Seed::new(1),
        rate_hz: 64,
        threads: 0,
    };
    assert!(Simulation::new(bad_threads).is_err());
}

fn covered(slices: u32, len: usize, runs: usize) -> Vec<Vec<usize>> {
    let mut s = sim();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let v = Arc::clone(&seen);
    s.add(
        System::new("sliced", move |ctx| {
            v.lock().unwrap().push(ctx.slice(len).collect::<Vec<_>>());
            Ok(())
        })
        .sliced(slices),
    );
    for _ in 0..runs {
        s.step().unwrap();
    }
    let out = seen.lock().unwrap().clone();
    out
}

#[test]
fn slices_partition_the_items_exactly_once_per_cycle() {
    let cycle = covered(4, 10, 4);
    assert_eq!(cycle.iter().map(Vec::len).collect::<Vec<_>>(), [2, 3, 2, 3]);
    let mut all: Vec<usize> = cycle.into_iter().flatten().collect();
    all.sort_unstable();
    assert_eq!(all, (0..10).collect::<Vec<_>>());
    assert_eq!(
        covered(4, 10, 8)[..4],
        covered(4, 10, 8)[4..],
        "the cycle repeats"
    );
}

#[test]
fn slices_cover_everything_even_with_fewer_items_than_slices() {
    let cycle = covered(5, 2, 5);
    let mut all: Vec<usize> = cycle.into_iter().flatten().collect();
    all.sort_unstable();
    assert_eq!(all, vec![0, 1]);
    assert!(covered(3, 0, 3).iter().all(Vec::is_empty));
}

#[test]
fn slice_index_counts_runs_not_ticks() {
    let mut s = sim();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let v = Arc::clone(&seen);
    s.add(
        System::new("sliced", move |ctx| {
            v.lock().unwrap().push((ctx.slice_index, ctx.slice_count));
            Ok(())
        })
        .every(2)
        .sliced(3),
    );
    for _ in 0..6 {
        s.step().unwrap();
    }
    assert_eq!(*seen.lock().unwrap(), [(0, 3), (1, 3), (2, 3)]);
}

#[test]
fn zero_slices_is_treated_as_one() {
    let cycle = covered(0, 4, 2);
    assert_eq!(cycle, [vec![0, 1, 2, 3], vec![0, 1, 2, 3]]);
}

fn budget_log(budget: Option<u32>, ticks: usize) -> (Vec<Vec<&'static str>>, Simulation) {
    let mut s = sim();
    s.set_budget(budget);
    let current = Arc::new(Mutex::new(Vec::new()));
    for (name, cost, priority) in [("a", 6, 2), ("b", 6, 1), ("c", 3, 0)] {
        let c = Arc::clone(&current);
        s.add(
            System::new(name, move |_| {
                c.lock().unwrap().push(name);
                Ok(())
            })
            .cost(cost)
            .priority(priority),
        );
    }
    let mut per_tick = Vec::new();
    for _ in 0..ticks {
        s.step().unwrap();
        per_tick.push(std::mem::take(&mut *current.lock().unwrap()));
    }
    (per_tick, s)
}

#[test]
fn without_a_budget_everything_runs() {
    let (log, s) = budget_log(None, 2);
    assert_eq!(log, [vec!["a", "b", "c"], vec!["a", "b", "c"]]);
    assert_eq!(s.stats().deferred, 0);
}

#[test]
fn a_budget_defers_the_lowest_priority_that_does_not_fit_and_nobody_starves() {
    let (log, s) = budget_log(Some(10), 6);
    assert_eq!(log[0], ["a", "c"]);
    assert_eq!(
        log[1],
        ["b", "c"],
        "the deferred system goes first next tick"
    );
    assert_eq!(log[2], ["a", "c"]);
    for name in ["a", "b", "c"] {
        let runs = log.iter().filter(|t| t.contains(&name)).count();
        assert!(runs >= 3, "{name} ran {runs} times");
    }
    assert_eq!(
        s.stats().deferred,
        6,
        "one system is deferred on each of the six ticks"
    );
    assert_eq!(s.stats().last_cost, 9);
}

#[test]
fn the_first_system_runs_even_if_it_alone_exceeds_the_budget() {
    let (log, _) = budget_log(Some(2), 3);
    assert!(log.iter().all(|t| !t.is_empty()), "{log:?}");
}
