//! One run of a simulation, hashed as it goes.

use atlas_core::Result;
use atlas_jobs::Perturbation;
use atlas_reflect::TypeRegistry;
use atlas_replay::HashCache;
use atlas_sim::Simulation;

/// Name used for the point taken at the end of a tick when hashing per tick.
pub const TICK_END: &str = "<tick end>";

/// How often the world is hashed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Granularity {
    /// Once at the end of every tick (cheap).
    Tick,
    /// After every system that ran (precise, and as many hashes as systems run).
    System,
}

/// The state hash at one point of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TracePoint {
    /// Tick being simulated.
    pub tick: u64,
    /// System that had just run, or [`TICK_END`].
    pub system: &'static str,
    /// Hash of the world (the value of [`atlas_replay::hash_world`]).
    pub hash: u64,
}

/// Runs `ticks` ticks of the simulation that `build(threads)` creates, with its pool perturbed
/// as `perturbation` says, and records the hash of the world at every point of the chosen
/// granularity. `script` runs before each tick with the
/// tick number and may change the simulation (inputs); it must depend only on the tick.
///
/// Every hash is taken with one [`HashCache`] and compared with the full one, so a run also
/// checks that its world changes only in ways a host with such a cache can see.
///
/// # Errors
/// If the simulation cannot be built or a system or the script fails; `ATL-CORE-0007` when a
/// component changed without a change tick.
pub fn trace(
    build: &dyn Fn(usize) -> Result<Simulation>,
    registry: &TypeRegistry,
    threads: usize,
    perturbation: Perturbation,
    ticks: u64,
    script: &dyn Fn(u64, &mut Simulation) -> Result<()>,
    granularity: Granularity,
) -> Result<Vec<TracePoint>> {
    let mut sim = build(threads)?;
    if perturbation != Perturbation::None {
        sim.perturb(perturbation)?;
    }
    let mut points = Vec::new();
    let mut cache = HashCache::new();
    for tick in 0..ticks {
        script(tick, &mut sim)?;
        match granularity {
            Granularity::Tick => {
                sim.step()?;
                points.push(TracePoint {
                    tick,
                    system: TICK_END,
                    hash: cache.hash_compared_on(sim.jobs(), &sim.world, registry)?,
                });
            }
            Granularity::System => {
                let mut stale = None;
                sim.step_observed(
                    &mut |system, world| match cache.hash_compared(world, registry) {
                        Ok(hash) => points.push(TracePoint { tick, system, hash }),
                        Err(error) => stale = Some(error),
                    },
                )?;
                if let Some(error) = stale {
                    return Err(error);
                }
            }
        }
    }
    Ok(points)
}

#[cfg(test)]
#[path = "trace_tests.rs"]
mod tests;
