//! `atlas-mcp`: the same MCP server as `atlas mcp serve`, under its own name for MCP client
//! configurations (the engine's server is `atlas-engine`). It is a thin alias of one entry: the
//! words after `atlas-mcp` are those after `atlas mcp`, so both serve the same tools and project
//! commands (`project.create`, `project.check`, `project.build`, `project.export` included) and refuse the same
//! command lines.
//!
//! ```text
//! atlas-mcp serve --project <dir> [--allow run,dangerous] [--approve <command>,...]
//! atlas-mcp serve --docs <dir>
//! ```
//!
//! Standard output carries only protocol messages; problems go to standard error.

use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = vec!["mcp".to_owned()];
    args.extend(std::env::args().skip(1));
    let cwd = std::env::current_dir().unwrap_or_default();
    let env = atlas_cli::process_environment();
    let outcome = atlas_cli::mcp_serve(&args, &cwd, &env, io::stdin().lock(), io::stdout().lock());
    for line in &outcome.stderr {
        eprintln!("{line}"); // api-style: allow(print) a command-line tool reports problems on stderr
    }
    ExitCode::from(outcome.code)
}
