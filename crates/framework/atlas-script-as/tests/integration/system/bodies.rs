//! The body calls of a script (`teleport`, `teleport_rotated`, L-runtime-42): a request for the
//! entity's physics body, taken only when the entity has one and the numbers make a pose, and
//! sent to the run only when the call ends well.

use std::cell::RefCell;

use super::{at_rest, get, load, load_error, mover, types};
use atlas_ecs::{Entity, World};
use atlas_script_as::{
    Bodies, BodyCall, BodyIs, BodyMotion, Cast, EntitySinks, Frame, Hit, Teleport,
};

/// The bodies of a run: the entities in `with_body` have one; the requests of the calls that
/// ended well, with their entity.
struct Moved {
    with_body: Vec<Entity>,
    calls: RefCell<Vec<(Entity, Vec<BodyCall>)>>,
}

impl Bodies for Moved {
    fn kind(&self, entity: Entity) -> BodyIs {
        if self.with_body.contains(&entity) {
            BodyIs::Dynamic
        } else {
            BodyIs::None
        }
    }

    fn coming(&self, _: &World, _: Entity) -> BodyIs {
        BodyIs::None
    }

    fn motion(&self, _: Entity) -> BodyMotion {
        BodyMotion::default()
    }

    fn cast(&self, _: Option<Entity>, _: &Cast<'_>) -> atlas_core::Result<Option<Hit>> {
        Ok(None)
    }

    fn send(&self, entity: Entity, calls: Vec<BodyCall>) {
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

fn sinks(bodies: &Moved) -> EntitySinks<'_> {
    EntitySinks {
        anims: None,
        bodies: Some(bodies),
        pointer: None,
        values: None,
        settings: None,
        game: None,
        contacts: None,
        spawns: None,
        log: None,
    }
}

#[test]
fn script_teleports_reach_the_run_with_their_entity() {
    let mut world = World::new();
    let a = world.spawn((mover(1.5, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let c = world.spawn((mover(2.5, 0.0, 0),)).unwrap();
    // `count` records what each call returned: 1 taken, 0 refused.
    let mut system = load(
        "void tick(Mover& m) {
            bool taken = false;
            if (m.speed > 2) {
                taken = teleport_rotated(1, 2, 3, 0, 0.6, 0, 0.8);
            } else {
                taken = teleport(m.speed, 2, 3);
            }
            m.count = 0;
            if (taken) { m.count = 1; }
        }",
    );
    let bodies = Moved {
        with_body: vec![a, c],
        calls: RefCell::new(Vec::new()),
    };
    assert!(system
        .run_with_sinks(&mut world, &types(), &frame(), sinks(&bodies))
        .is_empty());
    assert_eq!(get(&world, a).count, 1);
    assert_eq!(get(&world, b).count, 0, "b has no body");
    assert_eq!(get(&world, c).count, 1);
    assert_eq!(
        bodies.calls.borrow().as_slice(),
        [
            (
                a,
                vec![BodyCall::Teleport(Teleport {
                    position: [1.5, 2.0, 3.0],
                    rotation: None
                })]
            ),
            (
                c,
                vec![BodyCall::Teleport(Teleport {
                    position: [1.0, 2.0, 3.0],
                    rotation: Some([0.0, 0.6, 0.0, 0.8])
                })]
            ),
        ]
    );
    // Without a body sink the calls are refused and the tick still runs.
    assert!(system.run(&mut world, &types(), &frame()).is_empty());
    assert_eq!(get(&world, a).count, 0);
}

#[test]
fn a_teleport_that_is_not_a_pose_or_whose_call_fails_sends_nothing() {
    let mut world = World::new();
    let a = world.spawn((mover(1.5, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            m.count = 0;
            if (teleport_rotated(0, 0, 0, 0, 0, 0, 2)) { m.count = 1; }
            if (m.speed > 1) {
                teleport(5, 5, 5);
                int zero = 0;
                m.count = 1 / zero;
            }
        }",
    );
    let bodies = Moved {
        with_body: vec![a, b],
        calls: RefCell::new(Vec::new()),
    };
    let failures = system.run_with_sinks(&mut world, &types(), &frame(), sinks(&bodies));
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].entity, Some(a));
    assert_eq!(get(&world, b).count, 0, "not a rotation");
    assert!(
        bodies.calls.borrow().is_empty(),
        "{:?}",
        bodies.calls.borrow()
    );
    // The arguments are numbers, three or seven.
    let error = load_error("void tick() { teleport(1, 2); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0014");
    let error = load_error("void tick() { teleport(1, 2, true); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0011");
}

#[test]
fn script_physics_calls_check_their_arguments() {
    for (call, code) in [
        ("add_impulse(1, 2);", "ATL-LANG-0014"),
        ("add_impulse(1, 2, true);", "ATL-LANG-0011"),
        ("double v = body_velocity(0.5);", "ATL-LANG-0011"),
        ("ray_cast(0, 0, 0, 1, 0, 0, 5);", "ATL-LANG-0014"),
    ] {
        let error = load_error(&format!("void tick() {{ {call} }}"));
        assert_eq!(error.code().to_string(), code, "{call}: {error}");
    }
    for (call, fails) in [
        ("double v = body_velocity(3);", true),
        (
            "for (int i = 0; i < 1025; i += 1) { ray_cast(0, 0, 0, 1, 0, 0, 5, \"\"); }",
            true,
        ),
        (
            "for (int i = 0; i < 1024; i += 1) { ray_cast(0, 0, 0, 1, 0, 0, 5, \"\"); }",
            false,
        ),
    ] {
        let mut world = World::new();
        let entity = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
        let bodies = Moved {
            with_body: vec![entity],
            calls: RefCell::new(Vec::new()),
        };
        let mut system = load(&format!(
            "void tick(Mover& m) {{ add_force(1, 0, 0); {call} }}"
        ));
        let failures = system.run_with_sinks(&mut world, &types(), &frame(), sinks(&bodies));
        assert_eq!(failures.len(), usize::from(fails), "{call}: {failures:?}");
        if let Some(failure) = failures.first() {
            assert_eq!(failure.error.code().to_string(), "ATL-SCR-0014", "{call}");
        }
        // A call that failed sends nothing, one that ended well its push.
        assert_eq!(bodies.calls.borrow().is_empty(), fails, "{call}");
    }
}
