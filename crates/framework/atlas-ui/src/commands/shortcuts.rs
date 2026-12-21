//! The shortcut dispatcher: key events become commands through a [`BindingTable`]. A first chord
//! that starts a longer sequence is held as pending until the next chord or the timeout; time is
//! an input (milliseconds of the input clock), never read from the wall clock.

use super::bindings::{BindingTable, Resolution};
use super::chord::{Chord, CodeMap};
use super::when::Context;
use crate::input::KeyEvent;

/// How long the second chord of a sequence may take, in milliseconds.
pub const DEFAULT_TIMEOUT_MS: u64 = 1500; // fixed: the usual two-step chord window of editors

/// What a key event did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyOutcome {
    /// Run this command.
    Run(String),
    /// The chord starts a sequence: the next chord decides.
    Pending,
    /// The chord did not complete the pending sequence; the sequence is dropped and the chord is
    /// consumed.
    Cancelled,
    /// Nothing is bound: the event is for someone else.
    Unbound,
}

/// The shortcut state of one surface.
#[derive(Clone, Debug)]
pub struct Shortcuts {
    /// The bindings.
    pub table: BindingTable,
    /// The physical key codes of the host.
    pub codes: CodeMap,
    timeout_ms: u64,
    pending: Option<(Chord, u64)>,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self::new()
    }
}

impl Shortcuts {
    /// An empty table with the default timeout.
    #[must_use]
    pub fn new() -> Self {
        Self {
            table: BindingTable::new(),
            codes: CodeMap::new(),
            timeout_ms: DEFAULT_TIMEOUT_MS,
            pending: None,
        }
    }

    /// The timeout of a sequence.
    #[must_use]
    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }

    /// Sets the timeout of a sequence.
    pub fn set_timeout_ms(&mut self, ms: u64) {
        self.timeout_ms = ms;
    }

    /// The first chord still waiting for its second at `now`.
    #[must_use]
    pub fn pending(&self, now_ms: u64) -> Option<Chord> {
        self.pending
            .filter(|(_, deadline)| now_ms < *deadline)
            .map(|(c, _)| c)
    }

    /// Drops a pending chord whose time is over; true when one was dropped.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        if self.pending.is_some_and(|(_, d)| now_ms >= d) {
            self.pending = None;
            return true;
        }
        false
    }

    /// Handles a key event at an input time.
    pub fn key(&mut self, event: &KeyEvent, ctx: &Context, now_ms: u64) -> KeyOutcome {
        if !event.pressed {
            return KeyOutcome::Unbound;
        }
        self.tick(now_ms);
        let chord = Chord::from_event(event, &self.codes);
        if let Some((first, _)) = self.pending.take() {
            return match self.table.resolve(&[first, chord], ctx) {
                Resolution::Run(c) => KeyOutcome::Run(c.to_owned()),
                _ => KeyOutcome::Cancelled,
            };
        }
        match self.table.resolve(&[chord], ctx) {
            Resolution::Run(c) => KeyOutcome::Run(c.to_owned()),
            Resolution::Prefix => {
                self.pending = Some((chord, now_ms.saturating_add(self.timeout_ms)));
                KeyOutcome::Pending
            }
            Resolution::None => KeyOutcome::Unbound,
        }
    }
}
