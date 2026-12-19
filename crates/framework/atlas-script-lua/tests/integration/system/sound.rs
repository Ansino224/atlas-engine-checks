//! The sound calls of a Lua script, with the semantics of the `.as` ones: a handle is given at
//! once, the requests reach the run only when the call ends well, in call order.

use std::cell::{Cell, RefCell};

use atlas_ecs::World;
use atlas_script_as::{Frame, SoundCall, Sounds};

use super::common::{self, at_rest, get, load, load_code, mover};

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
fn lua_sound_calls_reach_the_run_when_the_call_ends_well() {
    let mut system = load(
        r#"
access = { writes = { "Mover" } }
function tick(e)
    local h = sound_play("sounds/door.wav")
    local k = sound_play_at("sounds/step.wav", 1.0, 2, e.Mover.speed)
    sound_volume(h, 0.5)
    sound_pitch(k, 2)
    sound_position(k, 4.0, 5.0, 6.0)
    sound_bus(h, "music")
    sound_stop(h)
    e.Mover.count = k
    if e.Mover.speed > 0 then error("stop") end
end
"#,
    );
    let mut world = World::new();
    // The failing entity runs first: what it asked for must not reach the run.
    world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let played = Played::default();
    let frame = Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: Some(&played),
        saves: None,
    };
    let failures: Vec<String> = system
        .run(&mut world, &common::types(), &frame)
        .iter()
        .map(|f| f.error.to_string())
        .collect();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(get(&world, a).count, 4, "the handle of its second sound");
    assert_eq!(
        played.calls.borrow().as_slice(),
        [
            SoundCall::Play {
                handle: 3,
                sound: "sounds/door.wav".to_owned(),
                position: None
            },
            SoundCall::Play {
                handle: 4,
                sound: "sounds/step.wav".to_owned(),
                position: Some([1.0, 2.0, 0.0])
            },
            SoundCall::Volume(3, 0.5),
            SoundCall::Pitch(4, 2.0),
            SoundCall::Position(4, [4.0, 5.0, 6.0]),
            SoundCall::Bus(3, "music".to_owned()),
            SoundCall::Stop(3),
        ]
    );
    // Without sounds a play gives handle 0 and nothing happens.
    let none = Frame {
        sounds: None,
        saves: None,
        ..frame
    };
    assert_eq!(system.run(&mut world, &common::types(), &none).len(), 1);
    assert_eq!(get(&world, a).count, 0);
    // The calls exist only while a tick runs, as the other host calls.
    assert_eq!(
        load_code("access = {}\nlocal h = sound_play(\"a.wav\")\nfunction tick(e) end"),
        "ATL-LUA-0001"
    );
}

#[test]
fn lua_asks_whether_a_sound_plays_and_which_clip_it_chose() {
    let mut system = load(
        r#"
access = { writes = { "Mover" } }
function tick(e)
    local h = sound_play("sounds/steps.atl")
    local n = sound_clip(h) * 10 + sound_clip(99)
    if sound_playing(h) then n = n + 1000 end
    if sound_playing(99) then n = n + 5000 end
    e.Mover.count = n
end
"#,
    );
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let played = Played::default();
    let frame = Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: Some(&played),
        saves: None,
    };
    assert!(system.run(&mut world, &common::types(), &frame).is_empty());
    assert_eq!(get(&world, a).count, 1069, "70, -1 and 1000");
    assert_eq!(
        played.calls.borrow().len(),
        1,
        "the questions are no requests"
    );
    let none = Frame {
        sounds: None,
        ..frame
    };
    assert!(system.run(&mut world, &common::types(), &none).is_empty());
    assert_eq!(get(&world, a).count, -11, "without sounds nothing plays");
}
