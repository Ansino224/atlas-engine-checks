//! Tests of `reopen` with a fake device: a lost device is re-opened when it comes back, a new
//! default device is followed (with its rate), a start with no device finds one later (RR-9), and
//! the mix keeps running in between, with nothing of the silence heard afterwards.

use std::any::Any;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use atlas_core::{err, Result};

use super::{Backend, Feed, Reopen, CHECK_EVERY, SILENT_RATE};
use crate::errors::DEVICE;
use crate::thread::{Pump, Step};
use crate::{
    AudioDriver, AudioEngine, AudioOutput, Clip, DriverConfig, MixerConfig, PlayParams, Sound,
};

/// The state of the fake system: whether a device is plugged, its name and rate, and the
/// feeds of the streams it started.
#[derive(Default)]
struct System {
    plugged: bool,
    name: String,
    rate: u32,
    started: Vec<Feed>,
    /// Looks at the default device (a system call on a real backend).
    queries: u32,
    /// Held by every stream that plays.
    streams: Arc<()>,
}

struct Fake(Arc<Mutex<System>>);

impl Backend for Fake {
    fn default_device(&mut self) -> Option<String> {
        let mut system = self.0.lock().unwrap();
        system.queries += 1;
        system.plugged.then(|| system.name.clone())
    }

    fn default_rate(&mut self) -> Result<u32> {
        let system = self.0.lock().unwrap();
        if system.plugged {
            Ok(system.rate)
        } else {
            Err(err!(DEVICE, reason = "unplugged"))
        }
    }

    fn start(&mut self, feed: &Feed) -> Result<Box<dyn Any + Send>> {
        let mut system = self.0.lock().unwrap();
        if !system.plugged {
            return Err(err!(DEVICE, reason = "unplugged"));
        }
        system.started.push(feed.clone());
        Ok(Box::new(Arc::clone(&system.streams)))
    }
}

fn system(rate: u32) -> Arc<Mutex<System>> {
    Arc::new(Mutex::new(System {
        plugged: true,
        name: "speakers".into(),
        rate,
        started: Vec::new(),
        queries: 0,
        streams: Arc::new(()),
    }))
}

/// Mixes `calls` blocks of 10 frames through `output`.
fn mix(output: &mut Reopen<Fake>, calls: u32) {
    for _ in 0..calls {
        let frames = output.frames_wanted(10);
        output.write(&vec![0.25; frames * 2]).unwrap();
    }
}

#[test]
fn a_device_that_fails_is_reopened_when_it_returns() {
    let sys = system(48_000);
    let mut output = Reopen::open(Fake(Arc::clone(&sys)));
    mix(&mut output, 3);
    assert!(output.is_playing());
    let first = sys.lock().unwrap().started[0].clone();
    assert!(!first.ring.is_empty(), "the first stream is fed");
    // Unplugged: the error callback marks the stream lost.
    sys.lock().unwrap().plugged = false;
    first.lost.store(true, Ordering::Relaxed);
    mix(&mut output, 1);
    assert!(!output.is_playing());
    // Without a device the mix keeps its clock: it takes what the tick made due.
    assert_eq!(output.frames_wanted(10), 10);
    mix(&mut output, 2 * CHECK_EVERY);
    assert_eq!(output.reopened(), 0);
    // Plugged again: re-opened within one check period, and the new stream is fed.
    sys.lock().unwrap().plugged = true;
    mix(&mut output, CHECK_EVERY + 1);
    assert!(output.is_playing());
    assert_eq!(output.reopened(), 1);
    let started = sys.lock().unwrap().started.clone();
    assert_eq!(started.len(), 2);
    assert!(!started[1].ring.is_empty(), "the new stream is fed");
}

#[test]
fn a_new_default_device_is_followed_with_its_rate() {
    let sys = system(48_000);
    let output = Reopen::open(Fake(Arc::clone(&sys)));
    let mut engine = AudioEngine::new(Box::new(output), MixerConfig::new(48_000)).unwrap();
    for _ in 0..3 {
        engine.advance(10).unwrap();
    }
    {
        let mut system = sys.lock().unwrap();
        system.name = "headphones".into();
        system.rate = 44_100;
    }
    for _ in 0..=CHECK_EVERY {
        engine.advance(10).unwrap();
    }
    assert_eq!(sys.lock().unwrap().started.len(), 2, "re-opened once");
    assert_eq!(engine.mixer().sample_rate(), 44_100, "the mixer follows");
    // The same device again is not re-opened.
    for _ in 0..3 * CHECK_EVERY {
        engine.advance(10).unwrap();
    }
    assert_eq!(sys.lock().unwrap().started.len(), 2);
    // 124 mix calls look at the default device once per check period (and at each open).
    let queries = sys.lock().unwrap().queries;
    assert!(queries <= 124 / CHECK_EVERY + 2, "{queries} looks");
}

/// A silent start: no device is there when the output is opened.
fn silent(sys: &Arc<Mutex<System>>) -> Reopen<Fake> {
    sys.lock().unwrap().plugged = false;
    Reopen::open(Fake(Arc::clone(sys)))
}

#[test]
fn a_device_plugged_after_a_silent_start_is_opened() {
    let sys = system(44_100);
    let mut output = silent(&sys);
    assert!(!output.is_playing());
    let missing = output.take_missing().unwrap();
    assert_eq!(missing.code().to_string(), "ATL-AUDIO-0008");
    // The mix goes on at the usual rate, and what it makes is dropped.
    assert_eq!(output.sample_rate(), SILENT_RATE);
    assert_eq!((output.frames_wanted(10), output.queued()), (10, None));
    mix(&mut output, 5 * CHECK_EVERY);
    assert!(!output.is_playing());
    sys.lock().unwrap().plugged = true;
    mix(&mut output, CHECK_EVERY + 1);
    assert!(output.is_playing());
    assert_eq!(output.sample_rate(), 44_100);
    assert_eq!(sys.lock().unwrap().started.len(), 1, "opened once");
}

#[test]
fn devices_that_come_and_go_leave_nothing_behind() {
    let sys = system(48_000);
    let mut output = silent(&sys);
    let mut feeds = Vec::new();
    for turn in 0..50_u32 {
        {
            let mut system = sys.lock().unwrap();
            system.plugged = true;
            // Every third time another device takes over while the last one still plays.
            system.name = format!("device {turn}");
        }
        mix(&mut output, 2 * CHECK_EVERY);
        assert!(output.is_playing(), "turn {turn}");
        let feed = sys.lock().unwrap().started.pop().unwrap();
        assert!(sys.lock().unwrap().started.is_empty(), "one at a time");
        feeds.push(Arc::downgrade(&feed.ring));
        if turn % 3 != 0 {
            sys.lock().unwrap().plugged = false;
            feed.lost.store(true, Ordering::Relaxed);
            drop(feed);
            mix(&mut output, 2 * CHECK_EVERY);
            assert!(!output.is_playing(), "turn {turn}");
        }
    }
    assert!(Arc::strong_count(&sys.lock().unwrap().streams) <= 2);
    let kept = feeds.iter().filter(|f| f.strong_count() > 0).count();
    assert!(kept <= 1, "{kept} rings are kept");
}

/// A run without a device, then one that takes ten ticks to open: what started in the silence is
/// over or goes on from where it is, never from its start, and the sound is not late afterwards.
#[test]
fn sounds_of_the_silence_do_not_wait_for_the_device() {
    const TICK: usize = 800;
    for plugged in [false, true] {
        let sys = system(48_000);
        // Silent from the start, or a device that another one replaces.
        let output = if plugged {
            Reopen::open(Fake(Arc::clone(&sys)))
        } else {
            silent(&sys)
        };
        let config = DriverConfig::new(MixerConfig::new(48_000), 60);
        let mut driver = AudioDriver::new(Box::new(output), config).unwrap();
        let mut pump = Pump::new(48_000);
        let step = |d: &mut AudioDriver, pump: &mut Pump| {
            let (core, output) = d.inline_parts().unwrap();
            pump.step(core, output).unwrap()
        };
        // The device plays a tick.
        let drain = |sys: &Mutex<System>| -> Vec<f32> {
            let feed = sys.lock().unwrap().started.last().cloned();
            let samples = (0..2 * TICK).map_while(|_| feed.as_ref()?.ring.pop());
            samples.collect()
        };
        let mut opened = sys.lock().unwrap().started.len();
        for _ in 0..2 * CHECK_EVERY {
            driver.commit_only();
            while step(&mut driver, &mut pump) != Step::Idle {}
            drain(&sys);
        }
        {
            let mut system = sys.lock().unwrap();
            system.plugged = true;
            system.name = "headphones".into();
        }
        // Ticks go by until the device is opened, and ten more while it opens.
        let clip = Arc::new(Clip::new(48_000, 1, vec![0.5; 2 * TICK]).unwrap());
        loop {
            driver.commit_only();
            let sounds = sys.lock().unwrap().started.len();
            if sounds > opened {
                break;
            }
            step(&mut driver, &mut pump);
            drain(&sys);
        }
        opened += 1;
        driver
            .play(Sound::Clip(Arc::clone(&clip)), PlayParams::default())
            .unwrap();
        for _ in 0..10 {
            driver.commit_only();
        }
        let mut heard = Vec::new();
        for _ in 0..20 {
            while step(&mut driver, &mut pump) != Step::Idle {}
            let queued = sys.lock().unwrap().started.last().unwrap().ring.len() / 2;
            assert!(queued <= 3 * TICK, "{queued} frames wait");
            heard.extend(drain(&sys));
            driver.commit_only();
        }
        assert_eq!(sys.lock().unwrap().started.len(), opened);
        assert!(
            heard.iter().all(|s| *s == 0.0),
            "a sound that ended in the silence is heard (plugged {plugged})"
        );
        // A sound of now is heard.
        driver
            .play(Sound::Clip(clip), PlayParams::default())
            .unwrap();
        let mut now = Vec::new();
        for _ in 0..4 {
            driver.commit_only();
            while step(&mut driver, &mut pump) != Step::Idle {}
            now.extend(drain(&sys));
        }
        assert!(now.iter().any(|s| *s > 0.1), "silent with a device");
    }
}
