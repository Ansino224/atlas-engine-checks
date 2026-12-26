//! The allocator that counts: every call goes to the system's.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};

use crate::{sizes, trace};

/// Whether the calls are counted; off, an allocation costs one relaxed load more.
static ON: AtomicBool = AtomicBool::new(false);
static BYTES: AtomicI64 = AtomicI64::new(0);
static BLOCKS: AtomicI64 = AtomicI64::new(0);
static ASKED: AtomicU64 = AtomicU64::new(0);

/// The system's allocator, counting what is alive while a [`flat`](crate::flat) check runs, and
/// the requests for [`asked`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Counting;

/// What is alive since the counting started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Live {
    pub bytes: i64,
    pub blocks: i64,
}

/// Starts the counting; `false` when [`Counting`] is not this program's allocator.
pub(crate) fn start() -> bool {
    ON.store(true, Ordering::SeqCst);
    let before = BLOCKS.load(Ordering::SeqCst);
    let probe = std::hint::black_box(Box::new(0_u8));
    let counted = BLOCKS.load(Ordering::SeqCst) != before;
    drop(probe);
    counted
}

/// How many blocks the whole program asked for, on every thread, since the first call of this
/// starts the counting; a request that only changes the size of a block is one too. Two calls
/// give the requests between them. It stays 0 in a program whose allocator is not [`Counting`],
/// so a test that expects none also needs a case that asks for some.
#[must_use]
pub fn asked() -> u64 {
    ON.store(true, Ordering::SeqCst);
    ASKED.load(Ordering::SeqCst)
}

pub(crate) fn live() -> Live {
    Live {
        bytes: BYTES.load(Ordering::SeqCst),
        blocks: BLOCKS.load(Ordering::SeqCst),
    }
}

/// A size as the counter holds it; no block is larger than `isize::MAX`.
fn bytes(size: usize) -> i64 {
    i64::try_from(size).unwrap_or(i64::MAX)
}

/// Counts a block of `size` bytes at `at` that came (a failed request gives none).
fn came(at: *mut u8, size: usize) {
    if ON.load(Ordering::Relaxed) && !at.is_null() {
        BYTES.fetch_add(bytes(size), Ordering::Relaxed);
        BLOCKS.fetch_add(1, Ordering::Relaxed);
        ASKED.fetch_add(1, Ordering::Relaxed);
        sizes::add(size, 1);
        trace::came(at.addr(), size);
    }
}

/// Counts a block of `size` bytes at `at` that goes.
fn goes(at: *mut u8, size: usize) {
    if ON.load(Ordering::Relaxed) {
        BYTES.fetch_sub(bytes(size), Ordering::Relaxed);
        BLOCKS.fetch_sub(1, Ordering::Relaxed);
        sizes::add(size, -1);
        trace::goes(at.addr());
    }
}

// SAFETY: each method passes its caller's arguments, whose rules are the same, to `System` and
// gives back what it answered. The counting never touches the block and never unwinds
// (`random_requests_through_it_keep_their_bytes`).
#[expect(unsafe_code, reason = "GlobalAlloc is an unsafe trait (ADR 0040)")]
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller keeps the rules of `alloc`, which are the system's
        // (`random_requests_through_it_keep_their_bytes`).
        let block = unsafe { System.alloc(layout) };
        came(block, layout.size());
        block
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as `alloc` (`random_requests_through_it_keep_their_bytes`).
        let block = unsafe { System.alloc_zeroed(layout) };
        came(block, layout.size());
        block
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // Before the block is given back: another thread may get the same address at once.
        goes(block, layout.size());
        // SAFETY: the block came from `System` with this layout, as the caller promises
        // (`random_requests_through_it_keep_their_bytes`).
        unsafe { System.dealloc(block, layout) }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        goes(block, layout.size());
        // SAFETY: the block came from `System` with this layout and `size` keeps the caller's
        // promise (`random_requests_through_it_keep_their_bytes`).
        let new = unsafe { System.realloc(block, layout, size) };
        if new.is_null() {
            came(block, layout.size()); // The old block is still there.
        } else {
            came(new, size);
        }
        new
    }
}
