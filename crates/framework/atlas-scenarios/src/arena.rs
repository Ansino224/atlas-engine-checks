//! The arena scenario: agents travelling between random goals on the Atlas ECS and scheduler.
//! [`world`] builds it, [`verify`] records it and replays it on several thread counts, and
//! [`check`] runs it through the determinism harness for `atlas test --determinism`.

pub mod verify;
pub mod world;

use atlas_core::Result;
use atlas_determinism::{check as harness, Plan, Report};
use atlas_math::Seed;
use atlas_sim::Simulation;

use verify::Scenario;
use world::{apply_input, build, registry, scripted_input, ArenaParams};

/// Repeats per thread count in the declared check: more than one catches hidden state.
const REPEATS: usize = 2; // fixed: two runs per thread count catch hidden state

/// The scenario that the goldens and the declared check share: 2 000 agents, 300 ticks, seed
/// 2026, a checkpoint every 50 ticks and a scripted input every 7.
#[must_use]
pub fn reference_scenario() -> Scenario {
    Scenario {
        params: ArenaParams {
            agents: 2000,
            ..ArenaParams::default()
        },
        seed: 2026,
        ticks: 300,
        checkpoint_every: 50,
        input_every: 7,
    }
}

/// Runs the reference scenario through the determinism harness on each thread count; the first
/// one is the reference.
///
/// # Errors
/// If a simulation fails or `threads` is empty or holds a zero.
pub fn check(threads: &[usize]) -> Result<Report> {
    check_with(&reference_scenario(), threads, &|_, _| Ok(()))
}

/// Like [`check`] for any scenario. `perturb(threads, sim)` is applied to every world right after
/// it is built, so a caller can make a deliberately different copy of the world.
///
/// # Errors
/// As [`check`].
pub fn check_with(
    scenario: &Scenario,
    threads: &[usize],
    perturb: &dyn Fn(usize, &mut Simulation) -> Result<()>,
) -> Result<Report> {
    let registry = registry()?;
    let build_for = |count: usize| -> Result<Simulation> {
        let mut sim = build(&scenario.params, scenario.seed, count)?;
        perturb(count, &mut sim)?;
        Ok(sim)
    };
    // The inputs depend only on the tick, as the harness requires.
    let script = |tick: u64, sim: &mut Simulation| -> Result<()> {
        if tick.is_multiple_of(scenario.input_every.max(1)) {
            let mut rng = Seed::new(scenario.seed).derive(tick).rng();
            apply_input(&mut sim.world, &scripted_input(&mut rng, &scenario.params));
        }
        Ok(())
    };
    harness(
        &build_for,
        &registry,
        &Plan::new(threads, REPEATS, scenario.ticks),
        &script,
    )
}
