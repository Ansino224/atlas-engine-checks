//! A bounded queue between one writer and one reader on different threads (AU-P1): the sound
//! commands from the game thread to the audio thread, and the voices that come back.
//!
//! Safe Rust, like [`SampleRing`](crate::SampleRing): a power-of-two array of slots and two
//! counters, written with release and read with acquire, so a value is in its slot before the
//! reader can see its count. A slot is a `Mutex<Option<T>>` only to move a value of any type
//! without `unsafe`: the counters give each slot to one side at a time, so its lock is never
//! contended (`try_lock`, an atomic exchange, never a wait). Neither side blocks or allocates
//! after the ring is made; a full ring hands the value back to the writer.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

/// The slots and the counters both sides share.
struct Shared<T> {
    slots: Box<[Mutex<Option<T>>]>,
    /// Values written since the start (wrapping).
    written: AtomicUsize,
    /// Values read since the start (wrapping).
    read: AtomicUsize,
}

impl<T> Shared<T> {
    fn len(&self) -> usize {
        let read = self.read.load(Ordering::Acquire);
        self.written.load(Ordering::Acquire).wrapping_sub(read)
    }

    /// The slot of count `at`, locked; `None` only if the counters were broken (never).
    fn slot(&self, at: usize) -> Option<MutexGuard<'_, Option<T>>> {
        match self.slots[at & (self.slots.len() - 1)].try_lock() {
            Ok(guard) => Some(guard),
            // A panic while a slot was held leaves a value that is still whole.
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }
}

/// The writing side of a ring.
pub struct RingSender<T>(Arc<Shared<T>>);

/// The reading side of a ring.
pub struct RingReceiver<T>(Arc<Shared<T>>);

impl<T> std::fmt::Debug for RingSender<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RingSender")
            .field("len", &self.len())
            .field("capacity", &self.capacity())
            .finish()
    }
}

impl<T> std::fmt::Debug for RingReceiver<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RingReceiver")
            .field("len", &self.len())
            .finish()
    }
}

/// A ring of at least `capacity` values (rounded up to a power of two, at least 2), as its
/// two sides.
#[must_use]
pub fn command_ring<T>(capacity: usize) -> (RingSender<T>, RingReceiver<T>) {
    let slots = (0..capacity.max(2).next_power_of_two())
        .map(|_| Mutex::new(None))
        .collect();
    let shared = Arc::new(Shared {
        slots,
        written: AtomicUsize::new(0),
        read: AtomicUsize::new(0),
    });
    (RingSender(Arc::clone(&shared)), RingReceiver(shared))
}

impl<T> RingSender<T> {
    /// Adds a value; a full ring gives it back.
    ///
    /// # Errors
    /// The value itself when the ring is full.
    pub fn push(&self, value: T) -> Result<(), T> {
        let shared = &*self.0;
        let written = shared.written.load(Ordering::Relaxed);
        let read = shared.read.load(Ordering::Acquire);
        if written.wrapping_sub(read) >= shared.slots.len() {
            return Err(value);
        }
        let Some(mut slot) = shared.slot(written) else {
            return Err(value);
        };
        *slot = Some(value);
        drop(slot);
        shared
            .written
            .store(written.wrapping_add(1), Ordering::Release);
        Ok(())
    }

    /// Values waiting to be read.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether no value waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Values the ring holds at most.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.0.slots.len()
    }
}

impl<T> RingReceiver<T> {
    /// Takes the oldest value; `None` when the ring is empty.
    pub fn pop(&self) -> Option<T> {
        let shared = &*self.0;
        let read = shared.read.load(Ordering::Relaxed);
        let written = shared.written.load(Ordering::Acquire);
        if read == written {
            return None;
        }
        let value = shared.slot(read)?.take();
        shared.read.store(read.wrapping_add(1), Ordering::Release);
        value
    }

    /// Values waiting to be read.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether no value waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
