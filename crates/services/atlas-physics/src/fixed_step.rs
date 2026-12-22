//! The fixed-step driver: turns frame time into whole physics steps, caps how many one frame may
//! run (a slow frame must not make the next one slower), and reports the time it dropped.

use atlas_core::{err, Result};
use atlas_math::Real;

use crate::errors::INVALID_VALUE;
use crate::PhysicsBackend;

/// What one frame of the driver decided.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Advance {
    /// Steps to run this frame (at most the cap).
    pub steps: u32,
    /// Simulated time dropped because the cap was reached (s); 0 when nothing was dropped.
    pub lost_time: Real,
    /// How far the leftover time is into the next step, 0 to 1 (for interpolated drawing).
    pub alpha: Real,
}

/// What [`FixedStep::run`] did in one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameReport {
    /// The driver's decision.
    pub advance: Advance,
    /// A step of this frame went past the world's limits.
    pub overflow: bool,
}

/// The part of a step below which the accumulated time still counts the step as due: 0 in f64,
/// where the sum of frame times is exact enough; `1e-4` with `precision-f32`, whose rounding of
/// a second of frames lands a hair under the boundary and would carry a whole step to the next
/// frame (L-physics-06).
// fixed: one value per precision; the f64 one keeps the plain floor
const BOUNDARY_SLACK: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
    0.0
} else {
    1e-4
};

/// Accumulates frame time and hands out fixed steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FixedStep {
    max_steps: u16,
    accumulator: Real,
}

impl FixedStep {
    /// A driver that runs at most `max_steps` steps per frame.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` when `max_steps` is 0.
    pub fn new(max_steps: u16) -> Result<Self> {
        if max_steps == 0 {
            return Err(err!(INVALID_VALUE, what = "catch-up cap of 0 steps"));
        }
        Ok(Self {
            max_steps,
            accumulator: 0.0,
        })
    }

    /// The most steps one frame may run.
    pub fn max_steps(&self) -> u16 {
        self.max_steps
    }

    /// Time carried to the next frame (s), always less than one step.
    pub fn leftover(&self) -> Real {
        self.accumulator
    }

    /// Adds `frame_time` and returns how many steps of `dt` are due, capped.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` for a negative or non-finite frame time or a step that is not positive.
    pub fn advance(&mut self, frame_time: Real, dt: Real) -> Result<Advance> {
        if !frame_time.is_finite() || frame_time < 0.0 {
            return Err(err!(INVALID_VALUE, what = "frame time"));
        }
        if !dt.is_finite() || dt <= 0.0 {
            return Err(err!(INVALID_VALUE, what = "time step"));
        }
        self.accumulator += frame_time;
        let due = (self.accumulator / dt + BOUNDARY_SLACK).floor();
        let steps = due.min(Real::from(self.max_steps));
        self.accumulator = (self.accumulator - due * dt).max(0.0);
        Ok(Advance {
            steps: steps as u32,
            lost_time: (due - steps) * dt,
            alpha: self.accumulator / dt,
        })
    }

    /// Advances `world` by the steps `frame_time` makes due, at the world's own step.
    ///
    /// # Errors
    /// The errors of [`FixedStep::advance`] and of the world's step.
    pub fn run(&mut self, world: &mut dyn PhysicsBackend, frame_time: Real) -> Result<FrameReport> {
        let advance = self.advance(frame_time, world.settings().dt)?;
        let mut overflow = false;
        for _ in 0..advance.steps {
            overflow |= world.step()?.overflow;
        }
        Ok(FrameReport { advance, overflow })
    }
}
