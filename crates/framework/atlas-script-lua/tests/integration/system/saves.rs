//! The save calls of a Lua script, with the semantics of the `.as` ones: a request says whether
//! the run took it and reaches the run only when the call ends well, in call order.

use std::cell::RefCell;

use atlas_ecs::World;
use atlas_script_as::{Frame, SaveCall, Saves};

use super::common::{self, at_rest, get, load, mover};

/// Slots a test can use: `kept` has a save, names with a capital are refused, and so is a
/// load of a slot with no save.
#[derive(Default)]
struct Slots {
    calls: RefCell<Vec<SaveCall>>,
}

impl Saves for Slots {
    fn takes(&self, call: &SaveCall) -> bool {
        let (SaveCall::Save(slot) | SaveCall::Load(slot) | SaveCall::Delete(slot)) = call;
        let named = !slot.bytes().any(|b| b.is_ascii_uppercase());
        named && (!matches!(call, SaveCall::Load(_)) || self.exists(slot))
    }
    fn exists(&self, slot: &str) -> bool {
        slot == "kept"
    }
    fn send(&self, calls: Vec<SaveCall>) {
        self.calls.borrow_mut().extend(calls);
    }
}

#[test]
fn lua_save_calls_reach_the_run_when_the_call_ends_well() {
    let mut system = load(
        r#"
access = { writes = { "Mover" } }
function tick(e)
    local n = 0
    if save_slot("one") then n = n + 1 end
    if load_slot("kept") then n = n + 10 end
    if load_slot("gone") then n = n + 1000000 end
    if delete_slot("three") then n = n + 100 end
    if save_slot("Bad") then n = n + 1000 end
    if slot_exists("kept") then n = n + 10000 end
    if slot_exists("gone") then n = n + 100000 end
    e.Mover.count = n
    if e.Mover.speed > 0 then error("stop") end
end
"#,
    );
    let mut world = World::new();
    // The failing entity runs first: what it asked for must not reach the run.
    world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let slots = Slots::default();
    let frame = Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: Some(&slots),
    };
    let failures = system.run(&mut world, &common::types(), &frame);
    assert_eq!(failures.len(), 1);
    assert_eq!(get(&world, a).count, 10_111);
    assert_eq!(
        slots.calls.borrow().as_slice(),
        [
            SaveCall::Save("one".to_owned()),
            SaveCall::Load("kept".to_owned()),
            SaveCall::Delete("three".to_owned()),
        ]
    );
    // Without saves every call says no.
    let none = Frame {
        saves: None,
        ..frame
    };
    let _ = system.run(&mut world, &common::types(), &none);
    assert_eq!(get(&world, a).count, 0);
}
