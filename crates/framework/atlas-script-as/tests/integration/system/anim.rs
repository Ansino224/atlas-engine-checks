//! The animation calls of a script (`anim_set_float`, `anim_set_bool`, `anim_trigger`, AN-6):
//! the parameters of the entity's animation graph, sent to the run only when the call ends well.

use std::cell::RefCell;

use super::{at_rest, get, load, load_error, mover, types};
use atlas_ecs::{Entity, World};
use atlas_script_as::{AnimCall, AnimParams, Frame};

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

#[test]
fn script_anim_calls_reach_the_run_with_their_entity() {
    let mut world = World::new();
    let a = world.spawn((mover(1.5, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            anim_set_float(\"speed\", m.speed);
            anim_set_bool(\"grounded\", m.speed < 1);
            if (m.speed > 1) { anim_trigger(\"jump\"); }
            m.count = 7;
        }",
    );
    let frame = Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: None,
    };
    let animated = Animated::default();
    assert!(system
        .run_animated(&mut world, &types(), &frame, &animated)
        .is_empty());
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
    assert!(system.run(&mut world, &types(), &frame).is_empty());
    // A call that fails sends nothing, and the next entity sends only its own calls.
    let mut failing = load(
        "void tick(Mover& m) {
            anim_trigger(\"jump\");
            if (m.speed > 1) {
                int zero = 0;
                m.count = 1 / zero;
            }
            anim_set_bool(\"grounded\", true);
        }",
    );
    let animated = Animated::default();
    let failures = failing.run_animated(&mut world, &types(), &frame, &animated);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].entity, Some(a));
    assert_eq!(
        animated.calls.borrow().as_slice(),
        [(
            Some(b),
            vec![
                AnimCall::Trigger("jump".to_owned()),
                AnimCall::Bool("grounded".to_owned(), true),
            ]
        )]
    );
    // The parameter is a string literal; the values are a number and a bool.
    let error = load_error("void tick() { anim_trigger(\"a\" + \"b\"); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0011");
    let error = load_error("void tick() { anim_set_float(\"speed\"); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0014");
    let error = load_error("void tick() { anim_set_bool(\"grounded\", 1.5); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0011");
}
