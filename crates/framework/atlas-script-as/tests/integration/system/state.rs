//! The state of a script for a saved game (SV-2): its variables that are not `const`, read
//! and put back into the script made again.

use std::collections::BTreeMap;

use super::{get, load, mover, run};
use atlas_ecs::World;
use atlas_lang::Value;

const COUNTER: &str = "const int STEP = 2;\nint n = 1;\nbool on = false;\n\
    void tick(Mover &m) { n += STEP; on = true; m.count = n; }";

#[test]
fn the_state_is_the_variables_that_are_not_const() {
    let mut world = World::new();
    let a = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let mut script = load(COUNTER);
    let first = [("n", Value::I32(1)), ("on", Value::Bool(false))];
    assert_eq!(script.state().unwrap(), first);
    assert!(run(&mut script, &mut world).is_empty());
    let state = script.state().unwrap();
    assert_eq!(state, [("n", Value::I32(3)), ("on", Value::Bool(true))]);
    let saved: BTreeMap<String, Value> = [("n", Value::I32(40)), ("STEP", Value::I32(9))]
        .map(|(name, value)| (name.to_owned(), value))
        .into();
    // Nothing changes until the variables are put in place.
    let (globals, carry) = script.restored(&saved).unwrap();
    assert_eq!(script.global("n"), Some(Value::I32(3)));
    assert_eq!(
        (carry.kept, carry.added),
        (vec!["n".to_owned()], vec!["on".to_owned()])
    );
    assert_eq!(carry.dropped, ["STEP"]);
    script.put_state(globals);
    assert_eq!(
        script.global("on"),
        Some(Value::Bool(false)),
        "as at its start"
    );
    assert!(run(&mut script, &mut world).is_empty());
    assert_eq!(get(&world, a).count, 42);
}

#[test]
fn a_script_of_constants_has_no_state() {
    let script = load("const double K = 1.5;\nvoid tick(Mover &m) { m.speed = K; }");
    assert_eq!(script.state().unwrap(), []);
    let (_, carry) = script.restored(&BTreeMap::new()).unwrap();
    assert_eq!(carry, atlas_script_as::GlobalCarry::default());
}
