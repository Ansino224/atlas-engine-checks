//! The audio side of the engine (AU-P1, audio-system sections 4 and 5): the [`Core`] that owns
//! the mixer and renders blocks, and the audio thread that runs it for a device.
//!
//! ```text
//!   game thread (engine.rs)                     audio side (Core)
//!   commands stamped (tick, offset) ──ring──▶   applied on their sample
//!   MixParams once a tick ──latest wins──▶      applied at the start of their tick
//!   fence: ticks committed ──atomic──▶          renders only committed ticks (plus a stall)
//!   voices dropped here ◀──return ring──        voices that left the mix
//! ```
//!
//! **Canonical blocks.** The core renders each tick from its first frame in blocks of
//! [`BLOCK_FRAMES`], the last one shorter, and splits a block where a command lands; so the
//! frames, and every sample, depend only on the commands, the values and the ticks, never on
//! how much a device asked for. The offline render and the live mix are the same bits as long as
//! no command arrives late.
//!
//! **Never allocates or frees.** The game thread makes the voices (their buffers, a clip
//! resampled to the output rate) and sends them in the commands; every list the mix fills holds
//! the budget from the start; voices that leave go back through the return ring and are dropped
//! on the game thread. The rings and the parameter slots are allocated when the engine is made.
//! What is left on this thread: a streamed voice reads its file here (AU-P4), and a coded error
//! (a failed stream read, a rate the device should never give) builds its message.
//!
//! **The thread** ([`Pump`]) keeps the device fed: it renders what is committed and what the
//! device has room for; when the device is about to run dry while the game has not committed
//! the next tick (a held game thread), it renders on anyway (a **stall**, counted) so a playing
//! sound goes on instead of clicking to silence, and commands that arrive for frames already
//! rendered play at once (**late**, counted). A device that starts (or comes back) empty is
//! first given [`LEAD_MS`] of silence (one and a half ticks at a slow rate), the room the game has
//! to be late without a stall. What the game committed while there was no device, or while this
//! thread opened it (a fraction of a second), is mixed and dropped first: a sound that began in the
//! silence goes on from where it is, and what is heard is not late (RR-9).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use atlas_core::{err, AtlasError, Result};
use atlas_math::Vec3;

use crate::command_ring::{RingReceiver, RingSender};
use crate::errors::DEVICE;
use crate::mixer::{Bus, Mixer, VoiceId, BLOCK_FRAMES};
use crate::output::AudioOutput;
use crate::params::{MixParams, ParamReader};
use crate::voice::Voice;

/// The least sound the device is given ahead of the game when it starts or comes back empty; a
/// slow game gives [`LEAD_TICKS`].
pub const LEAD_MS: u32 = 25; // fixed: above a 60 Hz tick (17 ms) with room for a late frame; a latency preset later (L-audio-12)

/// The lead in ticks, where that is longer than [`LEAD_MS`] (below 60 ticks a second): the game
/// commits up to a tick after the device starts.
const LEAD_TICKS: (u64, u64) = (3, 2); // fixed: one and a half, what LEAD_MS is at 60 Hz

/// Below this much sound in the device, a game that has not committed the next tick is a stall.
pub const LOW_MS: u32 = 8; // fixed: above a 256-frame device period (5.3 ms at 48 kHz) and the thread's idle sleep

/// How long the thread sleeps when there is nothing to render.
const IDLE: Duration = Duration::from_millis(1); // fixed: well under the stall margin (LEAD_MS - LOW_MS)

/// Buckets of the block time histogram: below 16 us, then each a doubling up to 4096 us and
/// above.
pub const TIME_BUCKETS: usize = 10; // fixed: 16 us to 4 ms in doublings covers a block from one voice to far over budget

/// A change of the mix sent from the game thread.
#[expect(
    clippy::large_enum_variant,
    reason = "a voice moves by value: boxed, it would be freed on the audio thread; the ring's slots are made once"
)]
pub(crate) enum Command {
    /// Start a voice the game thread made.
    Play(Voice),
    /// Stop a voice.
    Stop(VoiceId),
    /// Set a voice's gain.
    Gain(VoiceId, f32),
    /// Set a voice's pitch.
    Pitch(VoiceId, f32),
    /// Set a voice's pan.
    Pan(VoiceId, f32),
    /// Move a voice to a bus.
    Bus(VoiceId, Bus),
    /// Move a voice's emitter.
    Position(VoiceId, Vec3),
}

/// A command and the sample it lands on: frame `offset` of tick `tick`.
pub(crate) struct Stamped {
    pub(crate) tick: u64,
    pub(crate) offset: u32,
    pub(crate) command: Command,
}

/// The parameter block as sent: its number (from 1), its tick and the values.
#[derive(Clone, Debug, Default)]
pub(crate) struct Block {
    pub(crate) seq: u64,
    pub(crate) tick: u64,
    pub(crate) params: MixParams,
}

/// A voice that left the mix, on its way to be dropped on the game thread.
pub(crate) struct Retired(pub(crate) Voice);

/// What the audio side reports and the game side reads (relaxed counters), and the fence.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    /// Ticks committed: every command and value of a tick below it has been sent.
    pub(crate) fence: AtomicU64,
    /// The output rate.
    pub(crate) rate: AtomicU32,
    pub(crate) frames: AtomicU64,
    /// The bits of the largest absolute sample (non-negative floats order as their bits).
    pub(crate) peak: AtomicU32,
    pub(crate) underruns: AtomicU64,
    pub(crate) playing: AtomicU64,
    pub(crate) real: AtomicU64,
    pub(crate) stolen: AtomicU64,
    pub(crate) late: AtomicU64,
    pub(crate) stalls: AtomicU64,
    pub(crate) skipped: AtomicU64,
    pub(crate) prerolls: AtomicU64,
    pub(crate) freed: AtomicU64,
    pub(crate) errors: AtomicU64,
    pub(crate) times: [AtomicU64; TIME_BUCKETS],
    pub(crate) stop: AtomicBool,
}

/// The first frame of tick `tick`, counted from tick 0.
fn tick_start(rate: u32, tick_hz: u32, tick: u64) -> u128 {
    u128::from(rate) * u128::from(tick) / u128::from(tick_hz.max(1))
}

/// The histogram bucket of a block that took `us` microseconds.
pub(crate) fn bucket(us: u64) -> usize {
    ((u64::BITS - us.leading_zeros()).saturating_sub(4) as usize).min(TIME_BUCKETS - 1)
}

/// The mixer, the receiving ends and the place in the canonical blocks.
pub(crate) struct Core {
    mixer: Mixer,
    commands: RingReceiver<Stamped>,
    /// The command taken from the ring and not yet due.
    next: Option<Stamped>,
    params: ParamReader<Block>,
    /// The number of the last block applied (0: none).
    applied: u64,
    returns: RingSender<Retired>,
    pub(crate) shared: Arc<Shared>,
    tick_hz: u32,
    /// The tick being rendered and the frames of it already rendered.
    tick: u64,
    in_tick: usize,
    block: Vec<f32>,
}

impl Core {
    /// A core rendering from tick `first_tick` (`mixer` already returns its voices).
    pub(crate) fn new(
        mixer: Mixer,
        commands: RingReceiver<Stamped>,
        params: ParamReader<Block>,
        returns: RingSender<Retired>,
        shared: Arc<Shared>,
        tick_hz: u32,
        first_tick: u64,
    ) -> Self {
        Self {
            mixer,
            commands,
            next: None,
            params,
            applied: 0,
            returns,
            shared,
            tick_hz,
            tick: first_tick,
            in_tick: 0,
            block: vec![0.0; BLOCK_FRAMES * 2],
        }
    }

    /// The mixer.
    pub(crate) fn mixer(&self) -> &Mixer {
        &self.mixer
    }

    /// The tick being rendered.
    pub(crate) fn tick(&self) -> u64 {
        self.tick
    }

    /// The output rate.
    pub(crate) fn rate(&self) -> u32 {
        self.mixer.sample_rate()
    }

    /// Follows a new output rate (a device opened again at its own rate).
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for a rate outside 8000 to 192000 Hz.
    pub(crate) fn set_rate(&mut self, rate: u32) -> Result<()> {
        self.mixer.set_sample_rate(rate)?;
        self.shared.rate.store(rate, Ordering::Relaxed);
        Ok(())
    }

    fn tick_len(&self) -> usize {
        let rate = self.rate();
        (tick_start(rate, self.tick_hz, self.tick + 1) - tick_start(rate, self.tick_hz, self.tick))
            as usize
    }

    /// Frames from here up to the end of the ticks below `fence`.
    pub(crate) fn frames_to(&self, fence: u64) -> usize {
        let rate = self.rate();
        let end = tick_start(rate, self.tick_hz, fence);
        let here = tick_start(rate, self.tick_hz, self.tick) + self.in_tick as u128;
        usize::try_from(end.saturating_sub(here)).unwrap_or(usize::MAX)
    }

    fn pull(&mut self) {
        if self.next.is_none() {
            self.next = self.commands.pop();
        }
    }

    /// The frames of the next block: up to [`BLOCK_FRAMES`], the end of the tick or the sample
    /// of the next command, whichever comes first.
    pub(crate) fn next_len(&mut self) -> usize {
        self.pull();
        // A new lower rate may leave a tick shorter than what is rendered of it.
        let mut len = BLOCK_FRAMES.min(self.tick_len().saturating_sub(self.in_tick));
        if let Some(next) = &self.next {
            let offset = next.offset as usize;
            if next.tick == self.tick && offset > self.in_tick {
                len = len.min(offset - self.in_tick);
            }
        }
        len.max(1)
    }

    /// Applies what is due here: the latest values at the start of a tick, then the commands
    /// whose sample is reached (one already passed is late). Returns the commands applied.
    pub(crate) fn prepare(&mut self) -> usize {
        if self.in_tick == 0 {
            self.apply_params();
        }
        let mut applied = 0;
        loop {
            self.pull();
            let Some(next) = &self.next else {
                break;
            };
            let at = (next.tick, next.offset as usize);
            let here = (self.tick, self.in_tick);
            if at > here {
                break;
            }
            if at < here {
                self.shared.late.fetch_add(1, Ordering::Relaxed);
            }
            if let Some(stamped) = self.next.take() {
                self.apply(stamped.command);
                applied += 1;
            }
        }
        applied
    }

    fn apply(&mut self, command: Command) {
        let mixer = &mut self.mixer;
        // The game thread checked every value, and a voice that already ended is skipped, so
        // these calls cannot fail (an error would build a message, an allocation).
        match command {
            Command::Play(voice) => mixer.add_voice(voice),
            Command::Stop(id) => {
                mixer.stop(id);
            }
            Command::Gain(id, gain) if mixer.is_playing(id) => {
                let _ = mixer.set_gain(id, gain);
            }
            Command::Pitch(id, pitch) if mixer.is_playing(id) => {
                let _ = mixer.set_pitch(id, pitch);
            }
            Command::Pan(id, pan) if mixer.is_playing(id) => {
                let _ = mixer.set_pan(id, pan);
            }
            Command::Bus(id, bus) if mixer.is_playing(id) => {
                let _ = mixer.set_bus(id, bus);
            }
            Command::Position(id, at) if mixer.is_playing(id) => {
                let _ = mixer.set_emitter_position(id, at);
            }
            Command::Gain(..)
            | Command::Pitch(..)
            | Command::Pan(..)
            | Command::Bus(..)
            | Command::Position(..) => {}
        }
    }

    /// Applies the latest parameter block once its tick is reached; blocks replaced before
    /// they were read are counted as skipped.
    fn apply_params(&mut self) {
        self.params.update();
        let (tick, applied) = (self.tick, self.applied);
        let mixer = &mut self.mixer;
        let seq = self.params.read(|block| {
            if block.seq == applied || block.tick > tick {
                return None;
            }
            let params = &block.params;
            mixer.set_listener(params.listener);
            for (bus, gain) in [Bus::Master, Bus::Music, Bus::Effects]
                .into_iter()
                .zip(params.bus_gains)
            {
                let _ = mixer.set_bus_gain(bus, gain);
            }
            for voice in &params.voices {
                if mixer.is_playing(voice.voice) {
                    let _ = mixer.set_gain(voice.voice, voice.gain);
                    if let Some(at) = voice.position {
                        let _ = mixer.set_emitter_position(voice.voice, at);
                    }
                }
            }
            Some(block.seq)
        });
        if let Some(Some(seq)) = seq {
            let skipped = seq.saturating_sub(applied + 1);
            self.shared.skipped.fetch_add(skipped, Ordering::Relaxed);
            self.applied = seq;
        }
    }

    /// Renders the next canonical block and returns it (interleaved stereo).
    ///
    /// # Errors
    /// A failed read of a streamed voice.
    pub(crate) fn render_block(&mut self) -> Result<&[f32]> {
        self.prepare();
        let len = self.next_len();
        let started = Instant::now();
        let out = &mut self.block[..len * 2];
        self.mixer.render(out)?;
        let us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.shared.times[bucket(us)].fetch_add(1, Ordering::Relaxed);
        let peak = out.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
        self.in_tick += len;
        if self.in_tick >= self.tick_len() {
            self.tick += 1;
            self.in_tick = 0;
        }
        self.give_back();
        let shared = &self.shared;
        shared.frames.fetch_add(len as u64, Ordering::Relaxed);
        shared.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
        let stats = self.mixer.stats();
        shared
            .playing
            .store(stats.playing as u64, Ordering::Relaxed);
        shared.real.store(stats.real as u64, Ordering::Relaxed);
        shared.stolen.store(stats.stolen, Ordering::Relaxed);
        shared.freed.store(self.mixer.freed(), Ordering::Relaxed);
        Ok(&self.block[..len * 2])
    }

    /// Sends the voices that left the mix back to the game thread (those that do not fit wait).
    fn give_back(&mut self) {
        while let Some(voice) = self.mixer.pop_retired() {
            if let Err(Retired(voice)) = self.returns.push(Retired(voice)) {
                self.mixer.keep_retired(voice);
                break;
            }
        }
    }

    /// The addresses and sizes of every list the core fills (its tests compare them).
    #[cfg(test)]
    pub(crate) fn footprint(&self) -> Vec<(usize, usize)> {
        let mut out = self.mixer.footprint();
        out.push((self.block.as_ptr() as usize, self.block.capacity()));
        out
    }
}

/// What one step of the thread did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Rendered committed ticks.
    Rendered,
    /// Rendered past the committed ticks to keep the device from running dry.
    Stalled,
    /// Gave an empty device the lead in silence.
    Preroll,
    /// Nothing to do.
    Idle,
}

/// The thread's policy: what to render and when (the tests run it step by step).
pub(crate) struct Pump {
    rate: u32,
    low: usize,
    /// Rendered since the device last started; before that, an empty device gets the lead.
    started: bool,
    /// There was no device at the last step.
    away: bool,
    silence: Vec<f32>,
}

impl Pump {
    pub(crate) fn new(rate: u32) -> Self {
        let mut pump = Self {
            rate: 0,
            low: 0,
            started: false,
            away: false,
            silence: vec![0.0; BLOCK_FRAMES * 2],
        };
        pump.set_rate(rate);
        pump
    }

    fn set_rate(&mut self, rate: u32) {
        self.rate = rate;
        self.low = (u64::from(rate) * u64::from(LOW_MS) / 1000) as usize;
    }

    /// The frames an empty device is given ahead of a game of `tick_hz` ticks a second.
    fn lead(&self, tick_hz: u32) -> usize {
        let rate = u64::from(self.rate);
        let (ticks, of) = LEAD_TICKS;
        let slow = rate * ticks / (u64::from(tick_hz.max(1)) * of);
        (rate * u64::from(LEAD_MS) / 1000).max(slow) as usize
    }

    /// One step: give a device that starts empty the lead; else render the committed ticks the
    /// output has room for; else, past the fence, keep a device that is about to run dry fed.
    ///
    /// # Errors
    /// A failed output, a failed stream read, a device rate out of range.
    pub(crate) fn step(&mut self, core: &mut Core, output: &mut dyn AudioOutput) -> Result<Step> {
        let rate = output.sample_rate();
        if rate != core.rate() {
            core.set_rate(rate)?;
        }
        if rate != self.rate {
            self.set_rate(rate);
        }
        let queued = output.queued();
        if queued.is_none() {
            // No device clock (a null output, or a device that is away): only what is committed.
            self.started = false;
            self.away = true;
        }
        if queued == Some(0) && !self.started {
            let lead = self.lead(core.tick_hz);
            if std::mem::take(&mut self.away) {
                let fence = core.shared.fence.load(Ordering::Acquire);
                while core.frames_to(fence) > lead {
                    core.render_block()?;
                }
            }
            let mut left = output.frames_wanted(lead).min(lead);
            while left > 0 {
                let len = left.min(BLOCK_FRAMES);
                output.write(&self.silence[..len * 2])?;
                left -= len;
            }
            self.started = true;
            core.shared.prerolls.fetch_add(1, Ordering::Relaxed);
            return Ok(Step::Preroll);
        }
        let fence = core.shared.fence.load(Ordering::Acquire);
        if core.tick() < fence {
            let mut room = output.frames_wanted(core.frames_to(fence));
            if queued.is_none() && output.queued().is_some() {
                // A device was opened in that call, perhaps at another rate: it starts next step.
                return Ok(Step::Idle);
            }
            let mut rendered = false;
            while core.tick() < fence {
                let len = core.next_len();
                if len > room {
                    break;
                }
                output.write(core.render_block()?)?;
                room -= len;
                rendered = true;
            }
            if rendered {
                self.started = true;
                return Ok(Step::Rendered);
            }
        }
        match queued {
            Some(queued) if self.started && queued < self.low && core.tick() >= fence => {
                let room = output.frames_wanted(BLOCK_FRAMES);
                if core.next_len() > room {
                    return Ok(Step::Idle);
                }
                output.write(core.render_block()?)?;
                core.shared.stalls.fetch_add(1, Ordering::Relaxed);
                Ok(Step::Stalled)
            }
            _ => Ok(Step::Idle),
        }
    }
}

/// The audio thread of an engine: stopped and joined when dropped.
pub(crate) struct AudioThread {
    shared: Arc<Shared>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl std::fmt::Debug for AudioThread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioThread").finish_non_exhaustive()
    }
}

/// What the new thread tells the game thread once its output is open.
type Started = std::result::Result<(), (AtlasError, Box<Core>)>;

/// Opens the output of `open` on a new thread and runs `core` there.
///
/// # Errors
/// The error of `open` with the core back (the engine stays as it was), or `ATL-AUDIO-0008`
/// when the thread cannot start (the core is lost with it: `None`).
pub(crate) fn spawn<F>(
    core: Box<Core>,
    open: F,
) -> std::result::Result<AudioThread, (AtlasError, Option<Box<Core>>)>
where
    F: FnOnce() -> Result<Box<dyn AudioOutput>> + Send + 'static,
{
    let shared = Arc::clone(&core.shared);
    let (tell, told) = mpsc::channel::<Started>();
    let spawned = std::thread::Builder::new()
        .name("atlas-audio".to_owned())
        .spawn(move || {
            let mut core = core;
            match open() {
                Ok(output) => {
                    if tell.send(Ok(())).is_ok() {
                        run(&mut core, output);
                    }
                }
                Err(error) => {
                    let _ = tell.send(Err((error, core)));
                }
            }
        });
    let handle = match spawned {
        Ok(handle) => handle,
        Err(error) => return Err((err!(DEVICE, reason = error), None)),
    };
    match told.recv() {
        Ok(Ok(())) => Ok(AudioThread {
            shared,
            handle: Some(handle),
        }),
        Ok(Err((error, core))) => {
            let _ = handle.join();
            Err((error, Some(core)))
        }
        Err(_) => {
            let _ = handle.join();
            Err((
                err!(DEVICE, reason = "the audio thread ended at its start"),
                None,
            ))
        }
    }
}

/// The thread's loop: steps the pump until the engine stops it.
fn run(core: &mut Core, mut output: Box<dyn AudioOutput>) {
    let mut pump = Pump::new(output.sample_rate());
    let shared = Arc::clone(&core.shared);
    while !shared.stop.load(Ordering::Acquire) {
        match pump.step(core, output.as_mut()) {
            Ok(Step::Idle) => std::thread::sleep(IDLE),
            Ok(_) => {}
            Err(_) => {
                shared.errors.fetch_add(1, Ordering::Relaxed);
                std::thread::sleep(IDLE);
            }
        }
        shared
            .underruns
            .store(output.underruns(), Ordering::Relaxed);
    }
}

impl Drop for AudioThread {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
