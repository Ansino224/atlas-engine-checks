//! Atlas simulation core: deterministic multi-rate scheduler, with a discrete-event mode.

mod active;
mod agenda;
#[cfg(test)]
mod agenda_tests;
#[cfg(test)]
mod clock_tests;
mod context;
pub mod errors;
mod fidelity;
mod group;
#[cfg(test)]
mod group_tests;
#[cfg(test)]
mod parallel_tests;
mod schedule;
mod sim;
mod system;

pub use active::{ActiveSet, Asleep};
pub use agenda::{Clock, Event, SystemClock};
pub use context::{ParContext, SimContext};
pub use fidelity::{
    add_world_steps, apply_fidelity, request_level, steps_since_turn, update_fidelity,
    FidelityPolicy, FidelityReport, LastTurn, LevelRequest, Pinned, Position, WORLD_STEPS,
};
pub use group::SystemGroup;
pub use schedule::{Ambiguity, Schedule};
pub use sim::{SimConfig, SimStats, Simulation};
pub use system::{FailurePolicy, Name, System, RUN_TIME_NAME};

/// Registers the components of this crate that are state of a game ([`Asleep`], [`Pinned`],
/// [`LevelRequest`] and [`LastTurn`]), so that the world hash, a snapshot and a save hold them.
///
/// # Errors
/// `InvalidArgument` if another type has one of their names.
pub fn register_components(registry: &mut atlas_reflect::TypeRegistry) -> atlas_core::Result<()> {
    registry.register_component::<Asleep>()?;
    registry.register_component::<Pinned>()?;
    registry.register_component::<LevelRequest>()?;
    registry.register_component::<LastTurn>()
}
