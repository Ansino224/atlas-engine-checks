//! The pointer calls of a Lua script (`pointer_hold`, `pointer_held`), with the semantics of the
//! `.as` ones: a wish to hold the mouse pointer, answered by whether the run can hold it now,
//! sent to the run only when the call ends well (the last wish of the call wins).

use std::cell::{Cell, RefCell};

use atlas_ecs::World;
use atlas_script_as::{EntitySinks, Frame, Pointer};

use super::common::{self, at_rest, get, load, mover};

/// The pointer of a run: whether it can hold it now, whether it holds it, and the wishes the
/// calls that ended well sent.
struct Held {
    grants: bool,
    now: Cell<bool>,
    wishes: RefCell<Vec<bool>>,
}

impl Pointer for Held {
    fn grants(&self) -> bool {
        self.grants
    }

    fn held(&self) -> bool {
        self.now.get()
    }

    fn send(&self, hold: bool) {
        self.wishes.borrow_mut().push(hold);
    }
}

fn held(grants: bool, held: bool) -> Held {
    Held {
        grants,
        now: Cell::new(held),
        wishes: RefCell::new(Vec::new()),
    }
}

fn frame() -> Frame<'static> {
    Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: None,
    }
}

/// `count` gets 1 when `pointer_hold(true)` answered true, 10 when `pointer_held()` did; an
/// entity with a speed over 3 asks and then fails.
const ASK: &str = r#"
access = { writes = { "Mover" } }
function tick(e)
    local n = 0
    if pointer_hold(true) then n = n + 1 end
    if pointer_held() then n = n + 10 end
    if e.Mover.speed > 3 then error("stop") end
    if e.Mover.speed > 2 then pointer_hold(false) end
    e.Mover.count = n
end
"#;

#[test]
fn lua_pointer_calls_answer_from_the_run_and_send_the_last_wish() {
    let mut world = World::new();
    let failing = world.spawn((mover(4.0, 0.0, 0),)).unwrap();
    let a = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(2.5, 0.0, 0),)).unwrap();
    let mut system = load(ASK);
    let pointer = held(true, true);
    let sinks = EntitySinks {
        pointer: Some(&pointer),
        ..EntitySinks::default()
    };
    let failures = system.run_with_sinks(&mut world, &common::types(), &frame(), sinks);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].entity, Some(failing));
    assert_eq!(get(&world, a).count, 11);
    assert_eq!(get(&world, b).count, 11);
    // The failing call sent nothing; b's last wish was a release.
    assert_eq!(pointer.wishes.borrow().as_slice(), [true, false]);
}

#[test]
fn lua_pointer_calls_answer_false_when_the_run_cannot_hold() {
    let mut world = World::new();
    let a = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let mut system = load(ASK);
    let pointer = held(false, false);
    let sinks = EntitySinks {
        pointer: Some(&pointer),
        ..EntitySinks::default()
    };
    assert!(system
        .run_with_sinks(&mut world, &common::types(), &frame(), sinks)
        .is_empty());
    assert_eq!(get(&world, a).count, 0);
    assert_eq!(pointer.wishes.borrow().as_slice(), [true], "the wish waits");
    let mut system = load(ASK);
    assert!(system
        .run_with_sinks(
            &mut world,
            &common::types(),
            &frame(),
            EntitySinks::default()
        )
        .is_empty());
    assert_eq!(get(&world, a).count, 0, "no pointer: false");
}

#[test]
fn lua_pointer_hold_takes_one_boolean() {
    let mut world = World::new();
    world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let mut system = load(
        r#"
access = { writes = { "Mover" } }
function tick(e)
    pointer_hold(1)
end
"#,
    );
    let failures = system.run(&mut world, &common::types(), &frame());
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].error.code().to_string(), "ATL-LUA-0010");
}
