//! The `atlas` command line, first slice of the pipeline host: a content-addressed task cache
//! over a project folder, and the two commands the designs list first. Design:
//! [pipeline architecture](../../../../docs/design/distribution/pipeline-architecture.md) section
//! 10, [build and diagnostics](../../../../docs/design/distribution/build-and-diagnostics.md)
//! section 11.
//!
//! ```text
//! atlas check [folder]   resolve every .atl document, check identifiers and references
//! atlas build [folder]   check, then store the resolved documents; writes .atlas/build/manifest.txt
//! ```
//!
//! - [`ActionCache`]: task results stored by content in the object store of `atlas-history`, found
//!   by a key `(task, version, document)`, valid while every file the task read has the recorded
//!   hash. Verified on read; a damaged table is dropped and rebuilt.
//! - [`run`] and [`Mode`]: one task per document, in the order of the paths; editing a parent
//!   re-runs only the documents that read it. Results of a failed resolution are not cached.
//! - [`execute`] and [`parse_args`]: the command line as a function, so it is tested without a
//!   process; the binary only prints the [`Outcome`].
//!
//! Not yet: see the module document (the task graph with dependencies between tasks, `cook`,
//! `run`, `test`, `--explain`, a shared cache, parallel execution, cancellation).

mod actions;
#[cfg(test)]
mod actions_tests;
pub mod cache_place;
#[cfg(test)]
mod cache_place_tests;
#[cfg(test)]
mod capture_tests;
mod cli;
mod cli_run;
#[cfg(test)]
mod cli_tests;
mod colour;
#[cfg(test)]
mod colour_tests;
pub mod determinism;
#[cfg(test)]
mod determinism_tests;
pub mod document_icon;
pub mod engine_identity;
pub mod errors;
pub mod explain;
#[cfg(test)]
mod explain_tests;
pub mod export;
pub mod export_content;
#[cfg(test)]
mod export_material_tests;
#[cfg(test)]
mod export_names_tests;
#[cfg(test)]
mod export_options_tests;
mod export_report;
#[cfg(test)]
mod export_target_tests;
#[cfg(test)]
mod export_tests;
pub mod export_verify;
pub mod feedback;
#[cfg(test)]
mod feedback_tests;
#[cfg(test)]
mod fuzz_tests;
mod help;
#[cfg(test)]
mod hint_tests;
pub mod icon;
pub mod identity;
#[cfg(test)]
mod import_tests;
pub mod install_commands;
mod kept;
#[cfg(test)]
mod limits_tests;
mod mcp;
#[cfg(test)]
mod mcp_tests;
pub mod native;
#[cfg(test)]
mod native_tests;
#[cfg(test)]
mod new_tests;
mod notices;
#[cfg(test)]
mod notices_tests;
pub mod pe;
pub mod pe_edit;
pub mod pe_resources;
mod project_capture;
mod project_commands;
#[cfg(test)]
mod project_commands_tests;
pub mod project_test;
#[cfg(test)]
mod project_test_tests;
#[cfg(test)]
mod refs_tests;
pub mod run;
#[cfg(test)]
mod run_tests;
mod script_check;
#[cfg(test)]
mod settings_read_tests;
pub mod shader_cache;
#[cfg(test)]
mod shader_cache_tests;
mod shader_check;
#[cfg(test)]
mod shader_check_tests;
mod shader_variants;
#[cfg(test)]
mod shader_variants_tests;
pub mod shipped;
pub mod sign;
pub mod sound_cache;
#[cfg(test)]
mod sound_cache_tests;
mod tasks;
#[cfg(test)]
mod tasks_tests;
#[cfg(test)]
mod testutil;
mod update_commands;

pub use actions::{decode_table, encode_table, ActionCache, Record};
pub use cli::{
    execute, execute_in, parse_args, run_command, run_protocol_of, Command, Outcome, RUN_PROTOCOL,
};
pub use cli_run::{run_controlled_command, DEFAULT_FRAMES};
pub use colour::process_environment;
pub use mcp::{mcp_serve, McpTarget};
pub use project_commands::{
    check_folder, create_from_template, problems, register_project_commands,
    register_project_commands_with, Problem, TEMPLATES,
};
pub use tasks::{run, run_in, Mode, Summary};
