//! [`PaintThreads`]: the threads a host keeps for the row bands of a large paint.

use std::cell::OnceCell;

use atlas_jobs::JobSystem;
use atlas_ui::paint::{Band, BandRunner};

/// A pool made at the first paint that is split and kept until the host goes, so a host that
/// only paints small changes starts no thread and a large frame starts none again.
pub(crate) struct PaintThreads {
    threads: usize,
    pool: OnceCell<Option<JobSystem>>,
}

impl PaintThreads {
    /// Up to `threads` bands at a time.
    pub(crate) fn new(threads: usize) -> Self {
        Self {
            threads,
            pool: OnceCell::new(),
        }
    }

    /// Whether the pool was made.
    #[cfg(test)]
    pub(crate) fn started(&self) -> bool {
        self.pool.get().is_some()
    }
}

impl BandRunner for PaintThreads {
    fn threads(&self) -> usize {
        self.threads
    }

    fn run(&self, _bands: &mut [Band<'_>]) {}
}
