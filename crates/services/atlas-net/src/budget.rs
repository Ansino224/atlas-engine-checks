//! How many bytes a second a connection may send, and how that follows what is lost.

use std::time::Duration;

/// The bytes a second a connection may send when nobody says otherwise.
// fixed: the default of `bytes` in section 3.2 of the design; each connection takes its own
pub const DEFAULT_BYTES: u32 = 64_000;

/// Losses never take a connection below this many bytes a second.
// fixed: section 3.2 of the design
pub(crate) const LEAST_BYTES: u32 = 8_000;

/// What a second without many losses gives back.
// fixed: section 3.2 of the design
const GROWTH: u32 = 4_000;

/// One lost in this many is still accepted: 5 percent.
// fixed: section 3.2 of the design
const ACCEPTED: u32 = 20;

/// What a quiet connection saves up for later, in nanoseconds of its speed: a tenth of a second.
// fixed: three sends of 30 a second, so one that waited does not flood
const SAVED: i64 = 100_000_000;

// fixed: a unit
const NANOS: i64 = 1_000_000_000;

/// The budget of one connection.
#[derive(Debug)]
pub(crate) struct Budget {
    most: u32,
    rate: u32,
    /// Bytes times nanoseconds; below zero when the last datagram took more than there was.
    credit: i64,
    now: Duration,
    /// When the second being counted began.
    second: Duration,
    arrived: u32,
    lost: u32,
}

impl Budget {
    /// A budget that starts at its most, `bytes` a second and never less than [`LEAST_BYTES`].
    pub(crate) fn new(bytes: u32) -> Self {
        let most = bytes.max(LEAST_BYTES);
        Self {
            most,
            rate: most,
            credit: i64::from(most) * SAVED,
            now: Duration::ZERO,
            second: Duration::ZERO,
            arrived: 0,
            lost: 0,
        }
    }

    /// Bytes a second now.
    pub(crate) fn rate(&self) -> u32 {
        self.rate
    }

    /// Whether a datagram may leave. The last one may pass what is left; the next ones wait.
    pub(crate) fn open(&self) -> bool {
        self.credit > 0
    }

    pub(crate) fn spend(&mut self, bytes: usize) {
        let bytes = i64::try_from(bytes).unwrap_or(i64::MAX);
        self.credit = self.credit.saturating_sub(bytes.saturating_mul(NANOS));
    }

    pub(crate) fn arrived(&mut self) {
        self.arrived = self.arrived.saturating_add(1);
    }

    pub(crate) fn lost(&mut self) {
        self.lost = self.lost.saturating_add(1);
    }

    /// Moves the time on. A time before the last one changes nothing.
    pub(crate) fn advance(&mut self, now: Duration) {
        let passed = now.saturating_sub(self.now).min(Duration::from_secs(1));
        self.now = self.now.max(now);
        let earned = i64::from(self.rate) * passed.as_nanos() as i64;
        self.credit = (self.credit + earned).min(i64::from(self.rate) * SAVED);

        let mut seconds = now.saturating_sub(self.second).as_secs();
        if seconds == 0 {
            return;
        }
        self.second += Duration::from_secs(seconds);
        let told = self.arrived.saturating_add(self.lost);
        if self.lost.saturating_mul(ACCEPTED) > told {
            self.rate = (self.rate / 2).max(LEAST_BYTES);
            seconds -= 1;
        }
        let seconds = u32::try_from(seconds).unwrap_or(u32::MAX);
        let grown = self.rate.saturating_add(GROWTH.saturating_mul(seconds));
        self.rate = grown.min(self.most);
        self.arrived = 0;
        self.lost = 0;
    }
}
