//! Tests of `check`.

use std::sync::atomic::{AtomicU64, Ordering};

use atlas_core::Result;
use atlas_reflect::{reflect, TypeRegistry};
use atlas_sim::{SimConfig, Simulation, System};

use atlas_jobs::Perturbation;

use super::{check, Plan, RunId};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Counter {
    value: u64,
}
reflect!(Counter { value: u64 });

fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Counter>().unwrap();
    registry
}

// The signature must match the script parameter of `check`.
#[expect(
    clippy::unnecessary_wraps,
    reason = "The signature must match the script parameter of `check`"
)]
fn quiet(_: u64, _: &mut Simulation) -> Result<()> {
    Ok(())
}

/// A simulation of 300 counters with a deterministic system `ok` and, optionally, extra
/// systems that are not.
fn sim_with(threads: usize, extra: &dyn Fn(&mut Simulation)) -> Result<Simulation> {
    let mut sim = Simulation::new(SimConfig {
        threads,
        ..SimConfig::default()
    })?;
    sim.world
        .spawn_batch((0..300).map(|i| (Counter { value: i },)))?;
    sim.add(System::new("ok_a", |ctx| {
        let tick = ctx.tick;
        ctx.world
            .par_for_each_chunk::<(&mut Counter,)>(ctx.jobs, move |_, (counters,)| {
                for c in counters.iter_mut() {
                    c.value = c.value.wrapping_mul(31).wrapping_add(tick + 1);
                }
            })
    }));
    extra(&mut sim);
    sim.add(System::new("ok_z", |ctx| {
        ctx.world
            .for_each::<(&mut Counter,)>(|_, (c,)| c.value ^= 1)
    }));
    Ok(sim)
}

#[test]
fn a_deterministic_simulation_passes_on_every_thread_count_and_repeat() {
    let reg = registry();
    let build = |t| sim_with(t, &|_| {});
    let report = check(&build, &reg, &Plan::new(&[1, 2, 4, 8], 2, 40), &quiet).unwrap();
    assert!(report.passed(), "{report:?}");
    assert_eq!(report.runs.len(), 8);
    assert_eq!(
        report.reference,
        RunId {
            threads: 1,
            repeat: 0,
            perturbation: Perturbation::None
        }
    );
    assert_ne!(report.final_hash, 0);
}

#[test]
fn a_system_that_reads_the_thread_count_is_caught_with_its_name_and_tick() {
    let reg = registry();
    let build = |t| {
        sim_with(t, &|sim| {
            sim.add(System::new("leaky", |ctx| {
                if ctx.tick >= 5 {
                    let threads = ctx.jobs.threads() as u64;
                    ctx.world
                        .for_each::<(&mut Counter,)>(|_, (c,)| c.value += threads)?;
                }
                Ok(())
            }));
        })
    };
    let report = check(&build, &reg, &Plan::new(&[1, 2], 1, 20), &quiet).unwrap();
    let d = report.divergence.expect("must diverge");
    assert_eq!(d.tick, 5, "first tick where the thread count is read");
    assert_eq!(d.system, Some("leaky"), "{d:?}");
    assert_eq!(
        d.run,
        RunId {
            threads: 2,
            repeat: 0,
            perturbation: Perturbation::None
        }
    );
    assert_ne!(d.expected, d.actual);
}

#[test]
fn hidden_state_is_caught_by_repeating_the_same_thread_count() {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let reg = registry();
    let build = |t| {
        sim_with(t, &|sim| {
            sim.add(System::new("global_counter", |ctx| {
                let n = NEXT.fetch_add(1, Ordering::Relaxed);
                ctx.world
                    .for_each::<(&mut Counter,)>(|_, (c,)| c.value += n)
            }));
        })
    };
    let report = check(&build, &reg, &Plan::new(&[1], 2, 6), &quiet).unwrap();
    let d = report
        .divergence
        .expect("two runs of one thread count must differ");
    assert_eq!(
        d.run,
        RunId {
            threads: 1,
            repeat: 1,
            perturbation: Perturbation::None
        }
    );
    assert_eq!(d.system, Some("global_counter"));
}

#[test]
fn inputs_from_the_script_are_applied_identically_to_every_run() {
    let reg = registry();
    let build = |t| sim_with(t, &|_| {});
    let script = |tick: u64, sim: &mut Simulation| -> Result<()> {
        if tick.is_multiple_of(3) {
            sim.world
                .for_each::<(&mut Counter,)>(|_, (c,)| c.value += tick)?;
        }
        Ok(())
    };
    let report = check(&build, &reg, &Plan::new(&[1, 3], 1, 30), &script).unwrap();
    assert!(report.passed(), "{report:?}");
}

#[test]
fn runs_that_execute_different_systems_at_a_point_report_no_single_system() {
    let reg = registry();
    // Same systems and the same schedule hash, but one run executes `sometimes` on every
    // tick and the other on every second tick: the traces differ in which system ran.
    let build = |t| {
        sim_with(t, &|sim| {
            let period = if t > 1 { 2 } else { 1 };
            sim.add(
                System::new("sometimes", |ctx| {
                    ctx.world
                        .for_each::<(&mut Counter,)>(|_, (c,)| c.value += 1)
                })
                .every(period),
            );
        })
    };
    let report = check(&build, &reg, &Plan::new(&[1, 2], 1, 4), &quiet).unwrap();
    assert!(report.schedule_mismatch.is_none(), "{report:?}");
    let d = report.divergence.expect("different state must be reported");
    assert_eq!(d.tick, 1, "the first tick where the periods disagree");
    assert_eq!(
        d.system, None,
        "the two runs ran different systems at that point"
    );
}

#[test]
fn a_different_schedule_is_reported_even_when_the_state_matches() {
    let reg = registry();
    let build = |t| {
        sim_with(t, &|sim| {
            if sim.jobs().threads() > 1 {
                sim.add(System::new("does_nothing", |_| Ok(())));
            }
        })
    };
    let report = check(&build, &reg, &Plan::new(&[1, 2], 1, 3), &quiet).unwrap();
    assert!(!report.passed());
    assert!(
        report.divergence.is_none(),
        "the states were not even compared"
    );
    let mismatch = report.schedule_mismatch.expect("schedule hashes differ");
    assert_eq!(
        mismatch.run,
        RunId {
            threads: 2,
            repeat: 0,
            perturbation: Perturbation::None
        }
    );
    assert_ne!(mismatch.expected, mismatch.actual);
}

#[test]
fn a_system_that_only_works_in_the_usual_order_is_caught_by_a_perturbed_run() {
    let reg = registry();
    // It stores the start of the chunk the pool happened to reach first: always the first
    // chunk on one thread, so the ordinary runs agree; started from the last it differs.
    let build = |t| {
        sim_with(t, &|sim| {
            sim.add(System::new("first_come", |ctx| {
                let first = std::sync::Mutex::new(None);
                ctx.jobs.parallel_for(300, 50, |range| {
                    first.lock().unwrap().get_or_insert(range.start);
                });
                let start = first.into_inner().unwrap().unwrap_or(0) as u64;
                ctx.world
                    .for_each::<(&mut Counter,)>(|_, (c,)| c.value += start)
            }));
        })
    };
    let ordinary = check(&build, &reg, &Plan::new(&[1], 1, 6), &quiet).unwrap();
    assert!(ordinary.passed(), "the usual order hides it: {ordinary:?}");
    let perturbations = [Perturbation::Reverse];
    let plan = Plan::new(&[1], 1, 6).perturbed(&perturbations);
    let report = check(&build, &reg, &plan, &quiet).unwrap();
    let d = report.divergence.expect("the perturbed run must differ");
    assert_eq!(
        d.run,
        RunId {
            threads: 1,
            repeat: 0,
            perturbation: Perturbation::Reverse
        }
    );
    assert_eq!((d.tick, d.system), (0, Some("first_come")));
}

#[test]
fn a_deterministic_simulation_passes_under_every_perturbation_and_the_runs_are_listed() {
    let reg = registry();
    let build = |t| sim_with(t, &|_| {});
    let perturbations = [Perturbation::Reverse, Perturbation::Delays(11)];
    let plan = Plan::new(&[1, 4], 2, 12).perturbed(&perturbations);
    let report = check(&build, &reg, &plan, &quiet).unwrap();
    assert!(report.passed(), "{report:?}");
    // 2 thread counts x 2 repeats, then 2 perturbations x 2 thread counts.
    assert_eq!(report.runs.len(), 4 + 4);
    assert_eq!(report.runs[0].perturbation, Perturbation::None);
    assert_eq!(report.runs[4].perturbation, Perturbation::Reverse);
    assert_eq!(report.runs[7].perturbation, Perturbation::Delays(11));
}

#[test]
fn parallel_systems_pass_on_every_thread_count_and_under_every_perturbation() {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Other {
        value: u64,
    }
    reflect!(Other { value: u64 });
    let mut reg = registry();
    reg.register_component::<Other>().unwrap();
    let build = |t| {
        let mut sim = sim_with(t, &|_| {})?;
        sim.world
            .spawn_batch((0..300).map(|i| (Other { value: i * 3 },)))?;
        sim.add(
            System::parallel("par_counter", |ctx| {
                let tick = ctx.tick;
                ctx.world.for_each::<(&mut Counter,)>(move |_, (c,)| {
                    c.value = c.value.wrapping_mul(17).wrapping_add(tick);
                })
            })
            .writes::<Counter>(),
        );
        sim.add(
            System::parallel("par_other", |ctx| {
                ctx.world.for_each::<(&mut Other,)>(|_, (o,)| {
                    o.value = o.value.rotate_left(3) ^ 0x55;
                })
            })
            .writes::<Other>(),
        );
        Ok(sim)
    };
    let perturbations = [Perturbation::Reverse, Perturbation::Delays(5)];
    let plan = Plan::new(&[1, 2, 4], 2, 25).perturbed(&perturbations);
    let report = check(&build, &reg, &plan, &quiet).unwrap();
    assert!(report.passed(), "{report:?}");
    assert_eq!(report.runs.len(), 6 + 6);
}

#[test]
fn the_same_systems_in_the_same_order_pass_on_every_thread_count() {
    let reg = registry();
    let build = |t| sim_with(t, &|_| {});
    let report = check(&build, &reg, &Plan::new(&[1, 3], 1, 5), &quiet).unwrap();
    assert!(report.passed() && report.schedule_mismatch.is_none());
}

#[test]
fn zero_ticks_pass_and_bad_plans_are_rejected() {
    let reg = registry();
    let build = |t| sim_with(t, &|_| {});
    let report = check(&build, &reg, &Plan::new(&[1, 2], 1, 0), &quiet).unwrap();
    assert!(report.passed());
    assert_eq!(report.final_hash, 0);
    for plan in [
        Plan::new(&[], 1, 5),
        Plan::new(&[0], 1, 5),
        Plan::new(&[1], 0, 5),
    ] {
        assert!(check(&build, &reg, &plan, &quiet).is_err());
    }
}
