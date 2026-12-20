//! `atlas-ci-core`: the shared core of the `atlas-ci` tool, the modules every job uses.
//!
//! The repository on disk and its findings (`repo`, `report`, `console`, `glob`), quiet process
//! starts (`quiet`), the command line (`args`), the JSON writer (`pyjson`), the tiers (`tier`),
//! the package graph and the affected-crate selection (`layers`, `metadata`, `select`, `narrow`,
//! `changes`, `drafting`, `inputs`), the machine-wide build lock and its queue (`lock`,
//! `lock_permits`, `lock_queue`, `machine_room`, `locked`, `relaunch`) and the machine load
//! (`machine_load`). It holds no command table and no CI step: the jobs live in
//! `atlas-ci-checks` (the repository checks and slow gates) and `atlas-ci` (the run, mutation and
//! the program). Split out of `atlas-ci` on 2026-12-02 so an edit to a job does not recompile it
//! (L-ci-13). See `docs/modules/atlas-ci-core.md`.

pub mod args;
pub mod changes;
pub mod console;
pub mod drafting;
pub mod glob;
pub mod inputs;
pub mod layers;
pub mod lock;
pub mod lock_permits;
pub mod lock_queue;
pub mod locked;
pub mod machine_load;
pub mod machine_room;
pub mod metadata;
pub mod narrow;
pub mod pyjson;
pub mod quiet;
pub mod relaunch;
pub mod repo;
pub mod report;
pub mod select;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod tier;

#[cfg(test)]
mod args_tests;
#[cfg(test)]
mod changes_tests;
#[cfg(test)]
mod drafting_tests;
#[cfg(test)]
mod glob_tests;
#[cfg(test)]
mod inputs_tests;
#[cfg(test)]
mod layers_tests;
#[cfg(test)]
mod lock_permits_tests;
#[cfg(test)]
mod lock_queue_tests;
#[cfg(test)]
mod lock_tests;
#[cfg(test)]
mod machine_load_tests;
#[cfg(test)]
mod machine_room_tests;
#[cfg(test)]
mod metadata_tests;
#[cfg(test)]
mod narrow_tests;
#[cfg(test)]
mod pyjson_tests;
#[cfg(test)]
mod relaunch_tests;
#[cfg(test)]
mod repo_tests;
#[cfg(test)]
mod report_tests;
#[cfg(test)]
mod select_tests;
#[cfg(test)]
mod tier_tests;
