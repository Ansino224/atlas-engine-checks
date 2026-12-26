//! The leak check of the tests: a counting allocator and [`flat`], which repeats a cycle and
//! refuses memory or handles that grow with it ([`flat_after`]: after a step that empties the
//! bounded caches, which take longer to fill than a test runs). [`asked`] counts the requests, for
//! code that may make none.
//!
//! The crate is in the ledger of ADR 0040 (`docs/dependencies.md`, section "Confined unsafe"):
//! an allocator is an `unsafe` trait. Tests are its only users, so nothing of it is in a program
//! a person runs. A test binary names the allocator once:
//!
//! ```ignore
//! #[cfg(test)]
//! #[global_allocator]
//! static COUNTING: atlas_memtrack_alloc::Counting = atlas_memtrack_alloc::Counting;
//! ```

mod counting;
mod flat;
#[cfg(test)]
mod flat_tests;
mod handles;
mod sizes;
mod trace;

pub use counting::{asked, Counting};
pub use flat::{flat, flat_after, Flat, Leak};
pub use handles::process_handles;
