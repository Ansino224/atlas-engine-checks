//! A wait-free ring of samples between one writer (the game thread) and one reader (the
//! device's thread), in safe Rust: each slot is an `AtomicU32` holding the bits of an `f32`,
//! and the two counters are published with release and read with acquire, so a sample is
//! written before the reader can see its count. Neither side ever blocks or allocates.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// A single-writer, single-reader ring of `f32` samples.
#[derive(Debug)]
pub struct SampleRing {
    slots: Box<[AtomicU32]>,
    /// Samples written since the start (wrapping).
    written: AtomicUsize,
    /// Samples read since the start (wrapping).
    read: AtomicUsize,
}

impl SampleRing {
    /// A ring of at least `capacity` samples (rounded up to a power of two, so the wrapping
    /// counters index it correctly even after they wrap on a 32-bit machine).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            slots: (0..capacity.max(1).next_power_of_two())
                .map(|_| AtomicU32::new(0))
                .collect(),
            written: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        }
    }

    /// Samples the ring holds at most.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// Samples waiting to be read.
    #[must_use]
    pub fn len(&self) -> usize {
        let read = self.read.load(Ordering::Acquire);
        self.written.load(Ordering::Acquire).wrapping_sub(read)
    }

    /// Whether no sample is waiting.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Adds a sample (the writer side); `false` when the ring is full.
    pub fn push(&self, sample: f32) -> bool {
        let written = self.written.load(Ordering::Relaxed);
        let read = self.read.load(Ordering::Acquire);
        if written.wrapping_sub(read) >= self.slots.len() {
            return false;
        }
        self.slots[written & (self.slots.len() - 1)].store(sample.to_bits(), Ordering::Relaxed);
        self.written
            .store(written.wrapping_add(1), Ordering::Release);
        true
    }

    /// Takes the oldest sample (the reader side); `None` when the ring is empty.
    pub fn pop(&self) -> Option<f32> {
        let read = self.read.load(Ordering::Relaxed);
        let written = self.written.load(Ordering::Acquire);
        if read == written {
            return None;
        }
        let bits = self.slots[read & (self.slots.len() - 1)].load(Ordering::Relaxed);
        self.read.store(read.wrapping_add(1), Ordering::Release);
        Some(f32::from_bits(bits))
    }
}
