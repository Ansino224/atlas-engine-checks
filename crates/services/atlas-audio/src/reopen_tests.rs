//! Tests of `reopen` with a fake device: a lost device is re-opened when it comes back, a new
//! default device is followed (with its rate), and the mix keeps running in between.

use std::any::Any;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use atlas_core::{err, Result};

use super::{Backend, Feed, Reopen, CHECK_EVERY};
use crate::errors::DEVICE;
use crate::{AudioEngine, AudioOutput, MixerConfig};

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

    fn start(&mut self, feed: &Feed) -> Result<Box<dyn Any>> {
        let mut system = self.0.lock().unwrap();
        if !system.plugged {
            return Err(err!(DEVICE, reason = "unplugged"));
        }
        system.started.push(feed.clone());
        Ok(Box::new(()))
    }
}

fn system(rate: u32) -> Arc<Mutex<System>> {
    Arc::new(Mutex::new(System {
        plugged: true,
        name: "speakers".into(),
        rate,
        started: Vec::new(),
        queries: 0,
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
    let mut output = Reopen::open(Fake(Arc::clone(&sys))).unwrap();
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
    let output = Reopen::open(Fake(Arc::clone(&sys))).unwrap();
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

#[test]
fn no_device_at_the_start_is_a_coded_error() {
    let sys = system(48_000);
    sys.lock().unwrap().plugged = false;
    let Err(error) = Reopen::open(Fake(sys)) else {
        panic!("opened without a device")
    };
    assert_eq!(error.code().to_string(), "ATL-AUDIO-0008");
}
