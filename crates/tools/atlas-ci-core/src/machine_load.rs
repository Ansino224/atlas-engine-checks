//! `atlas-ci machine-load`: how busy the whole machine is (formerly `scripts/machine_load.py`).
//! A benchmark or a timing taken on a busy machine proves little, so the gates look at this number
//! before and after a measurement.
//!
//! The busy fraction is `1 - idle / (kernel + user)` between two readings of the system-wide CPU
//! times (Windows `GetSystemTimes`, Linux `/proc/stat`). The script read `GetSystemTimes` through
//! `ctypes`; this crate forbids `unsafe` and takes no dependency, so:
//!
//! - **Linux** reads `/proc/stat` directly: as strong as before.
//! - **Windows** starts one helper PowerShell process that compiles a three-line P/Invoke of
//!   `GetSystemTimes` once (the compile happens before the first reading, outside the measured
//!   window) and answers one line per request. The readings are the same counters, the window is
//!   the time between two requests. What is weaker: it needs PowerShell and about one second to
//!   start, the process itself costs a little CPU while it starts (before the window), and when
//!   PowerShell is missing the answer is "unknown". `typeperf` and `wmic` were rejected: counter
//!   names are localised and `wmic` is gone from current Windows.
//! - **Other systems** report "unknown" (the gates ignore an unknown load and say so).
//!
//! Usage: `atlas-ci machine-load [--seconds N]` prints the busy fraction over N seconds
//! (default 1).

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::time::Duration;

use crate::repo::Repo;
use crate::report::Report;

/// CPU times in the units of the source: `(idle, kernel_including_idle, user)`. On Linux the
/// fields are mapped to the same meaning (see [`parse_proc_stat`]).
pub type Ticks = (u64, u64, u64);

/// The busy fraction between two readings (`None` when unknown or no time passed).
pub fn busy_between(a: Option<Ticks>, b: Option<Ticks>) -> Option<f64> {
    let (a, b) = (a?, b?);
    let idle = b.0.checked_sub(a.0)? as f64; // a counter that went back is no measurement
    let total = (b.1.checked_sub(a.1)? as f64) + (b.2.checked_sub(a.2)? as f64);
    if total <= 0.0 {
        return None;
    }
    Some((1.0 - idle / total).clamp(0.0, 1.0))
}

/// `"26%"` or `"unknown"`.
pub fn fmt(fraction: Option<f64>) -> String {
    fraction.map_or_else(|| "unknown".to_string(), |f| format!("{:.0}%", f * 100.0))
    // fixed: percent
}

/// The first line of `/proc/stat` as ticks. Linux counts `user nice system idle iowait irq softirq
/// steal`; the mapping to the Windows meaning is idle = idle + iowait, kernel = system + irq +
/// softirq + idle + iowait (so it includes idle), user = user + nice + steal.
pub fn parse_proc_stat(text: &str) -> Option<Ticks> {
    let line = text.lines().next()?;
    let mut fields = line.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    let numbers: Vec<u64> = fields.map_while(|f| f.parse().ok()).collect();
    let at = |i: usize| numbers.get(i).copied().unwrap_or(0);
    if numbers.len() < 4 {
        return None; // fixed: user nice system idle are the minimum
    }
    let idle = at(3) + at(4);
    Some((idle, at(2) + at(5) + at(6) + idle, at(0) + at(1) + at(7)))
}

/// `"idle kernel user"` as the helper prints it (`None` for `none` or damaged text).
pub fn parse_ticks_line(line: &str) -> Option<Ticks> {
    let mut fields = line.split_whitespace().map(str::parse::<u64>);
    let ticks = (
        fields.next()?.ok()?,
        fields.next()?.ok()?,
        fields.next()?.ok()?,
    );
    fields.next().is_none().then_some(ticks)
}

/// The PowerShell helper: prints a reading at start and one per input line.
const HELPER: &str = r#"
$sig = '[DllImport("kernel32.dll")] public static extern bool GetSystemTimes(out long idle, out long kernel, out long user);'
$t = Add-Type -MemberDefinition $sig -Name SysTimes -Namespace AtlasLoad -PassThru
function Read-Times { $i = 0L; $k = 0L; $u = 0L; if ($t::GetSystemTimes([ref]$i, [ref]$k, [ref]$u)) { "$i $k $u" } else { "none" } }
Read-Times
while ($null -ne [Console]::In.ReadLine()) { Read-Times }
"#; // fixed: the whole helper program, see the module documentation

enum Source {
    /// Reads `/proc/stat` itself.
    Proc,
    /// A running PowerShell helper.
    Helper(Child, ChildStdin, BufReader<ChildStdout>),
    /// Nothing available.
    None,
}

/// A source of CPU readings that stays open between two readings.
pub struct Sampler {
    source: Source,
    first: Option<Ticks>,
}

impl Sampler {
    /// Opens the source and takes the first reading (on Windows this waits for the helper to
    /// start, about a second, before the reading).
    pub fn start() -> Self {
        if cfg!(windows) {
            if let Some((child, stdin, mut out)) = spawn_helper() {
                let mut line = String::new();
                let first = out
                    .read_line(&mut line)
                    .ok()
                    .and_then(|_| parse_ticks_line(&line));
                return Self {
                    source: Source::Helper(child, stdin, out),
                    first,
                };
            }
            return Self {
                source: Source::None,
                first: None,
            };
        }
        let first = std::fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|t| parse_proc_stat(&t));
        Self {
            source: if first.is_some() {
                Source::Proc
            } else {
                Source::None
            },
            first,
        }
    }

    fn read(&mut self) -> Option<Ticks> {
        match &mut self.source {
            Source::Proc => std::fs::read_to_string("/proc/stat")
                .ok()
                .and_then(|t| parse_proc_stat(&t)),
            Source::Helper(_, stdin, out) => {
                stdin.write_all(b"\n").ok()?;
                stdin.flush().ok()?;
                let mut line = String::new();
                out.read_line(&mut line).ok()?;
                parse_ticks_line(&line)
            }
            Source::None => None,
        }
    }

    /// A reading now, for a caller that keeps its own windows (the `step_load` module of `run`).
    pub fn reading(&mut self) -> Option<Ticks> {
        self.read()
    }

    /// The mean busy fraction between the start and now.
    pub fn stop(mut self) -> Option<f64> {
        let now = self.read();
        busy_between(self.first, now)
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        if let Source::Helper(child, _, _) = &mut self.source {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn spawn_helper() -> Option<(Child, ChildStdin, BufReader<ChildStdout>)> {
    let mut child = crate::quiet::command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", HELPER])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    Some((child, stdin, BufReader::new(stdout)))
}

/// The busy fraction of the machine over `seconds` (blocks that long, plus the start-up of the
/// helper on Windows).
pub fn sample(seconds: f64) -> Option<f64> {
    let sampler = Sampler::start();
    std::thread::sleep(Duration::from_secs_f64(seconds));
    sampler.stop()
}

/// `atlas-ci machine-load [--seconds N]`.
///
/// # Errors
/// A message for a bad argument.
pub fn run(_repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let mut seconds = 1.0;
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        if arg == "--seconds" {
            let value = iter.next().ok_or("--seconds needs a number")?;
            seconds = value
                .parse::<f64>()
                .ok()
                .filter(|s| s.is_finite() && *s > 0.0 && *s <= 3600.0) // fixed: an hour is more than anyone waits
                .ok_or_else(|| format!("--seconds needs a positive number, not '{value}'"))?;
        } else {
            return Err(format!("unknown argument '{arg}'"));
        }
    }
    let mut report = Report::new();
    report.note(format!("machine busy: {}", fmt(sample(seconds))));
    Ok(report)
}

fn command_text(program: &str, args: &[&str]) -> Option<String> {
    let output = crate::quiet::command(program).args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// The Windows release the way Python names it: 11 from build 22000, else 10.
pub fn windows_release(ver_output: &str) -> String {
    let build: u32 = ver_output
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find_map(|word| {
            let mut parts = word.split('.');
            (parts.next()? == "10" && parts.next()? == "0").then_some(())?;
            parts.next()?.parse().ok()
        })
        .unwrap_or(0);
    if build >= 22000 { "11" } else { "10" }.to_string() // fixed: the first Windows 11 build
}

/// The description stored in the baselines: `<processor> / <n> threads / <system> <release>`, the
/// same text the Python scripts wrote (`platform.processor()`, `os.cpu_count()`,
/// `platform.system()`, `platform.release()`), so an existing baseline matches on the same machine.
pub fn machine() -> String {
    let threads = std::thread::available_parallelism().map_or(0, std::num::NonZero::get);
    let (processor, system, release) = if cfg!(windows) {
        (
            std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default(),
            "Windows".to_string(),
            windows_release(&command_text("cmd", &["/C", "ver"]).unwrap_or_default()),
        )
    } else {
        (
            command_text("uname", &["-p"])
                .filter(|p| p != "unknown")
                .unwrap_or_default(),
            command_text("uname", &["-s"]).unwrap_or_default(),
            command_text("uname", &["-r"]).unwrap_or_default(),
        )
    };
    format!("{processor} / {threads} threads / {system} {release}")
}
