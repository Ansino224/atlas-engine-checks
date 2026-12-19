//! Sample programs of the MCP server's refusals before the dispatcher, the feedback notes, their
//! upload and the project's MCP grants file (`ATL-MCP-0010` to `0012`, `ATL-PROJECT-0029` and
//! `0030`, `ATL-CLI-0005`), and the scene an MCP client names that is not there
//! (`ATL-PROJECT-0035`); the console line's refusals (`ATL-CMD-0015` to `0017`). The rows are
//! in `rows_mcp.rs`, `rows_project.rs`, `rows_cli.rs` and `rows_cmd.rs`.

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

pub(super) fn project_0035() -> AtlasError {
    let Some(mut rig) = SceneRig::new("0035", false) else {
        return unexpected();
    };
    rig.call("ana", "scene.open", &[("path", "scenes/nope.atl")])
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

/// The first statement of a console line.
fn console_statement(text: &str) -> Option<command::line::Statement> {
    command::line::parse(text).statements.into_iter().next()
}

pub(super) fn cmd_0015() -> AtlasError {
    // A typo in a command id typed into the console: the fix names `scene.save`.
    let Some(statement) = console_statement("scene.sav") else {
        return unexpected();
    };
    command::line::classify(&statement, &["scene.save", "scene.open"], &["render.vsync"])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cmd_0016() -> AtlasError {
    // `size` is a number; `big` is not.
    let spec = command::CommandSpec::new(
        "scene.entity.make",
        "Make an entity",
        command::Tier::Edit,
        command::Schema::Object(vec![
            command::Field::required("name", command::Schema::Str),
            command::Field::optional("size", command::Schema::Float),
        ]),
        command::Schema::Any,
        Value::Struct(vec![("name".into(), Value::Str("Crate".into()))]),
    );
    let Some(statement) = console_statement("scene.entity.make Crate size=big") else {
        return unexpected();
    };
    match statement.words() {
        Ok(words) => command::line::args_for(&spec, &words)
            .err()
            .unwrap_or_else(unexpected),
        Err(error) => error,
    }
}

pub(super) fn cmd_0017() -> AtlasError {
    // The quote around the name is never closed.
    let Some(statement) = console_statement("scene.entity.make \"Big crate") else {
        return unexpected();
    };
    statement.words().err().unwrap_or_else(unexpected)
}
