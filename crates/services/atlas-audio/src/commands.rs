//! Sounds started from code (L-audio-07): a list of commands that systems and scripts write
//! during a tick (the `SoundCommands` resource of a project run) and the run applies in order
//! after the tick. A handle is given when the play is written, from a counter that only grows,
//! so the same ticks give the same handles and, applied to the mixer, the same mix in a replay.
//! Values are checked when the run applies them: a bad one is a diagnostic, not a panic.

use atlas_math::Vec3;

use crate::Bus;

/// The handle of a sound started from code: the number of its play in the run, from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SoundHandle(pub u64);

/// Distance within which a spatial sound started from code is heard, by default.
pub const DEFAULT_RANGE: f32 = 20.0; // fixed: the default range of an AudioSource

/// How a sound started from code plays.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundPlay {
    /// The sound file, relative to the project (`sounds/door.wav`), or a sound asset
    /// (`sounds/steps.atl`).
    pub sound: String,
    /// Gain, 0 and up.
    pub volume: f32,
    /// Speed: 1 as recorded, 2 an octave up.
    pub pitch: f32,
    /// The bus it plays through.
    pub bus: Bus,
    /// Starts again when it ends.
    pub looping: bool,
    /// Where it sounds from (heard within `range`); `None` plays it as it is.
    pub position: Option<Vec3>,
    /// Distance at which a spatial sound is no longer heard.
    pub range: f32,
}

impl SoundPlay {
    /// `sound` at full volume and pitch 1, on the effects bus, once, not spatial.
    #[must_use]
    pub fn new(sound: impl Into<String>) -> Self {
        Self {
            sound: sound.into(),
            volume: 1.0,
            pitch: 1.0,
            bus: Bus::Effects,
            looping: false,
            position: None,
            range: DEFAULT_RANGE,
        }
    }

    /// Plays it again each time it ends.
    #[must_use]
    pub fn looping(mut self, looping: bool) -> Self {
        self.looping = looping;
        self
    }

    /// Plays it from `position` in the world.
    #[must_use]
    pub fn at(mut self, position: Vec3) -> Self {
        self.position = Some(position);
        self
    }
}

/// One command of the list.
#[derive(Clone, Debug, PartialEq)]
pub enum SoundCommand {
    /// Start a sound with this handle.
    Play(SoundHandle, SoundPlay),
    /// Stop it.
    Stop(SoundHandle),
    /// Set its volume.
    Volume(SoundHandle, f32),
    /// Set its pitch.
    Pitch(SoundHandle, f32),
    /// Move it (a sound that is not spatial is unchanged).
    Position(SoundHandle, Vec3),
    /// Move it to another bus.
    Bus(SoundHandle, Bus),
}

/// The commands of the tick, in the order they were written, and the handle counter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundCommands {
    last: u64,
    list: Vec<SoundCommand>,
}

impl SoundCommands {
    /// The next handle (a script call reserves it before its play is known to end well).
    pub fn reserve(&mut self) -> SoundHandle {
        self.last += 1;
        SoundHandle(self.last)
    }

    /// The last handle given; handle 0 before the first one.
    #[must_use]
    pub fn last(&self) -> SoundHandle {
        SoundHandle(self.last)
    }

    /// Adds a command.
    pub fn push(&mut self, command: SoundCommand) {
        self.list.push(command);
    }

    /// Starts a sound after this tick; returns its handle.
    pub fn play(&mut self, play: SoundPlay) -> SoundHandle {
        let handle = self.reserve();
        self.push(SoundCommand::Play(handle, play));
        handle
    }

    /// Stops a sound.
    pub fn stop(&mut self, handle: SoundHandle) {
        self.push(SoundCommand::Stop(handle));
    }

    /// Sets the volume of a sound.
    pub fn set_volume(&mut self, handle: SoundHandle, volume: f32) {
        self.push(SoundCommand::Volume(handle, volume));
    }

    /// Sets the pitch of a sound.
    pub fn set_pitch(&mut self, handle: SoundHandle, pitch: f32) {
        self.push(SoundCommand::Pitch(handle, pitch));
    }

    /// Moves a spatial sound.
    pub fn set_position(&mut self, handle: SoundHandle, position: Vec3) {
        self.push(SoundCommand::Position(handle, position));
    }

    /// Moves a sound to another bus.
    pub fn set_bus(&mut self, handle: SoundHandle, bus: Bus) {
        self.push(SoundCommand::Bus(handle, bus));
    }

    /// Whether no command waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Forgets the waiting commands and counts on from the handle `last`.
    pub(crate) fn rewind(&mut self, last: SoundHandle) {
        self.last = last.0;
        self.list.clear();
    }

    /// The waiting commands, oldest first; the list is left empty (the handles count on).
    pub fn take(&mut self) -> Vec<SoundCommand> {
        std::mem::take(&mut self.list)
    }
}
