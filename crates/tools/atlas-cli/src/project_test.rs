//! `atlas test [folder]`: runs the tests of a project. A data project's scenarios
//! (`tests/*.scenario.atl`) run here through `atlas-test`; a project with its own crate runs
//! `cargo test` in its folder, whose template test runs the same scenarios with the project's
//! own setup. `--json <file>` and `--junit <file>` write the reports; the exit code is 0 when
//! every case passed, 1 when one failed and 2 when one could not run.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use atlas_core::{err, Result};
use atlas_project::MANIFEST_FILE;
use atlas_runtime::capture::Adapter;
use atlas_test::{Case, Harness, Options, Report, Status};

use crate::cli::{refused, Outcome};
use crate::errors::{NO_CARGO, USAGE};
use crate::native::is_native;

/// The options of `atlas test [folder]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestArgs {
    /// The project folder as given.
    pub folder: PathBuf,
    /// `--filter <text>`.
    pub filter: Option<String>,
    /// `--bless`.
    pub bless: bool,
    /// `--reason <text>`.
    pub reason: Option<String>,
    /// `--adapter software|card`: what the pictures are drawn on.
    pub adapter: Adapter,
    /// `--json <file>`.
    pub json: Option<PathBuf>,
    /// `--junit <file>`.
    pub junit: Option<PathBuf>,
}

/// Reads the arguments of `atlas test` without `--determinism`.
///
/// # Errors
/// `ATL-CLI-0001` for an unknown option, an option without its value or a second folder.
pub fn parse(rest: &[&str]) -> Result<TestArgs> {
    let mut out = TestArgs::default();
    let mut folder = None;
    let mut args = rest.iter().copied();
    while let Some(arg) = args.next() {
        let mut value = |what: &str| match args.next() {
            Some(v) if !v.starts_with('-') => Ok(v.to_owned()),
            _ => Err(err!(USAGE, reason = format!("`{arg}` needs {what}"))),
        };
        match arg {
            "--bless" => out.bless = true,
            "--filter" => out.filter = Some(value("a text")?),
            "--reason" => out.reason = Some(value("a text")?),
            "--adapter" => {
                out.adapter = Adapter::parse(&value("software or card")?)
                    .map_err(|e| err!(USAGE, reason = e.to_string()))?;
            }
            "--json" => out.json = Some(PathBuf::from(value("a file")?)),
            "--junit" => out.junit = Some(PathBuf::from(value("a file")?)),
            "--threads" => {
                return Err(err!(
                    USAGE,
                    reason = "`--threads` is an option of `atlas test --determinism`"
                ))
            }
            option if option.starts_with('-') => {
                return Err(err!(
                    USAGE,
                    reason = format!("`{option}` is not an option of `atlas test`")
                ))
            }
            path if folder.is_none() => folder = Some(PathBuf::from(path)),
            extra => {
                return Err(err!(
                    USAGE,
                    reason = format!("unexpected argument `{extra}`")
                ))
            }
        }
    }
    out.folder = folder.unwrap_or_else(|| PathBuf::from("."));
    Ok(out)
}

/// How a native project's tests start.
#[derive(Clone, Debug)]
pub struct NativeTest {
    /// The cargo program.
    pub cargo: OsString,
    /// `--bless`, passed as `ATLAS_TEST_BLESS=1`.
    pub bless: bool,
    /// `--filter`, passed as `ATLAS_TEST_FILTER`.
    pub filter: Option<String>,
    /// `--reason`, passed as `ATLAS_TEST_REASON`.
    pub reason: Option<String>,
    /// `--adapter`, passed as `ATLAS_TEST_ADAPTER`.
    pub adapter: Adapter,
    /// Where the pictures of a mismatch go, passed as `ATLAS_TEST_IMAGES`.
    pub images: Option<PathBuf>,
}

/// The program, arguments and environment of a native project's tests: `cargo test` with the
/// options in the variables `atlas_test::Options::from_env` reads.
#[must_use]
pub fn native_invocation(run: &NativeTest) -> (OsString, Vec<OsString>, Vec<(OsString, OsString)>) {
    let mut env: Vec<(OsString, OsString)> = Vec::new();
    if run.bless {
        env.push(("ATLAS_TEST_BLESS".into(), "1".into()));
    }
    for (name, value) in [
        ("ATLAS_TEST_FILTER", &run.filter),
        ("ATLAS_TEST_REASON", &run.reason),
    ] {
        if let Some(value) = value {
            env.push((name.into(), value.into()));
        }
    }
    if run.adapter != Adapter::default() {
        env.push(("ATLAS_TEST_ADAPTER".into(), run.adapter.word().into()));
    }
    if let Some(images) = &run.images {
        env.push(("ATLAS_TEST_IMAGES".into(), images.into()));
    }
    (run.cargo.clone(), vec![OsString::from("test")], env)
}

/// Runs `cargo test` in `dir`: one case, passed when cargo exits 0, with cargo's lines as its
/// log.
///
/// # Errors
/// `ATL-RUN-0006` when cargo cannot be started.
pub fn test_native(dir: &Path, run: &NativeTest) -> Result<Report> {
    let (program, args, env) = native_invocation(run);
    let output = Command::new(&program)
        .args(&args)
        .envs(env)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            err!(
                NO_CARGO,
                cargo = program.to_string_lossy(),
                reason = e.kind(),
                command = "cargo test",
                folder = dir.display()
            )
        })?;
    let mut log: Vec<String> = Vec::new();
    for stream in [&output.stdout, &output.stderr] {
        log.extend(String::from_utf8_lossy(stream).lines().map(str::to_owned));
    }
    let passed = output.status.success();
    Ok(Report {
        cases: vec![Case {
            name: "cargo test".to_owned(),
            file: "Cargo.toml".to_owned(),
            status: if passed {
                Status::Passed
            } else {
                Status::Failed
            },
            message: (!passed).then(|| format!("`cargo test` ended with {}", output.status)),
            ticks: 0,
            log,
        }],
    })
}

/// Writes a report file (relative to `cwd`), making its folder.
fn write_report(cwd: &Path, file: &Path, text: &str) -> Result<()> {
    let path = cwd.join(file);
    let io = |e: std::io::Error| {
        err!(
            atlas_test::errors::TEST_IO,
            action = "write",
            path = path.display(),
            reason = e
        )
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    std::fs::write(&path, text).map_err(io)
}

/// `atlas test [folder]` from `cwd`.
#[must_use]
pub fn run(args: &TestArgs, cwd: &Path) -> Outcome {
    let dir = cwd.join(&args.folder);
    if !dir.join(MANIFEST_FILE).is_file() {
        return refused(&err!(
            USAGE,
            reason = format!(
                "`{}` is not a project folder (it has no {MANIFEST_FILE})",
                dir.display()
            )
        ));
    }
    // The pictures of a mismatch go beside the report.
    let images = args
        .json
        .as_ref()
        .or(args.junit.as_ref())
        .and_then(|file| cwd.join(file).parent().map(Path::to_path_buf));
    let report = if is_native(&dir) {
        let native = NativeTest {
            cargo: OsString::from("cargo"),
            bless: args.bless,
            filter: args.filter.clone(),
            reason: args.reason.clone(),
            adapter: args.adapter,
            images,
        };
        match test_native(&dir, &native) {
            Ok(report) => report,
            Err(error) => return refused(&error),
        }
    } else {
        let options = Options {
            bless: args.bless,
            filter: args.filter.clone(),
            reason: args.reason.clone(),
            adapter: args.adapter,
            images,
        };
        Harness::data().run_folder(&dir, &options)
    };
    for (file, text) in [
        (&args.json, report.to_json()),
        (&args.junit, report.to_junit()),
    ] {
        if let Some(file) = file {
            if let Err(error) = write_report(cwd, file, &text) {
                return refused(&error);
            }
        }
    }
    let mut stdout = Vec::new();
    if is_native(&dir) {
        stdout.extend(report.cases.iter().flat_map(|c| c.log.iter().cloned()));
    }
    stdout.extend(report.lines());
    Outcome {
        code: report.exit_code(),
        stdout,
        stderr: Vec::new(),
    }
}
