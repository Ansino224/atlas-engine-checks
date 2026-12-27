//! The own mixer (ADR 0044): voices summed into a small bus graph at the output rate, in `f32`.
//!
//! ```text
//!   voice (gain, pan or emitter) ──▶ effects bus ──┐
//!   voice ─────────────────────────▶ music bus ────┼──▶ master bus ──▶ output
//!   voice ────────────────────────────────────────┘ (played on master directly)
//! ```
//!
//! Each output sample is `master * (direct + music * music_sum + effects * effects_sum)`, in that
//! order. The mix runs in fixed blocks of 128 frames (audio-system section 4); at the start of
//! every block the voice budget is applied: the voices are ranked by audibility (gain times
//! distance curve times bus gain, the older voice first on a tie), the loudest
//! `max_real_voices` render and the rest are **virtual**: their place in the sound moves on
//! without rendering, so one that becomes real again continues where it would be. Playing a
//! voice beyond `max_voices` stops (steals) the quietest. The ranking is skipped while every
//! voice fits the real budget, runs in the next block after a voice starts, stops or ends, and
//! after a change of gain, emitter or listener alone at most every `RERANK_BLOCKS` blocks.
//!
//! Nothing changes with a step (L-audio-02): voice gains, pans, positions, pitches and bus
//! gains ramp over `RAMP_MS` in sub-blocks of 32 frames (`ramp.rs`); a voice fades in when it
//! starts or turns real and out when it stops, is stolen or turns virtual (`FADE_MS`). A stopped
//! or stolen voice is gone at once for the API and keeps sounding only until its fade ends. A
//! clip at another rate than the mixer's is resampled once, band-limited, when it is preloaded
//! or first played (`sinc.rs`), so its voices copy frames.

use std::sync::Arc;

use atlas_core::{err, Result};

use crate::at_rate::{source_at, AtRate};
use crate::clip::{MAX_RATE, MIN_RATE};
use crate::errors::{INVALID_VALUE, UNKNOWN_NAME, UNKNOWN_VOICE};
use crate::ramp::{frame_value, frames_for_ms, Ramp, FADE_MS, RAMP_MS, SUB_FRAMES};
use crate::sinc::Kernel;
use crate::spatial::{Emitter, Listener};
use crate::stream::{CodedStream, WavStream};
use crate::voice::{Lens, Voice};
use crate::Clip;

/// Frames of one mix block.
pub const BLOCK_FRAMES: usize = 128; // fixed: the internal block of audio-system section 4

/// The highest pitch of a voice (four octaves up); a pitch is above 0 and at most this.
pub const MAX_PITCH: f32 = 16.0; // fixed: the resampler reads at most 16 source frames per output frame

/// Blocks between two rankings caused by a change of gain, emitter or listener alone.
pub(crate) const RERANK_BLOCKS: u32 = 4; // fixed: 512 frames, about 11 ms at 48 kHz

/// The most voice slots a mixer reserves up front, whatever its budget says.
const MAX_RESERVED: usize = 8192; // fixed: twice the largest budget measured (4096 voices), so a huge budget cannot reserve gigabytes

/// A bus of the graph.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Bus {
    /// The output: every other bus and the voices played on it directly.
    Master,
    /// Music.
    Music,
    /// Sound effects (the default).
    #[default]
    Effects,
}

impl Bus {
    /// The bus named `name` (`master`, `music`, `effects`).
    ///
    /// # Errors
    /// `ATL-AUDIO-0005` for another name.
    pub fn from_name(name: &str) -> Result<Self> {
        Ok(match name {
            "master" => Self::Master,
            "music" => Self::Music,
            "effects" => Self::Effects,
            other => {
                return Err(err!(
                    UNKNOWN_NAME,
                    name = other,
                    what = "bus",
                    known = "effects, music, master"
                ))
            }
        })
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// A sound to play: held in memory or streamed from its file.
#[derive(Debug)]
pub enum Sound {
    /// A decoded clip (it can play on many voices at once).
    Clip(Arc<Clip>),
    /// A stream (one voice).
    Stream(WavStream),
    /// A coded file in memory, decoded as it plays (one voice).
    Coded(CodedStream),
}

/// How a voice plays.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayParams {
    /// Gain, 0 and up.
    pub gain: f32,
    /// Pan of a voice without an emitter: -1 left to 1 right (a mono sound at constant power,
    /// a stereo one by balance).
    pub pan: f32,
    /// The bus it plays through.
    pub bus: Bus,
    /// Starts again when it ends.
    pub looping: bool,
    /// How fast the sound plays: 1 as recorded, 2 an octave up and twice as fast.
    pub pitch: f32,
    /// Where it sounds from; `None` plays it as it is (music, interface).
    pub emitter: Option<Emitter>,
}

impl Default for PlayParams {
    /// Full gain, centred, on the effects bus, once, as recorded, not spatial.
    fn default() -> Self {
        Self {
            gain: 1.0,
            pan: 0.0,
            bus: Bus::Effects,
            looping: false,
            pitch: 1.0,
            emitter: None,
        }
    }
}

/// The voice budget and the output rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MixerConfig {
    /// Output frames per second.
    pub sample_rate: u32,
    /// Voices rendered at once; the quieter ones are virtual.
    pub max_real_voices: usize,
    /// Voices playing at once, real and virtual; beyond it the quietest is stolen.
    pub max_voices: usize,
}

impl MixerConfig {
    /// The default budget (64 real of 256, audio-system section 6) at `sample_rate`.
    #[must_use]
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            max_real_voices: 64,
            max_voices: 256,
        }
    }
}

/// The handle of a playing voice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VoiceId(pub(crate) u64);

/// What the mixer is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MixStats {
    /// Voices playing, real and virtual.
    pub playing: usize,
    /// Voices rendered in the last block.
    pub real: usize,
    /// Voices virtual in the last block.
    pub virtual_voices: usize,
    /// Voices stolen by the budget since the mixer started.
    pub stolen: u64,
}

/// The mixer.
pub struct Mixer {
    config: MixerConfig,
    voices: Vec<Voice>,
    next_id: u64,
    bus_gains: [f32; 3],
    listener: Listener,
    buses: [Vec<f32>; 3],
    /// Loudness, id and index of every voice, loudest first (see `rank`).
    order: Vec<(f32, u64, usize)>,
    stolen: u64,
    /// Rankings done (tests read it).
    ranks: u64,
    /// A voice started, stopped or ended since the last ranking: rank in the next block.
    set_changed: bool,
    /// A gain, emitter or the listener changed since the last ranking: rank once
    /// `RERANK_BLOCKS` blocks have passed since it.
    params_changed: bool,
    /// Blocks mixed since the last ranking.
    since_rank: u32,
    /// Stopped and stolen voices while they fade out.
    fading: Vec<Voice>,
    /// The ramps of the bus gains (master, music, effects).
    bus_ramps: [Ramp; 3],
    /// Ramp lengths at the output rate.
    lens: Lens,
    /// The kernel of the voices' resampler.
    kernel: Kernel,
    /// Clips resampled to the output rate.
    at_rate: AtRate,
    /// Voices that left the mix, kept for the owner to take and drop elsewhere (the audio
    /// thread never frees: `thread.rs`); only while `returning`.
    retired: Vec<Voice>,
    returning: bool,
    /// Voices dropped here because `retired` was full (the audio thread's tests read it).
    freed: u64,
}

/// The ramp lengths at `rate`.
fn lens(rate: u32) -> Lens {
    Lens {
        ramp: frames_for_ms(rate, RAMP_MS),
        fade: frames_for_ms(rate, FADE_MS),
    }
}

impl std::fmt::Debug for Mixer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mixer")
            .field("config", &self.config)
            .field("voices", &self.voices.len())
            .field("bus_gains", &self.bus_gains)
            .finish_non_exhaustive()
    }
}

pub(crate) fn check_gain(what: &str, gain: f32) -> Result<()> {
    if gain.is_finite() && gain >= 0.0 {
        Ok(())
    } else {
        Err(err!(INVALID_VALUE, what = what, value = gain))
    }
}

fn check_rate(rate: u32) -> Result<()> {
    if (MIN_RATE..=MAX_RATE).contains(&rate) {
        Ok(())
    } else {
        Err(err!(INVALID_VALUE, what = "sample rate", value = rate))
    }
}

pub(crate) fn check_pitch(pitch: f32) -> Result<()> {
    if pitch > 0.0 && pitch <= MAX_PITCH {
        Ok(())
    } else {
        Err(err!(INVALID_VALUE, what = "pitch", value = pitch))
    }
}

pub(crate) fn check_params(params: &PlayParams) -> Result<()> {
    check_gain("gain", params.gain)?;
    check_pitch(params.pitch)?;
    if !(-1.0..=1.0).contains(&params.pan) {
        return Err(err!(INVALID_VALUE, what = "pan", value = params.pan));
    }
    if let Some(e) = params.emitter {
        if !e.position.is_finite() {
            return Err(err!(
                INVALID_VALUE,
                what = "emitter position",
                value = e.position
            ));
        }
        if !(e.min_distance.is_finite() && e.min_distance > 0.0) {
            return Err(err!(
                INVALID_VALUE,
                what = "minimum distance",
                value = e.min_distance
            ));
        }
        if !(e.range.is_finite() && e.range > e.min_distance) {
            return Err(err!(INVALID_VALUE, what = "range", value = e.range));
        }
    }
    Ok(())
}

impl Mixer {
    /// A mixer with no voice, every bus at gain 1, the listener at the origin.
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for a rate outside 8000 to 192000 Hz, or a budget of 0 real voices or
    /// fewer voices than real ones.
    pub fn new(config: MixerConfig) -> Result<Self> {
        check_rate(config.sample_rate)?;
        if config.max_real_voices == 0 || config.max_voices < config.max_real_voices {
            return Err(err!(
                INVALID_VALUE,
                what = "voice budget",
                value = format!("{} of {}", config.max_real_voices, config.max_voices)
            ));
        }
        // Every list the mix fills holds the whole budget from the start, so a block never
        // grows one (the audio thread does not allocate, `thread.rs`).
        let slots = config.max_voices.min(MAX_RESERVED) + 1;
        Ok(Self {
            config,
            voices: Vec::with_capacity(slots),
            next_id: 1,
            bus_gains: [1.0; 3],
            listener: Listener::default(),
            buses: [
                vec![0.0; BLOCK_FRAMES * 2],
                vec![0.0; BLOCK_FRAMES * 2],
                vec![0.0; BLOCK_FRAMES * 2],
            ],
            order: Vec::with_capacity(slots),
            stolen: 0,
            ranks: 0,
            set_changed: false,
            params_changed: false,
            since_rank: 0,
            fading: Vec::with_capacity(slots),
            bus_ramps: [Ramp::at(1.0); 3],
            lens: lens(config.sample_rate),
            kernel: Kernel::voice(),
            at_rate: AtRate::new(),
            retired: Vec::new(),
            returning: false,
            freed: 0,
        })
    }

    /// From now on, voices that leave the mix are kept for [`Mixer::pop_retired`] instead of
    /// being dropped here (up to twice the budget; beyond it they are dropped and counted).
    pub(crate) fn return_voices(&mut self) {
        self.returning = true;
        let slots = 2 * (self.config.max_voices.min(MAX_RESERVED) + 1);
        self.retired
            .reserve_exact(slots.saturating_sub(self.retired.len()));
    }

    /// A voice that left the mix, to drop elsewhere.
    pub(crate) fn pop_retired(&mut self) -> Option<Voice> {
        self.retired.pop()
    }

    /// Puts back a voice taken with [`Mixer::pop_retired`] (its slot is free, so it does not
    /// allocate).
    pub(crate) fn keep_retired(&mut self, voice: Voice) {
        self.dispose(voice);
    }

    /// Voices dropped by the mixer itself while it returns them (the list was full).
    pub(crate) fn freed(&self) -> u64 {
        self.freed
    }

    /// Where a voice that left the mix goes: the retired list while returning, else dropped.
    fn dispose(&mut self, voice: Voice) {
        if self.returning {
            if self.retired.len() < self.retired.capacity() {
                self.retired.push(voice);
            } else {
                self.freed += 1;
            }
        }
    }

    /// The addresses and sizes of every list the mix fills: equal before and after a block
    /// when it allocated nothing (the audio thread's tests compare them).
    #[cfg(test)]
    pub(crate) fn footprint(&self) -> Vec<(usize, usize)> {
        let mut out = vec![
            (self.voices.as_ptr() as usize, self.voices.capacity()),
            (self.order.as_ptr() as usize, self.order.capacity()),
            (self.fading.as_ptr() as usize, self.fading.capacity()),
            (self.retired.as_ptr() as usize, self.retired.capacity()),
        ];
        out.extend(
            self.buses
                .iter()
                .map(|b| (b.as_ptr() as usize, b.capacity())),
        );
        out
    }

    /// The output rate.
    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.config.sample_rate
    }

    /// Changes the output rate (a device opened at its own rate); playing voices follow.
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for a rate outside 8000 to 192000 Hz.
    pub fn set_sample_rate(&mut self, rate: u32) -> Result<()> {
        check_rate(rate)?;
        self.config.sample_rate = rate;
        self.lens = lens(rate);
        self.at_rate.clear();
        for voice in self.voices.iter_mut().chain(&mut self.fading) {
            voice.set_rate(rate);
        }
        Ok(())
    }

    /// Resamples `clip` to the output rate once, ahead of its first play, so playing it does
    /// not (`looping` picks the version whose ends join). A clip at the output rate, or one
    /// already resampled, costs nothing; a change of the output rate forgets the resampled
    /// clips.
    pub fn preload(&mut self, clip: &Arc<Clip>, looping: bool) {
        let _ = self
            .at_rate
            .get(Arc::clone(clip), self.config.sample_rate, looping);
    }

    /// Takes a voice out of the mix: it fades out if it is heard (and the fading list has room,
    /// which holds the whole budget), otherwise it leaves at once.
    fn retire(&mut self, mut voice: Voice) {
        let room = !self.returning || self.fading.len() < self.fading.capacity();
        if !voice.silent() && room {
            voice.stopping = true;
            self.fading.push(voice);
        } else {
            self.dispose(voice);
        }
    }

    /// Starts `sound` with `params`. Beyond `max_voices` the quietest voice is stolen, which
    /// may be this one.
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for a gain, pan or emitter out of range; a failed first read of a
    /// stream.
    pub fn play(&mut self, sound: Sound, params: PlayParams) -> Result<VoiceId> {
        check_params(&params)?;
        let rate = self.config.sample_rate;
        let source = source_at(&mut self.at_rate, sound, rate, params.looping);
        let id = self.next_id;
        self.next_id += 1;
        self.add_voice(Voice::new(id, source, params, rate)?);
        Ok(VoiceId(id))
    }

    /// Adds a voice made elsewhere (the game thread makes them for the audio thread): it
    /// follows the output rate, and beyond `max_voices` the quietest voice is stolen, which
    /// may be this one. Its id must be above every id played before (so `voices` stays sorted).
    pub(crate) fn add_voice(&mut self, mut voice: Voice) {
        voice.set_rate(self.config.sample_rate);
        self.next_id = self.next_id.max(voice.id + 1);
        // Ids only grow, so `voices` stays sorted by id (see `find`).
        self.voices.push(voice);
        self.set_changed = true;
        if self.voices.len() > self.config.max_voices {
            self.rank();
            if let Some(&(_, _, quietest)) = self.order.last() {
                let voice = self.voices.remove(quietest);
                self.retire(voice);
                self.stolen += 1;
            }
        }
    }

    /// The index of a playing voice: a binary search, since `voices` is sorted by id (ids only
    /// grow and removals keep the order).
    fn find(&self, id: VoiceId) -> Option<usize> {
        self.voices.binary_search_by_key(&id.0, |v| v.id).ok()
    }

    fn voice_mut(&mut self, id: VoiceId) -> Result<&mut Voice> {
        let index = self.find(id);
        index
            .and_then(|i| self.voices.get_mut(i))
            .ok_or_else(|| err!(UNKNOWN_VOICE, id = id.0))
    }

    /// Stops a voice; `false` when it was not playing. It is gone at once (`is_playing` is
    /// `false`) and fades out over `FADE_MS` if it was heard.
    pub fn stop(&mut self, id: VoiceId) -> bool {
        let Some(index) = self.find(id) else {
            return false;
        };
        let voice = self.voices.remove(index);
        self.retire(voice);
        self.set_changed = true;
        true
    }

    /// Whether the voice is still playing (real or virtual).
    #[must_use]
    pub fn is_playing(&self, id: VoiceId) -> bool {
        self.find(id).is_some()
    }

    /// Whether the voice was virtual in the last block; `None` when it is not playing.
    #[must_use]
    pub fn is_virtual(&self, id: VoiceId) -> Option<bool> {
        self.find(id)
            .and_then(|i| self.voices.get(i))
            .map(|v| !v.real)
    }

    /// Sets the gain of a voice.
    ///
    /// # Errors
    /// `ATL-AUDIO-0004` for a voice that is not playing; `ATL-AUDIO-0003` for a gain that is not
    /// finite or below 0.
    pub fn set_gain(&mut self, id: VoiceId, gain: f32) -> Result<()> {
        check_gain("gain", gain)?;
        let voice = self.voice_mut(id)?;
        if voice.params.gain.to_bits() != gain.to_bits() {
            voice.params.gain = gain;
            self.params_changed = true;
        }
        Ok(())
    }

    /// Sets the pitch of a voice.
    ///
    /// # Errors
    /// `ATL-AUDIO-0004` for a voice that is not playing; `ATL-AUDIO-0003` for a pitch that is
    /// not above 0 and at most [`MAX_PITCH`].
    pub fn set_pitch(&mut self, id: VoiceId, pitch: f32) -> Result<()> {
        check_pitch(pitch)?;
        let (rate, len) = (self.config.sample_rate, self.lens.ramp);
        let voice = self.voice_mut(id)?;
        voice.params.pitch = pitch;
        voice.retarget_pitch(rate, len);
        Ok(())
    }

    /// Moves a voice to another bus.
    ///
    /// # Errors
    /// `ATL-AUDIO-0004` for a voice that is not playing.
    pub fn set_bus(&mut self, id: VoiceId, bus: Bus) -> Result<()> {
        let voice = self.voice_mut(id)?;
        if voice.params.bus != bus {
            voice.params.bus = bus;
            self.params_changed = true;
        }
        Ok(())
    }

    /// How a voice plays now; `None` when it is not playing.
    #[must_use]
    pub fn params(&self, id: VoiceId) -> Option<&PlayParams> {
        self.find(id)
            .and_then(|i| self.voices.get(i))
            .map(|v| &v.params)
    }

    /// Moves the emitter of a spatial voice (a voice without one is unchanged).
    ///
    /// # Errors
    /// `ATL-AUDIO-0004` for a voice that is not playing; `ATL-AUDIO-0003` for a position that
    /// is not finite.
    pub fn set_emitter_position(&mut self, id: VoiceId, position: atlas_math::Vec3) -> Result<()> {
        if !position.is_finite() {
            return Err(err!(
                INVALID_VALUE,
                what = "emitter position",
                value = position
            ));
        }
        if let Some(emitter) = self.voice_mut(id)?.params.emitter.as_mut() {
            if emitter.position != position {
                emitter.position = position;
                self.params_changed = true;
            }
        }
        Ok(())
    }

    /// Sets the gain of a bus.
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for a gain that is not finite or below 0.
    pub fn set_bus_gain(&mut self, bus: Bus, gain: f32) -> Result<()> {
        check_gain("bus gain", gain)?;
        let slot = &mut self.bus_gains[bus.index()];
        if slot.to_bits() != gain.to_bits() {
            *slot = gain;
            self.params_changed = true;
        }
        Ok(())
    }

    /// The gain of a bus.
    #[must_use]
    pub fn bus_gain(&self, bus: Bus) -> f32 {
        self.bus_gains[bus.index()]
    }

    /// Moves the listener.
    pub fn set_listener(&mut self, listener: Listener) {
        if self.listener != listener {
            self.listener = listener;
            self.params_changed = true;
        }
    }

    /// The gain of a voice through its bus and the master.
    fn bus_path(&self, bus: Bus) -> f32 {
        let master = self.bus_gains[Bus::Master.index()];
        match bus {
            Bus::Master => master,
            other => self.bus_gains[other.index()] * master,
        }
    }

    /// Ranks the voices by audibility, loudest first, the older first on a tie, into `order`.
    fn rank(&mut self) {
        self.ranks += 1;
        self.order.clear();
        for (index, voice) in self.voices.iter().enumerate() {
            let loudness = voice.audibility(&self.listener) * self.bus_path(voice.params.bus);
            self.order.push((loudness, voice.id, index));
        }
        // Ids are unique, so the order is total and the unstable sort (which, unlike the stable
        // one, never allocates) gives the same result.
        self.order
            .sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    }

    /// Mixes the next `out.len() / 2` stereo frames into `out` (interleaved left, right; the
    /// earlier content is replaced). Voices that end are removed.
    ///
    /// # Errors
    /// A failed read of a streamed voice.
    pub fn render(&mut self, out: &mut [f32]) -> Result<()> {
        for block in out.chunks_mut(BLOCK_FRAMES * 2) {
            self.render_block(block)?;
        }
        Ok(())
    }

    fn render_block(&mut self, out: &mut [f32]) -> Result<()> {
        let len = out.len() - out.len() % 2;
        let frames = len / 2;
        self.apply_budget();
        for bus in &mut self.buses {
            bus[..len].fill(0.0);
        }
        let (listener, lens) = (self.listener, self.lens);
        for voice in self.voices.iter_mut().chain(&mut self.fading) {
            voice.begin_block(&listener, lens);
            if voice.silent() {
                voice.skip(frames)?;
            } else {
                voice.render(
                    &mut self.buses[voice.params.bus.index()][..len],
                    &self.kernel,
                )?;
            }
        }
        for (ramp, gain) in self.bus_ramps.iter_mut().zip(self.bus_gains) {
            ramp.set(f64::from(gain), lens.ramp);
        }
        let [direct, music_sum, effects_sum] = &self.buses;
        for (k, sub) in out[..len].chunks_mut(SUB_FRAMES * 2).enumerate() {
            let n = sub.len() / 2;
            let [master, music, effects] = self.bus_ramps.each_mut().map(|ramp| {
                let (a, b) = ramp.advance(n);
                (a as f32, b as f32)
            });
            for (i, frame) in sub.chunks_exact_mut(2).enumerate() {
                let m = frame_value(master.0, master.1, i, n);
                let mu = frame_value(music.0, music.1, i, n);
                let e = frame_value(effects.0, effects.1, i, n);
                for (c, sample) in frame.iter_mut().enumerate() {
                    let at = (k * SUB_FRAMES + i) * 2 + c;
                    *sample = m * (direct[at] + mu * music_sum[at] + e * effects_sum[at]);
                }
            }
        }
        out[len..].fill(0.0);
        let before = self.voices.len();
        let mut i = 0;
        while i < self.voices.len() {
            if self.voices[i].ended {
                let voice = self.voices.remove(i);
                self.dispose(voice);
            } else {
                i += 1;
            }
        }
        self.set_changed |= self.voices.len() != before;
        let mut i = 0;
        while i < self.fading.len() {
            if self.fading[i].ended || self.fading[i].silent() {
                // In order: the fading voices are summed in it.
                let voice = self.fading.remove(i);
                self.dispose(voice);
            } else {
                i += 1;
            }
        }
        Ok(())
    }

    /// Marks the voices real or virtual for the next block. Under the budget every voice is
    /// real and nothing is ranked; over it the voices are ranked when the set of voices changed,
    /// or when a gain, an emitter or the listener changed and `RERANK_BLOCKS` blocks have passed
    /// since the last ranking. Otherwise the marks of the last ranking hold: the audibility of
    /// an unchanged voice does not change, so they are the marks a new ranking would give.
    fn apply_budget(&mut self) {
        let real = self.config.max_real_voices;
        self.since_rank = self.since_rank.saturating_add(1);
        if self.voices.len() <= real {
            for voice in &mut self.voices {
                voice.real = true;
            }
            self.set_changed = false;
            self.params_changed = false;
            return;
        }
        let due = self.params_changed && self.since_rank >= RERANK_BLOCKS;
        if !(self.set_changed || due) {
            return;
        }
        self.rank();
        for (rank, &(_, _, index)) in self.order.iter().enumerate() {
            if let Some(voice) = self.voices.get_mut(index) {
                voice.real = rank < real;
            }
        }
        self.set_changed = false;
        self.params_changed = false;
        self.since_rank = 0;
    }

    /// Rankings done since the mixer started.
    #[cfg(test)]
    pub(crate) fn ranks(&self) -> u64 {
        self.ranks
    }

    /// Sets the pan of a voice without an emitter.
    ///
    /// # Errors
    /// `ATL-AUDIO-0004` for a voice that is not playing; `ATL-AUDIO-0003` for a pan outside -1
    /// to 1.
    pub fn set_pan(&mut self, id: VoiceId, pan: f32) -> Result<()> {
        if !(-1.0..=1.0).contains(&pan) {
            return Err(err!(INVALID_VALUE, what = "pan", value = pan));
        }
        self.voice_mut(id)?.params.pan = pan;
        Ok(())
    }

    /// Clips resampled at load since the mixer started.
    #[cfg(test)]
    pub(crate) fn resamples(&self) -> u64 {
        self.at_rate.count
    }

    /// Source frames a voice has passed since it started; `None` when it is not playing.
    #[cfg(test)]
    pub(crate) fn position(&self, id: VoiceId) -> Option<f64> {
        self.find(id)
            .and_then(|i| self.voices.get(i))
            .map(Voice::position)
    }

    /// What the mixer is doing.
    #[must_use]
    pub fn stats(&self) -> MixStats {
        let real = self.voices.iter().filter(|v| v.real).count();
        MixStats {
            playing: self.voices.len(),
            real,
            virtual_voices: self.voices.len() - real,
            stolen: self.stolen,
        }
    }
}
