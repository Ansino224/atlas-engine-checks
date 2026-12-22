//! Scripted input and the fixed clock: the input of a test is a list of action events by tick,
//! in the project's input actions (not raw keys, so a test survives a rebinding), turned into a
//! recording the run replays.

use std::collections::BTreeMap;

use atlas_core::Result;
use atlas_input::{ActionSample, TickInput};
use atlas_replay::{Recorder, Recording};
use atlas_runtime::RunValues;

use crate::scenario::InputValue;

/// The clock of a test run: a fixed tick rate, never the wall clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedClock {
    /// Ticks per second.
    pub rate_hz: u32,
}

impl FixedClock {
    /// The clock of a run of a project that sets no rate (`atlas_runtime::project::RATE_HZ`); that
    /// of a run is `FixedClock { rate_hz: run.values().rate_hz }`.
    #[must_use]
    pub fn run() -> Self {
        Self {
            rate_hz: atlas_runtime::project::RATE_HZ,
        }
    }

    /// Seconds of one tick.
    #[must_use]
    pub fn dt(self) -> f64 {
        1.0 / f64::from(self.rate_hz.max(1))
    }

    /// Simulated seconds of `ticks` ticks.
    #[must_use]
    pub fn seconds(self, ticks: u64) -> f64 {
        ticks as f64 * self.dt()
    }
}

/// Action events by tick: each holds its action at a value from its tick until the next event
/// of the same action.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputScript {
    events: Vec<(u64, String, InputValue)>,
}

impl InputScript {
    /// An empty script: every action at rest.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Holds `action` at `value` from `tick` on (events at one tick apply in the order given).
    pub fn set(&mut self, tick: u64, action: &str, value: InputValue) -> &mut Self {
        self.events.push((tick, action.to_owned(), value));
        self
    }

    /// The recording of the first `ticks` ticks of the script at the default seed and rate of a
    /// project, for `ProjectRun::replay`.
    ///
    /// # Errors
    /// The recorder's error (a tick recorded out of order).
    pub fn recording(&self, ticks: u64) -> Result<Recording> {
        let d = RunValues::default();
        self.recording_at(ticks, d.seed, d.rate_hz)
    }

    /// [`InputScript::recording`] for a run of `seed` at `rate_hz` ticks a second
    /// (`ProjectRun::values`).
    ///
    /// # Errors
    /// The recorder's error (a tick recorded out of order).
    pub fn recording_at(&self, ticks: u64, seed: u64, rate_hz: u32) -> Result<Recording> {
        let mut recorder = Recorder::new(seed, rate_hz);
        let mut held: BTreeMap<&str, InputValue> = BTreeMap::new();
        let mut was_down: BTreeMap<&str, bool> = BTreeMap::new();
        let mut events: Vec<&(u64, String, InputValue)> = self.events.iter().collect();
        events.sort_by_key(|event| event.0);
        let mut next = 0;
        for tick in 0..ticks {
            while let Some((at, action, value)) = events.get(next).copied() {
                if *at > tick {
                    break;
                }
                held.insert(action, *value);
                next += 1;
            }
            let mut input = TickInput::new(tick);
            for (&action, value) in &held {
                match *value {
                    InputValue::Vector(xy) => {
                        if xy != [0.0, 0.0] {
                            input.vectors.insert(action.to_owned(), xy);
                        }
                    }
                    InputValue::Button(v) => {
                        let down = v != 0.0;
                        let before = was_down.insert(action, down).unwrap_or(false);
                        let sample = ActionSample {
                            value: v,
                            down,
                            pressed: down && !before,
                            released: !down && before,
                        };
                        if !sample.is_rest() {
                            input.actions.insert(action.to_owned(), sample);
                        }
                    }
                }
            }
            recorder.tick_input(&input)?;
        }
        Ok(recorder.finish())
    }
}
