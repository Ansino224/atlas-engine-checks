//! Where the blocks that stay were asked for: read only after a check failed, because a stack
//! per allocation is slow.

use std::backtrace::Backtrace;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

/// The stacks turned into text (each one costs milliseconds).
const STACKS_READ: usize = 48; // fixed: enough to see the leak that is in every cycle
/// The places shown, and the lines of each.
const PLACES_SHOWN: usize = 4; // fixed: a failure one can read
const LINES_SHOWN: usize = 14; // fixed: a failure one can read

struct Block {
    size: usize,
    round: u32,
    stack: Backtrace,
}

struct Trace {
    round: u32,
    blocks: BTreeMap<usize, Block>,
}

static ON: AtomicBool = AtomicBool::new(false);
static TRACE: Mutex<Trace> = Mutex::new(Trace {
    round: 0,
    blocks: BTreeMap::new(),
});

thread_local! {
    /// This thread is inside the trace: what the trace itself allocates is not traced.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

/// Changes the trace, unless it is off or this thread is in it already.
fn with(change: impl FnOnce(&mut Trace)) {
    if !ON.load(Ordering::Relaxed) || INSIDE.try_with(|i| i.replace(true)).unwrap_or(true) {
        return;
    }
    change(&mut TRACE.lock().unwrap_or_else(PoisonError::into_inner));
    let _ = INSIDE.try_with(|i| i.set(false));
}

pub(crate) fn came(at: usize, size: usize) {
    with(|trace| {
        let block = Block {
            size,
            round: trace.round,
            stack: Backtrace::force_capture(),
        };
        trace.blocks.insert(at, block);
    });
}

pub(crate) fn goes(at: usize) {
    with(|trace| {
        trace.blocks.remove(&at);
    });
}

/// Traces from now on.
pub(crate) fn start() {
    ON.store(true, Ordering::SeqCst);
}

/// A cycle ended.
pub(crate) fn next_round() {
    with(|trace| trace.round += 1);
}

/// Whether the frame `name` with its place `at` is of the workspace, and not of this check. A
/// place is relative when the test runs in the folder of its crate.
fn is_own(name: &str, at: &str) -> bool {
    let ours = at.starts_with("at .") || at.contains("crates");
    let theirs = at.contains(".cargo") || at.contains("rustc");
    let check = ["trace", "counting", "flat"]
        .iter()
        .any(|part| name.contains(&format!("atlas_memtrack_alloc::{part}::")));
    at.starts_with("at ") && ours && !theirs && !check
}

/// The lines of the workspace's own code in a stack, innermost first; the whole stack when it
/// has none.
fn own_lines(stack: &str) -> String {
    let lines: Vec<&str> = stack.lines().map(str::trim).collect();
    let own: Vec<String> = lines
        .windows(2)
        .filter(|w| is_own(w[0], w[1]))
        .map(|w| format!("    {} {}", w[0], w[1]))
        .collect();
    let all = if own.is_empty() {
        lines.iter().map(|l| format!("    {l}")).collect()
    } else {
        own
    };
    let shown: Vec<String> = all.into_iter().take(LINES_SHOWN).collect();
    shown.join("\n")
}

/// Ends the trace and tells where the blocks of the first half of its cycles that are still
/// there were asked for, the most frequent place first.
pub(crate) fn finish() -> String {
    ON.store(false, Ordering::SeqCst);
    let mut trace = TRACE.lock().unwrap_or_else(PoisonError::into_inner);
    let half = trace.round / 2;
    let blocks = std::mem::take(&mut trace.blocks);
    drop(trace);
    let stayed: Vec<Block> = blocks.into_values().filter(|b| b.round < half).collect();
    let step = stayed.len().div_ceil(STACKS_READ).max(1);
    let mut places: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for block in stayed.iter().step_by(step) {
        let place = places
            .entry(own_lines(&block.stack.to_string()))
            .or_default();
        place.0 += 1;
        place.1 += block.size;
    }
    let mut places: Vec<_> = places.into_iter().collect();
    places.sort_by_key(|(_, (count, _))| std::cmp::Reverse(*count));
    let mut out = format!("{} blocks stayed; of one in {step}:", stayed.len());
    for (lines, (count, bytes)) in places.into_iter().take(PLACES_SHOWN) {
        let _ = write!(out, "\n  {count} blocks, {bytes} bytes from\n{lines}");
    }
    out
}
