//! The animation calls of a Lua script (`anim_set_float`, `anim_set_bool`, `anim_trigger`),
//! with the semantics of the `.as` ones: the parameters of the entity's animation graph, sent to
//! the run only when the call ends well, with the entity they ran for.

use std::cell::RefCell;

use atlas_ecs::{Entity, World};
use atlas_script_as::{AnimCall, AnimParams, Frame};

use super::common::{self, at_rest, get, load, mover};

/// The parameter requests of the calls that ended well, with their entity.
#[derive(Default)]
struct Animated {
    calls: RefCell<Vec<(Option<Entity>, Vec<AnimCall>)>>,
}

impl AnimParams for Animated {
    fn send(&self, entity: Option<Entity>, calls: Vec<AnimCall>) {
        self.calls.borrow_mut().push((entity, calls));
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

#[test]
fn lua_anim_calls_reach_the_run_with_their_entity() {
    let mut system = load(
        r#"
access = { writes = { "Mover" } }
function tick(e)
    anim_set_float("speed", e.Mover.speed)
    anim_set_bool("grounded", e.Mover.speed < 1)
    if e.Mover.speed > 1 then anim_trigger("jump") end
    e.Mover.count = 7
    if e.Mover.speed > 2 then error("stop") end
end
"#,
    );
    let mut world = World::new();
    // The failing entity runs first: what it asked for must not reach the run.
    let failing = world.spawn((mover(3.0, 0.0, 0),)).unwrap();
    let a = world.spawn((mover(1.5, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let animated = Animated::default();
    let failures = system.run_animated(&mut world, &common::types(), &frame(), &animated);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].entity, Some(failing));
    assert_eq!(get(&world, failing).count, 0);
    assert_eq!(get(&world, a).count, 7);
    assert_eq!(
        animated.calls.borrow().as_slice(),
        [
            (
                Some(a),
                vec![
                    AnimCall::Float("speed".to_owned(), 1.5),
                    AnimCall::Bool("grounded".to_owned(), false),
                    AnimCall::Trigger("jump".to_owned()),
                ]
            ),
            (
                Some(b),
                vec![
                    AnimCall::Float("speed".to_owned(), 0.0),
                    AnimCall::Bool("grounded".to_owned(), true),
                ]
            ),
        ]
    );
    // Without an animation sink the calls do nothing and the tick still runs.
    assert_eq!(system.run(&mut world, &common::types(), &frame()).len(), 1);
}

#[test]
fn lua_anim_calls_refuse_values_of_the_wrong_kind() {
    let mut world = World::new();
    world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    for (text, what) in [
        ("anim_set_bool(\"grounded\", 1)", "a number for a bool"),
        ("anim_set_float(\"speed\", true)", "a bool for a number"),
        ("anim_set_float(\"speed\", \"1\")", "a string for a number"),
        ("anim_trigger(7)", "a number for a name"),
    ] {
        let script =
            format!("access = {{ writes = {{ \"Mover\" }} }}\nfunction tick(e)\n    {text}\nend\n");
        let mut system = load(&script);
        let animated = Animated::default();
        let failures = system.run_animated(&mut world, &common::types(), &frame(), &animated);
        assert_eq!(failures.len(), 1, "{what}");
        assert!(
            failures[0].error.code().to_string().starts_with("ATL-LUA-"),
            "{what}: {}",
            failures[0].error
        );
        assert!(animated.calls.borrow().is_empty(), "{what}");
    }
}
