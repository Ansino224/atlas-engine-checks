//! Tests of `atlas test --determinism`: the scenarios are passed in by the test, so the command
//! is checked without a project; the scenarios are small simulations with one deterministic
//! system, and one that reads the thread count.

use atlas_core::Result;
use atlas_determinism::{check, Plan, Report};
use atlas_reflect::{reflect, TypeRegistry};
use atlas_sim::{SimConfig, Simulation, System};

use crate::cli::{execute, execute_with};
use crate::determinism::{parse_threads, run, Options, Scenario};
use crate::{parse_args, Command, Outcome};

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

/// A simulation of 300 counters with one deterministic system and, optionally, an extra system.
fn sim_with(threads: usize, extra: &dyn Fn(&mut Simulation)) -> Result<Simulation> {
    let mut sim = Simulation::new(SimConfig {
        threads,
        ..SimConfig::default()
    })?;
    sim.world
        .spawn_batch((0..300).map(|i| (Counter { value: i },)))?;
    sim.add(System::new("ok", |ctx| {
        let tick = ctx.tick;
        ctx.world
            .par_for_each_chunk::<(&mut Counter,)>(ctx.jobs, move |_, (counters,)| {
                for c in counters.iter_mut() {
                    c.value = c.value.wrapping_mul(31).wrapping_add(tick + 1);
                }
            })
    }));
    extra(&mut sim);
    Ok(sim)
}

fn steady_run(threads: &[usize]) -> Result<Report> {
    let reg = registry();
    let build = |t| sim_with(t, &|_| {});
    check(&build, &reg, &Plan::new(threads, 1, 20), &quiet)
}

fn leaky_run(threads: &[usize]) -> Result<Report> {
    let reg = registry();
    let build = |t| {
        sim_with(t, &|sim| {
            sim.add(System::new("leaky", |ctx| {
                if ctx.tick >= 5 {
                    let count = ctx.jobs.threads() as u64;
                    ctx.world
                        .for_each::<(&mut Counter,)>(|_, (c,)| c.value += count)?;
                }
                Ok(())
            }));
        })
    };
    check(&build, &reg, &Plan::new(threads, 1, 20), &quiet)
}

fn steady() -> Scenario {
    Scenario {
        name: "steady",
        check: steady_run,
    }
}

fn leaky() -> Scenario {
    Scenario {
        name: "leaky",
        check: leaky_run,
    }
}

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn run_with(scenarios: &[Scenario], items: &[&str]) -> Outcome {
    execute_with(&args(items), std::path::Path::new("."), scenarios)
}

#[test]
fn determinism_passes_on_a_deterministic_scenario() {
    let outcome = run_with(
        &[steady()],
        &["test", "--determinism", "--threads", "1,2,4"],
    );
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert_eq!(outcome.stdout.len(), 1, "{outcome:?}");
    assert!(outcome.stdout[0].starts_with("ok   steady:"), "{outcome:?}");
    assert!(outcome.stdout[0].contains("threads 1,2,4"), "{outcome:?}");
}

#[test]
fn determinism_fails_with_exit_one_and_names_the_divergence() {
    let outcome = run_with(&[leaky()], &["test", "--determinism", "--threads", "1,2"]);
    assert_eq!(outcome.code, 1, "{outcome:?}");
    assert_eq!(outcome.stdout.len(), 1, "{outcome:?}");
    let line = &outcome.stdout[0];
    assert!(line.starts_with("FAIL leaky:"), "{line}");
    assert!(
        line.contains("threads 2"),
        "names the run that differs: {line}"
    );
    assert!(line.contains("tick 5"), "names the first tick: {line}");
    assert!(line.contains("system leaky"), "names the system: {line}");
}

#[test]
fn no_declared_scenario_is_a_usage_error_not_a_pass() {
    // The headless-sim scenario is not declared by atlas-cli yet (its builder lives in
    // examples/headless-sim, a higher tier); the command with no scenario is a usage error.
    let outcome = run_with(&[], &["test", "--determinism"]);
    assert_eq!(outcome.code, 2, "{outcome:?}");
    assert!(outcome.stdout.is_empty(), "{outcome:?}");
}

#[test]
fn threads_without_the_flag_is_a_usage_error_naming_the_flag() {
    // `atlas test` alone runs a project's tests; `--threads` belongs to the determinism harness.
    let error = parse_args(&args(&["test", "--threads", "1"])).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-CLI-0001");
    assert!(error.to_string().contains("--determinism"), "{error}");
    let outcome = run_with(&[steady()], &["test", "--threads", "1"]);
    assert_eq!(outcome.code, 2, "{outcome:?}");
    assert!(outcome.stderr[0].contains("--determinism"), "{outcome:?}");
}

#[test]
fn filter_selects_one_scenario() {
    let scenarios = [steady(), leaky()];
    let outcome = run_with(
        &scenarios,
        &[
            "test",
            "--determinism",
            "--filter",
            "steady",
            "--threads",
            "1,2",
        ],
    );
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert_eq!(outcome.stdout.len(), 1, "{outcome:?}");
    assert!(outcome.stdout[0].contains("steady"), "{outcome:?}");

    let outcome = run_with(
        &scenarios,
        &[
            "test",
            "--determinism",
            "--filter",
            "lea",
            "--threads",
            "1,2",
        ],
    );
    assert_eq!(outcome.code, 1, "{outcome:?}");
    assert_eq!(outcome.stdout.len(), 1, "{outcome:?}");
    assert!(outcome.stdout[0].starts_with("FAIL leaky"), "{outcome:?}");
}

#[test]
fn filter_matching_nothing_is_a_usage_error() {
    let outcome = run_with(
        &[steady()],
        &["test", "--determinism", "--filter", "nothing-has-this-name"],
    );
    assert_eq!(outcome.code, 2, "{outcome:?}");
    assert!(outcome.stdout.is_empty(), "{outcome:?}");
    assert!(
        outcome.stderr[0].contains("nothing-has-this-name"),
        "{outcome:?}"
    );
}

#[test]
fn threads_option_parses_a_list_and_rejects_zero_and_garbage() {
    assert_eq!(parse_threads("1,2,4").unwrap(), vec![1, 2, 4]);
    assert_eq!(parse_threads("8").unwrap(), vec![8]);
    for bad in [
        "", "0", "1,0", "a", "1,,2", "1,2,", ",1", "-1", "1.5", " 1", "1 ",
    ] {
        assert!(parse_threads(bad).is_err(), "`{bad}` must be refused");
    }
    let parsed = parse_args(&args(&["test", "--determinism", "--threads", "2,3"])).unwrap();
    assert_eq!(
        parsed,
        Command::Determinism {
            options: Options {
                filter: None,
                threads: Some(vec![2, 3]),
            },
        }
    );
    let refused = parse_args(&args(&["test", "--determinism", "--threads", "0"]));
    assert_eq!(refused.unwrap_err().code().to_string(), "ATL-CLI-0001");
}

#[test]
fn output_is_one_line_per_scenario_in_a_stable_order() {
    // Given out of name order: the output must be sorted by name, not in the given order.
    let scenarios = [steady(), leaky()];
    let options = Options {
        filter: None,
        threads: Some(vec![1, 2]),
    };
    let first = run(&scenarios, &options);
    let second = run(&scenarios, &options);
    assert_eq!(first, second, "the output is the same on every run");
    assert_eq!(first.stdout.len(), 2, "{first:?}");
    assert!(first.stdout[0].starts_with("FAIL leaky:"), "{first:?}");
    assert!(first.stdout[1].starts_with("ok   steady:"), "{first:?}");
    assert_eq!(first.code, 1);
}

mod properties {
    use proptest::prelude::*;

    use crate::cli::execute_with;
    use crate::determinism::parse_threads;

    proptest! {
        #[test]
        fn any_thread_list_of_one_to_eight_positive_integers_parses_back(
            list in proptest::collection::vec(1_usize..=10_000, 1..=8)
        ) {
            let text = list.iter().map(ToString::to_string).collect::<Vec<_>>().join(",");
            prop_assert_eq!(parse_threads(&text).unwrap(), list);
        }

        #[test]
        fn arbitrary_arguments_never_panic_execute(
            items in proptest::collection::vec(
                proptest::sample::select(vec![
                    "test", "--determinism", "--filter", "--threads", "--filter=x", "0", "1",
                    "1,2", "x", "", "-", "--", "check", "help", "-h", "1,,2", "9999999999999999999999",
                ]),
                0..7,
            )
        ) {
            let args: Vec<String> = items.iter().map(|s| (*s).to_owned()).collect();
            // With no scenarios declared nothing can run: the answer is help, or a usage error.
            // A temporary folder: `check` writes `.atlas/` where it runs, and "." left one inside
            // the crate (cleanup audit, 2026-11-30).
            let scratch = crate::testutil::Scratch::new();
            let outcome = execute_with(&args, scratch.path(), &[]);
            prop_assert!(outcome.code == 0 || outcome.code == 2, "{outcome:?}");
        }
    }
}

fn declared_arena_threads(list: &str) -> Outcome {
    execute(
        &args(&[
            "test",
            "--determinism",
            "--filter",
            "arena",
            "--threads",
            list,
        ]),
        std::path::Path::new("."),
    )
}

#[test]
fn the_arena_scenario_is_declared() {
    let outcome = execute(
        &args(&["test", "--determinism", "--threads", "1"]),
        std::path::Path::new("."),
    );
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert!(
        outcome
            .stdout
            .iter()
            .any(|line| line.starts_with("ok   arena:")),
        "{outcome:?}"
    );
}

#[test]
fn test_determinism_passes_on_the_arena_scenario_with_threads_one_and_many() {
    let many = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .max(2);
    let list = format!("1,{many}");
    let outcome = declared_arena_threads(&list);
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert_eq!(outcome.stdout.len(), 1, "{outcome:?}");
    assert!(outcome.stdout[0].starts_with("ok   arena:"), "{outcome:?}");
    assert!(
        outcome.stdout[0].contains(&format!("threads 1,{many}")),
        "{outcome:?}"
    );
}

/// The arena with one agent moved on every thread count but the reference: a deliberately
/// perturbed copy of the world.
fn perturbed_arena(threads: &[usize]) -> atlas_core::Result<atlas_determinism::Report> {
    use atlas_scenarios::arena::world::Agent;
    atlas_scenarios::arena::check_with(
        &atlas_scenarios::arena::reference_scenario(),
        threads,
        &|count, sim| {
            if count != 1 {
                let first = sim.world.iter_entities().next();
                if let Some(agent) = first.and_then(|id| sim.world.get_mut::<Agent>(id)) {
                    agent.goal_x += 1.0;
                }
            }
            Ok(())
        },
    )
}

#[test]
fn a_perturbed_arena_fails_with_exit_one_and_names_the_divergence() {
    let perturbed = Scenario {
        name: "arena-perturbed",
        check: perturbed_arena,
    };
    let outcome = run_with(&[perturbed], &["test", "--determinism", "--threads", "1,2"]);
    assert_eq!(outcome.code, 1, "{outcome:?}");
    assert_eq!(outcome.stdout.len(), 1, "{outcome:?}");
    let line = &outcome.stdout[0];
    assert!(line.starts_with("FAIL arena-perturbed:"), "{line}");
    assert!(line.contains("diverges from threads 1 at tick"), "{line}");
    assert!(line.contains("system travel"), "{line}");
}
