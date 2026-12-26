//! How many blocks of each size are alive: the size of a block that stays often names its
//! container (a node of one map, the room of one list), also when no stack does because the list
//! was only given more room.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicI32, Ordering};

/// One counter per size; the last one holds that size and every larger one.
const COUNTERS: usize = 1 << 16; // fixed: 256 KiB, in test programs only
/// Where that last one is.
const LAST: usize = COUNTERS - 1; // fixed: the end of the table
/// The most sizes a text names.
const TOLD: usize = 6; // fixed: one line

static ALIVE: [AtomicI32; COUNTERS] = [const { AtomicI32::new(0) }; COUNTERS];

/// Counts `blocks` more blocks of `size` bytes.
pub(crate) fn add(size: usize, blocks: i32) {
    ALIVE[size.min(LAST)].fetch_add(blocks, Ordering::Relaxed);
}

/// The counters at one moment.
pub(crate) struct Table(Vec<i32>);

impl Table {
    /// An empty table with all its room.
    pub(crate) fn new() -> Self {
        Self(vec![0; COUNTERS])
    }

    /// Takes the counters as they are now.
    pub(crate) fn read(&mut self) {
        for (kept, now) in self.0.iter_mut().zip(&ALIVE) {
            *kept = now.load(Ordering::Relaxed);
        }
    }

    /// The sizes there are more or fewer blocks of than in `before`, most bytes first.
    pub(crate) fn since(&self, before: &Self) -> String {
        let pairs = self.0.iter().zip(&before.0).enumerate();
        let mut changed: Vec<(i64, i32, usize)> = pairs
            .filter(|(_, (now, then))| now != then)
            .map(|(size, (now, then))| {
                let more = now.wrapping_sub(*then);
                let bytes = i64::from(more) * i64::try_from(size).unwrap_or(i64::MAX);
                (bytes.abs(), more, size)
            })
            .collect();
        changed.sort_unstable_by(|a, b| b.cmp(a));
        let mut out = String::new();
        for (_, more, size) in changed.iter().take(TOLD) {
            let last = if *size == LAST { " or more" } else { "" };
            let _ = write!(out, "{more:+} of {size} bytes{last}, ");
        }
        match (out.strip_suffix(", "), changed.len().saturating_sub(TOLD)) {
            (None, _) => "none".to_owned(),
            (Some(told), 0) => told.to_owned(),
            (Some(told), more) => format!("{told} and {more} more sizes"),
        }
    }
}
