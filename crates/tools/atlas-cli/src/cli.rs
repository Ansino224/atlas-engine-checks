//! The command line: argument parsing and the report of a run. Nothing here prints: a run
//! returns an [`Outcome`] and `main` writes it, so the commands are tested without a process.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use atlas_core::{err, ColourMode, Environment, Result};

use crate::cli_run::{resolved, run_headless};
use crate::colour::{finish, split_colour};
use crate::determinism::{self, Options, Scenario};
use crate::errors::USAGE;
use crate::export::ExportOptions;
use crate::help::HELP;
use crate::mcp::{mcp_serve, McpTarget};
use crate::native::RunOptions;
use crate::project_commands::{check_folder, create_from_template};
use crate::run::{view_target, ViewTarget};
use crate::tasks::{Mode, Summary};
use atlas_runtime::camera::CameraAt;

/// The determinism scenarios this build of the command runs (see `determinism::DECLARED_SCENARIOS`).
const DECLARED_SCENARIOS: &[Scenario] = determinism::DECLARED_SCENARIOS;

/// The run protocol this `atlas` speaks: `run <folder> --control`, the lines `pause`, `resume`,
/// `step`, `stop` and the first line `atlas run: started`. A Studio needs a runner whose protocol
/// is at least its own. 2 (2026-11-30): `--window --control`, a window obeying the same lines.
/// 3 (2026-11-30): `--view <address> --view-token <hex>`, frames sent to the Studio's Game view.
/// 4 (2026-12-01): `--camera-at <eye> <target>` and the `scale <percent>` line. 5 (2026-12-01):
/// the `pause-on-error on|off` line, `atlas run: paused on error <code> after tick <n>`, and
/// a window or view run's diagnostic lines printed (an older runner ignores the line silently).
/// Without a new version (2026-12-07): a run answers `stop` with `atlas run: stopped at tick
/// <n>` as it takes it; a Studio given no answer by an older runner waits for its end instead.
pub const RUN_PROTOCOL: u32 = 5; // fixed: version 5 adds the `pause-on-error` line

/// The commands this build runs, as `atlas capabilities` lists them.
const CAPABILITIES: &[&str] = &[
    "check",
    "build",
    "new",
    "run",
    "run --control",
    "run --window --control",
    "run --control --view",
    "test",
    "test --determinism",
    "mcp serve",
    "export",
    "clean",
    "shader check",
    "feedback push",
    "stamp",
    "install",
    "uninstall",
    "source",
    "update",
    "update --check",
    "update --rollback",
    "doctor --residue",
    "explain",
    "capabilities",
]; // fixed: the commands of the help text

/// The line of `atlas --version`: `atlas <engine version> run-protocol <n>`.
#[must_use]
pub fn version_line() -> String {
    format!(
        "atlas {} run-protocol {RUN_PROTOCOL}",
        env!("CARGO_PKG_VERSION")
    )
}

fn printed(stdout: Vec<String>) -> Outcome {
    Outcome {
        code: 0,
        stdout,
        stderr: Vec::new(),
    }
}

/// `atlas capabilities`: the version line, then one line per command.
fn capabilities() -> Outcome {
    let mut lines = vec![version_line()];
    lines.extend(CAPABILITIES.iter().map(|c| (*c).to_owned()));
    printed(lines)
}

/// The run protocol named by a line of `atlas --version`
/// (`atlas <engine version> run-protocol <n>`); `None` for any other line.
#[must_use]
pub fn run_protocol_of(line: &str) -> Option<u32> {
    let mut words = line.split_whitespace();
    match (words.next(), words.next(), words.next(), words.next()) {
        (Some("atlas"), Some(_), Some("run-protocol"), Some(n)) if words.next().is_none() => {
            n.parse().ok()
        }
        _ => None,
    }
}

/// The start of a fix line (the word is painted when colour is on).
pub(crate) const FIX_PREFIX: &str = "  fix: "; // fixed: the shape of the line under a failure

/// What the user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Print the help.
    Help,
    /// Print the version line (`--version`).
    Version,
    /// Print the version line and the commands this build runs.
    Capabilities,
    /// Print the page of an error code (`atlas explain <code>`).
    Explain {
        /// The code as given.
        code: String,
    },
    /// Run a task over a project folder.
    Run {
        /// Check or build.
        mode: Mode,
        /// The project folder as given (relative to the current folder).
        folder: PathBuf,
    },
    /// Create a project in a new or empty folder.
    New {
        /// The folder as given (relative to the current folder).
        folder: PathBuf,
        /// `--template native`: a project with its own crate.
        native: bool,
        /// `--engine <dir>`: the engine source of a native project.
        engine: Option<PathBuf>,
        /// `--id <id>`: the id of the project instead of a new one.
        id: Option<String>,
    },
    /// Run the tests of a project (`atlas test [folder]`).
    ProjectTest {
        /// The folder, filter, bless and report options.
        args: crate::project_test::TestArgs,
    },
    /// Run the determinism harness over the declared scenarios.
    Determinism {
        /// The filter and the thread counts.
        options: Options,
    },
    /// Run a project headless (`atlas run [folder] [--frames N] [--control]`).
    RunProject {
        /// The project folder as given (relative to the current folder).
        folder: PathBuf,
        /// Ticks to run; without it a plain run does [`DEFAULT_FRAMES`] and a controlled run
        /// runs until `stop`.
        frames: Option<u64>,
        /// Read `pause`, `resume`, `step` and `stop` lines on standard input and pace the ticks.
        control: bool,
        /// Print the place of every entity before the report line.
        places: bool,
        /// `--window`, `--record <file>` and `--replay <file>`.
        options: RunOptions,
        /// `--view <address> --view-token <hex>`: render off screen and send the frames to the
        /// Studio's Game view listening there.
        view: Option<ViewTarget>,
    },
    /// Export a project (`atlas export [folder] [--preset <name>] [--target <name>] [--out <dir>]
    /// [--notices] [--strict] [--verify]`).
    Export {
        /// The project folder as given (relative to the current folder).
        folder: PathBuf,
        /// `--preset <name>`: the preset of the project's `export.atl`.
        preset: Option<String>,
        /// `--out <dir>`: the output folder, relative to the current folder.
        out: Option<PathBuf>,
        /// `--notices`: write the third-party notices even when the preset does not.
        notices: bool,
        /// `--strict` and `--verify`.
        options: ExportOptions,
        /// `--target <name>`: the target instead of the preset's, as typed (`windows-arm64`).
        target: Option<String>,
    },
    /// Empty the build cache of a project (`atlas clean [folder]`).
    Clean {
        /// The project folder as given (relative to the current folder).
        folder: PathBuf,
    },
    /// Check the engine's shaders and a project's (`atlas shader check [project] [--accept]`).
    ShaderCheck {
        /// The project folder as given; `None` for the project of the current folder, if any.
        folder: Option<PathBuf>,
        /// Write the variants the project has now as the accepted ones.
        accept: bool,
    },
    /// Send the unsent feedback notes of a project as GitHub issues (`atlas feedback push`).
    FeedbackPush {
        /// The project folder as given (relative to the current folder).
        folder: PathBuf,
    },
    /// Serve a project or the documentation over standard input and output.
    McpServe {
        /// The folder or documentation root.
        target: McpTarget,
        /// `--allow run`.
        run: bool,
        /// `--allow dangerous`.
        dangerous: bool,
        /// `--approve <command>[,...]`: dangerous commands the person starting the server
        /// approves for every use of this run.
        approve: Vec<String>,
    },
    /// Stamp an engine executable with its identity (`atlas stamp <exe> --as <role> --version <v>`).
    Stamp {
        /// The executable as given (relative to the current folder).
        exe: PathBuf,
        /// Which engine executable it is.
        role: crate::engine_identity::Role,
        /// The release.
        version: crate::engine_identity::EngineVersion,
    },
    /// Install a release for this user (`atlas install --from <zip or folder>`).
    Install(crate::install_commands::InstallArgs),
    /// Uninstall for this user (`atlas uninstall`).
    Uninstall(crate::install_commands::UninstallArgs),
    /// The update sources of the install (`atlas source add|list|remove`).
    Source(crate::install_commands::SourceArgs),
    /// Install the newer release the sources offer, or go back to the one before
    /// (`atlas update [--rollback] [--root <folder>]`).
    Update {
        /// `--rollback`.
        rollback: bool,
        /// The install folder; `%LOCALAPPDATA%\\Atlas Engine` without it.
        root: Option<PathBuf>,
    },
    /// Ask the sources for a newer release (`atlas update --check [--root <folder>]`).
    UpdateCheck {
        /// `--root`: the install folder, relative to the current folder.
        root: Option<PathBuf>,
    },
    /// The leftover scan (`atlas doctor --residue [--root <folder>]`).
    Residue {
        /// `--root`: the install folder, relative to the current folder.
        root: Option<PathBuf>,
    },
}

/// What a command printed and how it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// 0 passed, 1 the project has errors, 2 the command could not run.
    pub code: u8,
    /// Lines for standard output.
    pub stdout: Vec<String>,
    /// Lines for standard error.
    pub stderr: Vec<String>,
}

/// Reads the arguments of `atlas test`: the determinism harness with `--determinism`, else the
/// tests of a project.
fn parse_test(rest: &[&str]) -> Result<Command> {
    if !rest.contains(&"--determinism") {
        return Ok(Command::ProjectTest {
            args: crate::project_test::parse(rest)?,
        });
    }
    let mut options = Options::default();
    let mut args = rest.iter().copied();
    while let Some(arg) = args.next() {
        match arg {
            "--determinism" => {}
            "--filter" => match args.next() {
                Some(name) if !name.starts_with('-') => options.filter = Some(name.to_owned()),
                _ => return Err(err!(USAGE, reason = "`--filter` needs a scenario name")),
            },
            "--threads" => match args.next() {
                Some(list) if !list.starts_with('-') => {
                    options.threads = Some(determinism::parse_threads(list)?);
                }
                _ => {
                    return Err(err!(
                        USAGE,
                        reason = "`--threads` needs thread counts like 1,2,4"
                    ))
                }
            },
            other => {
                return Err(err!(
                    USAGE,
                    reason = format!("`{other}` is not an option of `atlas test`")
                ));
            }
        }
    }
    Ok(Command::Determinism { options })
}

/// An argument error of the runtime as the command line's own.
#[expect(clippy::needless_pass_by_value, reason = "the shape `map_err` takes")]
fn usage(error: atlas_core::AtlasError) -> atlas_core::AtlasError {
    err!(USAGE, reason = error.to_string())
}

/// Reads the arguments of `atlas run`.
fn parse_run(rest: &[&str]) -> Result<Command> {
    let (mut folder, mut frames, mut control, mut places) = (None, None, false, false);
    let mut options = RunOptions::default();
    let (mut view, mut token) = (None, None);
    let mut args = rest.iter().copied();
    while let Some(arg) = args.next() {
        match arg {
            "--control" => control = true,
            "--places" => places = true,
            "--window" => options.window = true,
            "--record-pipelines" => options.record_pipelines = true,
            "--view" | "--view-token" => {
                let Some(value) = args.next().filter(|v| !v.starts_with('-')) else {
                    return Err(err!(USAGE, reason = format!("`{arg}` needs a value")));
                };
                if arg == "--view" {
                    view = Some(value);
                } else {
                    token = Some(value);
                }
            }
            "--record" | "--replay" => {
                let file = match args.next() {
                    Some(file) if !file.starts_with('-') => Some(PathBuf::from(file)),
                    _ => return Err(err!(USAGE, reason = format!("`{arg}` needs a file"))),
                };
                if arg == "--record" {
                    options.record = file;
                } else {
                    options.replay = file;
                }
            }
            "--frames" => match args.next().and_then(|n| n.parse::<u64>().ok()) {
                Some(n) => frames = Some(n),
                None => return Err(err!(USAGE, reason = "`--frames` needs a whole number")),
            },
            "--camera-at" => {
                let (Some(eye), Some(target)) = (args.next(), args.next()) else {
                    return Err(err!(
                        USAGE,
                        reason = "`--camera-at` needs an eye and a target (`x,y,z` each)"
                    ));
                };
                let at = CameraAt::parse(eye, target)
                    .map_err(|e| err!(USAGE, reason = e.to_string()))?;
                options.camera_at = Some(at);
            }
            option if option.starts_with("--capture") => {
                let known = options
                    .captures
                    .read(option, &mut || args.next())
                    .map_err(usage)?;
                if !known {
                    return Err(err!(
                        USAGE,
                        reason = format!("`{option}` is not an option of `atlas run`")
                    ));
                }
            }
            option if option.starts_with('-') => {
                return Err(err!(
                    USAGE,
                    reason = format!("`{option}` is not an option of `atlas run`")
                ));
            }
            path if folder.is_none() => folder = Some(PathBuf::from(path)),
            extra => {
                return Err(err!(
                    USAGE,
                    reason = format!("unexpected argument `{extra}`")
                ));
            }
        }
    }
    let plain = !options.window && !control && view.is_none();
    options.captures.check(frames, plain).map_err(usage)?;
    let view = match (view, token) {
        (None, None) => None,
        (Some(address), Some(token)) if !options.window => Some(view_target(address, token)?),
        (Some(_), Some(_)) => {
            return Err(err!(
                USAGE,
                reason = "`--view` sends the frames to the Studio; it opens no `--window`"
            ));
        }
        _ => {
            return Err(err!(
                USAGE,
                reason = "`--view` and `--view-token` go together"
            ));
        }
    };
    Ok(Command::RunProject {
        folder: folder.unwrap_or_else(|| PathBuf::from(".")),
        frames,
        control,
        places,
        options,
        view,
    })
}

/// Reads the arguments of `atlas new`.
fn parse_new(rest: &[&str]) -> Result<Command> {
    const USE: &str = "atlas new <folder> [--template data|native] [--engine <dir>] [--id <id>]";
    let (mut folder, mut native, mut engine, mut id) = (None, false, None, None);
    let mut args = rest.iter().copied();
    while let Some(arg) = args.next() {
        match arg {
            "--template" => match args.next() {
                Some("native") => native = true,
                Some("data") => native = false,
                _ => return Err(err!(USAGE, reason = USE)),
            },
            "--engine" => match args.next() {
                Some(dir) if !dir.starts_with('-') => engine = Some(PathBuf::from(dir)),
                _ => return Err(err!(USAGE, reason = USE)),
            },
            "--id" => match args.next() {
                Some(text) => id = Some(text.to_owned()),
                None => return Err(err!(USAGE, reason = USE)),
            },
            path if !path.starts_with('-') && folder.is_none() => {
                folder = Some(PathBuf::from(path));
            }
            _ => return Err(err!(USAGE, reason = USE)),
        }
    }
    match folder {
        Some(folder) => Ok(Command::New {
            folder,
            native,
            engine,
            id,
        }),
        None => Err(err!(USAGE, reason = USE)),
    }
}

/// Reads the arguments after the program name. The global `--colour` option is taken out first,
/// so it may stand anywhere and does not change the command.
///
/// # Errors
/// `ATL-CLI-0001` for no command, an unknown command or option, too many arguments, or a bad
/// `--colour` value.
pub fn parse_args(args: &[String]) -> Result<Command> {
    let (_, rest) = split_colour(args)?;
    parse_command(&rest)
}

/// Reads the arguments of `atlas export`.
fn parse_export(rest: &[&str]) -> Result<Command> {
    const USE: &str =
        "atlas export [folder] [--preset <name>] [--target <name>] [--out <dir>] [--notices] [--strict] [--verify]"; // fixed: the usage line of the command
    let (mut folder, mut preset, mut out, mut target) = (None, None, None, None);
    let mut notices = false;
    let mut options = ExportOptions::default();
    let mut args = rest.iter().copied();
    while let Some(arg) = args.next() {
        match arg {
            "--notices" => notices = true,
            "--strict" => options.strict = true,
            "--verify" => options.verify = true,
            "--preset" | "--out" | "--target" => {
                let Some(value) = args.next().filter(|v| !v.starts_with('-')) else {
                    return Err(err!(USAGE, reason = USE));
                };
                match arg {
                    "--preset" => preset = Some(value.to_owned()),
                    "--target" => target = Some(value.to_owned()),
                    _ => out = Some(PathBuf::from(value)),
                }
            }
            path if !path.starts_with('-') && folder.is_none() => {
                folder = Some(PathBuf::from(path));
            }
            _ => return Err(err!(USAGE, reason = USE)),
        }
    }
    Ok(Command::Export {
        folder: folder.unwrap_or_else(|| PathBuf::from(".")),
        preset,
        out,
        notices,
        options,
        target,
    })
}

/// Reads the arguments of `atlas clean`: an optional folder.
fn parse_clean(rest: &[&str]) -> Result<Command> {
    const USE: &str = "atlas clean [folder]"; // fixed: the usage line of the command
    match rest {
        [] => Ok(Command::Clean {
            folder: PathBuf::from("."),
        }),
        [folder] if !folder.starts_with('-') => Ok(Command::Clean {
            folder: PathBuf::from(folder),
        }),
        _ => Err(err!(USAGE, reason = USE)),
    }
}

/// Reads the words after `atlas feedback`: `push` and an optional folder.
fn parse_feedback(rest: &[&str]) -> Result<Command> {
    const USE: &str = "atlas feedback push [folder]"; // fixed: the usage line of the command
    match rest {
        ["push"] => Ok(Command::FeedbackPush {
            folder: PathBuf::from("."),
        }),
        ["push", folder] if !folder.starts_with('-') => Ok(Command::FeedbackPush {
            folder: PathBuf::from(folder),
        }),
        _ => Err(err!(USAGE, reason = USE)),
    }
}

fn parse_command(args: &[String]) -> Result<Command> {
    let mut args = args.iter().map(String::as_str);
    let mode = match args.next() {
        None => return Err(err!(USAGE, reason = "no command given")),
        Some("help" | "--help" | "-h") => return Ok(Command::Help),
        Some("--version" | "-V") => return Ok(Command::Version),
        Some("capabilities") => return Ok(Command::Capabilities),
        Some("explain") => return crate::explain::parse(&args.collect::<Vec<_>>()),
        Some("stamp") => return crate::engine_identity::parse(&args.collect::<Vec<_>>()),
        Some("install") => return crate::install_commands::parse(&args.collect::<Vec<_>>()),
        Some("uninstall") => {
            return crate::install_commands::parse_uninstall(&args.collect::<Vec<_>>())
        }
        Some("source") => return crate::install_commands::parse_source(&args.collect::<Vec<_>>()),
        Some("update") => return crate::install_commands::parse_update(&args.collect::<Vec<_>>()),
        Some("doctor") => return crate::install_commands::parse_doctor(&args.collect::<Vec<_>>()),
        Some("check") => Mode::Check,
        Some("build") => Mode::Build,
        Some("test") => {
            let rest: Vec<&str> = args.collect();
            return parse_test(&rest);
        }
        Some("mcp") => {
            let rest: Vec<&str> = args.collect();
            return crate::mcp::parse(&rest);
        }
        Some("export") => {
            let rest: Vec<&str> = args.collect();
            return parse_export(&rest);
        }
        Some("clean") => {
            let rest: Vec<&str> = args.collect();
            return parse_clean(&rest);
        }
        Some("shader") => return crate::shader_check::parse(&args.collect::<Vec<_>>()),
        Some("feedback") => {
            let rest: Vec<&str> = args.collect();
            return parse_feedback(&rest);
        }
        Some("run") => {
            let rest: Vec<&str> = args.collect();
            return parse_run(&rest);
        }
        Some("new") => {
            let rest: Vec<&str> = args.collect();
            return parse_new(&rest);
        }
        Some(other) => {
            return Err(err!(USAGE, reason = format!("`{other}` is not a command")));
        }
    };
    let folder = match args.next() {
        None => PathBuf::from("."),
        Some(option) if option.starts_with('-') => {
            return Err(err!(USAGE, reason = format!("`{option}` is not an option")));
        }
        Some(folder) => PathBuf::from(folder),
    };
    if let Some(extra) = args.next() {
        return Err(err!(
            USAGE,
            reason = format!("unexpected argument `{extra}`")
        ));
    }
    Ok(Command::Run { mode, folder })
}

/// The lines of the failures of a run: `error: <path>: <message>`, and under it `  fix: <hint>`
/// when the failure has a hint.
pub(crate) fn failure_lines(summary: &Summary) -> Vec<String> {
    let mut lines = Vec::new();
    for (path, message) in &summary.failures {
        lines.push(format!("error: {path}: {message}"));
        if let Some(hint) = summary.hint(path, message) {
            lines.push(format!("{FIX_PREFIX}{hint}"));
        }
    }
    lines
}

pub(crate) fn refused(error: &atlas_core::AtlasError) -> Outcome {
    Outcome {
        code: 2,
        stdout: Vec::new(),
        stderr: vec![format!("error: {error}")],
    }
}

fn create(dir: &Path, native: bool, engine: Option<&Path>, id: Option<&str>) -> Outcome {
    let template = if native { "native" } else { "data" };
    match create_from_template(dir, template, engine, id) {
        Ok(name) => Outcome {
            code: 0,
            stdout: vec![format!("atlas new: created project `{name}`")],
            stderr: Vec::new(),
        },
        Err(error) => refused(&error),
    }
}

/// Runs the command line `args` (without the program name) from the folder `cwd`, with colour
/// off unless `--colour always` is given. The binary calls [`execute_in`] with the real
/// environment.
#[must_use]
pub fn execute(args: &[String], cwd: &Path) -> Outcome {
    execute_in(args, cwd, &Environment::default())
}

/// [`execute`] with the environment given by the caller: `env` decides what `--colour auto`
/// does. The colour choice is applied to the diagnostic lines of the outcome.
#[must_use]
pub fn execute_in(args: &[String], cwd: &Path, env: &Environment) -> Outcome {
    match split_colour(args) {
        Ok((mode, rest)) => finish(
            execute_with(&rest, cwd, DECLARED_SCENARIOS),
            mode.resolve(env),
        ),
        Err(error) => finish(refused(&error), ColourMode::Auto.resolve(env)),
    }
}

/// Runs the command line with standard input and output: `mcp serve` serves the protocol over
/// them, every other command is [`execute_in`]. The binary calls this.
pub fn run_command<R: BufRead, W: Write>(
    args: &[String],
    cwd: &Path,
    env: &Environment,
    input: R,
    output: W,
) -> Outcome {
    match parse_args(args) {
        Ok(Command::McpServe { .. }) => mcp_serve(args, cwd, env, input, output),
        _ => execute_in(args, cwd, env),
    }
}

/// Why `mcp serve` is refused outside the binary.
const MCP_FROM_BINARY: &str =
    "`atlas mcp serve` speaks MCP on standard input and output; run it from the atlas binary"; // fixed: the refusal of `mcp serve` outside the binary

/// [`execute`] with the determinism scenarios given by the caller (the tests pass their own).
pub(crate) fn execute_with(args: &[String], cwd: &Path, scenarios: &[Scenario]) -> Outcome {
    match parse_args(args) {
        Ok(Command::McpServe { .. }) => refused(&err!(USAGE, reason = MCP_FROM_BINARY)),
        Ok(Command::Help) => printed(HELP.lines().map(str::to_owned).collect()),
        Ok(Command::Version) => printed(vec![version_line()]),
        Ok(Command::Capabilities) => capabilities(),
        Ok(Command::Explain { code }) => crate::explain::run_installed(&code),
        Ok(Command::Stamp { exe, role, version }) => {
            crate::engine_identity::run(cwd, &exe, role, &version)
        }
        Ok(Command::Install(install)) => crate::install_commands::run(cwd, &install),
        Ok(Command::Uninstall(args)) => crate::install_commands::run_uninstall(cwd, &args),
        Ok(Command::Source(args)) => crate::install_commands::run_source(cwd, &args),
        Ok(Command::Update { rollback, root }) => {
            crate::update_commands::run_update(cwd, rollback, root.as_ref())
        }
        Ok(Command::UpdateCheck { root }) => {
            crate::install_commands::run_update_check(cwd, root.as_ref())
        }
        Ok(Command::Residue { root }) => crate::install_commands::run_residue(cwd, root.as_ref()),
        Ok(Command::New {
            folder,
            native,
            engine,
            id,
        }) => {
            let engine = engine.map(|e| cwd.join(e));
            create(&cwd.join(folder), native, engine.as_deref(), id.as_deref())
        }
        Ok(Command::RunProject {
            folder,
            frames,
            control,
            places,
            options,
            view,
        }) => {
            let options = resolved(options, cwd);
            let dir = cwd.join(folder);
            run_headless(&dir, (frames, control, places), &options, view.as_ref())
        }
        Ok(Command::Determinism { options }) => determinism::run(scenarios, &options),
        Ok(Command::Export {
            folder,
            preset,
            out,
            notices,
            options,
            target,
        }) => crate::export::export_command(
            &cwd.join(folder),
            (preset.as_deref(), target.as_deref()),
            out.map(|o| cwd.join(o)),
            notices,
            options,
        ),
        Ok(Command::Clean { folder }) => crate::export::clean_command(&cwd.join(folder)),
        Ok(Command::ShaderCheck { folder, accept }) => {
            crate::shader_check::run(cwd, folder.as_deref(), accept)
        }
        Ok(Command::FeedbackPush { folder }) => {
            crate::feedback::push(&cwd.join(folder), &mut crate::feedback::ProcessGh)
        }
        Ok(Command::ProjectTest { args }) => crate::project_test::run(&args, cwd),
        Ok(Command::Run { mode, folder }) => check_or_build(&cwd.join(folder), mode),
        Err(error) => refused(&error),
    }
}

/// `atlas check` or `atlas build` on the project in `folder`.
fn check_or_build(folder: &Path, mode: Mode) -> Outcome {
    let summary = match check_folder(folder, mode) {
        Ok(summary) => summary,
        Err(error) => return refused(&error),
    };
    let mut stdout: Vec<String> = summary
        .notes
        .iter()
        .map(|note| format!("note: {note}"))
        .collect();
    stdout.extend(failure_lines(&summary));
    let counts = format!(
        "{} documents ({} ran, {} from the cache)",
        summary.documents, summary.ran, summary.cached
    );
    let verb = match mode {
        Mode::Check => "check",
        Mode::Build => "build",
    };
    match summary.into_result() {
        Ok(_) => {
            stdout.push(format!("atlas {verb}: {counts}, all ok"));
            Outcome {
                code: 0,
                stdout,
                stderr: Vec::new(),
            }
        }
        Err(error) => {
            stdout.push(format!("atlas {verb}: {counts}"));
            Outcome {
                code: 1,
                stdout,
                stderr: vec![format!("error: {error}")],
            }
        }
    }
}
