//! Latest-wins parameter blocks (AU-P1, audio-system section 5): the continuous values of the
//! mix (the listener, the bus gains, the gains and places of the voices) written by the game
//! thread once a tick and read by the audio thread at the start of a tick, without a queue.
//!
//! A triple buffer in safe Rust: three slots, one owned by the writer, one by the reader and one
//! in the middle, whose index (and a "fresh" bit) is one atomic. The writer fills its slot and
//! swaps it into the middle; the reader swaps the middle out when it is fresh. A value the
//! reader never took is replaced by the next one (latest wins); neither side waits, and a slot's
//! `Mutex` is only how safe Rust moves a slot between threads: it is never contended.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, TryLockError};

use atlas_math::Vec3;

use crate::mixer::VoiceId;
use crate::spatial::Listener;

/// The index bits of the middle slot.
const INDEX: usize = 0b11; // fixed: three slots
/// Set when the middle slot holds a value the reader has not taken.
const FRESH: usize = 0b100; // fixed: the bit above the index

/// The three slots and the middle index.
struct Triple<T> {
    slots: [Mutex<T>; 3],
    middle: AtomicUsize,
}

impl<T> Triple<T> {
    /// Runs `f` on slot `index` (never contended; a poisoned slot still holds a whole value).
    fn with<R>(&self, index: usize, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        match self.slots[index & INDEX].try_lock() {
            Ok(mut slot) => Some(f(&mut slot)),
            Err(TryLockError::Poisoned(poisoned)) => Some(f(&mut poisoned.into_inner())),
            Err(TryLockError::WouldBlock) => None,
        }
    }
}

/// The writing side of a parameter block.
pub struct ParamWriter<T> {
    shared: Arc<Triple<T>>,
    back: usize,
}

/// The reading side of a parameter block.
pub struct ParamReader<T> {
    shared: Arc<Triple<T>>,
    front: usize,
}

impl<T> std::fmt::Debug for ParamWriter<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParamWriter").finish_non_exhaustive()
    }
}

impl<T> std::fmt::Debug for ParamReader<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParamReader").finish_non_exhaustive()
    }
}

/// A parameter block whose three slots start as `initial`, as its two sides.
#[must_use]
pub fn param_block<T: Clone>(initial: &T) -> (ParamWriter<T>, ParamReader<T>) {
    let shared = Arc::new(Triple {
        slots: [
            Mutex::new(initial.clone()),
            Mutex::new(initial.clone()),
            Mutex::new(initial.clone()),
        ],
        middle: AtomicUsize::new(1),
    });
    let writer = ParamWriter {
        shared: Arc::clone(&shared),
        back: 0,
    };
    (writer, ParamReader { shared, front: 2 })
}

impl<T> ParamWriter<T> {
    /// Writes the writer's slot with `write` (it holds an older value: overwrite all of it) and
    /// makes it the latest.
    pub fn publish(&mut self, write: impl FnOnce(&mut T)) {
        let _ = self.shared.with(self.back, write);
        let old = self.shared.middle.swap(self.back | FRESH, Ordering::AcqRel);
        self.back = old & INDEX;
    }
}

impl<T> ParamReader<T> {
    /// Takes the latest value if one was published since the last call; `true` when it did.
    pub fn update(&mut self) -> bool {
        if self.shared.middle.load(Ordering::Acquire) & FRESH == 0 {
            return false;
        }
        let old = self.shared.middle.swap(self.front, Ordering::AcqRel);
        self.front = old & INDEX;
        true
    }

    /// Reads the value taken last (the initial one before any).
    pub fn read<R>(&self, read: impl FnOnce(&T) -> R) -> Option<R> {
        self.shared.with(self.front, |value| read(value))
    }
}

/// The continuous values of a voice for a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceParams {
    /// The voice.
    pub voice: VoiceId,
    /// Its gain, 0 and up.
    pub gain: f32,
    /// Where its emitter is (a voice without one is not moved).
    pub position: Option<Vec3>,
}

/// The continuous values of the mix for a tick: what a [`ParamWriter`] of the engine carries.
#[derive(Clone, Debug, PartialEq)]
pub struct MixParams {
    /// The listener.
    pub listener: Listener,
    /// The gains of the buses master, music and effects.
    pub bus_gains: [f32; 3],
    /// The voices whose gain or place is set this tick.
    pub voices: Vec<VoiceParams>,
}

impl Default for MixParams {
    /// The listener at the origin, every bus at gain 1, no voice.
    fn default() -> Self {
        Self {
            listener: Listener::default(),
            bus_gains: [1.0; 3],
            voices: Vec::new(),
        }
    }
}
