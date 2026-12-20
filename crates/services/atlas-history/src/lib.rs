//! Atlas project history: versions, edit journal and crash recovery.

mod autosave;
#[cfg(test)]
mod autosave_tests;
pub mod errors;
mod hash;
mod journal;
mod repo;
mod sha256;
mod stat_table;
#[cfg(test)]
mod stat_table_tests;
mod store;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod testutil;
mod tree;

pub use autosave::{Autosave, Recoverable};
pub use hash::Hash;
pub use journal::{Journal, Replay};
pub use repo::{Change, ChangeKind, Repo, Version};
pub use sha256::{sha256, Sha256};
pub use store::Store;
pub use tree::Tree;
#[cfg(test)]
mod fuzz_tests;
