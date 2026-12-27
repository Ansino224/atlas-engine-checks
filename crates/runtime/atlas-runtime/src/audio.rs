//! Sound in a project run (feature `audio`, audio v0 of ADR 0044): the scene's
//! `AudioSource` entities and the sounds played from code, through `atlas-audio`, heard from
//! the first `AudioListener` (by entity order) or, without one, from the live camera.
//!
//! At load, every sound the scene names, and every one the settings declare for code
//! (`audio.preload`), is checked: the path stays inside the project, the bus exists, the file reads
//! with its import settings (`ATL-AUDIO-0001`, `0002`, `0005`, `0006`, `0007`). A sound is kept as
//! its load type says: decoded and shared, compressed, or streamed by each voice.
//!
//! A sound is a file or a **sound asset** (a `.atl` document, AU-P5a): several clips, how a play
//! chooses among them, ranges, a cooldown and a limit of instances. What a play chooses, whether
//! it may start, whose voice it takes and when it ends are decided by the [`SoundBook`] resource,
//! after the tick, in order (sources by entity, then commands), from simulation facts only; the
//! device, its rate and the mixer change none of it.
//!
//! **From code** (L-audio-07): the run holds the [`SoundCommands`] resource. A system writes
//! it (`play`, `stop`, `set_volume`, `set_pitch`, `set_position`, `set_bus`), and the `.as` and
//! Lua scripts reach it through their `sound_*` calls. A play gets its handle at once, from a
//! counter that only grows; the commands are applied after the tick in the order they were
//! written, so the same ticks (a replay) give the same mix. A sound played from code that the
//! settings do not declare is read when it is first played; a command that fails (a missing
//! file, a bad value, an unknown bus) is a diagnostic and the run goes on. A run whose scene
//! has no source creates its audio when code first plays a sound.
//!
//! After each tick (outside the simulation: nothing here writes the world, so the result hash
//! and a replay are the same with or without sound), the run starts every source it sees for
//! the first time with `play_on_start` (so a source spawned later plays too), moves the
//! emitters and the listener to their world matrices, stops the voices of despawned sources,
//! applies the tick's sound commands and commits the tick to the [`AudioDriver`] (AU-P1): the
//! starts, stops and changes as commands stamped with the tick, the listener, the master gain
//! and the sources' gains and places as the tick's latest-wins values. In a headless run the
//! tick is mixed at once on this thread into the null output at 48 kHz; in a window the mix
//! runs on its own audio thread and plays on the sound card
//! ([`ProjectRun::open_audio_device`]), so a slow frame no longer starves the device.

use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_audio::errors::INVALID_VALUE;
use atlas_audio::{
    frames_for_tick, voice_pitch, AudioDriver, AudioOutput, Bus, DriverConfig, Emitter,
    EngineStats, Listener, MixerConfig, NullOutput, OfflineOutput, Owner, PlayParams, Sound,
    SoundBook, SoundCommand, SoundCommands, SoundHandle, SoundStart, Verdict, VoiceId, VoiceParams,
    MIN_DISTANCE,
};
use atlas_core::{err, Diagnostics, Result};
use atlas_ecs::{Entity, World};
use atlas_math::{Mat4, Real, Vec3};
use atlas_scene::{AudioListener, AudioSource, WorldMatrix};
use atlas_sim::Simulation;

use crate::camera_turn;
use crate::content::ContentSource;
use crate::project::{ProjectRun, RunValues};
use crate::sound_files::SoundFiles;
use crate::ActiveCamera;

/// The rate of the null output of a headless run.
const NULL_RATE: u32 = 48_000; // fixed: the common device rate, so a headless run mixes what a window would

/// The audio of a run.
pub(crate) struct RunAudio {
    pub(crate) engine: AudioDriver,
    pub(crate) files: SoundFiles,
    /// Ticks a second of the run.
    rate_hz: u32,
    /// Every source already seen (started or not), with the last pass that found it.
    seen: BTreeMap<Entity, u64>,
    /// The generation of the world the sources of `seen` are of.
    generation: u64,
    /// The voices of every sound that plays or waits to.
    playing: BTreeMap<Owner, Vec<PlayingLayer>>,
    /// The number of the current tick's pass over the sources.
    pass: u64,
    /// Sources prepared on their first sight, the only per-source work that allocates
    /// (tests read it).
    prepared: u64,
    /// The loudness the person set for the whole game, its music and its effects.
    person: [f32; 3],
    /// The heartbeat of a watched run.
    heart: Option<Arc<crate::watchdog::Heartbeat>>,
}

/// One layer of a sound that plays.
struct PlayingLayer {
    /// Gain and pitch of the layer, which the volume and the pitch of the sound multiply.
    gain: f32,
    pitch: f32,
    state: LayerState,
}

enum LayerState {
    Voice(VoiceId),
    Waiting(Box<Waiting>),
}

/// A layer whose delay is not over.
struct Waiting {
    /// The tick it starts in, and the part of that tick that passes first.
    due: u64,
    part: f64,
    /// The sound file, and what its voice plays (a reload does not change it).
    name: String,
    sound: Option<Sound>,
    params: PlayParams,
}

/// The place of a source: its world matrix's translation, the origin without one.
fn place(world: &World, entity: Entity) -> Vec3 {
    world
        .get::<WorldMatrix>(entity)
        .map_or(Vec3::ZERO, |m| m.0.w_axis.truncate())
}

fn check_source(source: &AudioSource) -> Result<Bus> {
    let bus = Bus::from_name(&source.bus)?;
    if !(source.volume.is_finite() && source.volume >= 0.0) {
        return Err(err!(
            INVALID_VALUE,
            what = "AudioSource volume",
            value = source.volume
        ));
    }
    if source.spatial && !(source.range.is_finite() && Real::from(source.range) > MIN_DISTANCE) {
        return Err(err!(
            INVALID_VALUE,
            what = "AudioSource range",
            value = source.range
        ));
    }
    Ok(bus)
}

/// The sources of the world in entity order.
fn sources(world: &mut World) -> Result<Vec<(Entity, AudioSource)>> {
    let mut out = Vec::new();
    world.for_each::<(&AudioSource,)>(|e, (s,)| out.push((e, s.clone())))?;
    out.sort_by_key(|s| s.0);
    Ok(out)
}

/// The owner of the sound of a source.
pub(crate) fn owner_of(entity: Entity) -> Owner {
    Owner::Source(u64::from(entity.generation()) << 32 | u64::from(entity.index()))
}

/// The sound a command is about.
fn handle_of(command: &SoundCommand) -> SoundHandle {
    match command {
        SoundCommand::Play(h, _)
        | SoundCommand::Stop(h)
        | SoundCommand::Volume(h, _)
        | SoundCommand::Pitch(h, _)
        | SoundCommand::Position(h, _)
        | SoundCommand::Bus(h, _) => *h,
    }
}

/// What mixes the sound of a run at `rate_hz` into `output`, from tick `tick`.
fn driver(output: Box<dyn AudioOutput>, rate_hz: u32, tick: u64) -> Result<AudioDriver> {
    let config = DriverConfig {
        first_tick: tick,
        ..DriverConfig::new(MixerConfig::new(NULL_RATE), rate_hz)
    };
    AudioDriver::new(output, config)
}

impl RunAudio {
    /// The audio of a run at `rate_hz` of the project's files `source` from tick `tick`, with no
    /// sound loaded yet.
    pub(crate) fn empty(source: Arc<dyn ContentSource>, rate_hz: u32, tick: u64) -> Result<Self> {
        Ok(Self {
            engine: driver(Box::new(NullOutput::new(NULL_RATE)), rate_hz, tick)?,
            files: SoundFiles::new(source),
            rate_hz,
            seen: BTreeMap::new(),
            generation: 0,
            playing: BTreeMap::new(),
            pass: 0,
            prepared: 0,
            person: [1.0; 3],
            heart: None,
        })
    }

    /// Gives `sim` the [`SoundCommands`] and [`SoundBook`] resources, and returns the audio of
    /// its world with every sound of its sources and of `preload` read; `None` when the world has
    /// no `AudioSource` and `preload` names no sound.
    pub(crate) fn load(
        source: &Arc<dyn ContentSource>,
        preload: &[String],
        run: RunValues,
        sim: &mut Simulation,
    ) -> Result<Option<Self>> {
        sim.resources.insert(SoundCommands::default());
        sim.resources.insert(SoundBook::new(run.seed, run.rate_hz));
        let found = sources(&mut sim.world)?;
        if found.is_empty() && preload.is_empty() {
            return Ok(None);
        }
        let mut audio = Self::empty(Arc::clone(source), run.rate_hz, 0)?;
        for (_, audio_source) in &found {
            check_source(audio_source)?;
            // A source may have no sound yet.
            if audio_source.sound.is_empty() {
                continue;
            }
            audio.preload(&audio_source.sound, audio_source.looping)?;
        }
        for sound in preload {
            audio.preload(sound, false)?;
        }
        Ok(Some(audio))
    }

    /// Reads the sound `name`; a clip at another rate than the mixer's is resampled now, not on
    /// its first play.
    fn preload(&mut self, name: &str, looping: bool) -> Result<()> {
        let sound = self.files.load(name)?;
        for clip in &sound.asset.clips {
            if let Some(clip) = self.files.clip(&clip.sound) {
                self.engine.preload(clip, looping);
            }
        }
        Ok(())
    }

    /// Sources prepared by the ticks.
    #[cfg(test)]
    pub(crate) fn prepared(&self) -> u64 {
        self.prepared
    }

    /// How the mixer plays the layers of the sound of `owner` that have started.
    #[cfg(test)]
    pub(crate) fn layer_params(&self, owner: Owner) -> Vec<PlayParams> {
        let layers = self.playing.get(&owner).map_or(&[][..], Vec::as_slice);
        let mixer = self.engine.mixer();
        layers
            .iter()
            .filter_map(|l| match l.state {
                LayerState::Voice(v) => mixer?.params(v).cloned(),
                LayerState::Waiting(_) => None,
            })
            .collect()
    }

    /// Plays the sound `name` for `owner` as the book decides it.
    fn start(
        &mut self,
        book: &mut SoundBook,
        owner: Owner,
        name: &str,
        params: &PlayParams,
    ) -> Result<()> {
        let files = &mut self.files;
        let sound = match &self.heart {
            Some(heart) if !files.has(name) => heart.work("audio.load", || files.load(name)),
            _ => files.load(name),
        }?;
        let verdict = book.start(&SoundStart {
            owner,
            path: name,
            asset: &sound.asset,
            times: &sound.times,
            params,
        })?;
        let Verdict::Started(started) = verdict else {
            return Ok(());
        };
        for stolen in started.stolen {
            self.silence(stolen);
        }
        let mut layers = Vec::with_capacity(started.layers.len());
        for (layer, params) in started.layers {
            let Some(clip) = sound.asset.clips.get(layer.clip as usize) else {
                continue;
            };
            let voice = self.files.sound(&clip.sound)?;
            let state = if layer.delay_ms > 0.0 {
                let ticks = f64::from(layer.delay_ms) * f64::from(self.rate_hz) / 1000.0;
                LayerState::Waiting(Box::new(Waiting {
                    due: self.engine.tick() + ticks as u64,
                    part: ticks.fract(),
                    name: clip.sound.clone(),
                    sound: Some(voice),
                    params,
                }))
            } else {
                LayerState::Voice(self.engine.play(voice, params)?)
            };
            layers.push(PlayingLayer {
                gain: layer.gain,
                pitch: layer.pitch,
                state,
            });
        }
        self.playing.insert(owner, layers);
        Ok(())
    }

    /// Stops the voices of `owner`.
    fn silence(&mut self, owner: Owner) {
        for layer in self.playing.remove(&owner).unwrap_or_default() {
            if let LayerState::Voice(voice) = layer.state {
                self.engine.stop(voice);
            }
        }
    }

    /// Starts the layers whose delay ends in this tick, after its commands (they may have
    /// changed or stopped them), and forgets the sounds whose voices ended.
    fn start_due(&mut self, diagnostics: &Diagnostics) {
        let engine = &mut self.engine;
        let tick = engine.tick();
        let frames = frames_for_tick(engine.sample_rate(), self.rate_hz, tick);
        self.playing.retain(|_, layers| {
            layers.retain_mut(|layer| {
                let waiting = match &mut layer.state {
                    LayerState::Voice(voice) => return engine.is_playing(*voice),
                    LayerState::Waiting(waiting) if waiting.due > tick => return true,
                    LayerState::Waiting(waiting) => waiting,
                };
                let offset = (waiting.part * frames as f64) as u32;
                let Some(sound) = waiting.sound.take() else {
                    return false;
                };
                match engine.play_at(offset, sound, waiting.params.clone()) {
                    Ok(voice) => {
                        layer.state = LayerState::Voice(voice);
                        true
                    }
                    Err(error) => {
                        let diagnostic = error
                            .to_diagnostic()
                            .with_context("tick", tick.to_string())
                            .with_subject(format!("sound:{}", waiting.name));
                        diagnostics.report(diagnostic);
                        false
                    }
                }
            });
            !layers.is_empty()
        });
    }

    /// Applies one command; a handle whose sound ended (or never played) changes nothing.
    fn apply(&mut self, book: &mut SoundBook, command: &SoundCommand) -> Result<()> {
        let owner = Owner::Code(handle_of(command));
        if let SoundCommand::Play(_, play) = command {
            let params = PlayParams {
                gain: play.volume,
                pitch: play.pitch,
                bus: play.bus,
                looping: play.looping,
                emitter: play.position.map(|position| Emitter {
                    position,
                    min_distance: MIN_DISTANCE,
                    range: Real::from(play.range),
                }),
                ..PlayParams::default()
            };
            return self.start(book, owner, &play.sound, &params);
        }
        if book.is_live(owner) {
            match command {
                SoundCommand::Stop(_) => book.stop(owner),
                SoundCommand::Volume(_, volume) => book.set_volume(owner, *volume)?,
                SoundCommand::Pitch(_, pitch) => book.set_pitch(owner, *pitch)?,
                SoundCommand::Position(_, position) => book.set_position(owner, *position)?,
                SoundCommand::Bus(..) | SoundCommand::Play(..) => {}
            }
        }
        if let SoundCommand::Stop(_) = command {
            self.silence(owner);
            return Ok(());
        }
        let engine = &mut self.engine;
        for layer in self.playing.get_mut(&owner).into_iter().flatten() {
            let gain = |volume: f32| volume * layer.gain;
            let speed = |pitch: f32| voice_pitch(pitch, layer.pitch);
            match (&mut layer.state, command) {
                (LayerState::Voice(voice), _) if !engine.is_playing(*voice) => {}
                (LayerState::Voice(v), SoundCommand::Volume(_, x)) => {
                    engine.set_gain(*v, gain(*x))?;
                }
                (LayerState::Voice(v), SoundCommand::Pitch(_, x)) => {
                    engine.set_pitch(*v, speed(*x))?;
                }
                (LayerState::Voice(v), SoundCommand::Position(_, at)) => {
                    engine.set_emitter_position(*v, *at)?;
                }
                (LayerState::Voice(v), SoundCommand::Bus(_, bus)) => engine.set_bus(*v, *bus)?,
                (LayerState::Waiting(w), SoundCommand::Volume(_, x)) => w.params.gain = gain(*x),
                (LayerState::Waiting(w), SoundCommand::Pitch(_, x)) => w.params.pitch = speed(*x),
                (LayerState::Waiting(w), SoundCommand::Position(_, at)) => {
                    if let Some(emitter) = w.params.emitter.as_mut() {
                        emitter.position = *at;
                    }
                }
                (LayerState::Waiting(w), SoundCommand::Bus(_, bus)) => w.params.bus = *bus,
                (_, SoundCommand::Play(..) | SoundCommand::Stop(_)) => {}
            }
        }
        Ok(())
    }

    /// Moves the sounds of the sources that play to their entities and volumes.
    fn follow_sources(&mut self, world: &World, book: &mut SoundBook) -> Result<()> {
        for &entity in self.seen.keys() {
            let owner = owner_of(entity);
            let layers = self.playing.get_mut(&owner);
            let live = book.is_live(owner);
            if layers.is_none() && !live {
                continue;
            }
            let Some(source) = world.get::<AudioSource>(entity) else {
                continue;
            };
            let position = place(world, entity);
            if live {
                book.set_volume(owner, source.volume)?;
                book.set_position(owner, position)?;
            }
            for layer in layers.into_iter().flatten() {
                let gain = source.volume * layer.gain;
                match &mut layer.state {
                    LayerState::Voice(voice) if self.engine.is_playing(*voice) => {
                        self.engine.set_voice_params(VoiceParams {
                            voice: *voice,
                            gain,
                            position: Some(position),
                        })?;
                    }
                    LayerState::Voice(_) => {}
                    LayerState::Waiting(waiting) => {
                        waiting.params.gain = gain;
                        if let Some(emitter) = waiting.params.emitter.as_mut() {
                            emitter.position = position;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Marks the sources still in the world, forgets the others and stops their sounds. Returns
    /// those not seen before, in no order (nothing else is listed).
    fn sweep_sources(&mut self, world: &mut World, book: &mut SoundBook) -> Result<Vec<Entity>> {
        self.pass += 1;
        let pass = self.pass;
        let (mut fresh, mut alive) = (Vec::new(), 0_usize);
        let seen = &mut self.seen;
        world.for_each::<(&AudioSource,)>(|e, _| match seen.get_mut(&e) {
            Some(last) => {
                *last = pass;
                alive += 1;
            }
            None => fresh.push(e),
        })?;
        if alive < self.seen.len() {
            let mut gone = Vec::new();
            self.seen.retain(|entity, last| {
                if *last != pass {
                    gone.push(owner_of(*entity));
                }
                *last == pass
            });
            for owner in gone {
                book.stop(owner);
                self.silence(owner);
            }
        }
        Ok(fresh)
    }

    /// Starts the sources seen for the first time and stops those of despawned entities.
    fn tick_sources(&mut self, world: &mut World, book: &mut SoundBook) -> Result<()> {
        let mut fresh = self.sweep_sources(world, book)?;
        self.follow_sources(world, book)?;
        fresh.sort_unstable();
        for entity in fresh {
            self.prepared += 1;
            self.seen.insert(entity, self.pass);
            let Some(source) = world.get::<AudioSource>(entity) else {
                continue;
            };
            if !source.play_on_start || source.sound.is_empty() {
                continue;
            }
            let params = PlayParams {
                gain: source.volume,
                bus: check_source(source)?,
                looping: source.looping,
                emitter: source.spatial.then(|| Emitter {
                    position: place(world, entity),
                    min_distance: MIN_DISTANCE,
                    range: Real::from(source.range),
                }),
                ..PlayParams::default()
            };
            self.start(book, owner_of(entity), &source.sound, &params)?;
        }
        Ok(())
    }

    /// Plays the sounds of tick `tick` of `world`, heard from `camera` when no entity has an
    /// `AudioListener`, with the commands written during the tick; a command that fails is
    /// reported to `diagnostics`.
    fn tick(
        &mut self,
        world: &mut World,
        camera: Option<Listener>,
        tick: u64,
        commands: &[SoundCommand],
        book: &mut SoundBook,
        diagnostics: &Diagnostics,
    ) -> Result<()> {
        let mut ears: Option<(Entity, f32, Mat4)> = None;
        world.for_each::<(&AudioListener, &WorldMatrix)>(|e, (l, m)| {
            if ears.is_none_or(|(first, ..)| e < first) {
                ears = Some((e, l.volume, m.0));
            }
        })?;
        let (volume, listener) = match ears {
            Some((entity, volume, matrix)) => {
                let listener = Listener {
                    position: matrix.w_axis.truncate(),
                    rotation: camera_turn::of(world, entity, &matrix),
                };
                (volume, listener)
            }
            None => (1.0, camera.unwrap_or_default()),
        };
        self.engine.set_listener(listener);
        let [master, music, effects] = self.person;
        self.engine.set_bus_gain(Bus::Master, volume * master)?;
        self.engine.set_bus_gain(Bus::Music, music)?;
        self.engine.set_bus_gain(Bus::Effects, effects)?;
        book.begin(tick, listener.position);
        self.tick_sources(world, book)?;
        for command in commands {
            if let Err(error) = self.apply(book, command) {
                let diagnostic = error
                    .to_diagnostic()
                    .with_context("tick", tick.to_string())
                    .with_subject(format!("sound:{}", handle_of(command).0));
                diagnostics.report(diagnostic);
            }
        }
        self.start_due(diagnostics);
        self.engine.end_tick()?;
        Ok(())
    }
}

/// Plays the sounds of the tick just run (tick `tick`): one line of `ProjectRun::step`. The
/// commands the tick wrote are taken from the [`SoundCommands`] resource; a run with no audio
/// yet creates it when there are some. The [`SoundBook`] then has every handle of the tick
/// decided and what ended taken out.
pub(crate) fn after_tick(run: &mut ProjectRun, tick: u64) -> Result<()> {
    let sim = run.host.sim_mut();
    let commands = sim
        .resources
        .get_mut::<SoundCommands>()
        .map(SoundCommands::take)
        .unwrap_or_default();
    if run.audio.is_none() && !commands.is_empty() {
        let rate_hz = run.values.rate_hz;
        run.audio = Some(RunAudio::empty(Arc::clone(&run.source), rate_hz, tick)?);
    }
    let Some(mut book) = sim.resources.remove::<SoundBook>() else {
        return Ok(());
    };
    let mut played = Ok(());
    if let Some(audio) = run.audio.as_mut() {
        if audio.heart.is_none() {
            audio.heart.clone_from(&run.heart);
        }
        if let Some(settings) = sim.resources.get::<crate::PlayerSettings>() {
            audio.person = settings.volumes();
        }
        let camera = sim
            .resources
            .get::<ActiveCamera>()
            .and_then(|c| c.0)
            .map(|c| Listener {
                position: c.position,
                rotation: c.rotation,
            });
        played = audio.tick(
            &mut sim.world,
            camera,
            tick,
            &commands,
            &mut book,
            &sim.diagnostics,
        );
    } else {
        book.begin(tick, Vec3::ZERO);
    }
    if let Some(commands) = sim.resources.get::<SoundCommands>() {
        book.settle(commands);
    }
    sim.resources.insert(book);
    played
}

/// The sound of `next` goes on in the output of the run whose place it takes at `tick`: the device
/// stays open, and what played stops.
pub(crate) fn go_on(next: &mut ProjectRun, before: Option<RunAudio>, tick: u64) -> Result<()> {
    let rate_hz = next.values.rate_hz;
    if before.is_none() && next.audio.is_none() {
        return Ok(());
    }
    let audio = match &mut next.audio {
        Some(audio) => audio,
        none => none.insert(RunAudio::empty(Arc::clone(&next.source), rate_hz, tick)?),
    };
    let engine = if let Some(mut before) = before {
        let owners: Vec<Owner> = before.playing.keys().copied().collect();
        for owner in owners {
            before.silence(owner);
        }
        before.engine
    } else {
        driver(Box::new(NullOutput::new(NULL_RATE)), rate_hz, tick)?
    };
    let own = std::mem::replace(&mut audio.engine, engine);
    audio.engine.take_clips(own);
    Ok(())
}

/// After a load put another world in place, forgets the sources that world does not have: it gives
/// the identifiers used since the save out again, so the next tick may make a new source with the
/// identifier of one (SV-6). A source it has goes on, its sound too (L-audio-15).
pub(crate) fn after_load(run: &mut ProjectRun) -> Result<()> {
    let sim = run.host.sim_mut();
    let Some(audio) = run.audio.as_mut() else {
        return Ok(());
    };
    let generation = sim.world.generation();
    if std::mem::replace(&mut audio.generation, generation) == generation {
        return Ok(());
    }
    if let Some(book) = sim.resources.get_mut::<SoundBook>() {
        audio.sweep_sources(&mut sim.world, book)?;
    }
    Ok(())
}

impl ProjectRun {
    /// What the run's audio has played; `None` while the run has no sound (no `AudioSource` in
    /// the scene and nothing played from code yet).
    #[must_use]
    pub fn audio_stats(&self) -> Option<EngineStats> {
        self.audio.as_ref().map(|a| a.engine.stats())
    }

    /// Plays the run's sound from now on into memory, mixed at 48 kHz on this thread, for a test or
    /// a capture that hears it ([`ProjectRun::heard`]). What plays now is cut.
    ///
    /// # Errors
    /// The mixer cannot be made (it never fails at this rate).
    pub fn hear_offline(&mut self) -> Result<()> {
        let (rate_hz, tick) = (self.values.rate_hz, self.ticks());
        let audio = match &mut self.audio {
            Some(audio) => audio,
            none => none.insert(RunAudio::empty(Arc::clone(&self.source), rate_hz, tick)?),
        };
        audio.playing.clear();
        audio.engine = driver(Box::new(OfflineOutput::new(NULL_RATE)), rate_hz, tick)?;
        Ok(())
    }

    /// What the run has played since [`ProjectRun::hear_offline`]: stereo samples at 48 kHz.
    #[must_use]
    pub fn heard(&self) -> Option<&[f32]> {
        self.audio.as_ref().and_then(|a| a.engine.output_samples())
    }

    /// Plays the run's sound on the system's default output device instead of the null
    /// output (what a window does), mixed on its own audio thread, creating the run's audio
    /// when the scene has no source (code may play a sound later); `true` when the device
    /// plays.
    ///
    /// # Errors
    /// `ATL-AUDIO-0008` when no device can be opened (the run is silent, and the audio thread
    /// opens the default device once there is one: RR-9) or the audio thread cannot start.
    #[cfg(feature = "window")]
    pub fn open_audio_device(&mut self) -> Result<bool> {
        if self.audio.is_none() {
            let (rate_hz, tick) = (self.values.rate_hz, self.ticks());
            self.audio = Some(RunAudio::empty(Arc::clone(&self.source), rate_hz, tick)?);
        }
        let Some(audio) = self.audio.as_mut() else {
            return Ok(false);
        };
        let (tell, told) = std::sync::mpsc::channel();
        audio.engine.run_on_thread(move || {
            let mut device = atlas_audio::DeviceOutput::open();
            // The receiver waits below: a send cannot fail.
            let _ = tell.send(device.take_missing());
            Ok(Box::new(device) as Box<dyn AudioOutput>)
        })?;
        // The thread has opened its output by now; an engine already on its thread told nothing.
        match told.try_recv() {
            Ok(Some(missing)) => Err(missing),
            _ => Ok(true),
        }
    }
}
