//! Fixed-step time with interpolation.

use crate::{AtlasError, Result, SimDuration};

// tunable: time.max_steps_per_advance (planned)
const MAX_STEPS_PER_ADVANCE: u32 = 8;

/// Fixed-step clock: accumulates real time and decides how many simulation steps to run.
#[derive(Clone, Debug)]
pub struct FixedTime {
    rate_hz: u32,
    step: f64,
    accumulator: f64,
    ticks: u64,
}

impl FixedTime {
    /// Creates a clock with the given rate in steps per second.
    ///
    /// # Errors
    /// Returns `InvalidArgument` if `rate_hz` is 0.
    pub fn new(rate_hz: u32) -> Result<Self> {
        if rate_hz == 0 {
            return Err(AtlasError::InvalidArgument("fixed rate must be > 0".into()));
        }
        Ok(Self {
            rate_hz,
            step: 1.0 / f64::from(rate_hz),
            accumulator: 0.0,
            ticks: 0,
        })
    }

    /// Returns the duration of one step in seconds.
    #[must_use]
    pub fn dt(&self) -> f64 {
        self.step
    }

    /// Returns when step `step` begins, counted from the beginning of step 0 and rounded down to
    /// a count; `None` past 414 years. It is worked out from the number of the step, so it never
    /// drifts, at any rate.
    #[must_use]
    pub fn start_of(&self, step: u64) -> Option<SimDuration> {
        let counts = i128::from(step) * i128::from(SimDuration::PER_SECOND);
        i64::try_from(counts / i128::from(self.rate_hz))
            .ok()
            .map(SimDuration::from_counts)
    }

    /// Returns the length of step `step`: from its beginning to that of the next.
    ///
    /// At a rate that divides [`SimDuration::PER_SECOND`] every step is the same and its seconds
    /// have the bits of [`FixedTime::dt`]; at another (165) it changes by one count now and then,
    /// so the steps always add up to the time that passed.
    #[must_use]
    pub fn length_of(&self, step: u64) -> Option<SimDuration> {
        let end = self.start_of(step.checked_add(1)?)?;
        end.checked_sub(self.start_of(step)?)
    }

    /// Returns the first step that begins at or after `time` (step 0 for a time before it):
    /// where a wait ends. `None` when its number does not fit.
    #[must_use]
    pub fn step_at(&self, time: SimDuration) -> Option<u64> {
        let counts = i128::from(time.counts()) * i128::from(self.rate_hz);
        let per_second = i128::from(SimDuration::PER_SECOND);
        u64::try_from((counts + per_second - 1).div_euclid(per_second).max(0)).ok()
    }

    /// Returns the number of steps executed so far.
    #[must_use]
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    /// Returns the fraction of the next step already accumulated, in `[0, 1]`, for render
    /// interpolation.
    #[must_use]
    pub fn alpha(&self) -> f64 {
        self.accumulator / self.step
    }

    /// Adds real time and returns how many steps to run (at most 8 per call; leftover time
    /// from a huge jump is discarded). Non-finite or negative values are ignored.
    pub fn advance(&mut self, real_dt: f64) -> u32 {
        if real_dt.is_finite() && real_dt > 0.0 {
            self.accumulator += real_dt;
        }
        let mut steps = 0;
        while self.accumulator >= self.step && steps < MAX_STEPS_PER_ADVANCE {
            self.accumulator -= self.step;
            steps += 1;
        }
        if steps == MAX_STEPS_PER_ADVANCE {
            self.accumulator %= self.step;
        }
        steps
    }

    pub(crate) fn mark_tick(&mut self) {
        self.ticks += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::FixedTime;

    #[test]
    fn rejects_zero_rate() {
        assert!(FixedTime::new(0).is_err());
    }

    #[test]
    fn advance_runs_whole_steps_and_keeps_remainder() {
        let mut t = FixedTime::new(64).unwrap();
        assert_eq!(t.advance(2.5 / 64.0), 2);
        assert!((t.alpha() - 0.5).abs() < 1e-12);
        assert_eq!(t.advance(0.5 / 64.0), 1);
        assert!(t.alpha().abs() < 1e-12);
    }

    #[test]
    fn huge_jump_is_clamped() {
        let mut t = FixedTime::new(64).unwrap();
        assert_eq!(t.advance(10.0), 8);
        assert!(t.alpha() <= 1.0);
        assert_eq!(t.advance(0.0), 0);
    }

    #[test]
    fn invalid_deltas_are_ignored() {
        let mut t = FixedTime::new(64).unwrap();
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
            assert_eq!(t.advance(bad), 0);
        }
        assert!(t.alpha().abs() < 1e-12);
    }

    #[test]
    fn dt_matches_rate() {
        assert!((FixedTime::new(64).unwrap().dt() - 1.0 / 64.0).abs() < 1e-15);
    }
}
