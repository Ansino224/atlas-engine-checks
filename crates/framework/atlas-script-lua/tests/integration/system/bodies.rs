//! The body calls of a Lua script (`teleport`, `teleport_rotated`, L-runtime-42), with the
//! semantics of the `.as` ones: a request for the entity's physics body, taken only when the
//! entity has one and the numbers make a pose, sent to the run only when the call ends well.

use std::cell::RefCell;

use atlas_ecs::{Entity, World};
use atlas_script_as::{
    Bodies, BodyCall, BodyIs, BodyMotion, Cast, EntitySinks, Frame, Hit, Teleport,
};

use super::common::{self, at_rest, get, load, mover};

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

#[test]
fn lua_teleports_reach_the_run_with_their_entity() {
    let mut system = load(
        r#"
access = { writes = { "Mover" } }
function tick(e)
    local taken
    if e.Mover.speed > 2 then
        taken = teleport_rotated(1, 2, 3, 0, 0.6, 0, 0.8)
    else
        taken = teleport(e.Mover.speed, 2, 3)
    end
    if taken then e.Mover.count = 1 else e.Mover.count = 0 end
    if teleport_rotated(0, 0, 0, 0, 0, 0, 2) then e.Mover.count = 9 end
    if e.Mover.speed > 3 then
        teleport(5, 5, 5)
        error("stop")
    end
end
"#,
    );
    let mut world = World::new();
    // The failing entity runs first: what it asked for must not reach the run.
    let failing = world.spawn((mover(4.0, 0.0, 0),)).unwrap();
    let a = world.spawn((mover(1.5, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(0.0, 0.0, 5),)).unwrap();
    let c = world.spawn((mover(2.5, 0.0, 0),)).unwrap();
    let bodies = Moved {
        with_body: vec![failing, a, c],
        calls: RefCell::new(Vec::new()),
    };
    let sinks = EntitySinks {
        anims: None,
        bodies: Some(&bodies),
        pointer: None,
        values: None,
        settings: None,
        game: None,
        contacts: None,
        spawns: None,
        log: None,
    };
    let failures = system.run_with_sinks(&mut world, &common::types(), &frame(), sinks);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].entity, Some(failing));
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
    let failures = system.run(&mut world, &common::types(), &frame());
    assert_eq!(failures.len(), 1);
    assert_eq!(get(&world, a).count, 0);
}

#[test]
fn lua_teleport_refuses_values_of_the_wrong_kind() {
    for call in [
        "teleport(1, 2)",
        "teleport(1, 2, \"3\")",
        "teleport_rotated(1, 2, 3, 0, 0, 0)",
        "teleport(1, 2, 3, 4)",
    ] {
        let mut system = load(&format!(
            "access = {{ writes = {{ \"Mover\" }} }}\nfunction tick(e) {call} end\n"
        ));
        let mut world = World::new();
        world.spawn((mover(1.0, 0.0, 0),)).unwrap();
        let failures = system.run(&mut world, &common::types(), &frame());
        assert_eq!(failures.len(), 1, "{call}");
        assert_eq!(
            failures[0].error.code().to_string(),
            "ATL-LUA-0010",
            "{call}: {}",
            failures[0].error
        );
    }
}

#[test]
fn lua_physics_calls_refuse_values_of_the_wrong_kind() {
    for (call, code) in [
        ("add_impulse(1, 2)", "ATL-LUA-0010"),
        ("add_impulse(1, 2, \"3\")", "ATL-LUA-0010"),
        ("set_velocity(1, 2, 3, 4)", "ATL-LUA-0010"),
        ("body_velocity(0.5)", "ATL-LUA-0010"),
        ("body_velocity()", "ATL-LUA-0010"),
        ("body_velocity(3)", "ATL-SCR-0014"),
        ("hit_distance(1)", "ATL-LUA-0010"),
        ("ray_cast(0, 0, 0, 1, 0, 0, 5)", "ATL-LUA-0010"),
        ("ray_cast(0, 0, 0, 1, 0, 0, 5, 1)", "ATL-LUA-0010"),
        (
            "for i = 1, 1025 do ray_cast(0, 0, 0, 1, 0, 0, 5, \"\") end",
            "ATL-SCR-0014",
        ),
    ] {
        let mut system = load(&format!(
            "access = {{ writes = {{ \"Mover\" }} }}\nfunction tick(e) add_force(1, 0, 0) {call} end\n"
        ));
        let mut world = World::new();
        let entity = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
        let bodies = Moved {
            with_body: vec![entity],
            calls: RefCell::new(Vec::new()),
        };
        let sinks = EntitySinks {
            bodies: Some(&bodies),
            ..EntitySinks::default()
        };
        let failures = system.run_with_sinks(&mut world, &common::types(), &frame(), sinks);
        assert_eq!(failures.len(), 1, "{call}");
        let error = &failures[0].error;
        assert_eq!(error.code().to_string(), code, "{call}: {error}");
        assert!(bodies.calls.borrow().is_empty(), "{call}: nothing is sent");
    }
    // As many casts as the limit are fine.
    let mut system =
        load("access = {}\nfunction tick() for i = 1, 1024 do ray_cast(0, 0, 0, 1, 0, 0, 5, \"\") end end\n");
    let failures = system.run(&mut World::new(), &common::types(), &frame());
    assert!(failures.is_empty(), "{failures:?}");
}
