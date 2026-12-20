// fixed-constants: bound of the test perturbation
//! Perturbation: scheduling made deliberately awkward.
//!
//! Code that is meant to give the same result however the work is scheduled is only tested by
//! the schedules the scheduler happens to pick, which are usually the same few. A
//! [`Perturbation`] makes a [`JobSystem`](crate::JobSystem) pick unusual ones: chunks and tasks
//! started from the last instead of the first, or short pseudo-random pauses before each unit of
//! work that change which thread gets there first. What is defined to be ordered (the results
//! of `parallel_reduce`, the output positions of `parallel_map_into`) must not change; anything
//! that did depend on the usual order shows up as a different result.

/// How a job system schedules its work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Perturbation {
    /// The scheduler's own choice.
    #[default]
    None,
    /// Chunks and independent tasks are started from the last one.
    Reverse,
    /// A pause of a few microseconds, a pure function of this seed and the number of the unit,
    /// before every chunk and task.
    Delays(u64),
}

impl Perturbation {
    /// The longest pause [`Perturbation::Delays`] makes, in microseconds.
    pub const MAX_PAUSE_MICROS: u64 = 150;

    /// The pause before unit `unit` in microseconds (0 unless this is `Delays`).
    #[must_use]
    pub fn pause_micros(self, unit: u64) -> u64 {
        match self {
            Self::Delays(seed) => {
                // splitmix64 of the seed and the unit: a pure function, the same on every run.
                let mut z = seed ^ unit.wrapping_mul(0x9E37_79B9_7F4A_7C15);
                z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                (z ^ (z >> 31)) % (Self::MAX_PAUSE_MICROS + 1)
            }
            Self::None | Self::Reverse => 0,
        }
    }

    /// Whether work is started from the last unit.
    #[must_use]
    pub fn reversed(self) -> bool {
        self == Self::Reverse
    }

    /// Waits as the perturbation says before unit `unit`.
    pub(crate) fn before(self, unit: u64) {
        let micros = self.pause_micros(unit);
        if micros > 0 {
            std::thread::sleep(std::time::Duration::from_micros(micros));
        }
    }
}
