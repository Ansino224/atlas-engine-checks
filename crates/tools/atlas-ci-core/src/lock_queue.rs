//! What waiters of the build lock see and say: the holder's facts, the queue, the throttled
//! waiting message, and the note a mutation run writes into the lock.
//!
//! A waiter registers by creating `<lock file name>.wait-<pid>` next to the lock and removes it
//! when it stops waiting; a file whose process is gone (a crashed waiter) is not counted.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::lock::Owner;

/// A holder that has run longer than this is marked `long`.
pub const LONG_AFTER: Duration = Duration::from_mins(20); // fixed: the owner's rule for a long holder
/// The waiting message is repeated at most this often.
pub const REPEAT: Duration = Duration::from_secs(30); // fixed: often enough to see progress, rare enough for a log

const SECS_PER_MIN: u64 = 60; // fixed: unit
const SECS_PER_HOUR: u64 = 3600; // fixed: unit

/// An age in seconds as `45 s`, `2 min 05 s` or `1 h 02 min`.
pub fn age_text(secs: u64) -> String {
    if secs < SECS_PER_MIN {
        format!("{secs} s")
    } else if secs < SECS_PER_HOUR {
        format!("{} min {:02} s", secs / SECS_PER_MIN, secs % SECS_PER_MIN)
    } else {
        format!(
            "{} h {:02} min",
            secs / SECS_PER_HOUR,
            secs % SECS_PER_HOUR / SECS_PER_MIN
        )
    }
}

/// The holder's command, pid and age, marked `long` after twenty minutes; shared by the waiting
/// message and `atlas-ci lock`.
pub fn holder_facts(owner: &Owner, now: u64) -> String {
    let age = now.saturating_sub(owner.started);
    let long = if age > LONG_AFTER.as_secs() {
        ", long"
    } else {
        ""
    };
    format!(
        "\"{}\" (pid {}), {}{long}",
        owner.command,
        owner.pid,
        age_text(age)
    )
}

/// The waiting message; `queue` counts the waiting processes, this one included, and is shown
/// from two on.
pub fn waiting_message(owner: &Owner, now: u64, queue: usize) -> String {
    let mut text = format!(
        "waiting for the Atlas build lock: held by {}",
        holder_facts(owner, now)
    );
    if queue >= 2 {
        text = format!("{text}; queue: {queue}");
    }
    text
}

/// The holder line of `atlas-ci lock`; `queue` counts the waiters and is shown from one on.
pub fn status_line(owner: &Owner, now: u64, queue: usize, stale: bool) -> String {
    let mut text = format!("held by {}", holder_facts(owner, now));
    if queue >= 1 {
        text = format!("{text}; queue: {queue}");
    }
    if stale {
        text = format!("{text} (stale)");
    }
    text
}

/// The waiter file of a process.
pub fn waiter_path(lock: &Path, pid: u32) -> PathBuf {
    let name = lock
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    lock.with_file_name(format!("{name}.wait-{pid}"))
}

/// The process id in the name of a waiter file of the lock `lock_name`.
pub fn waiter_pid(lock_name: &str, file_name: &str) -> Option<u32> {
    file_name
        .strip_prefix(lock_name)?
        .strip_prefix(".wait-")?
        .parse()
        .ok()
}

/// How many waiter files name a live process; files of dead processes are removed.
pub fn live_waiters(lock: &Path, alive: &dyn Fn(u32) -> bool) -> usize {
    seats(lock, alive).len()
}

/// The priority of a waiter: a merge gate (T2, T3 or a train's probe) goes before every queued
/// T1, and a long run (the nightly) waits behind every normal one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// A long run that yields the lock between its steps.
    Low,
    /// Every other run (an agent's T1, `atlas-ci locked`).
    Normal,
    /// A merge gate: a run of T2 or T3, or any run that asks with `ATLAS_LOCK_PRIORITY=high`
    /// (the probes of `atlas-ci train`).
    High,
}

impl Priority {
    /// The priority of an `atlas-ci run` of `tier`; `asked` is `ATLAS_LOCK_PRIORITY`.
    pub fn for_run(tier: crate::tier::Tier, asked: Option<&str>) -> Self {
        if tier >= crate::tier::Tier::T2 || asked.is_some_and(|word| word.trim() == "high") {
            Priority::High
        } else {
            Priority::Normal
        }
    }
}

/// What a waiter file says: who waits, at which priority, since when (`ticket`, nanoseconds
/// since the Unix epoch), and whether it is a long run that gave the lock away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seat {
    /// Process id of the waiter (the file name is authoritative).
    pub pid: u32,
    /// Higher priority goes first.
    pub priority: Priority,
    /// Earlier tickets go first within a priority.
    pub ticket: u128,
    /// True for a run that yielded the lock and waits to take it back.
    pub yielding: bool,
    /// The waiter's command, for `atlas-ci lock`.
    pub command: String,
}

impl Seat {
    /// A seat taken now.
    pub fn new(pid: u32, priority: Priority, command: &str) -> Self {
        Self {
            pid,
            priority,
            ticket: crate::lock::now_nanos(),
            yielding: false,
            command: command.replace(['\r', '\n'], " "),
        }
    }

    /// The text of a waiter file.
    pub fn render(&self) -> String {
        let priority = match self.priority {
            Priority::Low => "low",
            Priority::Normal => "normal",
            Priority::High => "high",
        };
        format!(
            "pid={}\npriority={priority}\nticket={}\nyielding={}\ncommand={}\n",
            self.pid,
            self.ticket,
            u8::from(self.yielding),
            self.command
        )
    }

    /// Reads a waiter file of `pid`. A missing or bad field takes its default (normal priority,
    /// ticket 0, not yielding): the waiter files of older versions hold only the pid.
    pub fn parse(pid: u32, text: &str) -> Self {
        let mut seat = Self {
            pid,
            priority: Priority::Normal,
            ticket: 0,
            yielding: false,
            command: String::new(),
        };
        for line in text.lines() {
            match line.split_once('=') {
                Some(("priority", "low")) => seat.priority = Priority::Low,
                Some(("priority", "high")) => seat.priority = Priority::High,
                Some(("ticket", value)) => seat.ticket = value.parse().unwrap_or(0),
                Some(("yielding", value)) => seat.yielding = value == "1",
                Some(("command", value)) => seat.command = value.to_string(),
                _ => {}
            }
        }
        seat
    }

    /// The place in the line: higher priority first, then the earlier ticket, then the pid.
    fn key(&self) -> (std::cmp::Reverse<Priority>, u128, u32) {
        (std::cmp::Reverse(self.priority), self.ticket, self.pid)
    }
}

/// The seats of live waiters in turn order; files of dead processes are removed.
pub fn seats(lock: &Path, alive: &dyn Fn(u32) -> bool) -> Vec<Seat> {
    let dir = lock
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = lock
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut line = Vec::new();
    for entry in entries.flatten() {
        let file = entry.file_name().to_string_lossy().into_owned();
        let Some(pid) = waiter_pid(&name, &file) else {
            continue;
        };
        if alive(pid) {
            let text = fs::read_to_string(entry.path()).unwrap_or_default();
            line.push(Seat::parse(pid, &text));
        } else {
            let _ = fs::remove_file(entry.path());
        }
    }
    line.sort_by_key(Seat::key);
    line
}

/// How many other seats in `line` go before `me`.
pub fn seats_ahead(line: &[Seat], me: &Seat) -> usize {
    line.iter()
        .filter(|s| s.pid != me.pid && s.key() < me.key())
        .count()
}

/// True when no other seat in `line` goes before `me`.
pub fn my_turn(line: &[Seat], me: &Seat) -> bool {
    seats_ahead(line, me) == 0
}

/// The note of `atlas-ci lock` for a run that yielded the lock, if one waits to take it back.
pub fn yielding_note(lock: &Path, alive: &dyn Fn(u32) -> bool) -> Option<String> {
    seats(lock, alive)
        .into_iter()
        .find(|s| s.yielding)
        .map(|s| format!("yielding: \"{}\" (pid {})", s.command, s.pid))
}

/// Between two steps of a long run: when a permit holds the record of `token` and more waiters
/// of normal priority queue than there are free permits, releases that permit (never another
/// one), waits behind every normal waiter, and writes the same record back into a free permit (so
/// the parent's guard still releases it). `config.path` may name the lock or any of its permit
/// files. `me` is this process. True when the permit was yielded and is held again.
///
/// # Errors
/// A message when taking the lock back timed out or the lock file cannot be written; the lock is
/// then not held.
pub fn yield_turn(
    config: &crate::lock::Config,
    alive: &dyn Fn(u32) -> bool,
    token: u128,
    me: u32,
    command: &str,
    messages: &mut dyn Write,
) -> Result<bool, String> {
    let base = crate::lock_permits::base_of(&config.path);
    let Some((held, owner)) = crate::lock_permits::find_token(&base, token) else {
        return Ok(false);
    };
    let waiting = seats(&base, alive)
        .iter()
        .filter(|s| s.pid != me && s.priority > Priority::Low)
        .count();
    let count = crate::machine_room::granted(
        crate::lock_permits::permit_count(&base, config.permits),
        &config.machine,
    );
    let free = crate::lock_permits::free_count(&crate::lock_permits::permits(&base), count);
    if waiting <= free {
        return Ok(false);
    }
    let seat = Seat {
        yielding: true,
        ..Seat::new(me, Priority::Low, command)
    };
    // The seat exists before the release, so the line never loses this run.
    let _seat = Waiter::take_seat(&base, &seat);
    let _ = writeln!(
        messages,
        "yielding the Atlas build lock to a waiting run; \"{}\" takes it back after it",
        seat.command
    );
    fs::remove_file(&held)
        .map_err(|e| format!("cannot release the lock {}: {e}", held.display()))?;
    crate::lock::wait_and_create(config, alive, &owner, &seat, messages)?;
    Ok(true)
}

/// A registered waiter; dropping it removes its file.
#[derive(Debug)]
pub struct Waiter {
    path: PathBuf,
}

impl Waiter {
    /// Registers `pid` as waiting at normal priority; `None` when the file cannot be written
    /// (the waiter is then simply not counted).
    pub fn register(lock: &Path, pid: u32) -> Option<Self> {
        Self::take_seat(lock, &Seat::new(pid, Priority::Normal, ""))
    }

    /// Writes the waiter file of `seat`; `None` when it cannot be written.
    pub fn take_seat(lock: &Path, seat: &Seat) -> Option<Self> {
        let path = waiter_path(lock, seat.pid);
        let mut file = fs::File::create(&path).ok()?;
        file.write_all(seat.render().as_bytes()).ok()?;
        Some(Self { path })
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Lets an event through at most once per interval, by a clock the caller supplies.
#[derive(Debug)]
pub struct Throttle {
    last: Option<Duration>,
    every: Duration,
}

impl Throttle {
    /// A throttle that lets the first event through.
    pub fn new(every: Duration) -> Self {
        Self { last: None, every }
    }

    /// True when an event at time `at` (since the start) may be shown.
    pub fn due(&mut self, at: Duration) -> bool {
        let show = self
            .last
            .is_none_or(|last| at.saturating_sub(last) >= self.every);
        if show {
            self.last = Some(at);
        }
        show
    }
}

/// Appends `note` to the command of the permit (of the lock `lock`, `lock` itself first) that is
/// the one of `token` or of `pid`. True when the file was rewritten.
pub fn mark_long(lock: &Path, token: Option<u128>, pid: u32, note: &str) -> bool {
    let base = crate::lock_permits::base_of(lock);
    let candidates = std::iter::once(lock.to_path_buf()).chain(
        (0..crate::lock_permits::MAX_PERMITS).map(|i| crate::lock_permits::permit_path(&base, i)),
    );
    let found = candidates.into_iter().find_map(|path| {
        let owner = Owner::parse(&fs::read_to_string(&path).ok()?)?;
        (token == Some(owner.token) || owner.pid == pid).then_some((path, owner))
    });
    let Some((lock, mut owner)) = found else {
        return false;
    };
    if !owner.command.contains(note) {
        owner.command = format!("{} {note}", owner.command);
    }
    let temp = lock.with_extension(format!("mark-{pid}"));
    fs::write(&temp, owner.render()).is_ok() && fs::rename(&temp, &lock).is_ok()
}

/// What a mutation run adds to the text of the lock it runs under.
const LONG_NOTE: &str = "(long mutation run)"; // fixed: the words `atlas-ci lock` shows

/// Tells the waiters that the lock holder is a long mutation run: appends a note to the command
/// in the lock file, found through `ATLAS_LOCK_FILE` and the owner token in `ATLAS_LOCK_TOKEN`
/// (or this process id when the run holds the lock itself). True when the lock was marked.
pub fn mark_lock_as_long(get: &dyn Fn(&str) -> Option<String>) -> bool {
    let Ok(config) = crate::lock::Config::from_env(get) else {
        return false;
    };
    let token = get("ATLAS_LOCK_TOKEN").and_then(|t| t.parse().ok());
    mark_long(&config.path, token, std::process::id(), LONG_NOTE)
}
