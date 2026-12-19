//! When autosave writes, by input time only (the host feeds the time of each frame; the library
//! never reads a clock). Design [studio-history-and-autosave](../../../../../docs/design/studio/studio-history-and-autosave.md)
//! section 3.2: the journal is flushed in batches (every `flush` of input time while records are
//! pending), and a snapshot of the unsaved documents is taken when there are changes and either
//! the person has been idle for `idle` or `interval` has passed since the last snapshot.

use std::time::Duration;

use super::settings::AutosaveSettings;

/// What is due after a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Due {
    /// Flush the journal to the disk.
    pub flush: bool,
    /// Take a snapshot of the unsaved documents (it empties the journal).
    pub photo: bool,
}

/// The autosave clock.
#[derive(Clone, Debug, Default)]
pub struct Schedule {
    since_photo: Duration,
    since_edit: Duration,
    since_flush: Duration,
    unflushed: bool,
    unphotographed: bool,
}

impl Schedule {
    /// A top-level change was journalled now.
    pub fn edited(&mut self) {
        if !self.unphotographed {
            // The interval counts from the first change the last snapshot does not hold.
            self.since_photo = Duration::ZERO;
        }
        self.since_edit = Duration::ZERO;
        self.unflushed = true;
        self.unphotographed = true;
    }

    /// `dt` of input time passed; what is due now. Due work is taken as done.
    pub fn advance(&mut self, dt: Duration, settings: &AutosaveSettings) -> Due {
        if self.unphotographed {
            self.since_photo = self.since_photo.saturating_add(dt);
        }
        self.since_edit = self.since_edit.saturating_add(dt);
        self.since_flush = self.since_flush.saturating_add(dt);
        let mut due = Due::default();
        if self.unphotographed
            && (self.since_edit >= settings.idle || self.since_photo >= settings.interval)
        {
            due.photo = true;
            self.unphotographed = false;
            self.unflushed = false;
            self.since_photo = Duration::ZERO;
            self.since_flush = Duration::ZERO;
            return due;
        }
        if self.unflushed && self.since_flush >= settings.flush {
            due.flush = true;
            self.unflushed = false;
            self.since_flush = Duration::ZERO;
        }
        due
    }

    /// Everything was written (a save, a snapshot taken outside the schedule).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}
