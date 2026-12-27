//! The budget of a device recovery (L-rhi-08, runtime robustness RR-16): how often a lost
//! device is made again, and when the run gives up with `ATL-RHI-0010`. The hosts (the game
//! window, the Studio window, the Studio's Game view) share it, so they end on the same rule.

use std::time::{Duration, Instant};

use atlas_core::{err, AtlasError, Result};

use crate::errors::DEVICE_LOST;

/// Losses within [`LOSS_WINDOW`] that end the run: a device that keeps being lost is not made
/// again forever.
// fixed: runtime robustness section 4, "three losses within 60 s: message and exit 1"
pub const LOSSES_IN_A_MINUTE: usize = 3;

/// The window [`LOSSES_IN_A_MINUTE`] counts in.
// fixed: runtime robustness section 4 (60 s)
pub const LOSS_WINDOW: Duration = Duration::from_mins(1);

/// Failed tries to make the device again, in a row, that end the run.
// fixed: with the waits of `FIRST_WAIT` doubling, the last try is about 4 s after the loss, past
// the 2 s a Windows driver reset (TDR) takes by default
pub const RECREATE_TRIES: u32 = 5;

/// The wait after the first failed try; each further failure doubles it.
// fixed: a quarter of a second, so the first tries are quick and the last waits out a reset
const FIRST_WAIT: Duration = Duration::from_millis(250);

/// Counts device losses and the tries to make the device again.
#[derive(Clone, Debug, Default)]
pub struct DeviceRecovery {
    /// When the recent losses happened (only those within [`LOSS_WINDOW`] of the newest).
    losses: Vec<Instant>,
    /// Failed tries since the last loss.
    failed: u32,
    /// No try before this instant.
    next_try: Option<Instant>,
}

impl DeviceRecovery {
    /// A budget with no loss yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The device was lost at `now` for `reason`.
    ///
    /// # Errors
    /// `ATL-RHI-0010` when this is the [`LOSSES_IN_A_MINUTE`]th loss within [`LOSS_WINDOW`].
    pub fn lost(&mut self, now: Instant, reason: &str) -> Result<()> {
        self.losses
            .retain(|at| now.saturating_duration_since(*at) < LOSS_WINDOW);
        self.losses.push(now);
        self.failed = 0;
        self.next_try = None;
        if self.losses.len() >= LOSSES_IN_A_MINUTE {
            return Err(err!(
                DEVICE_LOST,
                reason = format!(
                    "{reason}; it was lost {} times within {} s",
                    self.losses.len(),
                    LOSS_WINDOW.as_secs()
                )
            ));
        }
        Ok(())
    }

    /// Whether a try to make the device again is due at `now`.
    #[must_use]
    pub fn may_try(&self, now: Instant) -> bool {
        self.next_try.is_none_or(|at| now >= at)
    }

    /// A try at `now` failed with `error`.
    ///
    /// # Errors
    /// `ATL-RHI-0010`, naming `error`, after [`RECREATE_TRIES`] failed tries in a row.
    pub fn failed(&mut self, now: Instant, error: &AtlasError) -> Result<()> {
        self.failed += 1;
        if self.failed >= RECREATE_TRIES {
            return Err(err!(
                DEVICE_LOST,
                reason = format!(
                    "it could not be made again after {} tries: {error}",
                    self.failed
                )
            ));
        }
        self.next_try = Some(now + FIRST_WAIT * 2_u32.pow(self.failed - 1));
        Ok(())
    }

    /// The device was made again: the next loss starts its tries afresh.
    pub fn recovered(&mut self) {
        self.failed = 0;
        self.next_try = None;
    }
}
