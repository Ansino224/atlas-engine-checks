//! Thread pool with `parallel_for` and deterministic reduction.

use std::ops::Range;

use atlas_core::{AtlasError, Result};
use rayon::prelude::*;

use crate::Perturbation;

/// Threads of the machine a run's workers leave free: the main (window) thread and the render
/// thread.
const KEPT_THREADS: usize = 2; // fixed: the main and the render threads (runtime-robustness section 5)
/// The most workers the automatic count gives.
const MAX_AUTO_WORKERS: usize = 16; // fixed: runtime-robustness section 5, kept until a frame time on more threads is measured (RR-7)

/// The worker threads of a run on a machine of `logical` threads when the project leaves the
/// count to the engine: two fewer, so the main and render threads keep a core, at least one
/// and at most 16. The audio thread and the background lane are small and not counted.
#[must_use]
pub fn workers_for(logical: usize) -> usize {
    logical
        .saturating_sub(KEPT_THREADS)
        .clamp(1, MAX_AUTO_WORKERS)
}

/// [`workers_for`] the threads of this machine (one when the system does not say).
#[must_use]
pub fn auto_workers() -> usize {
    workers_for(std::thread::available_parallelism().map_or(1, usize::from))
}

/// Pool of worker threads with work stealing (wraps `rayon`).
pub struct JobSystem {
    pool: rayon::ThreadPool,
    threads: usize,
    perturbation: Perturbation,
}

impl JobSystem {
    /// Creates a pool with the given number of threads.
    ///
    /// # Errors
    /// `InvalidArgument` if `threads` is 0; `Internal` if the system cannot create the threads.
    pub fn new(threads: usize) -> Result<Self> {
        Self::with_perturbation(threads, Perturbation::None)
    }

    /// Creates a pool whose scheduling is made deliberately awkward (see [`Perturbation`]), to
    /// shake out code that depends on the usual order.
    ///
    /// # Errors
    /// As [`JobSystem::new`].
    pub fn with_perturbation(threads: usize, perturbation: Perturbation) -> Result<Self> {
        if threads == 0 {
            return Err(AtlasError::InvalidArgument("threads must be > 0".into()));
        }
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("atlas-worker-{i}"))
            .build()
            .map_err(|e| AtlasError::Internal(e.to_string()))?;
        Ok(Self {
            pool,
            threads,
            perturbation,
        })
    }

    /// Returns the number of worker threads.
    #[must_use]
    pub fn threads(&self) -> usize {
        self.threads
    }

    /// Returns how the work is scheduled.
    #[must_use]
    pub fn perturbation(&self) -> Perturbation {
        self.perturbation
    }

    /// Runs the function inside the pool and returns its result.
    pub fn run<R: Send>(&self, f: impl FnOnce() -> R + Send) -> R {
        self.pool.install(f)
    }

    /// Splits `0..len` into chunks of `grain` elements and runs `f` on each in parallel.
    /// A grain of 0 is treated as 1.
    pub fn parallel_for<F>(&self, len: usize, grain: usize, f: F)
    where
        F: Fn(Range<usize>) + Sync,
    {
        atlas_profile::zone!("jobs.parallel_for");
        let grain = grain.max(1);
        let (chunks, perturbation) = (len.div_ceil(grain), self.perturbation);
        let run = |c: usize| {
            perturbation.before(c as u64);
            atlas_profile::zone!("jobs.chunk", f(chunk(c, grain, len)));
        };
        self.pool.install(|| {
            if perturbation.reversed() {
                (0..chunks).into_par_iter().rev().for_each(run);
            } else {
                (0..chunks).into_par_iter().for_each(run);
            }
        });
    }

    /// Writes `f(index, &src[index])` into `dst[index]` for every index both slices share, in
    /// parallel, chunks of `grain` elements at a time (a grain of 0 is treated as 1). The
    /// destination is **reused**: nothing is allocated, which matters for large buffers rebuilt
    /// every frame (a fresh 30 MB buffer costs about 6 ms of page faults, a reused one almost
    /// nothing). Every output depends only on its own input, so the result is identical with any
    /// number of threads. Elements of the longer slice beyond the shared length are untouched.
    pub fn parallel_map_into<T, U, F>(&self, src: &[T], dst: &mut [U], grain: usize, f: F)
    where
        T: Sync,
        U: Send,
        F: Fn(usize, &T) -> U + Sync,
    {
        atlas_profile::zone!("jobs.parallel_map_into");
        let grain = grain.max(1);
        let shared = src.len().min(dst.len());
        let (src, dst) = (&src[..shared], &mut dst[..shared]);
        let perturbation = self.perturbation;
        let run = |(c, (out, input)): (usize, (&mut [U], &[T]))| {
            perturbation.before(c as u64);
            atlas_profile::zone!("jobs.chunk");
            for (k, (slot, item)) in out.iter_mut().zip(input).enumerate() {
                *slot = f(c * grain + k, item);
            }
        };
        self.pool.install(|| {
            let pairs = dst
                .par_chunks_mut(grain)
                .zip(src.par_chunks(grain))
                .enumerate();
            if perturbation.reversed() {
                pairs.rev().for_each(run);
            } else {
                pairs.for_each(run);
            }
        });
    }

    /// Returns `f(index, &src[index])` for every index, in order, computed in parallel in chunks of
    /// `grain` elements (a grain of 0 is treated as 1). The new list is written by the threads
    /// themselves, so the page faults of a large one are shared too; where the list lives from
    /// one call to the next, [`JobSystem::parallel_map_into`] has none.
    pub fn parallel_map<T, U, F>(&self, src: &[T], grain: usize, f: F) -> Vec<U>
    where
        T: Sync,
        U: Send,
        F: Fn(usize, &T) -> U + Sync,
    {
        atlas_profile::zone!("jobs.parallel_map");
        let grain = grain.max(1);
        let perturbation = self.perturbation;
        let one = |(i, item): (usize, &T)| {
            if i % grain == 0 {
                perturbation.before((i / grain) as u64);
            }
            f(i, item)
        };
        self.pool.install(|| {
            let items = src.par_iter().with_min_len(grain).enumerate();
            if perturbation.reversed() {
                let mut out: Vec<U> = items.rev().map(one).collect();
                out.reverse();
                out
            } else {
                items.map(one).collect()
            }
        })
    }

    /// Sorts the slice by key in parallel (unstable sort: for equal keys the order
    /// is undefined; use a key that includes a tie-breaker if you need a unique order).
    pub fn parallel_sort_by_key<T, K, F>(&self, items: &mut [T], key: F)
    where
        T: Send,
        K: Ord,
        F: Fn(&T) -> K + Sync,
    {
        let key = &key;
        atlas_profile::zone!("jobs.parallel_sort");
        self.pool.install(|| items.par_sort_unstable_by_key(key));
    }

    /// Runs the two functions, possibly at the same time, and returns both results.
    pub fn join<A, B, RA, RB>(&self, a: A, b: B) -> (RA, RB)
    where
        A: FnOnce() -> RA + Send,
        B: FnOnce() -> RB + Send,
        RA: Send,
        RB: Send,
    {
        self.pool.install(|| rayon::join(a, b))
    }

    /// Applies `f` to every element of the slice in parallel, with exclusive access to each.
    pub fn parallel_for_each_mut<T, F>(&self, items: &mut [T], f: F)
    where
        T: Send,
        F: Fn(&mut T) + Sync,
    {
        atlas_profile::zone!("jobs.parallel_for_each_mut");
        let f = &f;
        let perturbation = self.perturbation;
        let run = |(i, item): (usize, &mut T)| {
            perturbation.before(i as u64);
            f(item);
        };
        self.pool.install(|| {
            let indexed = items.par_iter_mut().enumerate();
            if perturbation.reversed() {
                indexed.rev().for_each(run);
            } else {
                indexed.for_each(run);
            }
        });
    }

    /// Reduces `0..len` by chunks. The split depends only on `grain` and the partial results
    /// are combined in order, so the result is identical with any number of threads.
    pub fn parallel_reduce<T, M, R>(
        &self,
        len: usize,
        grain: usize,
        identity: T,
        map: M,
        reduce: R,
    ) -> T
    where
        T: Send,
        M: Fn(Range<usize>) -> T + Sync,
        R: Fn(T, T) -> T,
    {
        atlas_profile::zone!("jobs.parallel_reduce");
        let grain = grain.max(1);
        let (chunks, perturbation) = (len.div_ceil(grain), self.perturbation);
        let part = |c: usize| {
            perturbation.before(c as u64);
            atlas_profile::zone!("jobs.chunk", map(chunk(c, grain, len)))
        };
        let parts: Vec<T> = self.pool.install(|| {
            if perturbation.reversed() {
                // Started from the last chunk; the results are put back in chunk order.
                let mut parts: Vec<T> = (0..chunks).into_par_iter().rev().map(part).collect();
                parts.reverse();
                parts
            } else {
                (0..chunks).into_par_iter().map(part).collect()
            }
        });
        parts.into_iter().fold(identity, reduce)
    }
}

/// Runs the two functions, possibly at the same time, and returns both results. Use it inside
/// a pool task (for example inside [`JobSystem::run`]) for parallel recursion; outside
/// a pool they run one after the other.
pub fn join<A, B, RA, RB>(a: A, b: B) -> (RA, RB)
where
    A: FnOnce() -> RA + Send,
    B: FnOnce() -> RB + Send,
    RA: Send,
    RB: Send,
{
    rayon::join(a, b)
}

fn chunk(index: usize, grain: usize, len: usize) -> Range<usize> {
    let start = index * grain;
    start..(start + grain).min(len)
}

#[cfg(test)]
#[path = "system_tests.rs"]
mod tests;
