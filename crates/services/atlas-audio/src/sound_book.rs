//! The plays of a run as the simulation knows them (AU-P5a): which clips each play of a sound
//! asset chose, whether its limits let it start, whose voice it took and when it ends.
//!
//! Nothing comes back from the audio side. A sound's **end** is simulated from the length of its
//! file and its pitch, and its **loudness** (what the rule `quietest` compares) from its volume,
//! its clip's gain and the distance curve from the listener; bus gains, the mixer's fades and the
//! voice budget do not count. The calls come in order (the sources of the scene by entity, then
//! the commands of the tick), so the book is the same in a replay, at any thread count and with
//! any output or none.

use std::collections::BTreeMap;

use atlas_core::{err, Result};
use atlas_math::{Real, Vec3};

use crate::errors::INVALID_VALUE;
use crate::mixer::check_params;
use crate::{
    attenuation, choose, Emitter, Layer, PickState, PlayParams, SoundAsset, SoundCommands,
    SoundHandle, StealRule,
};

/// Distance within which a spatial sound of a run is at full gain.
pub const MIN_DISTANCE: Real = 1.0; // fixed: the AudioSource component has only a range in v0 (L-audio-06)

/// Who started a sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    /// The `AudioSource` of the entity with these bits.
    Source(u64),
    /// Code, with this handle.
    Code(SoundHandle),
}

/// How long a sound file plays at its own speed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipTime {
    /// Its frames.
    pub frames: u64,
    /// Frames per second.
    pub rate: u32,
}

/// A play, as the simulation asks for it.
#[derive(Clone, Copy, Debug)]
pub struct SoundStart<'a> {
    /// Who plays.
    pub owner: Owner,
    /// The name of the asset (or of the plain sound file).
    pub path: &'a str,
    /// Its asset ([`SoundAsset::plain`] for a plain file).
    pub asset: &'a SoundAsset,
    /// The length of each clip of the asset, in order.
    pub times: &'a [ClipTime],
    /// How it plays: the volume and the pitch multiply the asset's, its bus is used when the
    /// asset names none.
    pub params: &'a PlayParams,
}

/// A play that started.
#[derive(Clone, Debug, PartialEq)]
pub struct Started {
    /// What to start: each layer with the parameters of its voice, its gain and pitch applied.
    pub layers: Vec<(Layer, PlayParams)>,
    /// Who loses its voice.
    pub stolen: Vec<Owner>,
}

/// What the book says of a play.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// It starts.
    Started(Started),
    /// Refused: the asset is in its cooldown.
    Cooldown,
    /// Refused: the limit is reached and the asset steals no voice.
    Full,
}

/// What a save keeps of an asset.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssetMemory {
    /// Its picks.
    pub picks: PickState,
    /// Ticks until its cooldown ends.
    pub wait: u64,
}

/// A layer of a live play: what is left of it, in ticks, at the tick of the last change.
#[derive(Clone, Copy, Debug)]
struct Part {
    /// Until it starts.
    wait: f64,
    /// Of the file, at the file's own speed.
    left: f64,
    /// The layer's own pitch.
    pitch: f32,
}

/// A play that has not ended.
#[derive(Clone, Debug)]
struct Live {
    path: String,
    /// Its place in the order of the starts.
    start: u64,
    /// The clip it chose.
    clip: u32,
    /// The largest gain of its layers.
    gain: f32,
    volume: f32,
    pitch: f32,
    looping: bool,
    emitter: Option<Emitter>,
    parts: Vec<Part>,
    /// The tick of the last change of `parts`.
    at: u64,
    /// The first tick it no longer plays in.
    end: u64,
}

impl Live {
    /// Works `end` out of what is left at `self.at`.
    fn set_end(&mut self) {
        self.end = u64::MAX;
        if self.looping {
            return;
        }
        let longest = self
            .parts
            .iter()
            .map(|p| p.wait + p.left / f64::from(voice_pitch(self.pitch, p.pitch)))
            .fold(0.0, f64::max);
        self.end = self.at.saturating_add(longest.ceil() as u64);
    }

    /// Moves what is left to tick `now`.
    fn advance(&mut self, now: u64) {
        let passed = now.saturating_sub(self.at) as f64;
        for part in &mut self.parts {
            let waited = part.wait.min(passed);
            part.wait -= waited;
            let played = (passed - waited) * f64::from(voice_pitch(self.pitch, part.pitch));
            // Below 0 for a layer that ended before the longest one, which sets the end.
            part.left -= played;
        }
        self.at = now;
    }

    fn distance(&self, listener: Vec3) -> Real {
        self.emitter.map_or(0.0, |e| e.position.distance(listener))
    }

    fn loudness(&self, listener: Vec3) -> f32 {
        let curve = self.emitter.map_or(1.0, |e| {
            attenuation(self.distance(listener), e.min_distance, e.range)
        });
        self.gain * self.volume * curve
    }
}

/// The plays of a run (see the module documentation), a resource of its simulation.
#[derive(Clone, Debug)]
pub struct SoundBook {
    seed: u64,
    tick_hz: u32,
    /// The tick being decided.
    now: u64,
    /// The last handle whose play was decided.
    settled: u64,
    starts: u64,
    listener: Vec3,
    picks: BTreeMap<String, PickState>,
    /// The first tick an asset with a cooldown plays again in.
    ready: BTreeMap<String, u64>,
    live: BTreeMap<Owner, Live>,
    /// The clip of each sound that ended with the last tick, so a script still reads it.
    ended: BTreeMap<SoundHandle, u32>,
}

impl SoundBook {
    /// The book of a run of `seed` at `tick_hz` ticks a second.
    #[must_use]
    pub fn new(seed: u64, tick_hz: u32) -> Self {
        Self {
            seed,
            tick_hz,
            now: 0,
            settled: 0,
            starts: 0,
            listener: Vec3::ZERO,
            picks: BTreeMap::new(),
            ready: BTreeMap::new(),
            live: BTreeMap::new(),
            ended: BTreeMap::new(),
        }
    }

    /// Starts deciding tick `tick`, heard from `listener`.
    pub fn begin(&mut self, tick: u64, listener: Vec3) {
        self.now = tick;
        self.listener = listener;
    }

    /// Ends the tick: every handle of `commands` is decided, and a sound that does not play in
    /// the next tick has ended.
    pub fn settle(&mut self, commands: &SoundCommands) {
        self.now += 1;
        self.settled = commands.last().0;
        let (now, ended) = (self.now, &mut self.ended);
        ended.clear();
        self.live.retain(|owner, live| {
            let plays = live.end > now;
            if let (false, Owner::Code(handle)) = (plays, owner) {
                ended.insert(*handle, live.clip);
            }
            plays
        });
    }

    fn ticks(&self, ms: f32) -> f64 {
        f64::from(ms) * f64::from(self.tick_hz) / 1000.0
    }

    /// Who loses its voice to a play of `path` by `steal`.
    fn victim(&self, path: &str, steal: StealRule) -> Option<Owner> {
        let mut best: Option<(&Owner, &Live)> = None;
        for entry in self.live.iter().filter(|(_, l)| l.path == path) {
            let (_, live) = entry;
            let better = best.is_none_or(|(_, kept)| {
                let older = live.start < kept.start;
                let by_rule = match steal {
                    StealRule::Oldest | StealRule::None => std::cmp::Ordering::Equal,
                    StealRule::Quietest => live
                        .loudness(self.listener)
                        .total_cmp(&kept.loudness(self.listener)),
                    StealRule::Furthest => kept
                        .distance(self.listener)
                        .total_cmp(&live.distance(self.listener)),
                };
                by_rule.is_lt() || (by_rule.is_eq() && older)
            });
            if better {
                best = Some(entry);
            }
        }
        best.map(|(owner, _)| *owner)
    }

    /// Decides a play: its cooldown, its limit, what it chooses. A refused play and one with a
    /// bad value change nothing.
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for a volume, pitch or place out of range.
    pub fn start(&mut self, start: &SoundStart<'_>) -> Result<Verdict> {
        check_params(start.params)?;
        let (path, asset) = (start.path, start.asset);
        if self.ready.get(path).is_some_and(|&ready| self.now < ready) {
            return Ok(Verdict::Cooldown);
        }
        let mut stolen = Vec::new();
        if let Some(max) = asset.max_instances {
            let playing = self.live.values().filter(|l| l.path == path).count();
            if playing >= max as usize {
                if asset.steal == StealRule::None {
                    return Ok(Verdict::Full);
                }
                stolen.extend(self.victim(path, asset.steal));
            }
        }
        for owner in &stolen {
            self.live.remove(owner);
        }
        if asset.cooldown_ms > 0.0 {
            let wait = self.ticks(asset.cooldown_ms).ceil() as u64;
            self.ready.insert(path.to_owned(), self.now + wait);
        }
        let state = self.picks.entry(path.to_owned()).or_default();
        let layers = choose(asset, path, self.seed, state);
        let clip = layers.first().map_or(0, |l| l.clip);
        let parts = layers.iter().map(|layer| {
            let time = start.times.get(layer.clip as usize);
            let seconds = time.map_or(0.0, |t| t.frames as f64 / f64::from(t.rate.max(1)));
            Part {
                wait: self.ticks(layer.delay_ms),
                left: seconds * f64::from(self.tick_hz),
                pitch: layer.pitch,
            }
        });
        let mut live = Live {
            path: path.to_owned(),
            start: self.starts,
            clip,
            gain: layers.iter().map(|l| l.gain).fold(0.0, f32::max),
            volume: start.params.gain,
            pitch: start.params.pitch,
            looping: start.params.looping,
            emitter: start.params.emitter,
            parts: parts.collect(),
            at: self.now,
            end: 0,
        };
        live.set_end();
        self.starts += 1;
        self.live.insert(start.owner, live);
        let layers = layers
            .into_iter()
            .map(|layer| {
                let params = PlayParams {
                    gain: start.params.gain * layer.gain,
                    pitch: voice_pitch(start.params.pitch, layer.pitch),
                    bus: asset.bus.unwrap_or(start.params.bus),
                    ..start.params.clone()
                };
                (layer, params)
            })
            .collect();
        Ok(Verdict::Started(Started { layers, stolen }))
    }

    /// A sound was stopped.
    pub fn stop(&mut self, owner: Owner) {
        self.live.remove(&owner);
    }

    /// The volume of a sound changed.
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for a value that is not finite or negative.
    pub fn set_volume(&mut self, owner: Owner, volume: f32) -> Result<()> {
        if !(volume.is_finite() && volume >= 0.0) {
            return Err(err!(INVALID_VALUE, what = "volume", value = volume));
        }
        if let Some(live) = self.live.get_mut(&owner) {
            live.volume = volume;
        }
        Ok(())
    }

    /// The pitch of a sound changed: it ends sooner or later.
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for a value not above 0 or over `MAX_PITCH`.
    pub fn set_pitch(&mut self, owner: Owner, pitch: f32) -> Result<()> {
        if !(pitch > 0.0 && pitch <= crate::MAX_PITCH) {
            return Err(err!(INVALID_VALUE, what = "pitch", value = pitch));
        }
        if let Some(live) = self.live.get_mut(&owner) {
            live.advance(self.now);
            live.pitch = pitch;
            live.set_end();
        }
        Ok(())
    }

    /// A spatial sound moved.
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for a place that is not finite.
    pub fn set_position(&mut self, owner: Owner, position: Vec3) -> Result<()> {
        if !position.is_finite() {
            return Err(err!(
                INVALID_VALUE,
                what = "emitter position",
                value = position
            ));
        }
        if let Some(emitter) = self.live.get_mut(&owner).and_then(|l| l.emitter.as_mut()) {
            emitter.position = position;
        }
        Ok(())
    }

    /// Whether `owner`'s sound plays at the tick being decided.
    #[must_use]
    pub fn is_live(&self, owner: Owner) -> bool {
        self.live.contains_key(&owner)
    }

    /// Whether the sound `handle` has not ended, as a system or script asks in a tick: a play
    /// asked for in this tick counts, one that was refused, stolen, stopped or that failed does
    /// not from the next tick on.
    #[must_use]
    pub fn is_playing(&self, commands: &SoundCommands, handle: SoundHandle) -> bool {
        let waits = handle.0 > self.settled && handle <= commands.last();
        waits || self.is_live(Owner::Code(handle))
    }

    /// The place in its asset's list of the clip that the sound `handle` chose (the first one
    /// for mode `layer`), from the tick after the play until the sound ended; `None` before,
    /// after and for a play that did not start.
    #[must_use]
    pub fn clip(&self, handle: SoundHandle) -> Option<u32> {
        self.live
            .get(&Owner::Code(handle))
            .map(|l| l.clip)
            .or_else(|| self.ended.get(&handle).copied())
    }

    /// What a save keeps: the picks and the cooldown left of every asset played, by its name.
    /// What plays is not kept.
    #[must_use]
    pub fn memory(&self) -> BTreeMap<String, AssetMemory> {
        self.picks
            .iter()
            .map(|(path, picks)| {
                let ready = self.ready.get(path).copied().unwrap_or(0);
                let memory = AssetMemory {
                    picks: picks.clone(),
                    wait: ready.saturating_sub(self.now),
                };
                (path.clone(), memory)
            })
            .collect()
    }

    /// A load: the handles count on from `last`, the last one of the saved game. A sound that
    /// code started after it would have the handle of a sound to come, and one started before it
    /// is not in the save: each is stopped, by `commands`, whose waiting ones are forgotten. So a
    /// handle kept from before names a sound that has ended, and no new sound gets it.
    pub fn rewind(&mut self, commands: &mut SoundCommands, last: u64) {
        commands.rewind(SoundHandle(last));
        self.settled = last;
        self.ended.clear();
        self.live.retain(|owner, _| match owner {
            Owner::Code(handle) => {
                commands.stop(*handle);
                false
            }
            Owner::Source(_) => true,
        });
    }

    /// Takes the picks and cooldowns of a save; what plays goes on and still counts.
    pub fn restore(&mut self, memory: BTreeMap<String, AssetMemory>) {
        self.picks.clear();
        self.ready.clear();
        for (path, AssetMemory { picks, wait }) in memory {
            if wait > 0 {
                self.ready
                    .insert(path.clone(), self.now.saturating_add(wait));
            }
            self.picks.insert(path, picks);
        }
    }
}

/// The speed of a voice whose play has the pitch `play` and its layer the pitch `layer`.
#[must_use]
pub fn voice_pitch(play: f32, layer: f32) -> f32 {
    (play * layer).min(crate::MAX_PITCH)
}
