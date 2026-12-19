//! The pointer calls of a script (`pointer_hold`, `pointer_held`): a wish to hold the mouse
//! pointer hidden in place, answered by whether the run can hold it now, and sent to the run
//! only when the call ends well (the last wish of the call wins).

use std::cell::{Cell, RefCell};

use super::{at_rest, get, load, mover, types};
use atlas_ecs::World;
use atlas_script_as::{EntitySinks, Frame, Pointer};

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

fn sinks(pointer: &Held) -> EntitySinks<'_> {
    EntitySinks {
        pointer: Some(pointer),
        ..EntitySinks::default()
    }
}

/// `count` gets 1 when `pointer_hold(true)` answered true, 10 when `pointer_held()` did.
const ASK: &str = "void tick(Mover& m) {
    m.count = 0;
    if (pointer_hold(true)) { m.count += 1; }
    if (pointer_held()) { m.count += 10; }
}";

#[test]
fn a_hold_the_run_grants_answers_true_and_its_wish_reaches_the_run() {
    let mut world = World::new();
    let a = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let mut system = load(ASK);
    let pointer = held(true, true);
    assert!(system
        .run_with_sinks(&mut world, &types(), &frame(), sinks(&pointer))
        .is_empty());
    assert_eq!(get(&world, a).count, 11);
    assert_eq!(pointer.wishes.borrow().as_slice(), [true]);
}

#[test]
fn a_run_that_cannot_hold_answers_false_and_still_records_the_wish() {
    let mut world = World::new();
    let a = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let mut system = load(ASK);
    let pointer = held(false, false);
    assert!(system
        .run_with_sinks(&mut world, &types(), &frame(), sinks(&pointer))
        .is_empty());
    assert_eq!(get(&world, a).count, 0);
    assert_eq!(pointer.wishes.borrow().as_slice(), [true], "the wish waits");
    // No pointer at all (a run without one): false, and nothing to record.
    let mut system = load(ASK);
    assert!(system
        .run_with_sinks(&mut world, &types(), &frame(), EntitySinks::default())
        .is_empty());
    assert_eq!(get(&world, a).count, 0);
}

#[test]
fn a_release_answers_false_and_the_last_wish_of_a_call_wins() {
    let mut world = World::new();
    let a = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            m.count = 0;
            if (pointer_hold(true)) { m.count += 1; }
            if (pointer_hold(false)) { m.count += 100; }
        }",
    );
    let pointer = held(true, false);
    assert!(system
        .run_with_sinks(&mut world, &types(), &frame(), sinks(&pointer))
        .is_empty());
    assert_eq!(get(&world, a).count, 1);
    assert_eq!(pointer.wishes.borrow().as_slice(), [false]);
}

#[test]
fn a_failed_call_sends_no_wish() {
    let mut world = World::new();
    world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            pointer_hold(true);
            int zero = 0;
            m.count = 1 / zero;
        }",
    );
    let pointer = held(true, false);
    let failures = system.run_with_sinks(&mut world, &types(), &frame(), sinks(&pointer));
    assert_eq!(failures.len(), 1);
    assert!(pointer.wishes.borrow().is_empty());
}
