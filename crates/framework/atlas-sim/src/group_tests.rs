//! Tests of system groups: ordering between groups and inside them, enable and disable, the
//! coded errors, and the same result on any thread count.

use std::sync::{Arc, Mutex};

use atlas_math::Seed;

use crate::{SimConfig, Simulation, System, SystemGroup};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pos(f64);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Vel(f64);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hp(u64);

type Log = Arc<Mutex<Vec<&'static str>>>;

fn sim(threads: usize) -> Simulation {
    Simulation::new(SimConfig {
        seed: Seed::new(11),
        rate_hz: 64,
        threads,
    })
    .unwrap()
}

fn logged(log: &Log, name: &'static str) -> System {
    let log = Arc::clone(log);
    System::new(name, move |_| {
        log.lock().unwrap().push(name);
        Ok(())
    })
}

#[test]
fn a_group_runs_its_systems_in_declared_order() {
    let log = Log::default();
    let mut s = sim(2);
    s.add_group(SystemGroup::new("g")).unwrap();
    s.add(logged(&log, "p").in_group("g"));
    s.add(logged(&log, "q").in_group("g"));
    s.add(logged(&log, "r").in_group("g"));
    s.step().unwrap();
    assert_eq!(*log.lock().unwrap(), ["p", "q", "r"], "registration order");

    // An order declared between two members beats registration order: r before p, and q (free,
    // registered before r) keeps its place among the ready systems.
    let log = Log::default();
    let mut s = sim(2);
    s.add_group(SystemGroup::new("g")).unwrap();
    s.add(logged(&log, "p").in_group("g"));
    s.add(logged(&log, "q").in_group("g"));
    s.add(logged(&log, "r").in_group("g").before("p"));
    s.step().unwrap();
    assert_eq!(*log.lock().unwrap(), ["q", "r", "p"]);
}

#[test]
fn group_order_between_groups_is_respected() {
    let log = Log::default();
    let mut s = sim(2);
    s.add_group(SystemGroup::new("first").before("second"))
        .unwrap();
    s.add_group(SystemGroup::new("second")).unwrap();
    // `b` is registered first and has the higher priority, yet its group runs second.
    s.add(logged(&log, "b").in_group("second").priority(10));
    s.add(logged(&log, "a").in_group("first"));
    s.step().unwrap();
    assert_eq!(*log.lock().unwrap(), ["a", "b"]);
}

#[test]
fn a_system_outside_any_group_behaves_as_before() {
    let log = Log::default();
    let mut s = sim(2);
    s.add(logged(&log, "x"));
    s.add(logged(&log, "y").every(2));
    assert_eq!(s.schedule().unwrap().order(), ["x", "y"]);
    for _ in 0..3 {
        s.step().unwrap();
    }
    assert_eq!(*log.lock().unwrap(), ["x", "y", "x", "x", "y"]);
}

#[test]
fn a_disabled_group_does_not_run_its_systems() {
    let log = Log::default();
    let mut s = sim(2);
    s.add_group(SystemGroup::new("g")).unwrap();
    s.add(logged(&log, "outside"));
    s.add(logged(&log, "inside").in_group("g"));
    assert!(s.set_group_enabled("g", false));
    assert!(!s.set_group_enabled("nope", false), "no such group");
    s.step().unwrap();
    assert_eq!(*log.lock().unwrap(), ["outside"]);
}

#[test]
fn enabling_a_group_again_runs_it_from_the_next_tick() {
    let ticks = Arc::new(Mutex::new(Vec::new()));
    let mut s = sim(2);
    s.add_group(SystemGroup::new("g")).unwrap();
    let t = Arc::clone(&ticks);
    s.add(
        System::new("member", move |ctx| {
            t.lock().unwrap().push(ctx.tick);
            Ok(())
        })
        .in_group("g"),
    );
    s.step().unwrap(); // tick 0 runs
    assert!(s.set_group_enabled("g", false));
    s.step().unwrap(); // tick 1 does not
    s.step().unwrap(); // tick 2 does not
    assert!(s.set_group_enabled("g", true));
    s.step().unwrap(); // tick 3 runs again
    assert_eq!(*ticks.lock().unwrap(), [0, 3]);
}

#[test]
fn a_cycle_between_groups_is_a_coded_error_naming_both() {
    let mut s = sim(1);
    s.add_group(SystemGroup::new("physics").before("render"))
        .unwrap();
    s.add_group(SystemGroup::new("render").before("physics"))
        .unwrap();
    s.add(System::new("a", |_| Ok(())).in_group("physics"));
    s.add(System::new("b", |_| Ok(())).in_group("render"));
    let text = s.step().unwrap_err().to_string();
    assert!(text.contains("ATL-SIM-0013"), "{text}");
    assert!(
        text.contains("physics") && text.contains("render"),
        "{text}"
    );
}

#[test]
fn an_unknown_group_name_is_a_coded_error() {
    let mut s = sim(1);
    s.add(System::new("a", |_| Ok(())).in_group("missing"));
    let text = s.step().unwrap_err().to_string();
    assert!(text.contains("ATL-SIM-0011"), "{text}");

    let mut s = sim(1);
    s.add_group(SystemGroup::new("g").after("missing")).unwrap();
    let text = s.step().unwrap_err().to_string();
    assert!(text.contains("ATL-SIM-0011"), "{text}");
}

#[test]
fn a_duplicate_group_name_is_refused() {
    let mut s = sim(1);
    s.add_group(SystemGroup::new("g")).unwrap();
    let text = s.add_group(SystemGroup::new("g")).unwrap_err().to_string();
    assert!(text.contains("ATL-SIM-0012"), "{text}");
    let log = Log::default();
    s.add(logged(&log, "member").in_group("g"));
    s.step().unwrap();
    assert_eq!(*log.lock().unwrap(), ["member"], "the first group is kept");
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Snapshot(Vec<u64>);

/// A world run through groups: a parallel motion group, then an exclusive group that runs after it.
fn grouped(threads: usize) -> Simulation {
    let mut s = sim(threads);
    s.world
        .spawn_batch((0..500).map(|i| (Pos(f64::from(i)), Vel(0.5))))
        .unwrap();
    s.world
        .spawn_batch((0..300).map(|_| (Hp(1000), Pos(0.0))))
        .unwrap();
    s.add_group(SystemGroup::new("motion")).unwrap();
    s.add_group(SystemGroup::new("damage").after("motion"))
        .unwrap();
    s.add(
        System::parallel("move", |ctx| {
            ctx.world
                .for_each::<(&mut Pos, &Vel)>(|_, (p, v)| p.0 += v.0)
        })
        .reads::<Vel>()
        .writes::<Pos>()
        .in_group("motion"),
    );
    s.add(
        System::parallel("wear", |ctx| {
            let tick = ctx.tick;
            ctx.world.for_each::<(&mut Hp,)>(move |_, (h,)| {
                h.0 = h.0.wrapping_mul(31).wrapping_add(tick);
            })
        })
        .writes::<Hp>()
        .in_group("motion"),
    );
    s.add(
        System::new("heal", |ctx| {
            ctx.world
                .for_each::<(&mut Hp,)>(|_, (h,)| h.0 = h.0.wrapping_add(1))
        })
        .in_group("damage"),
    );
    s
}

fn snapshot(s: &mut Simulation) -> Snapshot {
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
    Snapshot(out)
}

#[test]
fn groups_give_the_same_world_hash_at_one_and_many_threads() {
    let run = |threads: usize| {
        let mut s = grouped(threads);
        for _ in 0..30 {
            s.step().unwrap();
        }
        snapshot(&mut s)
    };
    let reference = run(1);
    for threads in [2, 4, 8] {
        assert_eq!(run(threads), reference, "{threads} threads");
    }
}

#[test]
fn conflicting_access_inside_a_group_is_still_serialised() {
    let mut s = sim(4);
    s.add_group(SystemGroup::new("g")).unwrap();
    s.add(
        System::parallel("a", |_| Ok(()))
            .writes::<Pos>()
            .in_group("g"),
    );
    s.add(
        System::parallel("b", |_| Ok(()))
            .writes::<Pos>()
            .in_group("g"),
    );
    let schedule = s.schedule().unwrap();
    assert_ne!(
        schedule.stage_of(0),
        schedule.stage_of(1),
        "not in one stage"
    );
    assert!(
        schedule
            .ambiguities()
            .iter()
            .any(|a| a.first == "a" && a.second == "b"),
        "the conflict is still reported"
    );
    s.step().unwrap();
}

/// Names that a registration must survive without a panic, including empty, control, non-ASCII
/// and very long ones.
fn odd_names() -> Vec<&'static str> {
    let long: &'static str = Box::leak("g".repeat(4096).into_boxed_str());
    vec![
        "", " ", "\0", "é", "🚀", "a\nb", "{group}", "..\\x", "g", "g", long, // lang-ignore
    ]
}

#[test]
fn arbitrary_group_names_never_panic_registration() {
    let names = odd_names();
    let mut rng = Seed::new(99).rng();
    for _ in 0..200 {
        let mut s = sim(1);
        for _ in 0..6 {
            let name = names[rng.next_u32() as usize % names.len()];
            let other = names[rng.next_u32() as usize % names.len()];
            let _ = s.add_group(
                SystemGroup::new(name)
                    .before(other)
                    .every(rng.next_u32() % 3),
            );
            let _ = s.set_group_enabled(name, rng.next_u32().is_multiple_of(2));
            s.add(System::new(name, |_| Ok(())).in_group(other));
        }
        let _ = s.step();
    }
}

#[test]
fn for_random_group_graphs_without_cycles_the_order_respects_every_edge() {
    const GROUPS: [&str; 6] = ["g0", "g1", "g2", "g3", "g4", "g5"];
    const SYSTEMS: [&str; 24] = [
        "s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11", "s12", "s13",
        "s14", "s15", "s16", "s17", "s18", "s19", "s20", "s21", "s22", "s23",
    ];
    for case in 0..64_u64 {
        let mut rng = Seed::new(case).rng();
        let group_count = 1 + rng.next_u32() as usize % GROUPS.len();
        // Edges only go from a lower rank to a higher one, so the group graph has no cycle.
        let ranks: Vec<u32> = (0..group_count).map(|_| rng.next_u32() % 4).collect();
        let mut targets: Vec<Vec<usize>> = vec![Vec::new(); group_count];
        for a in 0..group_count {
            for b in 0..group_count {
                if ranks[a] < ranks[b] && rng.next_u32().is_multiple_of(3) {
                    targets[a].push(b);
                }
            }
        }
        let mut s = sim(2);
        for (g, to) in targets.iter().enumerate() {
            let mut group = SystemGroup::new(GROUPS[g]);
            for &b in to {
                group = group.before(GROUPS[b]);
            }
            s.add_group(group).unwrap();
        }
        let system_count = 1 + rng.next_u32() as usize % SYSTEMS.len();
        let mut membership = Vec::new();
        for (i, name) in SYSTEMS.iter().enumerate().take(system_count) {
            let pick = rng.next_u32() as usize % (group_count + 1);
            let priority = i32::try_from(rng.next_u32() % 5).unwrap_or(0) - 2;
            let mut system = System::new(*name, |_| Ok(())).priority(priority);
            if pick < group_count {
                system = system.in_group(GROUPS[pick]);
            }
            s.add(system);
            membership.push((i, (pick < group_count).then_some(pick)));
        }
        let order = s.schedule().unwrap().order().to_vec();
        let position = |name: &str| order.iter().position(|n| *n == name).unwrap();
        for (i, group) in &membership {
            for (j, other) in &membership {
                let (Some(g), Some(h)) = (group, other) else {
                    continue;
                };
                if targets[*g].contains(h) {
                    assert!(
                        position(SYSTEMS[*i]) < position(SYSTEMS[*j]),
                        "case {case}: {} (in {}) must run before {} (in {})",
                        SYSTEMS[*i],
                        GROUPS[*g],
                        SYSTEMS[*j],
                        GROUPS[*h]
                    );
                }
            }
        }
    }
}

#[test]
fn a_group_cadence_multiplies_the_cadence_and_the_step_of_its_members() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut s = sim(1);
    s.add_group(SystemGroup::new("slow").every(3)).unwrap();
    let log = Arc::clone(&seen);
    s.add(
        System::new("member", move |ctx| {
            log.lock().unwrap().push((ctx.tick, ctx.dt));
            Ok(())
        })
        .every(2)
        .in_group("slow"),
    );
    for _ in 0..13 {
        s.step().unwrap();
    }
    let base = 1.0 / 64.0;
    let seen = seen.lock().unwrap();
    let ticks: Vec<u64> = seen.iter().map(|(t, _)| *t).collect();
    assert_eq!(ticks, [0, 6, 12], "every 2 times every 3");
    for (_, dt) in seen.iter() {
        assert!((dt - 6.0 * base).abs() < 1e-12, "dt is the period: {dt}");
    }
}

#[test]
fn a_deferred_system_of_an_enabled_group_goes_first_in_the_next_tick() {
    let log = Log::default();
    let mut s = sim(1);
    s.add_group(SystemGroup::new("g")).unwrap();
    s.add(logged(&log, "first").in_group("g").cost(1));
    s.add(logged(&log, "second").in_group("g").cost(1));
    s.set_budget(Some(1));
    for _ in 0..4 {
        s.step().unwrap();
    }
    assert_eq!(*log.lock().unwrap(), ["first", "second", "first", "second"]);
}
