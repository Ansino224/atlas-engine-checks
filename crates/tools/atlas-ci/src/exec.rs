//! Starting the external commands of a step: the console of the caller stays attached, the lock
//! and idle-priority rules of [`crate::locked::prepare`] apply, and cargo's standard error is
//! copied through while the compile lines are counted (see [`crate::run_report`]).

use std::ffi::OsString;
use std::io::{BufRead, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::sync::{Arc, Mutex};

use crate::condense::Condenser;
use crate::repo::Repo;
use crate::run_report::{count_line, Units};

/// The cargo subcommands that compile and print `Compiling` or `Checking` lines.
const COMPILING: [&str; 6] = ["build", "check", "clippy", "test", "run", "bench"]; // fixed: the cargo subcommands that compile

/// One external command of a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cmd {
    /// What the failure message calls it (`failed: <label>`).
    pub label: String,
    /// The program to start.
    pub program: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// Environment variables set for this command only.
    pub env: Vec<(String, String)>,
}

impl Cmd {
    /// A command with no environment variables.
    pub fn new(label: &str, program: &str, args: &[&str]) -> Self {
        Self {
            label: label.to_string(),
            program: program.to_string(),
            args: args.iter().map(|a| (*a).to_string()).collect(),
            env: Vec::new(),
        }
    }

    /// A `cargo` command.
    pub fn cargo(label: &str, args: &[&str]) -> Self {
        Self::new(label, "cargo", args)
    }

    /// Adds arguments from owned strings.
    #[must_use]
    pub fn with_args(mut self, more: &[String]) -> Self {
        self.args.extend(more.iter().cloned());
        self
    }

    /// Sets an environment variable for this command only.
    #[must_use]
    pub fn with_env(mut self, key: &str, value: &str) -> Self {
        self.env.push((key.to_string(), value.to_string()));
        self
    }

    /// True for a cargo command that compiles and prints its progress (not `-q`, not `fmt`).
    pub fn prints_progress(&self) -> bool {
        self.program == "cargo"
            && self
                .args
                .first()
                .is_some_and(|sub| COMPILING.contains(&sub.as_str()))
            && !self.args.iter().any(|a| a == "-q" || a == "--quiet")
    }

    /// True when the command starts programs of this repository (a built program, a script, the
    /// tests) and does not only compile: those get the temporary folder of the checkout
    /// ([`crate::own_temp`]).
    pub fn starts_our_programs(&self) -> bool {
        self.program != "cargo" || crate::retry::is_test_run(self)
    }
}

/// Counts what cargo compiles while commands run.
#[derive(Debug, Clone, Default)]
pub struct Probe(Arc<Mutex<Units>>);

impl Probe {
    /// A probe that has seen nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// What was seen so far.
    pub fn units(&self) -> Units {
        self.0.lock().map(|u| u.clone()).unwrap_or_default()
    }

    fn count(&self, line: &str) {
        if let Ok(mut units) = self.0.lock() {
            count_line(line, &mut units);
        }
    }

    fn mark_observed(&self) {
        if let Ok(mut units) = self.0.lock() {
            units.observed = true;
        }
    }
}

/// Copies a child's standard error to ours line by line and counts the compile lines.
fn tee_stderr(
    stream: impl Read + Send + 'static,
    probe: Probe,
    log: PathBuf,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(stream);
        let mut raw = Vec::new();
        let mut err = std::io::stderr();
        let verbatim = std::env::var_os("ATLAS_CI_RAW").is_some();
        let mut condenser = Condenser::default();
        let mut file = open_log(&log);
        while matches!(reader.read_until(b'\n', &mut raw), Ok(n) if n > 0) {
            let text = String::from_utf8_lossy(&raw).into_owned();
            if let Some(file) = file.as_mut() {
                let _ = file.write_all(&raw);
            }
            if verbatim {
                let _ = err.write_all(&raw);
            } else if let Some(line) = condenser.feed(text.trim_end_matches(['\r', '\n'])) {
                let _ = writeln!(err, "{line}");
            }
            probe.count(&text);
            raw.clear();
        }
    })
}

/// The full text of cargo's standard error, kept for the reader who needs more than the
/// condensed form. The file is cut at the first use in a process and appended to afterwards.
fn open_log(path: &PathBuf) -> Option<std::fs::File> {
    static FIRST: std::sync::Once = std::sync::Once::new();
    open_log_once(path, &FIRST)
}

/// Opens `path` for appending, cutting it the first time `first` is seen in this process.
fn open_log_once(path: &PathBuf, first: &std::sync::Once) -> Option<std::fs::File> {
    let mut fresh = false;
    first.call_once(|| fresh = true);
    let _ = path.parent().map(std::fs::create_dir_all);
    std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(!fresh)
        .truncate(fresh)
        .open(path)
        .ok()
}

/// Runs the commands of one step.
#[derive(Debug, Clone)]
pub struct Runner<'a> {
    repo: &'a Repo,
    probe: Probe,
    temp: Vec<(&'static str, OsString)>,
    watch: Option<[String; 2]>,
}

impl<'a> Runner<'a> {
    /// A runner for the repository with a fresh probe.
    pub fn new(repo: &'a Repo) -> Self {
        Self {
            repo,
            probe: Probe::new(),
            temp: Vec::new(),
            watch: None,
        }
    }

    /// Starts every test binary through the watcher of `tool` (this program), which keeps what is
    /// known of a crash in `target/ci/crashes/` ([`crate::watch`]).
    #[must_use]
    pub fn with_watch(mut self, tool: &Path) -> Self {
        let crashes = self.repo.root().join("target").join("ci").join("crashes");
        self.watch = crate::watch::cargo_args(tool, &crashes);
        self
    }

    /// The arguments `cmd` starts with: a test run gets the watcher's after `test`.
    pub fn arguments(&self, cmd: &Cmd) -> Vec<String> {
        let mut args = cmd.args.clone();
        if let Some(watch) = &self.watch {
            if crate::retry::is_test_run(cmd) {
                args.splice(1..1, watch.iter().cloned());
            }
        }
        args
    }

    /// Gives the programs the commands start the temporary folder of this checkout, so a run in
    /// another checkout never shares it ([`crate::own_temp`]).
    ///
    /// # Errors
    /// Why the folder cannot be made.
    pub fn with_own_temp(mut self) -> Result<Self, String> {
        self.temp = crate::own_temp::env(
            &std::env::temp_dir(),
            self.repo.root(),
            std::env::var_os("ATLAS_LOCK_FILE"),
        )?;
        Ok(self)
    }

    /// The process of `cmd`: the lock and priority rules, the compile cache, the temporary
    /// folder, then the command's own environment.
    fn process(&self, cmd: &Cmd) -> Process {
        let mut process = crate::locked::prepare(
            &cmd.program,
            &self.arguments(cmd),
            crate::locked::low_priority_requested(),
        );
        process.envs(compile_cache(self.repo.root()));
        if cmd.starts_our_programs() {
            process.envs(self.temp.iter().map(|(k, v)| (*k, v)));
        }
        process
            .envs(cmd.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .current_dir(self.repo.root());
        process
    }

    /// What cargo compiled during the commands run so far.
    pub fn units(&self) -> Units {
        self.probe.units()
    }

    /// The repository.
    pub fn repo(&self) -> &Repo {
        self.repo
    }

    /// Where the full standard error of cargo is kept.
    fn log_path(&self) -> PathBuf {
        self.repo.root().join("target").join("ci").join("cargo.log")
    }

    /// Runs one command with the console attached.
    ///
    /// # Errors
    /// `failed: <label>` when it exits with a failure, or why it could not start.
    pub fn run(&self, cmd: &Cmd) -> Result<(), String> {
        let watch = cmd.prints_progress();
        let mut process = self.process(cmd);
        if watch {
            if std::io::stderr().is_terminal() {
                process.env("CARGO_TERM_COLOR", "always");
            }
            process.stderr(Stdio::piped());
        }
        let mut child = process
            .spawn()
            .map_err(|error| format!("cannot start {}: {error}", cmd.program))?;
        let tee = child
            .stderr
            .take()
            .map(|stream| tee_stderr(stream, self.probe.clone(), self.log_path()));
        let status = child
            .wait()
            .map_err(|error| format!("cannot wait for {}: {error}", cmd.program))?;
        if let Some(handle) = tee {
            let _ = handle.join();
        }
        if watch {
            self.probe.mark_observed();
        }
        if status.success() {
            Ok(())
        } else {
            Err(format!("failed: {}", cmd.label))
        }
    }

    /// Runs a test command with the console attached and also keeps what it printed on standard
    /// output (libtest's results and the names of failed tests, [`crate::retry`]); the text is
    /// copied to `target/ci/tests.log` too.
    pub fn run_keep_stdout(&self, cmd: &Cmd) -> (Result<(), String>, String) {
        static FIRST: std::sync::Once = std::sync::Once::new();
        let mut process = self.process(cmd);
        process.stdout(Stdio::piped());
        let watch = cmd.prints_progress();
        if watch {
            if std::io::stderr().is_terminal() {
                process.env("CARGO_TERM_COLOR", "always");
            }
            process.stderr(Stdio::piped());
        }
        let mut child = match process.spawn() {
            Ok(child) => child,
            Err(error) => {
                return (
                    Err(format!("cannot start {}: {error}", cmd.program)),
                    String::new(),
                )
            }
        };
        let tee = child
            .stderr
            .take()
            .map(|stream| tee_stderr(stream, self.probe.clone(), self.log_path()));
        let mut kept = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            let mut file = open_log_once(&self.log_path().with_file_name("tests.log"), &FIRST);
            let mut reader = std::io::BufReader::new(stdout);
            let mut line = Vec::new();
            let mut console = std::io::stdout();
            while matches!(reader.read_until(b'\n', &mut line), Ok(n) if n > 0) {
                let _ = console.write_all(&line);
                if let Some(file) = file.as_mut() {
                    let _ = file.write_all(&line);
                }
                kept.extend_from_slice(&line);
                line.clear();
            }
        }
        let status = child.wait();
        if let Some(handle) = tee {
            let _ = handle.join();
        }
        if watch {
            self.probe.mark_observed();
        }
        let text = String::from_utf8_lossy(&kept).into_owned();
        match status {
            Ok(status) if status.success() => (Ok(()), text),
            Ok(_) => (Err(format!("failed: {}", cmd.label)), text),
            Err(error) => (
                Err(format!("cannot wait for {}: {error}", cmd.program)),
                text,
            ),
        }
    }

    /// Runs a command and returns what it printed on standard output (standard error is copied
    /// through and counted).
    ///
    /// # Errors
    /// The reason it failed.
    pub fn capture(&self, cmd: &Cmd) -> Result<String, String> {
        let watch = cmd.prints_progress();
        let mut process = self.process(cmd);
        process.stdout(Stdio::piped()).stderr(if watch {
            Stdio::piped()
        } else {
            Stdio::inherit()
        });
        let mut child = process
            .spawn()
            .map_err(|error| format!("cannot start {}: {error}", cmd.program))?;
        let tee = child
            .stderr
            .take()
            .map(|stream| tee_stderr(stream, self.probe.clone(), self.log_path()));
        let mut text = String::new();
        if let Some(mut stdout) = child.stdout.take() {
            let mut bytes = Vec::new();
            let _ = stdout.read_to_end(&mut bytes);
            text = String::from_utf8_lossy(&bytes).into_owned();
        }
        let status = child
            .wait()
            .map_err(|error| format!("cannot wait for {}: {error}", cmd.program))?;
        if let Some(handle) = tee {
            let _ = handle.join();
        }
        if status.success() {
            Ok(text)
        } else {
            Err(format!("failed: {}", cmd.label))
        }
    }
}

/// The file name of a built program on this system.
pub fn exe_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// The path of a built program: `<target>/<profile folder>/<name>`.
pub fn built_program(target_dir: &std::path::Path, profile_dir: &str, name: &str) -> PathBuf {
    target_dir.join(profile_dir).join(exe_name(name))
}

/// Where the project-local compile cache program lives, relative to the repository root.
const CACHE_PROGRAM: &str = ".tools/sccache/sccache.exe";

/// The largest size of the shared compile cache (owner decision 20, 2026-12-01: the default of
/// 10 GB evicted the workspace's dependencies between packages); the slot overlay of
/// `scripts/worktrees.py` sets the same value.
const CACHE_SIZE: &str = "25G"; // fixed: owner decision 20

/// The environment that makes cargo use the project-local `sccache` (official release kept in
/// `.tools/sccache/`, cache in `.tools/sccache-cache/`, both inside the repository and ignored by
/// git). An agent worktree uses the main checkout's program and cache, never a private one (a
/// private cache is cold). Empty when the program is not there or the caller already chose a
/// wrapper, so a missing tool never breaks a build.
pub fn compile_cache(root: &Path) -> Vec<(&'static str, OsString)> {
    compile_cache_with(root, std::env::var_os("RUSTC_WRAPPER").is_some())
}

/// [`compile_cache`] with the "caller already chose a wrapper" fact given.
pub fn compile_cache_with(root: &Path, wrapper_chosen: bool) -> Vec<(&'static str, OsString)> {
    let home = crate::repo::main_checkout(root).unwrap_or_else(|| root.to_path_buf());
    let program = home.join(CACHE_PROGRAM);
    if !program.is_file() || wrapper_chosen {
        return Vec::new();
    }
    vec![
        ("RUSTC_WRAPPER", program.into_os_string()),
        (
            "SCCACHE_DIR",
            home.join(".tools").join("sccache-cache").into_os_string(),
        ),
        ("SCCACHE_CACHE_SIZE", OsString::from(CACHE_SIZE)),
    ]
}

/// The repository a mutation copy at `<root>/target/mutants/tree` was made from, or the tree
/// itself (a run in place).
fn origin_of_copy(tree: &Path) -> &Path {
    let mutants = tree.parent().filter(|_| tree.ends_with("tree"));
    let target = mutants
        .filter(|m| m.ends_with("mutants"))
        .and_then(Path::parent);
    target
        .filter(|t| t.ends_with("target"))
        .and_then(Path::parent)
        .unwrap_or(tree)
}

/// The compile cache of the processes `cargo mutants` starts in the tree `tree` (L-ci-17): the
/// cache of the repository the copy was made from.
pub fn mutation_cache(tree: &Path) -> Vec<(&'static str, OsString)> {
    mutation_cache_with(tree, std::env::var_os("RUSTC_WRAPPER").is_some())
}

/// [`mutation_cache`] with the "caller already chose a wrapper" fact given.
pub fn mutation_cache_with(tree: &Path, wrapper_chosen: bool) -> Vec<(&'static str, OsString)> {
    compile_cache_with(origin_of_copy(tree), wrapper_chosen)
}
