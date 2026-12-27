//! The audio thread (AU-P1): the command ring under overflow, the latest-wins parameter
//! blocks, a command landing on its sample, the live mix equal to the offline render, a held
//! game thread (a counted stall, no click) and a core that never allocates or frees.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atlas_math::{Quat, Real, Vec3};

use crate::thread::{Pump, Step};
use crate::{
    command_ring, frames_for_tick, param_block, AudioDriver, AudioOutput, Bus, Clip, DriverConfig,
    Emitter, EngineStats, Listener, MixerConfig, NullOutput, OfflineOutput, PlayParams, SampleRing,
    Sound, VoiceId, VoiceParams, LEAD_MS, LOW_MS,
};

/// How long a test waits for the audio thread before it calls it hung: a guard against a hang only,
/// never a speed claim (three agents' builds stretched short guards past, 2026-12-06).
const HANG: Duration = Duration::from_mins(5);

const RATE: u32 = 48_000;
const HZ: u32 = 60;
/// Frames of one tick at `RATE` and `HZ`.
const TICK: usize = 800;

fn driver(output: Box<dyn AudioOutput>, commands: usize) -> AudioDriver {
    let mut config = DriverConfig::new(MixerConfig::new(output.sample_rate()), HZ);
    config.commands = commands;
    AudioDriver::new(output, config).unwrap()
}

/// The clips made ready for a driver go to the one that takes its place, those of the other rate
/// and its own do not.
#[test]
fn a_driver_takes_the_clips_of_the_next_scene() {
    let at = |rate| driver(Box::new(NullOutput::new(rate)), 16);
    let other = Arc::new(Clip::new(44_100, 1, vec![0.5; 441]).unwrap());
    let (mut now, mut next, mut far) = (at(RATE), at(RATE), at(32_000));
    let own = Arc::new(Clip::new(22_050, 1, vec![0.5; 441]).unwrap());
    now.preload(&own, false);
    next.preload(&other, false);
    far.preload(&other, false);
    now.take_clips(next);
    assert_eq!(now.ready_clips(), 1);
    now.preload(&other, false);
    assert_eq!(now.ready_clips(), 1, "it was ready");
    now.take_clips(far);
    assert_eq!(now.ready_clips(), 0);
}

/// A mono clip at `RATE`: a sine of `hz` at half scale (`hz` 0: a constant half).
fn clip(hz: f64, frames: usize) -> Arc<Clip> {
    let samples = (0..frames)
        .map(|n| {
            if hz == 0.0 {
                0.5
            } else {
                (0.5 * (std::f64::consts::TAU * hz * n as f64 / f64::from(RATE)).sin()) as f32
            }
        })
        .collect();
    Arc::new(Clip::new(RATE, 1, samples).unwrap())
}

fn looping() -> PlayParams {
    PlayParams {
        looping: true,
        ..PlayParams::default()
    }
}

/// Waits for `done` with a deadline (never a fixed sleep).
fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + HANG;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// An output with no clock that keeps what it gets where the test reads it.
struct Capture {
    samples: Arc<Mutex<Vec<f32>>>,
}

impl AudioOutput for Capture {
    fn sample_rate(&self) -> u32 {
        RATE
    }

    fn frames_wanted(&mut self, due: usize) -> usize {
        due
    }

    fn write(&mut self, stereo: &[f32]) -> atlas_core::Result<()> {
        self.samples.lock().unwrap().extend_from_slice(stereo);
        Ok(())
    }
}

/// What a device the test plays by hand holds and has played.
#[derive(Default)]
struct DeviceState {
    queue: VecDeque<f32>,
    played: Vec<f32>,
}

/// A device that holds at most `target` frames and plays them when the test says ([`play`]).
struct Device {
    target: usize,
    state: Arc<Mutex<DeviceState>>,
}

impl AudioOutput for Device {
    fn sample_rate(&self) -> u32 {
        RATE
    }

    fn frames_wanted(&mut self, _due: usize) -> usize {
        self.target
            .saturating_sub(self.state.lock().unwrap().queue.len() / 2)
    }

    fn write(&mut self, stereo: &[f32]) -> atlas_core::Result<()> {
        self.state.lock().unwrap().queue.extend(stereo);
        Ok(())
    }

    fn queued(&self) -> Option<usize> {
        Some(self.state.lock().unwrap().queue.len() / 2)
    }
}

fn play(state: &Mutex<DeviceState>, frames: usize) {
    let mut state = state.lock().unwrap();
    let n = (frames * 2).min(state.queue.len());
    let taken: Vec<f32> = state.queue.drain(..n).collect();
    state.played.extend(taken);
}

#[test]
fn command_ring_keeps_order_under_overflow() {
    let (tx, rx) = command_ring::<u32>(3);
    assert_eq!(tx.capacity(), 4, "rounded up to a power of two");
    assert_eq!(rx.pop(), None);
    for v in 0..4 {
        tx.push(v).unwrap();
    }
    assert_eq!(tx.push(4), Err(4), "a full ring gives the value back");
    assert_eq!(tx.len(), 4);
    assert_eq!((rx.pop(), rx.pop()), (Some(0), Some(1)));
    tx.push(4).unwrap();
    tx.push(5).unwrap();
    assert_eq!(tx.push(6), Err(6));
    let rest: Vec<_> = std::iter::from_fn(|| rx.pop()).collect();
    assert_eq!(rest, [2, 3, 4, 5]);
    // Against a plain queue over many wraps.
    let (tx, rx) = command_ring::<u64>(8);
    let mut model = VecDeque::new();
    let (mut seed, mut next) = (7_u64, 0_u64);
    for _ in 0..20_000 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        if seed >> 62 < 2 {
            match tx.push(next) {
                Ok(()) => model.push_back(next),
                Err(v) => assert_eq!((v, model.len()), (next, 8)),
            }
            next += 1;
        } else {
            assert_eq!(rx.pop(), model.pop_front());
        }
        assert_eq!(rx.len(), model.len());
    }
    // Across threads, every value arrives once and in order through a small ring.
    let (tx, rx) = command_ring::<u64>(8);
    let writer = std::thread::spawn(move || {
        let mut next = 0;
        while next < 100_000 {
            match tx.push(next) {
                Ok(()) => next += 1,
                Err(_) => std::thread::yield_now(),
            }
        }
    });
    let mut expected = 0;
    while expected < 100_000 {
        match rx.pop() {
            Some(v) => {
                assert_eq!(v, expected);
                expected += 1;
            }
            None => std::thread::yield_now(),
        }
    }
    writer.join().unwrap();
}

#[test]
fn param_block_is_latest_wins_and_never_torn() {
    let (mut writer, mut reader) = param_block(&0_u32);
    assert!(!reader.update(), "nothing published");
    assert_eq!(reader.read(|v| *v), Some(0));
    for v in 1..=3 {
        writer.publish(|slot| *slot = v);
    }
    assert!(reader.update());
    assert_eq!(reader.read(|v| *v), Some(3), "the latest wins");
    assert!(!reader.update(), "taken once");
    assert_eq!(reader.read(|v| *v), Some(3), "kept until a new one");
    writer.publish(|slot| *slot = 4);
    assert!(reader.update());
    assert_eq!(reader.read(|v| *v), Some(4));
    // Across threads: a block is read whole, and never older than one read before.
    let (mut writer, mut reader) = param_block(&[0_u64; 32]);
    let last = 50_000;
    let thread = std::thread::spawn(move || {
        for n in 1..=last {
            writer.publish(|slot| *slot = [n; 32]);
        }
    });
    let mut seen = 0;
    while seen < last {
        reader.update();
        let block = reader.read(|b| *b).unwrap();
        assert!(block.iter().all(|v| *v == block[0]), "torn: {block:?}");
        assert!(block[0] >= seen, "went back from {seen} to {}", block[0]);
        seen = block[0];
    }
    thread.join().unwrap();
}

#[test]
fn command_lands_on_its_sample() {
    let dc = clip(0.0, 4800);
    for (tick, offset) in [(0_u64, 0_u32), (2, 0), (2, 1), (3, 127), (3, 129), (4, 799)] {
        let mut d = driver(Box::new(OfflineOutput::new(RATE)), 64);
        for t in 0..=tick + 1 {
            if t == tick {
                d.play_at(offset, Sound::Clip(Arc::clone(&dc)), looping())
                    .unwrap();
            }
            d.end_tick().unwrap();
        }
        let out = d.output_samples().unwrap();
        let before: usize = (0..tick).map(|t| frames_for_tick(RATE, HZ, t)).sum();
        let land = before + offset as usize;
        // The fade-in starts at 0 on the landing frame and is heard from the next one.
        assert!(
            out[..=land * 2].iter().all(|s| *s == 0.0),
            "({tick}, {offset}): sound before frame {land}"
        );
        assert!(
            out[(land + 1) * 2] > 0.0,
            "({tick}, {offset}): silent after {land}"
        );
    }
    // An offset past the tick is refused where it is written.
    let mut d = driver(Box::new(NullOutput::new(RATE)), 64);
    let past = u32::try_from(TICK).unwrap();
    assert!(d.play_at(past, Sound::Clip(dc), looping()).is_err());
}

/// The scripted run: two loops (one spatial), a one-shot at a sample, a pitch, a bus, a gain
/// and a stop; `moving` also moves the listener, the master gain and the spatial voice every
/// tick (latest-wins values).
fn script(d: &mut AudioDriver, tick: u64, moving: bool, voices: &mut Vec<VoiceId>) {
    match tick {
        0 => {
            let spatial = PlayParams {
                emitter: Some(Emitter {
                    position: Vec3::new(2.0, 0.0, -2.0),
                    min_distance: 1.0,
                    range: 20.0,
                }),
                ..looping()
            };
            voices.push(d.play(Sound::Clip(clip(220.0, 4800)), spatial).unwrap());
            let music = PlayParams {
                gain: 0.5,
                bus: Bus::Music,
                ..looping()
            };
            let chord = Sound::Clip(clip(330.0, 2400));
            voices.push(d.play_at(300, chord, music).unwrap());
        }
        5 => {
            let shot = Sound::Clip(clip(550.0, 2400));
            voices.push(d.play_at(517, shot, PlayParams::default()).unwrap());
        }
        10 => d.set_pitch(voices[1], 1.5).unwrap(),
        12 => d.set_bus(voices[1], Bus::Effects).unwrap(),
        14 => d.set_gain(voices[1], 0.25).unwrap(),
        20 => assert!(d.stop(voices[0])),
        _ => {}
    }
    if moving {
        let yaw = (tick as Real * 7.0).to_radians();
        d.set_listener(Listener {
            position: Vec3::ZERO,
            rotation: Quat::from_rotation_y(yaw),
        });
        d.set_bus_gain(Bus::Master, 1.0 - tick as f32 / 100.0)
            .unwrap();
        let params = VoiceParams {
            voice: voices[0],
            gain: 0.8,
            position: Some(Vec3::new(2.0 - tick as Real * 0.1, 0.0, -2.0)),
        };
        d.set_voice_params(params).unwrap();
    }
}

const TICKS: u64 = 30;

fn offline(moving: bool) -> Vec<f32> {
    let mut d = driver(Box::new(OfflineOutput::new(RATE)), 64);
    let mut voices = Vec::new();
    for tick in 0..TICKS {
        script(&mut d, tick, moving, &mut voices);
        d.end_tick().unwrap();
    }
    d.output_samples().unwrap().to_vec()
}

fn live(moving: bool) -> (Vec<f32>, EngineStats) {
    let samples = Arc::new(Mutex::new(Vec::new()));
    let mut d = driver(Box::new(NullOutput::new(RATE)), 64);
    let shared = Arc::clone(&samples);
    d.run_on_thread(move || Ok(Box::new(Capture { samples: shared }) as Box<dyn AudioOutput>))
        .unwrap();
    assert!(d.is_threaded() && d.mixer().is_none());
    let mut voices = Vec::new();
    for tick in 0..TICKS {
        script(&mut d, tick, moving, &mut voices);
        d.end_tick().unwrap();
        if moving {
            // Latest wins: a value is only sure to be heard if the audio side reached its tick
            // before the next one is written, so this run steps with it.
            let due = (tick + 1) * TICK as u64;
            wait_for("the tick", || d.stats().frames == due);
        }
    }
    let total = TICKS * TICK as u64;
    wait_for("the render", || d.stats().frames == total);
    let stats = d.stats();
    drop(d);
    let out = samples.lock().unwrap().clone();
    (out, stats)
}

#[test]
fn live_and_offline_mix_match() {
    for moving in [false, true] {
        let expected = offline(moving);
        assert!(expected.iter().any(|s| s.abs() > 0.1), "audible");
        let (got, stats) = live(moving);
        assert_eq!(got.len(), expected.len());
        assert!(got == expected, "moving {moving}: the live mix differs");
        assert_eq!((stats.late, stats.stalls, stats.errors), (0, 0, 0));
        if moving {
            // Stepped with the audio side, so every tick's values were read.
            assert_eq!(stats.skipped, 0);
        }
    }
}

#[test]
fn values_apply_at_the_start_of_their_tick() {
    let mut d = driver(Box::new(OfflineOutput::new(RATE)), 64);
    d.play(Sound::Clip(clip(0.0, 4800)), looping()).unwrap();
    for tick in 0..5 {
        if tick == 3 {
            d.set_bus_gain(Bus::Master, 0.0).unwrap();
        }
        d.end_tick().unwrap();
    }
    let out = d.output_samples().unwrap();
    let start = 3 * TICK;
    assert!(out[(start - 1) * 2] > 0.3, "full before its tick");
    assert!(
        out[(start + 1) * 2] < out[(start - 1) * 2],
        "ramps from its first frame"
    );
    // The ramp rests from the first sub-block edge after RAMP_MS (256 frames at 48 kHz).
    assert!(out[(start + 256) * 2..].iter().all(|s| *s == 0.0));
    assert_eq!(d.stats().skipped, 0, "inline, every block is read");
}

#[test]
fn stall_is_counted_not_silent() {
    let state = Arc::new(Mutex::new(DeviceState::default()));
    let device = Device {
        target: 3 * TICK,
        state: Arc::clone(&state),
    };
    let mut d = driver(Box::new(device), 64);
    let mut pump = Pump::new(RATE);
    let step = |d: &mut AudioDriver, pump: &mut Pump| {
        let (core, output) = d.inline_parts().unwrap();
        pump.step(core, output).unwrap()
    };
    let lead = (RATE * LEAD_MS / 1000) as usize;
    let low = (RATE * LOW_MS / 1000) as usize;
    // An empty device gets the lead in silence before the first tick.
    let voice = d.play(Sound::Clip(clip(200.0, 9600)), looping()).unwrap();
    d.commit_only();
    assert_eq!(step(&mut d, &mut pump), Step::Preroll);
    assert_eq!(state.lock().unwrap().queue.len(), lead * 2);
    for _ in 0..4 {
        assert_eq!(step(&mut d, &mut pump), Step::Rendered);
        play(&state, TICK);
        d.commit_only();
    }
    assert_eq!(step(&mut d, &mut pump), Step::Rendered);
    // The game holds: nothing is committed while the device plays on.
    assert_eq!(step(&mut d, &mut pump), Step::Idle, "enough is queued");
    let queued = state.lock().unwrap().queue.len() / 2;
    play(&state, queued - low + 1);
    assert_eq!(step(&mut d, &mut pump), Step::Stalled);
    let mut stalls = 1;
    for _ in 0..20 {
        play(&state, 128);
        if step(&mut d, &mut pump) == Step::Stalled {
            stalls += 1;
        }
    }
    let counted = d.stats();
    assert_eq!((counted.stalls, counted.late), (stalls, 0));
    let rendered = usize::try_from(counted.frames).unwrap();
    // The game comes back: the stop it writes lands on a frame already rendered.
    assert!(d.stop(voice));
    for _ in 0..5 {
        d.commit_only();
    }
    while step(&mut d, &mut pump) != Step::Idle {}
    assert_eq!(d.stats().late, 1);
    play(&state, 100 * TICK);
    let played = state.lock().unwrap().played.clone();
    let left: Vec<f32> = played.iter().step_by(2).copied().collect();
    let start = left.iter().position(|s| *s != 0.0).unwrap();
    assert!(start > lead, "the lead was silence");
    let end = left.iter().rposition(|s| *s != 0.0).unwrap();
    assert!(
        end >= lead + rendered,
        "the sound went on through the stall: {end} < {}",
        lead + rendered
    );
    // From the first sound to the stop, never a gap or a step: a 200 Hz sine at 0.35 moves
    // at most 0.009 a frame.
    let jump = left[start..end]
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0_f32, f32::max);
    assert!(jump < 0.02, "a click of {jump}");
}

/// The game commits its first tick up to a whole tick after the device starts: the lead covers
/// that at a slow rate too, so nothing it sends lands late, and it is what it was at 60 Hz.
#[test]
fn the_lead_is_longer_than_a_tick_at_a_slow_rate() {
    let at_60 = (RATE * LEAD_MS / 1000) as usize;
    for (hz, lead) in [
        (20, 3600),
        (30, 2400),
        (60, at_60),
        (120, at_60),
        (480, at_60),
    ] {
        let state = Arc::new(Mutex::new(DeviceState::default()));
        let tick = frames_for_tick(RATE, hz, 0);
        let device = Device {
            target: 8 * tick.max(TICK),
            state: Arc::clone(&state),
        };
        let config = DriverConfig::new(MixerConfig::new(RATE), hz);
        let mut d = AudioDriver::new(Box::new(device), config).unwrap();
        let mut pump = Pump::new(RATE);
        let step = |d: &mut AudioDriver, pump: &mut Pump| {
            let (core, output) = d.inline_parts().unwrap();
            pump.step(core, output).unwrap()
        };
        assert_eq!(step(&mut d, &mut pump), Step::Preroll);
        assert_eq!(state.lock().unwrap().queue.len() / 2, lead, "{hz} Hz");
        for _ in 0..4 {
            // Almost a tick passes before the commit.
            play(&state, tick - 1);
            assert_eq!(step(&mut d, &mut pump), Step::Idle, "{hz} Hz");
            d.play(Sound::Clip(clip(200.0, 960)), PlayParams::default())
                .unwrap();
            d.commit_only();
            while step(&mut d, &mut pump) == Step::Rendered {}
            play(&state, 1);
        }
        let counted = d.stats();
        assert_eq!((counted.stalls, counted.late), (0, 0), "{hz} Hz");
    }
}

#[test]
fn audio_thread_never_allocates() {
    let mut config = DriverConfig::new(MixerConfig::new(RATE), HZ);
    config.mixer.max_real_voices = 16;
    config.mixer.max_voices = 32;
    let mut d = AudioDriver::new(Box::new(NullOutput::new(RATE)), config).unwrap();
    let short = clip(440.0, 4800);
    let long = clip(110.0, 24_000);
    let footprint = d.inline_parts().unwrap().0.footprint();
    let (mut plays, mut blocks, mut tick) = (0_u64, 0_u64, 0_u64);
    let mut playing = Vec::new();
    while blocks < 10_000 {
        // 500 plays a second, a third of them long, some stopped, all moving.
        let due = (tick + 1) * 500 / u64::from(HZ) - tick * 500 / u64::from(HZ);
        for k in 0..due {
            let sound = if (plays + k) % 3 == 0 { &long } else { &short };
            let params = PlayParams {
                gain: 0.1 + (plays % 7) as f32 * 0.1,
                emitter: Some(Emitter {
                    position: Vec3::new((plays % 11) as Real - 5.0, 0.0, -3.0),
                    min_distance: 1.0,
                    range: 30.0,
                }),
                ..PlayParams::default()
            };
            let offset = u32::try_from((k * 97) % TICK as u64).unwrap();
            let id = d
                .play_at(offset, Sound::Clip(Arc::clone(sound)), params)
                .unwrap();
            playing.push(id);
            plays += 1;
        }
        if tick % 3 == 0 {
            if let Some(id) = playing.first().copied() {
                d.stop(id);
            }
        }
        playing.retain(|id| d.is_playing(*id));
        for (n, id) in playing.iter().enumerate() {
            let params = VoiceParams {
                voice: *id,
                gain: 0.5,
                position: Some(Vec3::new((tick % 9) as Real - 4.0, n as Real * 0.1, -2.0)),
            };
            d.set_voice_params(params).unwrap();
        }
        d.set_listener(Listener {
            position: Vec3::ZERO,
            rotation: Quat::from_rotation_y((tick as Real).to_radians()),
        });
        d.end_tick().unwrap();
        tick += 1;
        blocks = d.block_times().iter().sum();
        let now = d.inline_parts().unwrap().0.footprint();
        assert!(now == footprint, "a list moved or grew by block {blocks}");
    }
    let stats = d.stats();
    assert!(stats.mix.stolen > 0, "the budget was exercised");
    assert_eq!(stats.freed, 0, "a voice was dropped on the audio side");
    assert_eq!(
        stats.late, 0,
        "a command written out of order of its sample came late"
    );
    // Every voice that left the mix came back to be dropped here.
    for _ in 0..60 {
        for id in std::mem::take(&mut playing) {
            d.stop(id);
        }
        d.end_tick().unwrap();
    }
    assert_eq!(d.stats().mix.playing, 0);
    assert_eq!(d.returned(), plays);
}

#[test]
fn returned_voices_wait_when_the_return_ring_is_full() {
    // A budget of one voice: its return ring and retired list hold 4 each.
    let mut config = DriverConfig::new(MixerConfig::new(RATE), HZ);
    config.mixer.max_real_voices = 1;
    config.mixer.max_voices = 1;
    let mut d = AudioDriver::new(Box::new(NullOutput::new(RATE)), config).unwrap();
    let footprint = d.inline_parts().unwrap().0.footprint();
    let tone = clip(440.0, 48_000);
    let mut ids = Vec::new();
    // Each play past the first is stolen at once: 4 fill the return ring in the first block,
    // 6 more at frame 200 find it full: 4 wait in the retired list, 2 are dropped (counted).
    for offset in [0, 0, 0, 0, 0, 200, 200, 200, 200, 200, 200] {
        let sound = Sound::Clip(Arc::clone(&tone));
        ids.push(d.play_at(offset, sound, looping()).unwrap());
    }
    d.end_tick().unwrap();
    assert_eq!(d.inline_parts().unwrap().0.footprint(), footprint);
    assert_eq!(d.stats().freed, 2);
    assert_eq!(d.returned(), 4, "the ring's worth");
    d.end_tick().unwrap();
    assert_eq!(d.returned(), 8, "the waiting ones came next");
    assert!(d.stop(ids[0]));
    for _ in 0..3 {
        d.end_tick().unwrap();
    }
    assert_eq!(d.returned(), 9);
}

#[test]
fn overflowed_commands_wait_and_are_never_lost() {
    let tone = clip(440.0, 2400);
    let render = |commands: usize| {
        let mut d = driver(Box::new(OfflineOutput::new(RATE)), commands);
        let mut ids = Vec::new();
        for tick in 0..6 {
            if tick == 1 {
                for k in 0..40_u32 {
                    let params = PlayParams {
                        gain: 0.02,
                        ..PlayParams::default()
                    };
                    let sound = Sound::Clip(Arc::clone(&tone));
                    ids.push(d.play_at(k * 19, sound, params).unwrap());
                }
            }
            if tick == 2 {
                for id in ids.iter().step_by(3) {
                    d.stop(*id);
                }
            }
            d.end_tick().unwrap();
        }
        (d.output_samples().unwrap().to_vec(), d.stats())
    };
    let (small, small_stats) = render(4);
    let (large, large_stats) = render(1024);
    assert!(small_stats.overflowed > 0, "the small ring overflowed");
    assert_eq!(large_stats.overflowed, 0);
    assert_eq!((small_stats.late, large_stats.late), (0, 0));
    assert!(small == large, "a command was lost or moved");
    assert!(small.iter().any(|s| s.abs() > 0.005), "audible");
}

/// A device ring the measurement drains in real time, 256 frames a period.
struct RealDevice {
    ring: Arc<SampleRing>,
    target: usize,
}

impl AudioOutput for RealDevice {
    fn sample_rate(&self) -> u32 {
        RATE
    }

    fn frames_wanted(&mut self, _due: usize) -> usize {
        self.target.saturating_sub(self.ring.len() / 2)
    }

    fn write(&mut self, stereo: &[f32]) -> atlas_core::Result<()> {
        for s in stereo {
            self.ring.push(*s);
        }
        Ok(())
    }

    fn queued(&self) -> Option<usize> {
        Some(self.ring.len() / 2)
    }
}

/// Measures the latency from a committed play to its first sample leaving a 256-frame device,
/// and the block time histogram, at 60 Hz in real time. Run by hand:
/// `cargo test -p atlas-audio --release measure_thread -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement in real time (about 6 s), run by hand"]
fn measure_thread_latency_and_block_times() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let ring = Arc::new(SampleRing::new(RATE as usize));
    let device = RealDevice {
        ring: Arc::clone(&ring),
        target: (RATE / 20) as usize,
    };
    let onsets = Arc::new(Mutex::new(Vec::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let consumer = {
        let (onsets, stop) = (Arc::clone(&onsets), Arc::clone(&stop));
        std::thread::spawn(move || {
            let period = Duration::from_secs_f64(256.0 / f64::from(RATE));
            let (mut next, mut quiet) = (Instant::now(), 0_usize);
            while !stop.load(Ordering::Relaxed) {
                for _ in 0..256 {
                    let left = ring.pop().unwrap_or(0.0);
                    let _ = ring.pop();
                    if left == 0.0 {
                        quiet += 1;
                    } else {
                        if quiet > 2400 {
                            onsets.lock().unwrap().push(Instant::now());
                        }
                        quiet = 0;
                    }
                }
                next += period;
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        })
    };
    let mut d = driver(Box::new(NullOutput::new(RATE)), 4096);
    d.run_on_thread(move || Ok(Box::new(device) as Box<dyn AudioOutput>))
        .unwrap();
    let blip = clip(0.0, 480);
    let mut commits = Vec::new();
    let start = Instant::now();
    for tick in 0..360_u32 {
        if tick % 30 == 15 {
            d.play(Sound::Clip(Arc::clone(&blip)), PlayParams::default())
                .unwrap();
        }
        d.end_tick().unwrap();
        if tick % 30 == 15 {
            commits.push(Instant::now());
        }
        let next = start + Duration::from_secs_f64(f64::from(tick + 1) / f64::from(HZ));
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    let settle = Instant::now() + Duration::from_millis(200);
    while Instant::now() < settle {
        std::thread::sleep(Duration::from_millis(5));
    }
    stop.store(true, Ordering::Relaxed);
    consumer.join().unwrap();
    let onsets = onsets.lock().unwrap().clone();
    // Each onset against the last play committed before it (an onset the device missed
    // under load does not shift the others).
    let mut latencies: Vec<f64> = onsets
        .iter()
        .filter_map(|o| commits.iter().rev().find(|c| *c <= o).map(|c| *o - *c))
        .map(|gap| gap.as_secs_f64() * 1000.0)
        .collect();
    latencies.sort_by(f64::total_cmp);
    let stats = d.stats();
    println!(
        "plays {} onsets {} latency ms: min {:.1} median {:.1} max {:.1}",
        commits.len(),
        onsets.len(),
        latencies.first().unwrap_or(&0.0),
        latencies.get(latencies.len() / 2).unwrap_or(&0.0),
        latencies.last().unwrap_or(&0.0)
    );
    println!(
        "block times (<16us, then doublings to >=4096us): {:?}",
        d.block_times()
    );
    println!(
        "stalls {} late {} prerolls {} underruns {}",
        stats.stalls, stats.late, stats.prerolls, stats.underruns
    );
}

/// A device opened again at a lower rate in the middle of a tick: the rest of the tick may be
/// over already at the new rate, and the thread goes on.
#[test]
fn a_lower_rate_in_the_middle_of_a_tick_ends_the_tick() {
    let mut d = driver(Box::new(NullOutput::new(RATE)), 64);
    d.commit_only();
    let (core, _) = d.inline_parts().unwrap();
    // 768 frames of the 800 of tick 0 at 48 kHz; at 8 kHz a tick is 133.
    let mut rendered = 0;
    while rendered < 700 {
        rendered += core.render_block().unwrap().len() / 2;
    }
    assert_eq!(core.tick(), 0);
    core.set_rate(8000).unwrap();
    assert_eq!(core.next_len(), 1);
    core.render_block().unwrap();
    assert_eq!(core.tick(), 1);
    assert_eq!(core.next_len(), 128);
}
