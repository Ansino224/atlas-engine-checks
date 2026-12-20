//! Sample programs of the MCP server's refusals before the dispatcher, the feedback notes, their
//! upload and the project's MCP grants file (`ATL-MCP-0010` to `0012`, `ATL-PROJECT-0029` and
//! `0030`, `ATL-CLI-0005`). The rows are in `rows_mcp.rs`, `rows_project.rs` and `rows_cli.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

pub(super) fn mcp_0010() -> AtlasError {
    // Valid JSON, but a request needs a method.
    atlas_mcp::rpc::message_error(r#"{"jsonrpc":"2.0","id":3}"#).unwrap_or_else(unexpected)
}

pub(super) fn mcp_0011() -> AtlasError {
    match DocsRoot::open(std::path::Path::new(".")) {
        Ok(docs) => atlas_mcp::server::check_tool(&DocsTools::new(docs), "docs.nothing")
            .err()
            .unwrap_or_else(unexpected),
        Err(error) => error,
    }
}

pub(super) fn mcp_0012() -> AtlasError {
    // A note with only its id: `sent` and the other fields are missing.
    atlas_mcp::feedback_of(
        "note.atl",
        "//! atlas feedback 1\n{ id: \"f-0123456789abcdef\" }\n",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn project_0029() -> AtlasError {
    // A grants file that names a tier that does not exist.
    atlas_project::mcp_grants_of(
        ".atlas/mcp-grants.atl",
        "//! atlas mcp_grants 1\n{ default: [\"read\", \"root\"] }\n",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn project_0030() -> AtlasError {
    // A repository without its owner.
    atlas_project::feedback_settings_of(
        "settings.atl",
        "//! atlas settings 1
{ feedback: { repository: \"Atlas-Engine\" } }
",
    )
    .err()
    .unwrap_or_else(unexpected)
}

/// A machine without the GitHub CLI: starting `gh` fails as a missing program does.
struct NoGh;

impl atlas_cli::feedback::GhRunner for NoGh {
    fn gh(&mut self, _args: &[&str]) -> std::io::Result<atlas_cli::feedback::GhOutput> {
        Err(std::io::Error::new(std::io::ErrorKind::NotFound, "gh"))
    }
}

pub(super) fn cli_0005() -> AtlasError {
    // `atlas feedback push` checks `gh` before it sends anything.
    atlas_cli::feedback::gh_ready("Ansino224/Atlas-Engine", &mut NoGh)
        .err()
        .unwrap_or_else(unexpected)
}
