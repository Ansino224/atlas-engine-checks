//! Determinism harness: runs the same simulation several times and says where it first stops
//! being identical.
//!
//! A simulation is deterministic when its state depends only on its seed and its inputs. The
//! harness checks that claim directly: it builds the simulation once per thread count (and
//! several times per thread count, to catch hidden state such as a clock or a global counter),
//! hashes the world after every tick, and compares every run with the first one. When a run
//! differs it runs the pair again hashing after **every system** and reports the first tick and
//! the first system where the states split, which is where to look. It also compares the
//! **schedule hash** (the resolved order of the systems) of every run first, so a run that
//! orders its systems differently is reported even when its state happens to match.
//!
//! A run can also be kept in a **golden** file ([`Golden`], [`check_golden`]) and compared with
//! later, which catches what every run in one process shares: a changed rounding, a new default,
//! a different machine. Perturbed runs ([`Plan::perturbed`]) make the thread pool schedule work
//! in unusual orders to expose code that only works in the usual one.
//!
//! ```
//! use atlas_determinism::{check, Plan};
//! use atlas_reflect::TypeRegistry;
//! use atlas_sim::{SimConfig, Simulation};
//!
//! let build = |threads: usize| {
//!     Simulation::new(SimConfig { threads, ..SimConfig::default() })
//! };
//! let report = check(&build, &TypeRegistry::new(), &Plan::new(&[1, 2], 2, 10), &|_, _| Ok(())).unwrap();
//! assert!(report.passed());
//! ```

mod check;
pub mod errors;
mod golden;
#[cfg(test)]
mod golden_tests;
mod trace;

pub use atlas_jobs::Perturbation;
pub use check::{check, Divergence, Plan, Report, RunId, ScheduleMismatch};
pub use golden::{check_golden, Golden, GoldenMismatch, GoldenMode, GoldenOutcome};
pub use trace::{trace, Granularity, TracePoint, TICK_END};
