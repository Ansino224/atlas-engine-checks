//! The game thread's side of the audio.
//!
//! - [`AudioDriver`] (AU-P1): sound commands stamped with their tick and sample, the continuous
//!   values of each tick, and the fence that commits a tick. It makes every voice here (its
//!   buffers, its clip resampled to the output rate), checks every value, and sends both
//!   through the command ring of `thread.rs`; the audio side only applies them. With the null or
//!   offline output the audio side runs on the caller's thread inside
//!   [`AudioDriver::end_tick`] (the same code, so a test or a headless run is deterministic);
//!   [`AudioDriver::run_on_thread`] moves it to its own thread with a device.
//! - [`AudioEngine`]: a mixer and its output on the caller's thread, called directly (offline
//!   renders, tools and the tests of the mixer).
//!
//! [`frames_for_tick`] turns ticks into frames with whole numbers only, so the frames of a run
//! do not drift and a run with the null or offline output mixes exactly the same frames on
//! every machine.

use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use atlas_core::{err, Result};
use atlas_math::Vec3;

use crate::at_rate::{source_at, AtRate};
use crate::clip::MIN_RATE;
use crate::command_ring::{command_ring, RingReceiver, RingSender};
use crate::errors::{INVALID_VALUE, UNKNOWN_VOICE};
use crate::mixer::{check_gain, check_params, check_pitch, MixStats, Mixer, MixerConfig, VoiceId};
use crate::output::AudioOutput;
use crate::params::{param_block, MixParams, ParamWriter, VoiceParams};
use crate::thread::TIME_BUCKETS;
use crate::thread::{spawn, AudioThread, Block, Command, Core, Retired, Shared, Stamped};
use crate::voice::Voice;
use crate::{Bus, Clip, Listener, PlayParams, Sound};

/// The frames that tick `tick` of a simulation at `tick_hz` covers at `rate`: the frames from
/// `floor(rate * tick / tick_hz)` up to `floor(rate * (tick + 1) / tick_hz)`; `0` when
/// `tick_hz` is 0.
#[must_use]
pub fn frames_for_tick(rate: u32, tick_hz: u32, tick: u64) -> usize {
    if tick_hz == 0 {
        return 0;
    }
    let at = |t: u64| u128::from(rate) * u128::from(t) / u128::from(tick_hz);
    (at(tick.saturating_add(1)) - at(tick)) as usize
}

/// What an engine has played.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EngineStats {
    /// Frames written to the output.
    pub frames: u64,
    /// The largest absolute sample written.
    pub peak: f32,
    /// Times the device found its buffer empty.
    pub underruns: u64,
    /// The mixer's voices.
    pub mix: MixStats,
    /// Commands applied after their sample was rendered (the game thread was late).
    pub late: u64,
    /// Blocks rendered past the committed ticks so the device would not run dry.
    pub stalls: u64,
    /// Times the command ring was full at a commit (the rest waited; nothing is lost).
    pub overflowed: u64,
    /// Parameter blocks replaced before the audio side read them.
    pub skipped: u64,
    /// Times an empty device was given the lead in silence.
    pub prerolls: u64,
    /// Voices dropped on the audio side because the return ring and list were full.
    pub freed: u64,
    /// Errors on the audio thread (a failed stream read or output).
    pub errors: u64,
}

/// A [`Mixer`] playing into an [`AudioOutput`] on the caller's thread, called directly (offline
/// renders and tools; a project run plays through an [`AudioDriver`]).
pub struct AudioEngine {
    mixer: Mixer,
    output: Box<dyn AudioOutput>,
    scratch: Vec<f32>,
    frames: u64,
    peak: f32,
}

impl std::fmt::Debug for AudioEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioEngine")
            .field("mixer", &self.mixer)
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

impl AudioEngine {
    /// An engine with the budget of `config` mixing at the rate of `output` (the rate of
    /// `config` is replaced by it).
    ///
    /// # Errors
    /// As `Mixer::new`.
    pub fn new(output: Box<dyn AudioOutput>, config: MixerConfig) -> Result<Self> {
        let config = MixerConfig {
            sample_rate: output.sample_rate(),
            ..config
        };
        Ok(Self {
            mixer: Mixer::new(config)?,
            output,
            scratch: Vec::new(),
            frames: 0,
            peak: 0.0,
        })
    }

    /// The mixer.
    #[must_use]
    pub fn mixer(&self) -> &Mixer {
        &self.mixer
    }

    /// The mixer, to play and change voices.
    pub fn mixer_mut(&mut self) -> &mut Mixer {
        &mut self.mixer
    }

    /// Plays into `output` from now on; the mixer follows its rate.
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for an output rate outside 8000 to 192000 Hz.
    pub fn set_output(&mut self, output: Box<dyn AudioOutput>) -> Result<()> {
        self.mixer.set_sample_rate(output.sample_rate())?;
        self.output = output;
        Ok(())
    }

    /// Mixes what the output wants after `due` frames of simulated time and writes it; returns
    /// the frames written.
    ///
    /// # Errors
    /// A failed read of a streamed voice; a failed output; `ATL-AUDIO-0003` when a re-opened
    /// device plays at a rate outside 8000 to 192000 Hz.
    pub fn advance(&mut self, due: usize) -> Result<usize> {
        let frames = self.output.frames_wanted(due);
        // A device opened again may play at another rate: the mixer follows it.
        let rate = self.output.sample_rate();
        if rate != self.mixer.sample_rate() {
            self.mixer.set_sample_rate(rate)?;
        }
        self.scratch.resize(frames * 2, 0.0);
        self.mixer.render(&mut self.scratch)?;
        self.peak = self
            .scratch
            .iter()
            .fold(self.peak, |peak, s| peak.max(s.abs()));
        self.output.write(&self.scratch)?;
        self.frames += frames as u64;
        Ok(frames)
    }

    /// What the output kept, for an output that keeps it (`OfflineOutput`).
    #[must_use]
    pub fn output_samples(&self) -> Option<&[f32]> {
        self.output.samples()
    }

    /// What the engine has played.
    #[must_use]
    pub fn stats(&self) -> EngineStats {
        EngineStats {
            frames: self.frames,
            peak: self.peak,
            underruns: self.output.underruns(),
            mix: self.mixer.stats(),
            ..EngineStats::default()
        }
    }
}

/// Commands the ring holds by default.
pub const COMMAND_RING: usize = 4096; // fixed: a tick of 500 plays per second is 9; room for a burst of thousands before the fence waits

/// How a driver is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriverConfig {
    /// The voice budget (its rate is replaced by the output's).
    pub mixer: MixerConfig,
    /// Ticks per second of the simulation that drives it (1 to 8000).
    pub tick_hz: u32,
    /// The tick its first commands are for.
    pub first_tick: u64,
    /// Commands the ring holds.
    pub commands: usize,
}

impl DriverConfig {
    /// The budget of `mixer` driven at `tick_hz` from tick 0, with a ring of [`COMMAND_RING`].
    #[must_use]
    pub fn new(mixer: MixerConfig, tick_hz: u32) -> Self {
        Self {
            mixer,
            tick_hz,
            first_tick: 0,
            commands: COMMAND_RING,
        }
    }
}

/// Where the audio side runs.
enum Mode {
    /// On the caller's thread, into an output with no clock of its own.
    Inline {
        core: Box<Core>,
        output: Box<dyn AudioOutput>,
    },
    /// On its own thread.
    Thread {
        /// Kept for its drop, which stops and joins the thread.
        _running: AudioThread,
    },
    /// Lost (the thread could not start after it took the core): commands are dropped.
    Gone,
}

/// The mixer driven by the simulation's ticks through the audio side: the game thread's handle.
pub struct AudioDriver {
    tick_hz: u32,
    /// The tick commands are stamped with now.
    tick: u64,
    next_id: u64,
    /// Voices playing as the game thread knows (a voice that ended leaves when it comes back).
    live: BTreeSet<VoiceId>,
    /// This tick's commands, until it is committed.
    pending: Vec<Stamped>,
    /// Committed commands that did not fit in the ring yet.
    overflow: VecDeque<Stamped>,
    overflowed: u64,
    commands: RingSender<Stamped>,
    current: MixParams,
    seq: u64,
    writer: ParamWriter<Block>,
    returns: RingReceiver<Retired>,
    /// Voices given back by the audio side and dropped here.
    returned: u64,
    shared: Arc<Shared>,
    at_rate: AtRate,
    mode: Mode,
}

impl std::fmt::Debug for AudioDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioDriver")
            .field("tick", &self.tick)
            .field("live", &self.live.len())
            .finish_non_exhaustive()
    }
}

/// Moves waiting commands into the ring until it is full; `false` when some still wait.
fn flush(ring: &RingSender<Stamped>, overflow: &mut VecDeque<Stamped>) -> bool {
    while let Some(stamped) = overflow.pop_front() {
        if let Err(stamped) = ring.push(stamped) {
            overflow.push_front(stamped);
            return false;
        }
    }
    true
}

impl AudioDriver {
    /// An engine with the budget of `config` mixing at the rate of `output`, on the caller's
    /// thread (an output with no clock of its own: null or offline).
    ///
    /// # Errors
    /// As `Mixer::new`; `ATL-AUDIO-0003` for a tick rate outside 1 to 8000.
    pub fn new(output: Box<dyn AudioOutput>, config: DriverConfig) -> Result<Self> {
        if !(1..=MIN_RATE).contains(&config.tick_hz) {
            return Err(err!(
                INVALID_VALUE,
                what = "tick rate",
                value = config.tick_hz
            ));
        }
        let rate = output.sample_rate();
        let mut mixer = Mixer::new(MixerConfig {
            sample_rate: rate,
            ..config.mixer
        })?;
        mixer.return_voices();
        let (commands, receiver) = command_ring(config.commands);
        let (back, returns) = command_ring(2 * config.mixer.max_voices.min(4096) + 2);
        let (writer, reader) = param_block(&Block::default());
        let shared = Arc::new(Shared::default());
        shared.fence.store(config.first_tick, Ordering::Release);
        shared.rate.store(rate, Ordering::Relaxed);
        let core = Core::new(
            mixer,
            receiver,
            reader,
            back,
            Arc::clone(&shared),
            config.tick_hz,
            config.first_tick,
        );
        Ok(Self {
            tick_hz: config.tick_hz,
            tick: config.first_tick,
            next_id: 1,
            live: BTreeSet::new(),
            pending: Vec::new(),
            overflow: VecDeque::new(),
            overflowed: 0,
            commands,
            current: MixParams::default(),
            seq: 0,
            writer,
            returns,
            returned: 0,
            shared,
            at_rate: AtRate::new(),
            mode: Mode::Inline {
                core: Box::new(core),
                output,
            },
        })
    }

    /// The output rate.
    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.shared.rate.load(Ordering::Relaxed)
    }

    /// The tick the next commands are for.
    #[must_use]
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// The mixer, while it runs on the caller's thread.
    #[must_use]
    pub fn mixer(&self) -> Option<&Mixer> {
        match &self.mode {
            Mode::Inline { core, .. } => Some(core.mixer()),
            Mode::Thread { .. } | Mode::Gone => None,
        }
    }

    /// Whether the mix runs on its own thread.
    #[must_use]
    pub fn is_threaded(&self) -> bool {
        matches!(self.mode, Mode::Thread { .. })
    }

    /// Resamples `clip` to the output rate once, ahead of its first play (`looping` picks the
    /// version whose ends join).
    pub fn preload(&mut self, clip: &Arc<Clip>, looping: bool) {
        let rate = self.sample_rate();
        let _ = self.at_rate.get(Arc::clone(clip), rate, looping);
    }

    /// Starts `sound` with `params` at the first frame of this tick.
    ///
    /// # Errors
    /// As [`AudioDriver::play_at`].
    pub fn play(&mut self, sound: Sound, params: PlayParams) -> Result<VoiceId> {
        self.play_at(0, sound, params)
    }

    /// Starts `sound` with `params` at frame `offset` of this tick (counted from the tick's
    /// first frame, [`frames_for_tick`]). Beyond the budget the quietest voice is stolen when
    /// it lands, which may be this one.
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for a gain, pan, pitch or emitter out of range or an offset past the
    /// tick; a failed first read of a stream.
    pub fn play_at(&mut self, offset: u32, sound: Sound, params: PlayParams) -> Result<VoiceId> {
        check_params(&params)?;
        let rate = self.sample_rate();
        if offset as usize >= frames_for_tick(rate, self.tick_hz, self.tick) {
            return Err(err!(INVALID_VALUE, what = "sample offset", value = offset));
        }
        let source = source_at(&mut self.at_rate, sound, rate, params.looping);
        let id = self.next_id;
        self.next_id += 1;
        let voice = Voice::new(id, source, params, rate)?;
        self.live.insert(VoiceId(id));
        self.send(offset, Command::Play(voice));
        Ok(VoiceId(id))
    }

    fn send(&mut self, offset: u32, command: Command) {
        self.pending.push(Stamped {
            tick: self.tick,
            offset,
            command,
        });
    }

    fn known(&self, id: VoiceId) -> Result<()> {
        if self.live.contains(&id) {
            Ok(())
        } else {
            Err(err!(UNKNOWN_VOICE, id = id.0))
        }
    }

    /// Whether the voice still plays as far as this thread knows (a voice that ended is known
    /// to have ended once the audio side gives it back: after the tick it ended in, on the
    /// caller's thread).
    #[must_use]
    pub fn is_playing(&self, id: VoiceId) -> bool {
        self.live.contains(&id)
    }

    /// Stops a voice at the start of this tick; `false` when it was not playing. It fades out
    /// over `FADE_MS` if it was heard.
    pub fn stop(&mut self, id: VoiceId) -> bool {
        if !self.live.remove(&id) {
            return false;
        }
        self.send(0, Command::Stop(id));
        true
    }

    /// Sets the gain of a voice at the start of this tick.
    ///
    /// # Errors
    /// `ATL-AUDIO-0004` for a voice that is not playing; `ATL-AUDIO-0003` for a gain that is not
    /// finite or below 0.
    pub fn set_gain(&mut self, id: VoiceId, gain: f32) -> Result<()> {
        check_gain("gain", gain)?;
        self.known(id)?;
        self.send(0, Command::Gain(id, gain));
        Ok(())
    }

    /// Sets the pitch of a voice at the start of this tick.
    ///
    /// # Errors
    /// `ATL-AUDIO-0004` for a voice that is not playing; `ATL-AUDIO-0003` for a pitch that is
    /// not above 0 and at most `MAX_PITCH`.
    pub fn set_pitch(&mut self, id: VoiceId, pitch: f32) -> Result<()> {
        check_pitch(pitch)?;
        self.known(id)?;
        self.send(0, Command::Pitch(id, pitch));
        Ok(())
    }

    /// Sets the pan of a voice without an emitter at the start of this tick.
    ///
    /// # Errors
    /// `ATL-AUDIO-0004` for a voice that is not playing; `ATL-AUDIO-0003` for a pan outside -1
    /// to 1.
    pub fn set_pan(&mut self, id: VoiceId, pan: f32) -> Result<()> {
        if !(-1.0..=1.0).contains(&pan) {
            return Err(err!(INVALID_VALUE, what = "pan", value = pan));
        }
        self.known(id)?;
        self.send(0, Command::Pan(id, pan));
        Ok(())
    }

    /// Moves a voice to another bus at the start of this tick.
    ///
    /// # Errors
    /// `ATL-AUDIO-0004` for a voice that is not playing.
    pub fn set_bus(&mut self, id: VoiceId, bus: Bus) -> Result<()> {
        self.known(id)?;
        self.send(0, Command::Bus(id, bus));
        Ok(())
    }

    /// Moves the emitter of a spatial voice at the start of this tick (a voice without one is
    /// unchanged).
    ///
    /// # Errors
    /// `ATL-AUDIO-0004` for a voice that is not playing; `ATL-AUDIO-0003` for a position that
    /// is not finite.
    pub fn set_emitter_position(&mut self, id: VoiceId, position: Vec3) -> Result<()> {
        if !position.is_finite() {
            return Err(err!(
                INVALID_VALUE,
                what = "emitter position",
                value = position
            ));
        }
        self.known(id)?;
        self.send(0, Command::Position(id, position));
        Ok(())
    }

    /// Moves the listener from this tick on (a continuous value: latest wins).
    pub fn set_listener(&mut self, listener: Listener) {
        self.current.listener = listener;
    }

    /// Sets the gain of a bus from this tick on (latest wins).
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for a gain that is not finite or below 0.
    pub fn set_bus_gain(&mut self, bus: Bus, gain: f32) -> Result<()> {
        check_gain("bus gain", gain)?;
        self.current.bus_gains[bus as usize] = gain;
        Ok(())
    }

    /// Sets the gain and the emitter's place of a voice for this tick (latest wins: a moving
    /// source sends this every tick; a voice that ended is skipped).
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for a gain that is not finite or below 0 or a place that is not finite.
    pub fn set_voice_params(&mut self, params: VoiceParams) -> Result<()> {
        check_gain("gain", params.gain)?;
        if let Some(at) = params.position.filter(|at| !at.is_finite()) {
            return Err(err!(INVALID_VALUE, what = "emitter position", value = at));
        }
        self.current.voices.push(params);
        Ok(())
    }

    /// Takes back the voices the audio side is done with and drops them here.
    fn take_back(&mut self) {
        while let Some(Retired(voice)) = self.returns.pop() {
            self.live.remove(&VoiceId(voice.id));
            self.returned += 1;
        }
    }

    /// Sends this tick's commands (in the order of their samples, then as written) and values,
    /// and moves the fence past it once every command is in the ring; returns the tick.
    fn send_tick(&mut self) -> u64 {
        self.take_back();
        let tick = self.tick;
        self.pending.sort_by_key(|s| s.offset);
        self.overflow.extend(self.pending.drain(..));
        self.seq += 1;
        let (seq, current) = (self.seq, &self.current);
        self.writer.publish(|block| {
            block.seq = seq;
            block.tick = tick;
            block.params.clone_from(current);
        });
        self.current.voices.clear();
        if flush(&self.commands, &mut self.overflow) {
            self.shared.fence.store(tick + 1, Ordering::Release);
        } else {
            self.overflowed += 1;
        }
        tick
    }

    /// Commits this tick: its commands and values go to the audio side and the fence moves past
    /// it. On the caller's thread the tick is mixed into the output now. Returns the frames of
    /// the tick.
    ///
    /// # Errors
    /// On the caller's thread: a failed read of a streamed voice or a failed output.
    pub fn end_tick(&mut self) -> Result<usize> {
        let frames = frames_for_tick(self.sample_rate(), self.tick_hz, self.tick);
        let tick = self.send_tick();
        self.tick += 1;
        if let Mode::Inline { core, output } = &mut self.mode {
            let shared = &self.shared;
            while core.tick() <= tick {
                // Commands that waited for room go in as the core applies the due ones.
                while !self.overflow.is_empty() {
                    if flush(&self.commands, &mut self.overflow) {
                        shared.fence.store(tick + 1, Ordering::Release);
                    }
                    if core.prepare() == 0 {
                        break;
                    }
                }
                output.write(core.render_block()?)?;
            }
            shared
                .underruns
                .store(output.underruns(), Ordering::Relaxed);
            self.take_back();
        }
        Ok(frames)
    }

    /// Takes the clips `other` resampled ahead ([`AudioDriver::preload`]) in place of its own: the
    /// sounds of another scene, whose driver this one replaces. The voices that play keep theirs.
    pub fn take_clips(&mut self, other: Self) {
        self.at_rate.clear();
        if other.sample_rate() == self.sample_rate() {
            self.at_rate = other.at_rate;
        }
    }

    /// The clips resampled ahead.
    #[cfg(test)]
    pub(crate) fn ready_clips(&self) -> usize {
        self.at_rate.len()
    }

    /// Voices given back by the audio side and dropped here.
    #[cfg(test)]
    pub(crate) fn returned(&self) -> u64 {
        self.returned
    }

    /// Commits this tick without mixing it on the caller's thread (the tests step the thread's
    /// policy by hand).
    #[cfg(test)]
    pub(crate) fn commit_only(&mut self) {
        self.send_tick();
        self.tick += 1;
    }

    /// The audio side and its output, for the tests that step the thread's policy by hand.
    #[cfg(test)]
    pub(crate) fn inline_parts(&mut self) -> Option<(&mut Core, &mut dyn AudioOutput)> {
        match &mut self.mode {
            Mode::Inline { core, output } => Some((core.as_mut(), output.as_mut())),
            Mode::Thread { .. } | Mode::Gone => None,
        }
    }

    /// Moves the mix to its own thread, which opens its output with `open` (a device) and keeps
    /// it fed: rendering the committed ticks, a stall when the game is late, the lead in
    /// silence when the device starts empty.
    ///
    /// # Errors
    /// The error of `open` (the mix stays on this thread with its output); `ATL-AUDIO-0008`
    /// when the thread cannot start.
    pub fn run_on_thread<F>(&mut self, open: F) -> Result<()>
    where
        F: FnOnce() -> Result<Box<dyn AudioOutput>> + Send + 'static,
    {
        let Mode::Inline { core, output } = std::mem::replace(&mut self.mode, Mode::Gone) else {
            return Ok(());
        };
        match spawn(core, open) {
            Ok(thread) => {
                self.mode = Mode::Thread { _running: thread };
                Ok(())
            }
            Err((error, Some(core))) => {
                self.mode = Mode::Inline { core, output };
                Err(error)
            }
            Err((error, None)) => Err(error),
        }
    }

    /// What the output kept, for an output that keeps it on the caller's thread
    /// (`OfflineOutput`).
    #[must_use]
    pub fn output_samples(&self) -> Option<&[f32]> {
        match &self.mode {
            Mode::Inline { output, .. } => output.samples(),
            Mode::Thread { .. } | Mode::Gone => None,
        }
    }

    /// Blocks rendered by how long they took: below 16 us, then doublings up to 4096 us and
    /// above.
    #[must_use]
    pub fn block_times(&self) -> [u64; TIME_BUCKETS] {
        self.shared
            .times
            .each_ref()
            .map(|n| n.load(Ordering::Relaxed))
    }

    /// What the engine has played (on its own thread, as of the last block it rendered).
    #[must_use]
    pub fn stats(&self) -> EngineStats {
        let s = &*self.shared;
        let load = |n: &AtomicU64| n.load(Ordering::Relaxed);
        let playing = load(&s.playing) as usize;
        let real = load(&s.real) as usize;
        EngineStats {
            frames: load(&s.frames),
            peak: f32::from_bits(s.peak.load(Ordering::Relaxed)),
            underruns: load(&s.underruns),
            mix: MixStats {
                playing,
                real,
                virtual_voices: playing.saturating_sub(real),
                stolen: load(&s.stolen),
            },
            late: load(&s.late),
            stalls: load(&s.stalls),
            overflowed: self.overflowed,
            skipped: load(&s.skipped),
            prerolls: load(&s.prerolls),
            freed: load(&s.freed),
            errors: load(&s.errors),
        }
    }
}
