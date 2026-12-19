//! The watcher around each test binary (L-test-12). `cargo test` starts every test binary of a run
//! through `atlas-ci watch-test` (cargo's `runner`), so a binary that crashes leaves in
//! `target/ci/crashes/<time>-<process>-<binary>/` what was lost three times:
//!
//! - `crash.txt`: the binary, its arguments, the exit code and the tests that had not finished;
//! - `crash.dmp` and `debugger.log`: the memory and the stacks of every thread, when the binary
//!   loads the native graphics libraries and a console debugger is installed;
//! - the binary and its symbols, which the next build would replace.
//!
//! Why a debugger: Windows ends a process whose heap it found damaged without telling anyone (no
//! event, no dump, no exception handler; measured 2026-12-12), and a process started from Git Bash
//! inherits an error mode that silences every other crash too. A debugger attached to the one
//! process needs no setting of the machine. Without a debugger the binary gets the default error
//! mode, so Windows records the crashes it does record.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use crate::console::say;

/// The word of the command line that starts the watcher.
pub const COMMAND: &str = "watch-test";

/// How many crashes are kept: a dump holds the whole memory of a test binary.
pub const KEPT: usize = 3; // fixed: the newest crash and two to compare, up to about 1 GB each

/// How long the dump of a crashed binary may take to be written.
const DUMP_WAIT: Duration = Duration::from_mins(5); // fixed: a hang guard, a dump takes seconds

/// The first words of the line the watcher prints after a binary that failed: the binary's file
/// stem follows ([`crate::retry::failed_by_binary`] reads it).
pub const FAILED_BINARY: &str = "atlas-ci watch-test: failed binary ";

/// The first words of the line that reports a crash.
const CRASHED: &str = "crashed: ";

/// `0xC0000000`: the exit codes of a process ended by an error have these two bits.
const ERROR_BITS: u32 = 0xC000_0000; // fixed: the severity of a Windows status

/// A test binary that names this library opens the native graphics libraries.
const GRAPHICS: &[u8] = b"d3d12.dll"; // fixed: what the graphics library loads by name

/// The extra arguments that make cargo start each test binary through the watcher of `tool`;
/// `None` when a path has a quote, which a TOML literal string cannot hold.
#[must_use]
pub fn cargo_args(tool: &Path, crashes: &Path) -> Option<[String; 2]> {
    let (tool, crashes) = (tool.to_string_lossy(), crashes.to_string_lossy());
    (!tool.contains('\'') && !crashes.contains('\'')).then(|| {
        [
            "--config".to_string(),
            format!("target.'cfg(all())'.runner=['{tool}', '{COMMAND}', '{crashes}']"),
        ]
    })
}

/// The name of the crash behind an exit code, or `None` when the program ended by itself (a
/// failed test, its own code) or the person stopped it.
#[must_use]
pub fn crash_name(code: i32) -> Option<&'static str> {
    let code = u32::from_ne_bytes(code.to_ne_bytes());
    match code {
        0xC000_0374 => Some("heap corruption"),
        0xC000_0005 => Some("access violation"),
        0xC000_00FD => Some("stack overflow"),
        0xC000_0409 => Some("abort"),
        0x8000_0003 => Some("breakpoint"),
        0xC000_013A => None, // Ctrl-C
        _ if code & 0xF000_0000 == ERROR_BITS => Some("abnormal end"),
        _ => None,
    }
}

/// The tests that have a verdict in what libtest printed.
#[must_use]
pub fn finished(stdout: &str) -> BTreeSet<String> {
    stdout
        .lines()
        .filter_map(|line| line.strip_prefix("test ")?.split_once(" ... "))
        .filter(|(_, verdict)| {
            ["ok", "FAILED", "ignored"]
                .iter()
                .any(|word| verdict.starts_with(word))
        })
        .map(|(name, _)| name.trim_end_matches(" - should panic").to_string())
        .collect()
}

/// The tests of `listed` (`--list --format terse`) without a verdict in `stdout`.
#[must_use]
pub fn unfinished(listed: &str, stdout: &str) -> Vec<String> {
    let done = finished(stdout);
    listed
        .lines()
        .filter_map(|line| line.trim_end().strip_suffix(": test"))
        .filter(|name| !done.contains(*name))
        .map(str::to_string)
        .collect()
}

/// The crash a watched test run reported on its standard output.
#[must_use]
pub fn crash_note(stdout: &str) -> Option<&str> {
    stdout.lines().find(|line| line.starts_with(CRASHED))
}

/// Removes all but the newest [`KEPT`] crashes (their names start with the time).
pub fn keep_newest(crashes: &Path) {
    let mut dirs: Vec<PathBuf> = fs::read_dir(crashes)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| !is_scratch(path))
        .collect();
    dirs.sort();
    for old in dirs.iter().rev().skip(KEPT) {
        let _ = fs::remove_dir_all(old);
    }
}

/// True for the folder of a binary that still runs.
fn is_scratch(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

/// The console debugger of this machine: on the `PATH` (the `WinDbg` of the Store puts `cdbX64`
/// there) or of the Windows SDK. `ATLAS_CI_DEBUGGER=off` uses none.
#[must_use]
pub fn find_debugger() -> Option<PathBuf> {
    if !cfg!(windows) || std::env::var("ATLAS_CI_DEBUGGER").is_ok_and(|v| v == "off") {
        return None;
    }
    let on_path = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .flat_map(|dir| [dir.join("cdbX64.exe"), dir.join("cdb.exe")]);
    let of_sdk = std::env::var_os("ProgramFiles(x86)")
        .map(|dir| Path::new(&dir).join("Windows Kits/10/Debuggers/x64/cdb.exe"));
    // The Store's program is a link Windows follows only when it starts it: no `is_file`.
    on_path
        .chain(of_sdk)
        .find(|program| program.symlink_metadata().is_ok())
}

/// True when the binary opens the native graphics libraries.
fn uses_graphics(binary: &Path) -> bool {
    fs::read(binary).is_ok_and(|bytes| bytes.windows(GRAPHICS.len()).any(|w| w == GRAPHICS))
}

/// A debugger attached to a running binary.
struct Attached {
    process: Child,
}

/// What the debugger does: passes every event by, and at an exception nobody handled writes the
/// stacks and the memory, then lets the process die of it.
fn script(dump: &Path) -> String {
    format!(
        "sxi ld\nsxi ud\nsxi out\nsxi eh\nsxd av\nsxd sov\nsxn ch\nsxe -h ch\ng\n\
         .lastevent\nkn 60\n~*kn 40\nlm\n.dump /ma /o {}\ngn\ngn\n",
        dump.display()
    )
}

impl Attached {
    /// Attaches `debugger` to the process `pid`; its files go to `folder`. `None` when it cannot
    /// start: the tests run on without it.
    fn start(debugger: &Path, pid: u32, binary: &Path, folder: &Path) -> Option<Self> {
        fs::create_dir_all(folder).ok()?;
        let commands = folder.join("debugger.txt");
        fs::write(&commands, script(&folder.join("crash.dmp"))).ok()?;
        let log = fs::File::create(folder.join("debugger.log")).ok()?;
        let process = crate::quiet::command(debugger)
            .args(["-G", "-p", &pid.to_string(), "-cf"])
            .arg(&commands)
            // The symbols beside the binary only: nothing is fetched.
            .env("_NT_SYMBOL_PATH", binary.parent().unwrap_or(Path::new(".")))
            .stdin(Stdio::null())
            .stderr(log.try_clone().ok()?)
            .stdout(log)
            .spawn()
            .ok()?;
        Some(Self { process })
    }

    /// Waits for the dump of a crash, or ends the debugger of a binary that ended by itself.
    fn finish(mut self, crashed: bool) {
        let start = Instant::now();
        while crashed && start.elapsed() < DUMP_WAIT {
            if matches!(self.process.try_wait(), Ok(Some(_)) | Err(_)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50)); // fixed: how often a dump is looked for
        }
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Where the crashes of a run go and the debugger that looks at them.
#[derive(Debug, Clone)]
pub struct Watch {
    /// The folder of the crashes.
    pub crashes: PathBuf,
    /// The console debugger to attach, if any.
    pub debugger: Option<PathBuf>,
}

impl Watch {
    /// Runs the test binary with its own standard input and error, copies its standard output to
    /// `out` and keeps what is known of a crash. Returns the exit code of the binary.
    ///
    /// # Errors
    /// Why the binary cannot start or be waited for.
    pub fn run(&self, binary: &Path, args: &[String], out: &mut dyn Write) -> Result<i32, String> {
        // The binary keeps the error mode it inherits: the default mode of Windows shows a system
        // error box, which waits for a click, when a test starts a program that cannot start, and
        // the test then never ends (2026-12-18, the atlas-cli tests of a broken executable).
        let mut child = crate::quiet::command(binary)
            .args(args)
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", binary.display()))?;
        let scratch = self.crashes.join(format!(".{}", child.id()));
        let attached = self
            .debugger
            .as_ref()
            .and_then(|program| Attached::start(program, child.id(), binary, &scratch));
        let mut seen = Vec::new();
        if let Some(mut stdout) = child.stdout.take() {
            let mut chunk = [0_u8; 8192]; // fixed: a read of a pipe
            while let Ok(n @ 1..) = stdout.read(&mut chunk) {
                let _ = out.write_all(&chunk[..n]);
                let _ = out.flush();
                seen.extend_from_slice(&chunk[..n]);
            }
        }
        let status = child
            .wait()
            .map_err(|e| format!("cannot wait for {}: {e}", binary.display()))?;
        let code = status.code().unwrap_or(1); // fixed: a signal is a failure
        let crash = match status.code() {
            Some(code) => crash_name(code),
            None => Some("a signal"),
        };
        if let Some(attached) = attached {
            attached.finish(crash.is_some());
        }
        if code != 0 {
            // Names the binary of the failures above, so the run knows their package (WF-1).
            let stem = binary.file_stem().unwrap_or_default().to_string_lossy();
            say(out, &format!("{FAILED_BINARY}{stem}"));
        }
        if let Some(name) = crash {
            let seen = String::from_utf8_lossy(&seen);
            say(out, "");
            say(out, &self.keep(binary, args, (code, name), &seen, &scratch));
        } else {
            let _ = fs::remove_dir_all(&scratch);
        }
        Ok(code)
    }

    /// Writes what is known of a crash and returns the line that reports it.
    fn keep(
        &self,
        binary: &Path,
        args: &[String],
        (code, name): (i32, &str),
        seen: &str,
        scratch: &Path,
    ) -> String {
        let file = binary.file_name().unwrap_or_default().to_string_lossy();
        let pid = scratch.file_name().unwrap_or_default().to_string_lossy();
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let folder = self
            .crashes
            .join(format!("{seconds:012}-{}-{file}", pid.trim_matches('.')));
        let listed = crate::quiet::command(binary)
            .args(args)
            .args(["--list", "--format", "terse"])
            .stdin(Stdio::null())
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let left = unfinished(&listed, seen);
        let mut text = format!(
            "binary: {}\narguments: {}\nsoftware adapter asked for: {}\nexit code: {code:#X} {name}\nfinished tests: {}\nnot finished:\n",
            binary.display(),
            args.join(" "),
            std::env::var("ATLAS_TEST_GPU").unwrap_or_default(),
            finished(seen).len()
        );
        for test in &left {
            let _ = writeln!(text, "  {test}");
        }
        let _ = fs::create_dir_all(&self.crashes);
        if fs::rename(scratch, &folder).is_err() {
            let _ = fs::create_dir_all(&folder);
        }
        let _ = fs::write(folder.join("crash.txt"), text);
        for kept in [binary.to_path_buf(), binary.with_extension("pdb")] {
            if let Some(name) = kept.file_name() {
                let _ = fs::copy(&kept, folder.join(name));
            }
        }
        keep_newest(&self.crashes);
        format!(
            "{CRASHED}{file} {code:#X} {name}, {} tests not finished, kept in {}",
            left.len(),
            folder.display()
        )
    }
}

/// `atlas-ci watch-test <crashes> <binary> <arguments...>`, started by cargo: the exit code is the
/// one of the binary, so cargo reports the crash as it always did.
pub fn run(args: &[String]) -> i32 {
    let mut out = std::io::stdout();
    let [crashes, binary, rest @ ..] = args else {
        say(
            &mut std::io::stderr(),
            "usage: atlas-ci watch-test <crashes> <binary> [arguments]",
        );
        return 2; // fixed: exit code 2 means the command could not run
    };
    let binary = Path::new(binary);
    let watch = Watch {
        crashes: PathBuf::from(crashes),
        debugger: find_debugger().filter(|_| uses_graphics(binary)),
    };
    watch.run(binary, rest, &mut out).unwrap_or_else(|message| {
        say(
            &mut std::io::stderr(),
            &format!("atlas-ci {COMMAND}: {message}"),
        );
        2 // fixed: exit code 2 means the command could not run
    })
}
