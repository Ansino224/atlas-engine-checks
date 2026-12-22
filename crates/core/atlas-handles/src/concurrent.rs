//! The concurrent table: independent shards, each a [`HandleTable`] behind its own lock.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use atlas_core::{err, Result};

use crate::errors::{LEAKED, NOT_RESERVED, STALE_HANDLE};
use crate::{Handle, HandleTable, LeakReport};

const SHARD_BITS: u32 = 4; // fixed: 16 shards, more than the 12 threads of the reference machine
const SHARDS: usize = 1 << SHARD_BITS; // fixed: derived from SHARD_BITS

static NEXT_LANE: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static LANE: usize = NEXT_LANE.fetch_add(1, Ordering::Relaxed);
}

/// A [`HandleTable`] that many threads can use through `&self`.
///
/// The slots are split into 16 shards, each with its own lock, free list and per-slot
/// generations. The low 4 bits of a handle's index name its shard, the rest is the slot inside
/// the shard, so a handle finds its shard without any shared state. A thread creates in the shard
/// of its *lane* (a number given to each thread on first use), so threads that create and remove
/// their own entries do not contend. Generations are per slot and bumped on free exactly as in
/// the single-thread table, so a stale handle is rejected whatever the other threads did and a
/// live handle is never equal to another live one.
///
/// Which index a create returns depends on thread timing (unlike [`HandleTable`]); use
/// [`ConcurrentHandleTable::create_on_lane`] to fix the shard in a test or a replay. Values are
/// read through closures ([`ConcurrentHandleTable::with`]) because a reference cannot outlive
/// the shard lock.
pub struct ConcurrentHandleTable<T> {
    label: &'static str,
    shards: [Mutex<HandleTable<T>>; SHARDS],
}

fn lock<T>(shard: &Mutex<HandleTable<T>>) -> MutexGuard<'_, HandleTable<T>> {
    // A panic in a caller's closure cannot leave the table half-changed: every change is made
    // by one `HandleTable` call, so a poisoned lock is still consistent.
    shard.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<T> ConcurrentHandleTable<T> {
    /// Creates an empty table; `label` names it in errors and leak reports.
    #[must_use]
    pub fn new(label: &'static str) -> Self {
        Self {
            label,
            shards: std::array::from_fn(|_| Mutex::new(HandleTable::new(label))),
        }
    }

    fn split(handle: Handle<T>) -> (usize, Handle<T>) {
        let shard = (handle.index() & (SHARDS as u32 - 1)) as usize;
        (
            shard,
            Handle::new(handle.index() >> SHARD_BITS, handle.generation()),
        )
    }

    fn join(shard: usize, local: Handle<T>) -> Handle<T> {
        // A shard past 2^28 slots would overflow here; it needs more than 2^32 handles in all.
        Handle::new(
            (local.index() << SHARD_BITS) | shard as u32,
            local.generation(),
        )
    }

    fn stale(&self, handle: Handle<T>) -> atlas_core::AtlasError {
        err!(
            STALE_HANDLE,
            table = self.label,
            index = handle.index(),
            generation = handle.generation()
        )
    }

    fn this_lane() -> usize {
        LANE.with(|lane| *lane)
    }

    /// Takes a slot in the shard of `lane` and returns its handle, value not stored yet.
    #[must_use = "a reserved handle must be inserted or released"]
    pub fn reserve_on_lane(&self, lane: usize) -> Handle<T> {
        let shard = lane % SHARDS;
        Self::join(shard, lock(&self.shards[shard]).reserve())
    }

    /// [`ConcurrentHandleTable::reserve_on_lane`] with the calling thread's lane.
    #[must_use = "a reserved handle must be inserted or released"]
    pub fn reserve(&self) -> Handle<T> {
        self.reserve_on_lane(Self::this_lane())
    }

    /// Stores `value` in the shard of `lane` and returns its handle.
    pub fn create_on_lane(&self, lane: usize, value: T) -> Handle<T> {
        let shard = lane % SHARDS;
        Self::join(shard, lock(&self.shards[shard]).create(value))
    }

    /// Stores `value` in the calling thread's shard and returns its handle.
    pub fn create(&self, value: T) -> Handle<T> {
        self.create_on_lane(Self::this_lane(), value)
    }

    /// Stores the value of a reserved handle.
    ///
    /// # Errors
    /// `ATL-HANDLE-0001` if the handle is stale or foreign; `ATL-HANDLE-0002` if it is live but
    /// not reserved.
    pub fn insert(&self, handle: Handle<T>, value: T) -> Result<()> {
        let (shard, local) = Self::split(handle);
        let mut guard = lock(&self.shards[shard]);
        if guard.insert(local, value).is_ok() {
            return Ok(());
        }
        Err(if guard.contains(local) {
            err!(
                NOT_RESERVED,
                table = self.label,
                index = handle.index(),
                generation = handle.generation()
            )
        } else {
            self.stale(handle)
        })
    }

    /// Runs `read` on the value and returns its result, or `None` if the handle is stale,
    /// foreign or only reserved. The shard stays locked while `read` runs: keep it short and do
    /// not call this table from inside it.
    pub fn with<R>(&self, handle: Handle<T>, read: impl FnOnce(&T) -> R) -> Option<R> {
        let (shard, local) = Self::split(handle);
        lock(&self.shards[shard]).get(local).map(read)
    }

    /// Like [`ConcurrentHandleTable::with`] with mutable access.
    pub fn with_mut<R>(&self, handle: Handle<T>, change: impl FnOnce(&mut T) -> R) -> Option<R> {
        let (shard, local) = Self::split(handle);
        lock(&self.shards[shard]).get_mut(local).map(change)
    }

    /// Returns a copy of the value, or `None` under the conditions of
    /// [`ConcurrentHandleTable::with`].
    #[must_use]
    pub fn get_cloned(&self, handle: Handle<T>) -> Option<T>
    where
        T: Clone,
    {
        self.with(handle, T::clone)
    }

    /// Returns whether the handle refers to a stored value.
    #[must_use]
    pub fn contains(&self, handle: Handle<T>) -> bool {
        self.with(handle, |_| ()).is_some()
    }

    /// Removes and returns the value; the handle (and every copy of it) becomes stale.
    ///
    /// # Errors
    /// `ATL-HANDLE-0001` if the handle is stale, foreign or only reserved.
    pub fn remove(&self, handle: Handle<T>) -> Result<T> {
        let (shard, local) = Self::split(handle);
        let removed = lock(&self.shards[shard]).remove(local);
        removed.map_err(|_| self.stale(handle))
    }

    /// Gives back a reserved handle that was never initialised.
    ///
    /// # Errors
    /// `ATL-HANDLE-0001` if the handle is stale, foreign or not reserved.
    pub fn release(&self, handle: Handle<T>) -> Result<()> {
        let (shard, local) = Self::split(handle);
        let released = lock(&self.shards[shard]).release(local);
        released.map_err(|_| self.stale(handle))
    }

    /// Number of slots holding a value (a moment-in-time sum when other threads are changing
    /// the table).
    #[must_use]
    pub fn len(&self) -> usize {
        self.shards.iter().map(|shard| lock(shard).len()).sum()
    }

    /// Returns whether no slot holds a value.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Number of reserved slots that have no value yet.
    #[must_use]
    pub fn reserved_len(&self) -> usize {
        self.shards
            .iter()
            .map(|shard| lock(shard).reserved_len())
            .sum()
    }

    /// Reports the handles still alive, summed over the shards.
    #[must_use]
    pub fn leak_report(&self) -> LeakReport {
        LeakReport {
            table: self.label,
            live: self.len(),
            reserved: self.reserved_len(),
        }
    }

    /// Ends the table's life and fails if anything is still alive.
    ///
    /// # Errors
    /// `ATL-HANDLE-0003` if any slot still holds a value or is reserved.
    pub fn finish(self) -> Result<()> {
        let report = self.leak_report();
        if report.is_clean() {
            Ok(())
        } else {
            Err(err!(
                LEAKED,
                table = report.table,
                live = report.live,
                reserved = report.reserved
            ))
        }
    }
}

#[cfg(test)]
#[path = "concurrent_tests.rs"]
mod tests;
