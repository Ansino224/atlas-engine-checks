//! `atlas mcp serve`: the MCP server of a project (`cmd.find`, `cmd.run`, `cmd.batch`, with the
//! project commands of this crate, `project.create`, `project.check`, `project.build` and
//! `project.export`) or of the documentation (`docs.*`), over standard input and output. The
//! protocol is the library's:
//! `atlas-mcp` owns the server, the tools and the transport; this module reads the options, opens
//! the folder and calls [`atlas_mcp::server::serve`]. When a project session ends, the unsent
//! feedback notes are pushed as GitHub issues (`atlas feedback push`, best effort), unless the
//! project is a sample of the engine repository or a copy under the system temporary folder.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use atlas_command::{Grants, Registry, Tier};
use atlas_core::{err, AtlasError, ColourMode, Environment, Result};
use atlas_mcp::server::{serve, Server};
use atlas_mcp::transport::StdioTransport;
use atlas_mcp::{CmdTools, DocsRoot, DocsTools, ToolSet};

use crate::cli::{parse_args, refused, Command, Outcome};
use crate::colour::{finish, split_colour};
use crate::errors::USAGE;
use crate::feedback::{push_at_session_end, GhRunner, ProcessGh};

/// The usage line of `atlas mcp serve` (the code's message starts with "Usage:").
const MCP_USAGE: &str = "atlas mcp serve --project <dir> [--allow run,dangerous] [--approve <command>,...] | atlas mcp serve --docs <dir>";

/// What `atlas mcp serve` serves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpTarget {
    /// A project folder: the command tools `cmd.find`, `cmd.run`, `cmd.batch`.
    Project(PathBuf),
    /// A documentation folder: the read-only `docs.*` tools.
    Docs(PathBuf),
}

fn usage(reason: impl Into<String>) -> AtlasError {
    err!(USAGE, reason = reason.into())
}

/// Reads the words after `atlas mcp`, which must be `serve` and then the options.
///
/// # Errors
/// `ATL-CLI-0001` for anything but `serve --project <dir>` or `serve --docs <dir>`, a repeated
/// or missing folder, an `--allow` list that is not `run` and `dangerous`, or `--allow` with
/// `--docs` (the documentation server is read-only).
pub(crate) fn parse(rest: &[&str]) -> Result<Command> {
    let mut words = match rest {
        ["--help" | "-h"] | ["serve", "--help" | "-h"] => return Ok(Command::Help),
        ["serve", tail @ ..] => tail.iter().copied(),
        _ => return Err(usage(MCP_USAGE)),
    };
    let mut target = None;
    let mut run = false;
    let mut dangerous = false;
    let mut allow_given = false;
    let mut approve: Vec<String> = Vec::new();
    while let Some(word) = words.next() {
        match word {
            "--project" | "--docs" => {
                if target.is_some() {
                    return Err(usage("give one of `--project` and `--docs`, once"));
                }
                let dir = match words.next() {
                    Some(dir) if !dir.starts_with('-') => PathBuf::from(dir),
                    _ => return Err(usage(format!("`{word}` needs a folder"))),
                };
                target = Some(if word == "--project" {
                    McpTarget::Project(dir)
                } else {
                    McpTarget::Docs(dir)
                });
            }
            "--allow" => {
                if allow_given {
                    return Err(usage("`--allow` is given once"));
                }
                allow_given = true;
                let Some(list) = words.next() else {
                    return Err(usage("`--allow` needs run, dangerous or both"));
                };
                for name in list.split(',') {
                    match name {
                        "run" => run = true,
                        "dangerous" => dangerous = true,
                        _ => {
                            return Err(usage(format!(
                                "`--allow` takes run and dangerous, not `{list}`"
                            )));
                        }
                    }
                }
            }
            "--approve" => {
                if !approve.is_empty() {
                    return Err(usage("`--approve` is given once"));
                }
                let list = words.next().unwrap_or_default();
                approve = list.split(',').map(str::to_owned).collect();
                let command = |id: &String| {
                    !id.is_empty()
                        && id.bytes().all(|b| {
                            b.is_ascii_lowercase() || b.is_ascii_digit() || b"._".contains(&b)
                        })
                };
                if !approve.iter().all(command) {
                    return Err(usage(format!(
                        "`--approve` takes command ids such as demo.wipe, not `{list}`"
                    )));
                }
            }
            other => {
                return Err(usage(format!(
                    "`{other}` is not an option of `atlas mcp serve`"
                )));
            }
        }
    }
    let Some(target) = target else {
        return Err(usage(MCP_USAGE));
    };
    if allow_given && matches!(target, McpTarget::Docs(_)) {
        return Err(usage(
            "`--allow` applies to `--project`; the documentation server is read-only",
        ));
    }
    if !approve.is_empty() && !dangerous {
        return Err(usage(
            "`--approve` needs `--allow dangerous`: it approves uses of dangerous commands",
        ));
    }
    Ok(Command::McpServe {
        target,
        run,
        dangerous,
        approve,
    })
}

/// The grants of a project server: read and edit, plus run and dangerous when allowed.
pub(crate) fn grants(run: bool, dangerous: bool) -> Grants {
    let mut grants = CmdTools::agent_grants();
    if run {
        grants = grants.with(Tier::Run);
    }
    if dangerous {
        grants = grants.with(Tier::Dangerous);
    }
    grants
}

/// Runs the session over `input` and `output` until the input ends.
fn answer<T: ToolSet, R: BufRead, W: Write>(mut server: Server<T>, input: R, output: W) -> Outcome {
    let mut transport = StdioTransport::new(input, output);
    match serve(&mut server, &mut transport) {
        Ok(()) => Outcome {
            code: 0,
            stdout: Vec::new(),
            stderr: Vec::new(),
        },
        Err(error) => Outcome {
            code: 1,
            stdout: Vec::new(),
            stderr: vec![format!("error: {}", AtlasError::Io(error))],
        },
    }
}

/// The command tools of the project in `dir`: the commands of `atlas-project` and the project
/// commands of this crate (`project.create`, `project.check`, `project.build`, `project.export`).
fn project_tools(dir: &Path, grants: Grants) -> Result<CmdTools> {
    let mut registry = Registry::new();
    atlas_project::register(&mut registry)?;
    crate::project_commands::register_project_commands(&mut registry)?;
    CmdTools::with_registry(dir, registry, grants)
}

fn session<R: BufRead, W: Write>(
    args: &[String],
    cwd: &Path,
    input: R,
    output: W,
    gh: &mut dyn GhRunner,
    temp: &Path,
) -> Outcome {
    let (run, dangerous, approve, target) = match parse_args(args) {
        Ok(Command::McpServe {
            target,
            run,
            dangerous,
            approve,
        }) => (run, dangerous, approve, target),
        Ok(_) => return refused(&usage(MCP_USAGE)),
        Err(error) => return refused(&error),
    };
    match target {
        McpTarget::Project(dir) => {
            let dir = cwd.join(dir);
            match project_tools(&dir, grants(run, dangerous)) {
                Ok(tools) => {
                    let server = Server::new(tools.approve_at_start(&approve));
                    let mut outcome = answer(server, input, output);
                    // Best effort: the notes of the session go up when the project allows it
                    // and is a person's own (not a sample or a copy under `temp`); a problem is
                    // a line on standard error and never changes the exit code.
                    outcome.stderr.extend(push_at_session_end(&dir, gh, temp));
                    outcome
                }
                Err(error) => refused(&error),
            }
        }
        McpTarget::Docs(dir) => match DocsRoot::open(&cwd.join(dir)) {
            Ok(root) => answer(Server::new(DocsTools::new(root)), input, output),
            Err(error) => refused(&error),
        },
    }
}

/// Serves the MCP session of `args` (`mcp serve ...`) over `input` and `output`. Standard output
/// carries only protocol messages; a refusal is written to standard error only.
pub fn mcp_serve<R: BufRead, W: Write>(
    args: &[String],
    cwd: &Path,
    env: &Environment,
    input: R,
    output: W,
) -> Outcome {
    mcp_serve_with(
        args,
        cwd,
        *env,
        input,
        output,
        &mut ProcessGh,
        &std::env::temp_dir(),
    )
}

/// [`mcp_serve`] with the runner of `gh` and the system temporary folder `temp` given by the
/// caller (the tests pass a fake runner and a folder of their own).
pub(crate) fn mcp_serve_with<R: BufRead, W: Write>(
    args: &[String],
    cwd: &Path,
    env: Environment,
    input: R,
    output: W,
    gh: &mut dyn GhRunner,
    temp: &Path,
) -> Outcome {
    let mode = split_colour(args).map_or(ColourMode::Auto, |(mode, _)| mode);
    finish(
        session(args, cwd, input, output, gh, temp),
        mode.resolve(&env),
    )
}
