//! The input of a project run: feeding it, remapping it, recording it and replaying it; and the
//! camera the run draws through.

use atlas_camera::CameraState;
use atlas_core::{err, Result};
use atlas_input::Input;
use atlas_platform::InputState;
use atlas_replay::errors::CONFIG_MISMATCH;
use atlas_replay::{Recorder, Recording};

use crate::project::{InputFeed, ProjectRun, RATE_HZ, RUN_SEED};
use crate::ActiveCamera;

impl ProjectRun {
    /// Gives the input the raw input of a frame (call it once per frame, before the ticks of the
    /// frame). A replaying run ignores it: its input comes from the recording.
    pub fn feed(&mut self, raw: &InputState) {
        if let InputFeed::Live(input) = &mut self.input {
            input.update(raw);
        }
    }

    /// The project's input, to remap it at run time (`Input::rebind`) or switch its contexts;
    /// `None` while the run replays a recording.
    pub fn input_mut(&mut self) -> Option<&mut Input> {
        match &mut self.input {
            InputFeed::Live(input) => Some(input),
            InputFeed::Replay(_) => None,
        }
    }

    /// Starts recording the input of every tick from the next one on (a replay starts from tick
    /// 0, so start before the first tick). A recording in progress starts again.
    pub fn record(&mut self) {
        self.recorder = Some(Recorder::new(RUN_SEED, RATE_HZ));
    }

    /// Ends the recording and returns it (`None` when none was started).
    pub fn take_recording(&mut self) -> Option<Recording> {
        self.recorder.take().map(Recorder::finish)
    }

    /// Makes the input of every tick the recorded one (call it before the first tick): the run
    /// then gives its systems the input the recorded run gave them, so the same project gives
    /// the same world.
    ///
    /// # Errors
    /// `ATL-REPLAY-0005` when the recording was made at another seed or rate;
    /// `ATL-REPLAY-0004` when its inputs are not tick inputs.
    pub fn replay(&mut self, recording: &Recording) -> Result<()> {
        if recording.seed != RUN_SEED || recording.rate_hz != RATE_HZ {
            return Err(err!(
                CONFIG_MISMATCH,
                recorded = format!("seed {} at {} Hz", recording.seed, recording.rate_hz),
                actual = format!("seed {RUN_SEED} at {RATE_HZ} Hz")
            ));
        }
        // A reload is an input event of its own (`{ reload: [...] }`, feature `live-reload`):
        // it is not a tick input, and a build without live reload says it cannot repeat it.
        let mut inputs = recording.clone();
        inputs.inputs.retain(|e| e.value.field("reload").is_none());
        #[cfg(feature = "live-reload")]
        self.live.replay(
            recording
                .inputs
                .iter()
                .filter_map(|e| Some((e.tick, crate::live::recorded(&e.value)?)))
                .collect(),
        );
        #[cfg(not(feature = "live-reload"))]
        if let Some(e) = recording
            .inputs
            .iter()
            .find(|e| e.value.field("reload").is_some())
        {
            self.pending.push(format!(
                "atlas run: warning: the recording reloads files from tick {}; this build has \
                 no live reload, so the replay runs the files as they were at load",
                e.tick
            ));
        }
        self.input = InputFeed::Replay(inputs.tick_inputs()?);
        Ok(())
    }

    /// The camera the run draws through, as of the last tick (`None` before the first tick or
    /// while the scene has no camera).
    #[must_use]
    pub fn active_camera(&self) -> Option<CameraState> {
        self.host
            .sim()
            .resources
            .get::<ActiveCamera>()
            .and_then(|active| active.0)
    }
}
