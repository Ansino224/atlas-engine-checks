//! The sound calls of a script (`sound_play`, `sound_play_at`, `sound_stop`, `sound_volume`,
//! `sound_pitch`, `sound_position`, `sound_bus`): a handle is given at once, the requests reach
//! the run only when the call ends well, in call order.

use std::cell::{Cell, RefCell};

use super::{at_rest, get, load, load_error, mover, types};
use atlas_ecs::World;
use atlas_script_as::{Frame, SoundCall, Sounds};

/// Sounds a test can play: handles from 1, and the requests of the calls that ended well.
#[derive(Default)]
struct Played {
    next: Cell<u64>,
    calls: RefCell<Vec<SoundCall>>,
}

impl Sounds for Played {
    fn reserve(&self) -> u64 {
        self.next.set(self.next.get() + 1);
        self.next.get()
    }
    fn send(&self, calls: Vec<SoundCall>) {
        self.calls.borrow_mut().extend(calls);
    }
    fn playing(&self, handle: u64) -> bool {
        handle == 1
    }
    fn clip(&self, handle: u64) -> Option<u32> {
        (handle == 1).then_some(7)
    }
}

#[test]
fn script_sound_calls_reach_the_run_when_the_call_ends_well() {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            uint64 h = sound_play(\"sounds/door.wav\");
            uint64 k = sound_play_at(\"sounds/step.wav\", 1.0, 2, m.speed);
            sound_volume(h, 0.5);
            sound_pitch(k, 2);
            sound_position(k, 4.0, 5.0, 6.0);
            sound_bus(h, \"music\");
            sound_stop(h);
            m.count = int(k);
        }",
    );
    let played = Played::default();
    let frame = Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: Some(&played),
        saves: None,
    };
    assert!(system.run(&mut world, &types(), &frame).is_empty());
    assert_eq!(get(&world, a).count, 2, "the handle of the second sound");
    assert_eq!(
        played.calls.borrow().as_slice(),
        [
            SoundCall::Play {
                handle: 1,
                sound: "sounds/door.wav".to_owned(),
                position: None
            },
            SoundCall::Play {
                handle: 2,
                sound: "sounds/step.wav".to_owned(),
                position: Some([1.0, 2.0, 0.0])
            },
            SoundCall::Volume(1, 0.5),
            SoundCall::Pitch(2, 2.0),
            SoundCall::Position(2, [4.0, 5.0, 6.0]),
            SoundCall::Bus(1, "music".to_owned()),
            SoundCall::Stop(1),
        ]
    );
    // Without sounds a play gives handle 0 and nothing happens.
    let none = Frame {
        sounds: None,
        saves: None,
        ..frame
    };
    assert!(system.run(&mut world, &types(), &none).is_empty());
    assert_eq!(get(&world, a).count, 0);
    // A call that fails plays nothing; its handle is not given again.
    let mut failing = load(
        "void tick(Mover& m) {
            sound_play(\"sounds/door.wav\");
            int zero = 0;
            m.count = 1 / zero;
        }",
    );
    let played = Played::default();
    let frame = Frame {
        sounds: Some(&played),
        saves: None,
        ..none
    };
    assert_eq!(failing.run(&mut world, &types(), &frame).len(), 1);
    assert!(played.calls.borrow().is_empty());
    assert_eq!(played.next.get(), 1);
    // The sound path is a string literal; the other arguments are numbers.
    let error = load_error("void tick() { sound_play(\"a\" + \"b\"); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0011");
    let error = load_error("void tick() { sound_volume(1); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0014");
    let error = load_error("void tick() { sound_stop(true); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0011");
}

#[test]
fn script_asks_whether_a_sound_plays_and_which_clip_it_chose() {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            uint64 h = sound_play(\"sounds/steps.atl\");
            m.count = sound_clip(h) * 10 + sound_clip(99);
            if (sound_playing(h)) { m.count += 1000; }
            if (sound_playing(99)) { m.count += 5000; }
        }",
    );
    let played = Played::default();
    let frame = Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: Some(&played),
        saves: None,
    };
    assert!(system.run(&mut world, &types(), &frame).is_empty());
    assert_eq!(get(&world, a).count, 1069, "70, -1 and 1000");
    // The questions are no requests, and without sounds nothing plays.
    assert_eq!(played.calls.borrow().len(), 1);
    let none = Frame {
        sounds: None,
        ..frame
    };
    assert!(system.run(&mut world, &types(), &none).is_empty());
    assert_eq!(get(&world, a).count, -11);
    let error = load_error("void tick() { sound_playing(); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0014");
}
