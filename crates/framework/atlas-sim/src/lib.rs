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

pub use active::ActiveSet;
pub use agenda::{Clock, Event, SystemClock};
pub use context::{ParContext, SimContext};
pub use fidelity::{
    apply_fidelity, update_fidelity, FidelityPolicy, FidelityReport, Pinned, Position,
};
pub use group::SystemGroup;
pub use schedule::{Ambiguity, Schedule};
pub use sim::{SimConfig, SimStats, Simulation};
pub use system::{FailurePolicy, Name, System, RUN_TIME_NAME};
