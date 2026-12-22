//! The save calls of a script (`save_slot`, `load_slot`, `delete_slot`, `slot_exists`): a
//! request says whether the run took it and reaches the run only when the call ends well, in
//! call order.

use std::cell::RefCell;

use super::{at_rest, get, load, load_error, mover, types};
use atlas_ecs::World;
use atlas_script_as::{Frame, SaveCall, Saves};

/// Slots a test can use: `kept` has a save, names with a capital are refused, and so are a
/// load of a slot with no save and a kind that is not `checkpoint`. The run began from a save.
#[derive(Default)]
struct Slots {
    calls: RefCell<Vec<SaveCall>>,
}

impl Saves for Slots {
    fn takes(&self, call: &SaveCall) -> bool {
        let (SaveCall::Save(slot)
        | SaveCall::SaveAs(slot, _)
        | SaveCall::Load(slot)
        | SaveCall::Delete(slot)) = call;
        if matches!(call, SaveCall::SaveAs(_, kind) if kind != "checkpoint") {
            return false;
        }
        let named = !slot.bytes().any(|b| b.is_ascii_uppercase());
        named && (!matches!(call, SaveCall::Load(_)) || self.exists(slot))
    }
    fn exists(&self, slot: &str) -> bool {
        slot == "kept"
    }
    fn began_from_save(&self) -> bool {
        true
    }
    fn send(&self, calls: Vec<SaveCall>) {
        self.calls.borrow_mut().extend(calls);
    }
}

#[test]
fn script_save_calls_reach_the_run_when_the_call_ends_well() {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            int n = 0;
            if (save_slot(\"one\")) { n += 1; }
            if (load_slot(\"kept\")) { n += 10; }
            if (load_slot(\"gone\")) { n += 1000000; }
            if (delete_slot(\"three\")) { n += 100; }
            if (save_slot(\"Bad\")) { n += 1000; }
            if (slot_exists(\"kept\")) { n += 10000; }
            if (slot_exists(\"gone\")) { n += 100000; }
            m.count = n;
        }",
    );
    let slots = Slots::default();
    let frame = Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: Some(&slots),
    };
    assert!(system.run(&mut world, &types(), &frame).is_empty());
    assert_eq!(get(&world, a).count, 10_111);
    assert_eq!(
        slots.calls.borrow().as_slice(),
        [
            SaveCall::Save("one".to_owned()),
            SaveCall::Load("kept".to_owned()),
            SaveCall::Delete("three".to_owned()),
        ]
    );
    // Without saves every call says no and nothing is asked.
    let none = Frame {
        saves: None,
        ..frame
    };
    assert!(system.run(&mut world, &types(), &none).is_empty());
    assert_eq!(get(&world, a).count, 0);
    // A call that fails asks for nothing.
    let mut failing = load(
        "void tick(Mover& m) {
            save_slot(\"one\");
            int zero = 0;
            m.count = 1 / zero;
        }",
    );
    let slots = Slots::default();
    let frame = Frame {
        saves: Some(&slots),
        ..none
    };
    assert_eq!(failing.run(&mut world, &types(), &frame).len(), 1);
    assert!(slots.calls.borrow().is_empty());
    // The slot is a string literal.
    let error = load_error("void tick() { save_slot(\"a\" + \"b\"); }");
    assert!(error.code().to_string().starts_with("ATL-"), "{error}");
}

#[test]
fn a_failed_call_s_saves_do_not_reach_the_next_entity() {
    let mut world = World::new();
    let a = world.spawn((mover(2.0, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    // The first entity asks for a save and then fails; the second asks for its own and ends well.
    let mut system = load(
        "void tick(Mover& m) {
            if (m.speed > 1) {
                save_slot(\"failed\");
                int zero = 0;
                m.count = 1 / zero;
            } else {
                save_slot(\"kept\");
                m.count = 3;
            }
        }",
    );
    let slots = Slots::default();
    let frame = Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: Some(&slots),
    };
    let failures = system.run(&mut world, &types(), &frame);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].entity, Some(a));
    assert_eq!(get(&world, b).count, 3);
    assert_eq!(
        slots.calls.borrow().as_slice(),
        [SaveCall::Save("kept".to_owned())]
    );
}

/// `save_slot_as` names a slot and a save kind, and `run_from_save` asks the run (SV-5).
#[test]
fn a_script_saves_with_a_kind_and_asks_if_the_run_began_from_a_save() {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            int n = 0;
            if (save_slot_as(\"one\", \"checkpoint\")) { n += 1; }
            if (save_slot_as(\"one\", \"other\")) { n += 10; }
            if (save_slot_as(\"Bad\", \"checkpoint\")) { n += 100; }
            if (run_from_save()) { n += 1000; }
            m.count = n;
        }",
    );
    let slots = Slots::default();
    let frame = Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: Some(&slots),
    };
    assert!(system.run(&mut world, &types(), &frame).is_empty());
    assert_eq!(get(&world, a).count, 1001);
    let asked = SaveCall::SaveAs("one".to_owned(), "checkpoint".to_owned());
    assert_eq!(slots.calls.borrow().as_slice(), [asked]);
    let none = Frame {
        saves: None,
        ..frame
    };
    assert!(system.run(&mut world, &types(), &none).is_empty());
    assert_eq!(get(&world, a).count, 0);
    for wrong in ["save_slot_as(\"a\");", "run_from_save(1);"] {
        let error = load_error(&format!("void tick() {{ {wrong} }}"));
        assert!(error.code().to_string().starts_with("ATL-LANG-"), "{error}");
    }
}
