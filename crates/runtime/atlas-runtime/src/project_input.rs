//! The input of a project run: feeding it, remapping it, recording it and replaying it; and the
//! camera the run draws through.

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use atlas_camera::CameraState;
use atlas_core::{err, Result};
use atlas_input::Input;
use atlas_platform::InputState;
use atlas_replay::errors::CONFIG_MISMATCH;
use atlas_replay::{Recorder, Recording, MAX_RECORDING_BYTES};

use crate::project::{InputFeed, ProjectRun};
use crate::project_main::file_error;
#[cfg(feature = "saves")]
use crate::replay_slots::{self, SlotCopies};
use crate::scene_change;
use crate::ActiveCamera;

/// The seed and the ticks a second of the recording in the file `path`, for
/// [`Project::run_at`](crate::Project::run_at): what replays a recording gives them to the load,
/// so a project whose settings changed since replays its old recordings.
///
/// # Errors
/// `ATL-PROJECT-0005` when the file does not read; the errors of the recording.
pub fn recorded_values(path: &Path) -> Result<(u64, u32)> {
    let recording = read_recording(path)?;
    Ok((recording.seed, recording.rate_hz))
}

fn read_recording(path: &Path) -> Result<Recording> {
    let failed = |e: std::io::Error| file_error("read", path, &e);
    let file = File::open(path).map_err(failed)?;
    Recording::check_size(file.metadata().map_err(failed)?.len())?;
    let mut text = String::new();
    // Bounded again: a file can grow after it was asked.
    file.take(MAX_RECORDING_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(failed)?;
    Recording::from_atl(&text)
}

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
    /// 0, so start before the first tick). A recording in progress starts again. With the feature
    /// `saves` it also keeps what the run finds in the save slots and the saves, loads and deletes
    /// made between ticks (see [`ProjectRun::write_recording`]).
    pub fn record(&mut self) {
        self.recorder = Some(Recorder::new(self.values.seed, self.values.rate_hz));
        #[cfg(feature = "saves")]
        replay_slots::start_recording(self);
    }

    /// Ends the recording and returns it (`None` when none was started).
    pub fn take_recording(&mut self) -> Option<Recording> {
        let recording = self.recorder.take().map(Recorder::finish);
        #[cfg(feature = "saves")]
        if recording.is_some() {
            replay_slots::end_recording(self);
        }
        recording
    }

    /// Ends the recording and writes it to `path` as `.atl` text, with the save slots it read
    /// beside it in `<path>.slots/` (no folder when it read none); `false` when none was started.
    ///
    /// # Errors
    /// `ATL-PROJECT-0005` when the file cannot be written, `ATL-SAVE-0008` when a slot cannot; the
    /// errors of [`Recording::to_atl`]. The file is replaced whole or stays as it was.
    pub fn write_recording(&mut self, path: &Path) -> Result<bool> {
        let Some(recording) = self.take_recording() else {
            return Ok(false);
        };
        // Before anything is written: a recording that has no text leaves the old one whole.
        let text = recording.to_atl()?;
        // The slots first: a recording on disk has its copies.
        #[cfg(feature = "saves")]
        self.take_slot_copies().write(path)?;
        atlas_core::fs::write_atomically(path, text.as_bytes())
            .map_err(|e| file_error("write", path, &e))?;
        Ok(true)
    }

    /// [`ProjectRun::replay`] of the recording in the file `path`, with the save slots it kept
    /// beside it.
    ///
    /// # Errors
    /// `ATL-PROJECT-0005` when the file does not read; the errors of the recording and of
    /// [`ProjectRun::replay`].
    pub fn replay_file(&mut self, path: &Path) -> Result<()> {
        let recording = read_recording(path)?;
        #[cfg(feature = "saves")]
        {
            // The copies are slots of this project: up to its ceiling, not the default one.
            let service = self.host.sim().resources.get::<crate::saves::SaveService>();
            let ceiling = service.map_or(atlas_save::DEFAULT_MAX_SIZE, |s| s.slots.max_size());
            self.replay_with(&recording, SlotCopies::read(path, &recording, ceiling)?)
        }
        #[cfg(not(feature = "saves"))]
        self.replay(&recording)
    }

    /// Makes the input of every tick the recorded one (call it before the first tick): the run
    /// then gives its systems the input the recorded run gave them, so the same project gives
    /// the same world. With the feature `saves` the run saves to and loads from slots of its own,
    /// a temporary folder removed with it, never those of the project; they start empty.
    ///
    /// # Errors
    /// `ATL-REPLAY-0005` when the recording was made at another seed or rate than the run was
    /// loaded with (load it with [`recorded_values`] and `Project::run_at`);
    /// `ATL-REPLAY-0004` when its inputs are not tick inputs, or when it read a save slot (give
    /// the copies it kept: [`ProjectRun::replay_file`], or `replay_with`).
    pub fn replay(&mut self, recording: &Recording) -> Result<()> {
        #[cfg(feature = "saves")]
        return self.replay_with(recording, SlotCopies::default());
        #[cfg(not(feature = "saves"))]
        {
            let slot = |v: &atlas_reflect::Value| v.field("slot").is_some();
            let first = recording.inputs.iter().find(|e| slot(&e.value));
            self.replay_input(recording)?;
            if let Some(e) = first {
                self.pending.push(format!(
                    "atlas run: warning: the recording uses save slots from tick {}; this build \
                     has no saves, so the replay goes on without them",
                    e.tick
                ));
            }
            Ok(())
        }
    }

    /// [`ProjectRun::replay`] with the save slots the recorded run read
    /// ([`ProjectRun::take_slot_copies`]): each is put in its slot at the tick the run found it.
    ///
    /// # Errors
    /// Those of [`ProjectRun::replay`]; `ATL-REPLAY-0004` also for a copy that is missing or is
    /// not the one recorded; `ATL-SAVE-0008` when the temporary folder cannot be made. The run
    /// is as it was.
    #[cfg(feature = "saves")]
    pub fn replay_with(&mut self, recording: &Recording, copies: SlotCopies) -> Result<()> {
        let slots = replay_slots::SlotReplay::new(recording, copies)?;
        self.replay_input(recording)?;
        replay_slots::start(self, slots);
        Ok(())
    }

    /// Gives the ticks the input of `recording`, without its events about the save slots, and the
    /// changes of scene their ticks.
    fn replay_input(&mut self, recording: &Recording) -> Result<()> {
        let run = self.values;
        if recording.seed != run.seed || recording.rate_hz != run.rate_hz {
            return Err(err!(
                CONFIG_MISMATCH,
                recorded = format!("seed {} at {} Hz", recording.seed, recording.rate_hz),
                actual = format!("seed {} at {} Hz", run.seed, run.rate_hz)
            ));
        }
        // A reload is an input event of its own (`{ reload: [...] }`, feature `live-reload`):
        // it is not a tick input, and a build without live reload says it cannot repeat it.
        let mut inputs = recording.clone();
        let own = ["reload", "slot", "scene"];
        inputs
            .inputs
            .retain(|e| own.iter().all(|own| e.value.field(own).is_none()));
        let ticks = inputs.tick_inputs()?;
        let changes = recording.inputs.iter();
        let changes = changes.filter_map(|e| Some((e.tick, scene_change::recorded(&e.value)?)));
        self.scenes.replay(changes.collect());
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
        self.input = InputFeed::Replay(ticks);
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
