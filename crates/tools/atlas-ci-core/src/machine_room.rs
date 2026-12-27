//! How many builds the machine has room for: the build lock ([`crate::lock`]) grants its permits
//! from the machine instead of only from the owner's count ([L-ci-26, L-ci-27]).
//!
//! - **Threads:** a build runs `CARGO_BUILD_JOBS` jobs (6, the cap of `.cargo/config.toml`, when
//!   the variable is not set; `scripts/res.py` sets it to half the threads by default), so the
//!   machine has room for `threads / jobs` builds, at least one. The owner's count
//!   (`atlas-ci lock --permits N`, `ATLAS_LOCK_PERMITS`) stays the maximum: the lock grants the
//!   smaller of the two.
//! - **Memory:** a build that would start beside another one waits while the free memory is less
//!   than the estimated peak of one build plus a reserve for the owner's programs, and its waiting
//!   line says so. The first build always starts (waiting would not free memory that other
//!   programs hold). An unknown free memory never blocks.
//!
//! Free memory comes from `/proc/meminfo` (`MemAvailable`) on Linux and from one PowerShell call
//! (`Win32_OperatingSystem.FreePhysicalMemory`, about a second) on Windows; this crate takes no
//! dependency and no `unsafe`. Other systems report it unknown.
//!
//! [L-ci-26, L-ci-27]: ../../../../docs/limitations/atlas-ci.md

use std::time::Duration;

use crate::lock_queue::Throttle;

/// Build jobs of one build when `CARGO_BUILD_JOBS` is not set.
pub const DEFAULT_JOBS: usize = 6; // fixed: the `jobs` cap of .cargo/config.toml
/// Estimated peak memory of one build, in gigabytes (measured, see the module page).
pub const DEFAULT_BUILD_GB: f64 = 3.0; // fixed: measured peak of a T1 build (2.48 GB), rounded up (docs/modules/atlas-ci.md)
/// Memory left free for the owner's programs beside the builds, in gigabytes.
pub const RESERVE_GB: f64 = 2.0; // fixed: room for a browser and an editor to grow
/// Bytes in a gigabyte.
const GIB: f64 = 1_073_741_824.0; // fixed: 2^30
/// The largest build estimate accepted from the environment, in gigabytes.
const MAX_BUILD_GB: f64 = 1024.0; // fixed: more than any machine this runs on

/// What the machine offers the builds.
#[derive(Debug, Clone, Copy)]
pub struct Machine {
    /// Logical threads.
    pub threads: usize,
    /// Build jobs of one build.
    pub jobs: usize,
    /// Estimated peak memory of one build, in bytes.
    pub build_bytes: u64,
    /// Memory kept free for the owner's programs, in bytes.
    pub reserve_bytes: u64,
    /// The free memory in bytes now, `None` when unknown ([`free_memory`]; tests pass a fake).
    pub free_memory: fn() -> Option<u64>,
}

fn bytes_of(gb: f64) -> u64 {
    // fixed: gigabytes to bytes; the value is checked to be finite and small first
    (gb * GIB) as u64
}

/// `"6.0 GB"`.
pub fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / GIB)
}

impl Machine {
    /// The machine of this process: its threads, `CARGO_BUILD_JOBS` (else [`DEFAULT_JOBS`]) and
    /// `ATLAS_LOCK_BUILD_GB` (else [`DEFAULT_BUILD_GB`]), read through `get`.
    ///
    /// # Errors
    /// A message when `ATLAS_LOCK_BUILD_GB` is not a positive number of gigabytes.
    pub fn from_env(get: &dyn Fn(&str) -> Option<String>) -> Result<Self, String> {
        let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        let jobs = get("CARGO_BUILD_JOBS")
            .and_then(|text| text.trim().parse::<usize>().ok())
            .filter(|jobs| *jobs > 0)
            .unwrap_or(DEFAULT_JOBS);
        let build_gb = match get("ATLAS_LOCK_BUILD_GB").filter(|t| !t.trim().is_empty()) {
            None => DEFAULT_BUILD_GB,
            Some(text) => text
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|gb| gb.is_finite() && *gb > 0.0 && *gb <= MAX_BUILD_GB)
                .ok_or_else(|| {
                    format!("ATLAS_LOCK_BUILD_GB must be a number of gigabytes, not '{text}'")
                })?,
        };
        Ok(Self {
            threads,
            jobs,
            build_bytes: bytes_of(build_gb),
            reserve_bytes: bytes_of(RESERVE_GB),
            free_memory,
        })
    }

    /// A machine that never limits the lock (tests of the queue and the permits).
    pub fn unlimited() -> Self {
        Self {
            threads: usize::MAX,
            jobs: 1,
            build_bytes: 0,
            reserve_bytes: 0,
            free_memory: || None,
        }
    }

    /// How many builds the threads have room for: `threads / jobs`, at least one.
    pub fn thread_permits(&self) -> usize {
        (self.threads / self.jobs.max(1)).max(1)
    }

    /// The free memory a build needs before it starts beside another one.
    pub fn needed_bytes(&self) -> u64 {
        self.build_bytes.saturating_add(self.reserve_bytes)
    }

    /// The reason a build may not start beside another one now, or `None` when it may.
    pub fn memory_short(&self) -> Option<String> {
        memory_short((self.free_memory)(), self.needed_bytes())
    }
}

/// Holds back a build that would start beside another one while free memory is short. The free
/// memory is read at most once per interval (a reading starts a tool on Windows); the first build
/// (nothing beside it) is never held back.
#[derive(Debug)]
pub struct MemoryGate {
    check: Throttle,
    short: Option<String>,
}

impl MemoryGate {
    /// A gate that reads the free memory at most once per `every`.
    pub fn new(every: Duration) -> Self {
        Self {
            check: Throttle::new(every),
            short: None,
        }
    }

    /// True when a build that may start at `at` (time since the wait began) must wait for memory;
    /// `beside` says whether another build holds a permit.
    pub fn blocks(&mut self, beside: bool, at: Duration, machine: &Machine) -> bool {
        if !beside {
            self.short = None;
        } else if self.check.due(at) {
            self.short = machine.memory_short();
        }
        self.short.is_some()
    }

    /// Why the last [`MemoryGate::blocks`] held a build back, if it did.
    pub fn reason(&self) -> Option<&str> {
        self.short.as_deref()
    }
}

/// The permits the lock grants: the owner's count, lowered to what the threads have room for.
pub fn granted(owner: usize, machine: &Machine) -> usize {
    owner.min(machine.thread_permits()).max(1)
}

/// The reason to wait when `free` bytes are fewer than `needed`; `None` when they are enough or
/// unknown.
pub fn memory_short(free: Option<u64>, needed: u64) -> Option<String> {
    let free = free?;
    (free < needed).then(|| {
        format!(
            "free memory {}, a build beside another needs {}",
            gb(free),
            gb(needed)
        )
    })
}

/// `MemAvailable` of `/proc/meminfo`, in bytes.
pub fn parse_meminfo(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with("MemAvailable:"))?;
    let mut words = line.split_whitespace().skip(1);
    let kib: u64 = words.next()?.parse().ok()?;
    (words.next() == Some("kB")).then(|| kib.saturating_mul(1024)) // fixed: kibibytes
}

/// The free memory the Windows query prints (kilobytes, one number), in bytes.
pub fn parse_windows_free(text: &str) -> Option<u64> {
    let kib: u64 = text.trim().parse().ok()?;
    Some(kib.saturating_mul(1024)) // fixed: kibibytes
}

/// The free memory of the machine now, in bytes; `None` when unknown.
pub fn free_memory() -> Option<u64> {
    if cfg!(windows) {
        let output = crate::quiet::command("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory",
            ])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        return parse_windows_free(&String::from_utf8_lossy(&output.stdout));
    }
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| parse_meminfo(&text))
}
