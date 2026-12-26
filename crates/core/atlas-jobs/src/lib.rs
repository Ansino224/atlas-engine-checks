//! Planificador de tareas multihilo de Atlas.

mod background;
#[cfg(test)]
mod background_tests;
mod graph;
mod perturb;
#[cfg(test)]
mod perturb_tests;
mod priority;
#[cfg(test)]
mod priority_tests;
mod system;

pub use background::{Background, Ticket};
pub use graph::{TaskGraph, TaskId};
pub use perturb::Perturbation;
pub use priority::Priority;
pub use system::{auto_workers, join, workers_for, JobSystem};
