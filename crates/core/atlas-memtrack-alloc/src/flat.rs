//! The check: a cycle repeated until what it keeps shows.
//!
//! The memory is read after `n` cycles, after `2 n` and after `4 n`. A list that gets an item in
//! every cycle doubles its room at least once in each of the two spans, so it grows in both; what
//! happens once (a cache that fills, a lazy table) grows in one at most. A cycle that keeps less
//! than a byte is flat.
//!
//! Memory that goes up and down (the nodes of a map whose keys change, a buffer that keeps the
//! room of the largest frame) can be up at the three readings by chance. So `4 n` and then `8 n`
//! more cycles decide: a leak adds in each about what it added before or more, and what has a
//! bound does not grow with the cycles. A reading waits a little for threads on their way out.

use std::fmt;
use std::process::Command;
use std::time::Duration;

use crate::counting::{live, start, Live};
use crate::{process_handles, sizes, trace};

/// Set in the process that measures.
const ALONE: &str = "ATLAS_LEAK_CHECK_ALONE"; // fixed: the name of the variable
/// What the measuring process writes before its figures.
const MARK: &str = "leak check: "; // fixed: read by the process that started it
/// What it writes around the text of a leak.
const FOUND: &str = "leak found: "; // fixed: read by the process that started it
const END: &str = "leak end"; // fixed: read by the process that started it
/// The most cycles run again with the stacks of their allocations.
const TRACED: u32 = 16; // fixed: a leak is in every cycle
/// How often a reading that grew is read again, for threads that are ending, and how long apart.
const READINGS: u32 = 100; // fixed: one second in all
const APART: Duration = Duration::from_millis(10); // fixed: with READINGS

/// What a cycle that keeps nothing measured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flat(String);

impl fmt::Display for Flat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a check failed: what grew, and where the memory that stays was asked for.
#[derive(Clone, PartialEq, Eq)]
pub struct Leak(String);

// The text itself: a test unwraps it, and the escapes of a string would hide its lines.
impl fmt::Debug for Leak {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for Leak {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Leak {}

/// Runs `cycle` over what `setup` made and refuses memory or handles that grow with it. The
/// memory is the whole program's, so the test that calls this runs again alone in a process of
/// its own, and `setup` and `cycle` run only there. A cycle runs `4 * cycles` times, four times
/// that before a leak is told. One call per test: the other process runs the whole test.
///
/// # Errors
/// [`Leak`] when a byte or more, or half a handle or more, stays per cycle; when the test fails
/// alone; and when the program does not use the [`Counting`](crate::Counting) allocator.
pub fn flat<S>(
    cycles: u32,
    setup: impl FnOnce() -> S,
    cycle: impl FnMut(&mut S),
) -> Result<Flat, Leak> {
    flat_after(cycles, setup, cycle, |_| {})
}

/// [`flat`] with `settle` run before each reading: it empties the caches that have a bound and a
/// test of it, and that take more cycles to fill than a test runs, or collects garbage.
///
/// # Errors
/// As [`flat`].
pub fn flat_after<S>(
    cycles: u32,
    setup: impl FnOnce() -> S,
    cycle: impl FnMut(&mut S),
    settle: impl FnMut(&mut S),
) -> Result<Flat, Leak> {
    let thread = std::thread::current();
    match thread.name() {
        Some(test) if test != "main" && std::env::var_os(ALONE).is_none() => alone(test),
        _ => measure(cycles, setup, cycle, settle),
    }
}

/// Runs the test named `test` of this program again in a process of its own.
fn alone(test: &str) -> Result<Flat, Leak> {
    let failed = |e: std::io::Error| Leak(format!("the test did not start alone: {e}"));
    let out = Command::new(std::env::current_exe().map_err(failed)?)
        .args([test, "--exact", "--include-ignored", "--nocapture"])
        .arg("--test-threads=1")
        .env(ALONE, "1")
        .output()
        .map_err(failed)?;
    let said = String::from_utf8_lossy(&out.stdout);
    if let Some((_, leak)) = said.split_once(FOUND) {
        let leak = leak.split_once(END).map_or(leak, |(leak, _)| leak);
        return Err(Leak(leak.trim_end().to_owned()));
    }
    // The harness writes the name of the test on the same line.
    let figures = said.lines().find_map(|l| l.split_once(MARK));
    match figures {
        Some((_, figures)) if out.status.success() => Ok(Flat(figures.to_owned())),
        _ => Err(Leak(format!(
            "{}\n{said}{}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ))),
    }
}

#[derive(Clone, Copy)]
struct Seen {
    live: Live,
    handles: i64,
}

fn seen() -> Seen {
    Seen {
        live: live(),
        handles: process_handles().map_or(0, i64::from),
    }
}

/// What a span of `cycles` added: bytes, blocks and handles.
fn added(from: Seen, to: Seen) -> [i64; 3] {
    [
        to.live.bytes - from.live.bytes,
        to.live.blocks - from.live.blocks,
        to.handles - from.handles,
    ]
}

/// Whether what these spans added, each of its number of cycles, could be a leak: bytes in every
/// one, or handles in every one, and from the third on at least three quarters of the ones before
/// it (a leak adds more than they did; the quarter is for what goes up and down beside it). The
/// first is left out of that sum: what a program makes once, late, would hide a small leak.
fn grows(spans: &[([i64; 3], u32)]) -> bool {
    let steady = |of: fn(&[i64; 3]) -> i64, per: i64| {
        let totals: Vec<i64> = spans.iter().map(|(added, _)| of(added)).collect();
        let mut each = spans.iter().zip(&totals);
        let every = each.all(|((_, n), total)| total * per >= i64::from(*n));
        let goes_on = |i: usize| totals[i] * 4 >= totals[1..i].iter().sum::<i64>() * 3;
        every && (2..totals.len()).all(goes_on)
    };
    steady(|added| added[0], 1) || steady(|added| added[2], 2)
}

fn measure<S>(
    cycles: u32,
    setup: impl FnOnce() -> S,
    mut cycle: impl FnMut(&mut S),
    mut settle: impl FnMut(&mut S),
) -> Result<Flat, Leak> {
    // Their room is there before the first reading.
    let (mut before, mut after) = (sizes::Table::new(), sizes::Table::new());
    let mut spans = Vec::with_capacity(4);
    if !start() {
        return Err(Leak(
            "this test binary does not name `Counting` as its #[global_allocator]".into(),
        ));
    }
    let cycles = cycles.max(1);
    let mut state = setup();
    let mut run = |n: u32| {
        for _ in 0..n {
            cycle(&mut state);
        }
        settle(&mut state);
    };
    run(cycles);
    let mut last = seen();
    for n in [cycles, cycles * 2, cycles * 4, cycles * 8] {
        if spans.len() >= 2 && !grows(&spans) {
            break;
        }
        before.read();
        run(n);
        let mut now = seen();
        for _ in 0..READINGS {
            if !grows(&[(added(last, now), n)]) {
                break;
            }
            std::thread::sleep(APART);
            now = seen();
        }
        after.read();
        spans.push((added(last, now), n));
        last = now;
    }
    let per = |total: i64, n: u32| total as f64 / f64::from(n);
    let span = |&([bytes, blocks, handles], n): &([i64; 3], u32)| {
        format!(
            "{:.2} bytes, {:.3} blocks, {:.3} handles",
            per(bytes, n),
            per(blocks, n),
            per(handles, n)
        )
    };
    let figures = format!(
        "{} cycles, {} bytes alive, per cycle {}",
        u64::from(cycles) + spans.iter().map(|(_, n)| u64::from(*n)).sum::<u64>(),
        last.live.bytes,
        spans.iter().map(span).collect::<Vec<_>>().join(" then ")
    );
    let figures = format!(
        "{figures}; blocks of the last span: {}",
        after.since(&before)
    );
    if !grows(&spans) {
        // The process that started this one reads it.
        println!("{MARK}{figures}"); // api-style: allow(print) the answer of a test process
        return Ok(Flat(figures));
    }
    trace::start();
    for _ in 0..cycles.min(TRACED) {
        cycle(&mut state);
        trace::next_round();
    }
    settle(&mut state);
    let leak = format!("a cycle keeps memory: {figures}\n{}", trace::finish());
    println!("{FOUND}{leak}\n{END}"); // api-style: allow(print) the answer of a test process
    Err(Leak(leak))
}
