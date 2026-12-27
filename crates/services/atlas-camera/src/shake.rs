//! Shake: a seeded offset that fades out over a number of ticks. It is a pure function of the
//! seed and the tick, so a simulation gives the same shake on every machine and in a replay.

use atlas_math::{CounterRng, Real, Vec3};

/// One shake of the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shake {
    /// The largest offset on each axis at the start, in world units.
    pub amplitude: Real,
    /// How many ticks it lasts; the offset fades linearly to zero over them.
    pub ticks: u64,
    /// The seed of its noise.
    pub seed: u64,
}

impl Shake {
    /// The offset `tick` ticks after the shake started: on each axis a value in
    /// `[-amplitude, amplitude)` times the fade `1 - tick / ticks`; zero from `ticks` on.
    #[must_use]
    pub fn offset(&self, tick: u64) -> Vec3 {
        if tick >= self.ticks {
            return Vec3::ZERO;
        }
        let fade = 1.0 - tick as Real / self.ticks as Real;
        let rng = CounterRng::new(self.seed);
        let axis =
            |stream: u64| ((rng.f64(stream, tick) * 2.0 - 1.0) as Real) * self.amplitude * fade;
        Vec3::new(axis(0), axis(1), axis(2))
    }
}
