//! The machine-wide build lock: one heavy build at a time, so several agents or terminals queue
//! instead of starting hundreds of compiler processes at once. It replaces `scripts/lock.ps1`,
//! which used a Windows named mutex (`Global\AtlasBuildLock`).
//!
//! A named mutex needs `unsafe` or a dependency in Rust, and does not exist on other systems.
//! This lock is a file created exclusively (`create_new`, atomic on every file system that
//! matters): whoever creates it owns the lock, and the file says who: process id, start time (Unix
//! seconds), a token and the command. Releasing removes the file (only when it still names this
//! owner).
//!
//! A crashed owner cannot release, so a waiter treats the lock as **stale** and takes it over when
//! the owner's process is gone, or the lock is older than the stale limit (a reused process id
//! cannot hold a lock forever), or the file is unreadable and older than a few seconds. Taking over
//! renames the stale file to a private name first: of several waiters only one wins the rename.
//!
//! What is weaker than the mutex: the file lives in the temporary folder of the user account (or
//! at `ATLAS_LOCK_FILE`), so two different accounts on one machine do not see each other's lock;
//! the mutex was machine-wide. Set `ATLAS_LOCK_FILE` to a shared path to get that back.
//!
//! Permits ([`crate::lock_permits`]): the lock may let up to four builds run at once. Permit 0 is
//! the lock file, permit k is `<lock file>.p<k>`, the count is in `<lock file>.permits` (1 when
//! missing, `ATLAS_LOCK_PERMITS` overrides it). Each permit file is a lock as described above.
//! The machine lowers that count to what its threads have room for, and a build that would start
//! beside another one waits while free memory is short ([`crate::machine_room`];
//! `ATLAS_LOCK_BUILD_GB` sets the estimated peak of one build).
//!
//! Environment: `ATLAS_LOCK_HELD=1` (set for every child of a lock holder) means "a parent holds
//! it; do not wait"; `ATLAS_LOCK_WAIT_MINUTES` (default 60, fractions allowed) bounds the wait;
//! `ATLAS_LOCK_STALE_MINUTES` (default 1440) is the age after which a lock counts as stale even
//! when its process id is alive; `ATLAS_LOCK_FILE` moves the file (a permit file names its lock);
//! `ATLAS_LOCK_PERMITS` sets the permit count. The waiting message goes to
//! standard error only: the old script printed it on standard output and it leaked into
//! generated files.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::lock_permits::{
    base_of, free_count, lowest_free, permit_count, permit_path, permits, MAX_PERMITS,
};
use crate::lock_queue::{
    seats, seats_ahead, waiting_message, Priority, Seat, Throttle, Waiter, REPEAT,
};
use crate::machine_room::{granted, Machine, MemoryGate};

/// Name of the lock file inside the temporary folder.
pub const FILE_NAME: &str = "atlas-build.lock"; // fixed: the well-known name every worktree agrees on
/// Minutes to wait for the lock before giving up: longer than a T2 at the 90th percentile of the
/// 14 days to 2026-12-18 (2342 s of wall, its own wait included; median 962 s, 162 runs), so a
/// request behind one T2 gets through, and short enough that a holder stuck for an hour is named
/// instead of hidden behind two (120 minutes until WF-1; one T1 waited 7200 s and failed).
const DEFAULT_WAIT_MINUTES: f64 = 60.0; // fixed: see the measurement above
/// Minutes after which a lock is stale even if its process id is alive.
const DEFAULT_STALE_MINUTES: f64 = 1440.0; // fixed: longer than any real build or night run
/// How often a waiter looks at the lock.
const POLL: Duration = Duration::from_millis(250); // fixed: queueing builds last minutes
/// How often a waiter checks that the waiters ahead of it still live.
const LIVENESS: Duration = Duration::from_secs(2); // fixed: a crashed waiter blocks the line this long at most
/// How often a waiter held back by short memory reads the free memory again.
const MEMORY_RECHECK: Duration = Duration::from_secs(10); // fixed: the reading starts a tool on Windows (about a second)
/// An unreadable lock file younger than this is a write in progress, not a stale lock.
const UNREADABLE_GRACE: Duration = Duration::from_secs(10); // fixed: writing the owner takes microseconds
/// Seconds a holder's process may appear to start after its record (clock rounding of the two
/// readings); a later start is another process that reused the pid.
const START_SLACK: u64 = 2; // fixed: whole seconds on both sides

/// Who holds the lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    /// Process id of the holder.
    pub pid: u32,
    /// When the lock was taken, in seconds since the Unix epoch.
    pub started: u64,
    /// Distinguishes two owners with the same pid and second.
    pub token: u128,
    /// The command the holder runs, for the waiting message and `atlas-ci lock`.
    pub command: String,
}

impl Owner {
    /// The text of the lock file.
    pub fn render(&self) -> String {
        format!(
            "pid={}\nstarted={}\ntoken={}\ncommand={}\n",
            self.pid, self.started, self.token, self.command
        )
    }

    /// Reads the text of a lock file; `None` when a field is missing or malformed.
    pub fn parse(text: &str) -> Option<Self> {
        let mut pid = None;
        let mut started = None;
        let mut token = None;
        let mut command = String::new();
        for line in text.lines() {
            let (key, value) = line.split_once('=')?;
            match key {
                "pid" => pid = value.parse().ok(),
                "started" => started = value.parse().ok(),
                "token" => token = value.parse().ok(),
                "command" => command = value.to_string(),
                _ => {}
            }
        }
        Some(Self {
            pid: pid?,
            started: started?,
            token: token?,
            command,
        })
    }
}

/// Why a lock may be taken over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stale {
    /// The owner's process no longer exists.
    ProcessGone(u32),
    /// The lock is older than the stale limit.
    TooOld,
    /// The pid is alive but its process started after the record was written: the owner died
    /// and another program got its pid (seen after a reboot, 2026-11-30).
    PidReused(u32),
}

/// Decides whether a lock is stale at time `now` (Unix seconds). `alive` tells whether a process
/// id exists; `started_at` when the process that has the id now started (Unix seconds, `None`
/// when unknown, which never makes a lock stale).
pub fn staleness(
    owner: &Owner,
    now: u64,
    stale_after: Duration,
    alive: &dyn Fn(u32) -> bool,
    started_at: &dyn Fn(u32) -> Option<u64>,
) -> Option<Stale> {
    if !alive(owner.pid) {
        return Some(Stale::ProcessGone(owner.pid));
    }
    if started_at(owner.pid).is_some_and(|start| start > owner.started.saturating_add(START_SLACK))
    {
        return Some(Stale::PidReused(owner.pid));
    }
    if now.saturating_sub(owner.started) > stale_after.as_secs() {
        return Some(Stale::TooOld);
    }
    None
}

/// How the lock behaves.
#[derive(Debug, Clone)]
pub struct Config {
    /// The lock file.
    pub path: PathBuf,
    /// How long to wait for a busy lock.
    pub wait: Duration,
    /// How often to look again.
    pub poll: Duration,
    /// Age after which a lock is stale whatever its process does.
    pub stale_after: Duration,
    /// `ATLAS_LOCK_PERMITS`: a permit count that overrides the count file next to the lock.
    pub permits: Option<usize>,
    /// When the process with a pid started ([`process_start_time`]; tests pass a fake).
    pub started_at: fn(u32) -> Option<u64>,
    /// What the machine has room for: it lowers the permit count and holds back a build that
    /// would start beside another one while free memory is short ([`crate::machine_room`]).
    pub machine: Machine,
}

fn minutes(value: Option<String>, name: &str, default: f64) -> Result<Duration, String> {
    let Some(text) = value.filter(|v| !v.trim().is_empty()) else {
        return Ok(Duration::from_secs_f64(default * 60.0)); // fixed: minutes to seconds
    };
    match text.trim().parse::<f64>() {
        Ok(m) if m.is_finite() && m >= 0.0 => Ok(Duration::from_secs_f64(m * 60.0)), // fixed: minutes to seconds
        _ => Err(format!("{name} must be a number of minutes, not '{text}'")),
    }
}

impl Config {
    /// Reads the configuration from environment variables through `get` (so tests need no real
    /// environment).
    ///
    /// # Errors
    /// A message when a number of minutes cannot be read.
    pub fn from_env(get: &dyn Fn(&str) -> Option<String>) -> Result<Self, String> {
        let path = get("ATLAS_LOCK_FILE")
            .filter(|p| !p.is_empty())
            .map_or_else(|| std::env::temp_dir().join(FILE_NAME), PathBuf::from);
        Ok(Self {
            path,
            wait: minutes(
                get("ATLAS_LOCK_WAIT_MINUTES"),
                "ATLAS_LOCK_WAIT_MINUTES",
                DEFAULT_WAIT_MINUTES,
            )?,
            poll: POLL,
            stale_after: minutes(
                get("ATLAS_LOCK_STALE_MINUTES"),
                "ATLAS_LOCK_STALE_MINUTES",
                DEFAULT_STALE_MINUTES,
            )?,
            permits: get("ATLAS_LOCK_PERMITS")
                .and_then(|text| crate::lock_permits::parse_count(&text)),
            started_at: process_start_time,
            machine: Machine::from_env(get)?,
        })
    }

    /// The configuration of the real environment.
    ///
    /// # Errors
    /// A message when a number of minutes cannot be read.
    pub fn from_process_env() -> Result<Self, String> {
        Self::from_env(&|name| std::env::var(name).ok())
    }
}

/// True when the environment says a parent process holds the lock (`ATLAS_LOCK_HELD=1`).
pub fn held_by_parent() -> bool {
    std::env::var("ATLAS_LOCK_HELD").is_ok_and(|v| v == "1")
}

/// Seconds since the Unix epoch.
pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Nanoseconds since the Unix epoch (lock tokens and waiter tickets).
pub fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

/// True when a process with this id exists. Without unsafe code and without a dependency the
/// answer comes from the operating system's own tools: `tasklist` on Windows, `/proc` or
/// `kill -0` elsewhere. When the tool cannot be started the answer is "alive", so the age limit
/// is the only way out of such a lock.
pub fn process_alive(pid: u32) -> bool {
    if cfg!(windows) {
        let output = crate::quiet::command("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output();
        return output.map_or(true, |o| {
            String::from_utf8_lossy(&o.stdout).contains(&format!(",\"{pid}\","))
        });
    }
    if Path::new("/proc/self").exists() {
        return Path::new(&format!("/proc/{pid}")).exists();
    }
    crate::quiet::command("kill")
        .args(["-0", &pid.to_string()])
        .output()
        .map_or(true, |o| o.status.success())
}

/// When the process with this id started, in seconds since the Unix epoch, or `None` when it does
/// not exist or the answer is unavailable. Without unsafe code the operating system's tools
/// answer: PowerShell's `Get-Process` on Windows (about half a second, so callers ask once per
/// pid), `ps -o etimes=` elsewhere.
pub fn process_start_time(pid: u32) -> Option<u64> {
    if cfg!(windows) {
        let script = format!(
            "[DateTimeOffset]::new((Get-Process -Id {pid} -ErrorAction Stop).StartTime).ToUnixTimeSeconds()"
        );
        let output = crate::quiet::command("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        return String::from_utf8_lossy(&output.stdout).trim().parse().ok();
    }
    let output = crate::quiet::command("ps")
        .args(["-o", "etimes=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let elapsed: u64 = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .ok()?;
    Some(now_secs().saturating_sub(elapsed))
}

/// A held lock; dropping it releases the lock (also while unwinding a panic).
#[derive(Debug)]
pub struct Guard {
    path: PathBuf,
    owner: Owner,
}

impl Guard {
    /// The owner record this guard wrote.
    pub fn owner(&self) -> &Owner {
        &self.owner
    }

    /// The permit file this guard holds.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        // Only remove a file that still names this owner: a lock someone else took over after
        // calling ours stale must stay.
        // (pid and token: a mutation run may have appended a note to the command).
        // A child that yielded the permit may have taken another one back: look there too.
        let ours = |path: &Path| {
            fs::read_to_string(path)
                .ok()
                .and_then(|text| Owner::parse(&text))
                .is_some_and(|o| o.pid == self.owner.pid && o.token == self.owner.token)
        };
        let base = base_of(&self.path);
        let held = std::iter::once(self.path.clone())
            .chain((0..MAX_PERMITS).map(|index| permit_path(&base, index)))
            .find(|path| ours(path));
        if let Some(path) = held {
            let _ = fs::remove_file(path);
        }
    }
}

fn try_create(path: &Path, owner: &Owner) -> Result<bool, String> {
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            file.write_all(owner.render().as_bytes())
                .map_err(|e| format!("cannot write the lock file {}: {e}", path.display()))?;
            Ok(true)
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(format!(
            "cannot create the lock file {}: {e}",
            path.display()
        )),
    }
}

/// What a lock file holds right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// No lock file.
    Free,
    /// A readable owner record.
    Held(Owner),
    /// A file that is not an owner record; the age is how long ago it was written.
    Unreadable(Duration),
}

/// Reads the lock file.
pub fn state(path: &Path) -> State {
    match fs::read_to_string(path) {
        Ok(text) => {
            Owner::parse(&text).map_or_else(|| State::Unreadable(file_age(path)), State::Held)
        }
        Err(e) if e.kind() == ErrorKind::NotFound => State::Free,
        Err(_) => State::Unreadable(file_age(path)),
    }
}

fn file_age(path: &Path) -> Duration {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .unwrap_or_default()
}

/// Removes a stale lock file. The file is renamed to a private name first, so of several waiters
/// only one removes it; if the renamed file turns out to be a different (live) lock it is put
/// back.
fn take_over(path: &Path, seen: &State) {
    let private = path.with_extension(format!("stale-{}", std::process::id()));
    if fs::rename(path, &private).is_err() {
        return; // another waiter was faster
    }
    let still_the_same = fs::read_to_string(&private)
        .ok()
        .map(|text| Owner::parse(&text))
        .is_some_and(|now| match seen {
            State::Held(owner) => now.as_ref() == Some(owner),
            State::Unreadable(_) => now.is_none(),
            State::Free => false,
        });
    if still_the_same {
        let _ = fs::remove_file(&private);
    } else {
        // We moved a lock that was taken in between: give it back (fails if yet another lock was
        // created, then the moved one is dropped).
        let _ = fs::hard_link(&private, path);
        let _ = fs::remove_file(&private);
    }
}

fn stale_reason(
    seen: &State,
    config: &Config,
    alive: &dyn Fn(u32) -> bool,
    started_at: &dyn Fn(u32) -> Option<u64>,
    now: u64,
) -> Option<String> {
    match seen {
        State::Free => None,
        State::Held(owner) => {
            staleness(owner, now, config.stale_after, alive, started_at).map(|why| match why {
                Stale::ProcessGone(pid) => format!("process {pid} is gone"),
                Stale::PidReused(pid) => {
                    format!("process {pid} started after the lock: its pid was reused")
                }
                Stale::TooOld => format!(
                    "it is older than {} minutes",
                    config.stale_after.as_secs() / 60
                ), // fixed: seconds to minutes
            })
        }
        State::Unreadable(age) => {
            (*age > UNREADABLE_GRACE).then(|| "its file is unreadable".to_string())
        }
    }
}

/// The error of a wait that ran out: how long it waited and every holder with its command.
pub fn timeout_message(waited: Duration, slots: &[(PathBuf, State)], now: u64) -> String {
    let holders: Vec<String> = slots
        .iter()
        .filter_map(|(_, seen)| match seen {
            State::Held(owner) => Some(crate::lock_queue::holder_facts(owner, now)),
            _ => None,
        })
        .collect();
    let minutes = waited.as_secs() / 60; // fixed: seconds to minutes
    if holders.is_empty() {
        format!("timed out after {minutes} min waiting for the Atlas build lock (no holder left; the machine had no room)")
    } else {
        format!(
            "timed out after {minutes} min waiting for the Atlas build lock: held by {}",
            holders.join(", ")
        )
    }
}

/// Takes the lock, waiting while another live process holds it.
///
/// `command` describes this holder in the lock file. Progress messages (waiting, taking over a
/// stale lock) go to `messages`, which callers connect to standard error.
///
/// # Errors
/// A message when the wait ran out or the lock file cannot be created.
pub fn acquire(
    config: &Config,
    alive: &dyn Fn(u32) -> bool,
    command: &str,
    messages: &mut dyn Write,
) -> Result<Guard, String> {
    let owner = Owner {
        pid: std::process::id(),
        started: now_secs(),
        token: now_nanos(),
        command: command.replace(['\r', '\n'], " "),
    };
    acquire_as(config, alive, owner, Priority::Normal, messages)
}

/// Takes the lock for the record `owner` at `priority`, waiting for its turn (see
/// [`wait_and_create`]).
///
/// # Errors
/// A message when the wait ran out or the lock file cannot be created.
pub fn acquire_as(
    config: &Config,
    alive: &dyn Fn(u32) -> bool,
    owner: Owner,
    priority: Priority,
    messages: &mut dyn Write,
) -> Result<Guard, String> {
    let seat = Seat::new(owner.pid, priority, &owner.command);
    let path = wait_and_create(config, alive, &owner, &seat, messages)?;
    Ok(Guard { path, owner })
}

/// Waits in line under `seat` and writes `owner` into a permit file when it is this seat's turn:
/// fewer live waiters ahead of it (higher priority, or the same priority with an earlier ticket)
/// than free permits (first come, first served; a long run waits behind every normal one). It
/// takes the lowest free permit. A stale permit is taken over whatever the line. With one permit
/// (the default) this is the single lock it always was. Returns the permit file it holds.
///
/// # Errors
/// A message when the wait ran out or the lock file cannot be created.
pub fn wait_and_create(
    config: &Config,
    alive: &dyn Fn(u32) -> bool,
    owner: &Owner,
    seat: &Seat,
    messages: &mut dyn Write,
) -> Result<PathBuf, String> {
    let began = std::time::Instant::now();
    let base = base_of(&config.path);
    let _waiter = Waiter::take_seat(&base, seat);
    let mut throttle = Throttle::new(REPEAT);
    let mut liveness = Throttle::new(LIVENESS);
    let mut memory = MemoryGate::new(MEMORY_RECHECK);
    let unchecked = |_: u32| true;
    // A start time is asked once per pid: the tool is slow, and a live process keeps its start.
    let starts = std::cell::RefCell::new(std::collections::BTreeMap::new());
    let started_at = |pid: u32| {
        *starts
            .borrow_mut()
            .entry(pid)
            .or_insert_with(|| (config.started_at)(pid))
    };
    loop {
        // Asking whether a process lives starts a tool on Windows: the waiters ahead and the
        // holders are checked once per LIVENESS (a holder on every poll started `tasklist` four
        // times a second, audit F-005), and this process never.
        let checked = |pid: u32| pid == seat.pid || alive(pid);
        let check: &dyn Fn(u32) -> bool = if liveness.due(began.elapsed()) {
            &checked
        } else {
            &unchecked
        };
        let line = seats(&base, check);
        let count = granted(permit_count(&base, config.permits), &config.machine);
        let slots = permits(&base);
        if seats_ahead(&line, seat) < free_count(&slots, count) {
            if let Some(index) = lowest_free(&slots, count) {
                let beside = slots.iter().any(|(_, s)| *s != State::Free);
                if !memory.blocks(beside, began.elapsed(), &config.machine) {
                    let path = permit_path(&base, index);
                    if try_create(&path, owner)? {
                        return Ok(path);
                    }
                }
            }
        }
        let slots = permits(&base);
        let mut took_over = false;
        for (path, seen) in &slots {
            if let Some(reason) = stale_reason(seen, config, check, &started_at, now_secs()) {
                let _ = writeln!(messages, "taking over a stale Atlas build lock ({reason})");
                take_over(path, seen);
                took_over = true;
            }
        }
        if took_over {
            continue;
        }
        if throttle.due(began.elapsed()) {
            let holder = slots.iter().find_map(|(_, seen)| match seen {
                State::Held(holder) => Some(holder),
                _ => None,
            });
            let text = match (holder, memory.reason()) {
                (_, Some(reason)) => {
                    format!("waiting for memory before starting beside another build ({reason})")
                }
                (Some(holder), None) => {
                    let queue = line.len().max(1); // fixed: this process waits too
                    waiting_message(holder, now_secs(), queue)
                }
                (None, None) => {
                    "waiting for the Atlas build lock (another build is running)...".to_string()
                }
            };
            let _ = writeln!(messages, "{text}");
        }
        if began.elapsed() >= config.wait {
            return Err(timeout_message(config.wait, &slots, now_secs()));
        }
        thread::sleep(config.poll);
    }
}
