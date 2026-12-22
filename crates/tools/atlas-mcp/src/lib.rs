//! Atlas Studio own MCP server: strict JSON with limits, JSON-RPC 2.0, the MCP protocol over
//! newline-delimited stdio, and the read-only `docs.*` tools over a documentation folder.
//!
//! The binaries `atlas mcp serve` and `atlas-mcp serve` (both in `atlas-cli`, one entry) serve the
//! tools on standard input and output; the
//! library lets a test (or another host) drive the same server over any [`transport::Transport`].

#[cfg(test)]
mod audit_fix_tests;
#[cfg(test)]
mod autosave_tests;
#[cfg(test)]
mod budget_tests;
mod cmd_json;
mod cmd_specs;
mod cmd_tools;
#[cfg(test)]
mod cmd_tools_more_tests;
#[cfg(test)]
mod cmd_tools_tests;
#[cfg(test)]
mod collab_tests;
mod docs_catalog;
#[cfg(test)]
mod docs_catalog_tests;
mod docs_fs;
#[cfg(test)]
mod docs_fs_tests;
mod docs_search;
#[cfg(test)]
mod docs_search_tests;
mod docs_tools;
#[cfg(test)]
mod docs_tools_tests;
pub mod errors;
mod feedback;
#[cfg(test)]
mod feedback_tests;
#[cfg(test)]
mod grants_tests;
mod json;
#[cfg(test)]
mod json_tests;
mod json_util;
#[cfg(test)]
mod presentation_tests;
pub mod rpc;
#[cfg(test)]
mod rpc_tests;
#[cfg(test)]
mod scene_session_tests;
#[cfg(test)]
mod scene_undo_tests;
mod served_paths;
#[cfg(test)]
mod served_paths_tests;
pub mod server;
#[cfg(test)]
mod server_tests;
#[cfg(test)]
mod test_support;
pub mod transport;
#[cfg(test)]
mod transport_tests;

pub use cmd_tools::CmdTools;
pub use docs_catalog::{crates, CrateInfo};
pub use docs_fs::{DocInfo, DocKind, DocsRoot};
pub use docs_tools::{DocsTools, ToolOutput, ToolSet, ToolSpec};
pub use feedback::{feedback_of, feedback_text, Feedback, FEEDBACK_FOLDER, FEEDBACK_VERSION};
pub use json::{parse, parse_with, write, Json, JsonLimits};
#[cfg(test)]
mod fuzz_tests;
#[cfg(test)]
mod hardening_tests;
