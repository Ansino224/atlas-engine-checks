//! `atlas-ci-checks`: the repository checks and the slow gates of the `atlas-ci` tool.
//!
//! The rules of the repository (`api_style`, `determinism_flags`, `docs`, `doctests`,
//! `exact_versions`, `formats`, `genericity`, `language`, `quarantine`, `root_files`, `size`,
//! `tunables`), the shader check of the run (`shaders`), the project-local
//! tools (`tools`) and the gates and timings that start cargo (`bench`, `bench_logic`,
//! `build_time`, `coverage`, `loop_times`). Each module is the body of one `atlas-ci` command; the
//! command table, the run and mutation live in `atlas-ci`, the shared core in `atlas-ci-core`
//! (its modules are imported here under their own names, so the paths read `crate::repo` as
//! before the split of 2026-12-02, L-ci-13). See `docs/modules/atlas-ci-checks.md`.

pub mod api_style;
pub mod bench;
pub mod bench_logic;
pub mod build_time;
pub mod coverage;
pub mod determinism_flags;
pub mod docs;
pub mod doctests;
pub mod exact_versions;
pub mod formats;
pub mod genericity;
pub mod language;
pub mod loop_times;
pub mod quarantine;
pub mod root_files;
pub mod shaders;
pub mod size;
pub mod tools;
pub mod tunables;

#[cfg(test)]
mod api_style_tests;
#[cfg(test)]
mod bench_logic_tests;
#[cfg(test)]
mod bench_tests;
#[cfg(test)]
mod build_time_tests;
#[cfg(test)]
mod coverage_tests;
#[cfg(test)]
mod determinism_flags_tests;
#[cfg(test)]
mod docs_tests;
#[cfg(test)]
mod doctests_tests;
#[cfg(test)]
mod exact_versions_tests;
#[cfg(test)]
mod formats_tests;
#[cfg(test)]
mod genericity_tests;
#[cfg(test)]
mod language_tests;
#[cfg(test)]
mod loop_times_tests;
#[cfg(test)]
mod quarantine_tests;
#[cfg(test)]
mod root_files_tests;
#[cfg(test)]
mod shaders_tests;
#[cfg(test)]
mod tools_tests;
#[cfg(test)]
mod tunables_tests;

#[cfg(test)]
use atlas_ci_core::test_support;
use atlas_ci_core::{changes, console, layers, machine_load, pyjson, quiet, repo, report, select};
