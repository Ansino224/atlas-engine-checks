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

/// The most threads a paint uses by default.
const MOST_THREADS: usize = 4; // fixed: from two to four threads a whole HUD gains a tenth (TG-7); the rest is the game's

impl PaintThreads {
    /// Half the threads of the machine, the rest is the game's, and at most [`MOST_THREADS`].
    pub(crate) fn of_machine() -> Self {
        let machine = std::thread::available_parallelism().map_or(1, usize::from);
        Self::new((machine / 2).clamp(1, MOST_THREADS))
    }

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

    fn run(&self, bands: &mut [Band<'_>]) {
        let pool = self.pool.get_or_init(|| JobSystem::new(self.threads).ok());
        // With no pool the painter paints the bands itself.
        if let Some(pool) = pool {
            pool.parallel_for_each_mut(bands, Band::paint);
        }
    }
}
