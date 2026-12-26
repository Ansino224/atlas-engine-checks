//! The contact calls of a Lua script (GS-3b), with the semantics of the `.as` ones: the same
//! script in both languages leaves the same movers; an index or an axis out of range fails the
//! call with `ATL-SCR-0014`, an argument of the wrong kind with `ATL-LUA-0010`.

use std::collections::BTreeMap;

use atlas_ecs::{Entity, World};
use atlas_script::{Bindings, Contact, Contacts, EntitySinks, Frame};
use atlas_script_as::ScriptSystem;

use super::common::{self, at_rest, get, load, mover, Mover};

/// The contacts of a run: a list per entity and the layers each entity is on.
#[derive(Default)]
struct Touching {
    lists: BTreeMap<Entity, Vec<Contact>>,
    layers: BTreeMap<Entity, Vec<&'static str>>,
}

impl Contacts for Touching {
    fn count(&self, entity: Entity) -> usize {
        self.lists.get(&entity).map_or(0, Vec::len)
    }

    fn contact(&self, entity: Entity, index: usize) -> Option<Contact> {
        self.lists.get(&entity)?.get(index).copied()
    }

    fn on_layer(&self, other: Entity, layer: &str) -> bool {
        self.layers.get(&other).is_some_and(|l| l.contains(&layer))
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

fn sinks(contacts: &Touching) -> EntitySinks<'_> {
    EntitySinks {
        contacts: Some(contacts),
        ..EntitySinks::default()
    }
}

const READ_AS: &str = "void tick(Mover& m) {
    int n = contact_count();
    m.count = n * 1000;
    m.speed = 0;
    m.offset.x = 0;
    m.offset.y = 0;
    m.offset.z = 0;
    int i = 0;
    while (i < n) {
        if (contact_began(i)) m.count += 1;
        if (contact_ended(i)) m.count += 10;
        if (contact_sensor(i)) m.count += 100;
        if (contact_other_on(i, \"walker\")) m.speed += 1000;
        m.speed += contact_impulse(i) + contact_other(i);
        m.offset.x += contact_point(i, 0) + contact_normal(i, 0);
        m.offset.y += contact_point(i, 1) + contact_normal(i, 1);
        m.offset.z += contact_point(i, 2) + contact_normal(i, 2);
        if (m.offset.z > 100) { int z = 0; m.count = 1 / z; }
        i += 1;
    }
}";

const READ_LUA: &str = r#"
access = { writes = { "Mover" } }
function tick(e)
    local m = e.Mover
    local n = contact_count()
    m.count = n * 1000
    m.speed = 0
    m.offset.x = 0
    m.offset.y = 0
    m.offset.z = 0
    for i = 0, n - 1 do
        if contact_began(i) then m.count = m.count + 1 end
        if contact_ended(i) then m.count = m.count + 10 end
        if contact_sensor(i) then m.count = m.count + 100 end
        if contact_other_on(i, "walker") then m.speed = m.speed + 1000 end
        m.speed = m.speed + contact_impulse(i) + contact_other(i)
        m.offset.x = m.offset.x + contact_point(i, 0) + contact_normal(i, 0)
        m.offset.y = m.offset.y + contact_point(i, 1) + contact_normal(i, 1)
        m.offset.z = m.offset.z + contact_point(i, 2) + contact_normal(i, 2)
        if m.offset.z > 100 then error("stop") end
    end
end
"#;

fn contact(other: Entity, began: bool, ended: bool, sensor: bool, z: f64) -> Contact {
    Contact {
        other,
        began,
        ended,
        sensor,
        point: [1.0, 2.0, z],
        normal: [0.0, -1.0, 0.0],
        impulse: 0.75,
    }
}

/// Four movers: `a` touches `b` and `d` (a sensor, on the layer `walker`), `b` touches `a`
/// and fails (a point far up), `c` touches nothing, `d` (spawned again, with a generation)
/// touches `a`, ended.
fn world() -> (World, [Entity; 4], Touching) {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let c = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let gone = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    assert!(world.despawn(gone));
    let d = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut touching = Touching::default();
    touching.lists.insert(
        a,
        vec![
            contact(b, true, false, false, 4.0),
            contact(d, false, false, true, 0.5),
        ],
    );
    touching
        .lists
        .insert(b, vec![contact(a, true, false, false, 400.0)]);
    touching
        .lists
        .insert(d, vec![contact(a, false, true, false, 0.0)]);
    touching.layers.insert(d, vec!["walker"]);
    (world, [a, b, c, d], touching)
}

#[test]
fn lua_contacts_match_the_as_contacts() {
    let types = common::types();
    let mut script =
        ScriptSystem::load("read.as", READ_AS, &Bindings::from_registry(&types)).unwrap();
    let mut lua = load(READ_LUA);
    let mut outcomes: Vec<(Vec<Mover>, Vec<Option<Entity>>)> = Vec::new();
    for as_script in [true, false] {
        let (mut world, entities, touching) = world();
        let failures = if as_script {
            script.run_with_sinks(&mut world, &types, &frame(), sinks(&touching))
        } else {
            lua.run_with_sinks(&mut world, &types, &frame(), sinks(&touching))
        };
        let failed = failures.into_iter().map(|f| f.entity).collect();
        let movers = entities.iter().map(|e| get(&world, *e)).collect();
        outcomes.push((movers, failed));
    }
    let (movers, failed) = &outcomes[0];
    assert_eq!(movers[0].count, 2000 + 1 + 100);
    assert_eq!(movers[2].count, 0);
    assert_eq!(movers[3].count, 1000 + 10);
    assert!(
        movers[0].speed > 4_294_967_296.0,
        "the id of d carries its generation: {movers:?}"
    );
    assert_eq!(failed.len(), 1);
    assert_eq!(
        outcomes[1], outcomes[0],
        "the Lua script leaves what the .as script leaves"
    );
}

/// Runs `call` in the tick of every mover of [`world`]; returns the failures' entities and
/// codes.
fn run_call(call: &str) -> Vec<(Option<Entity>, String)> {
    let (mut world, _, touching) = world();
    let text = format!(
        "access = {{ writes = {{ \"Mover\" }} }}\nfunction tick(e)\n    \
         if contact_count() == 1 then {call} end\nend\n"
    );
    let mut system = load(&text);
    system
        .run_with_sinks(&mut world, &common::types(), &frame(), sinks(&touching))
        .into_iter()
        .map(|f| (f.entity, f.error.code().to_string()))
        .collect()
}

#[test]
fn lua_contact_calls_fail_out_of_range_and_on_the_wrong_kind() {
    let (_, [_, b, _, d], _) = world();
    for call in [
        "contact_impulse(1)",
        "contact_impulse(-1)",
        "contact_began(5)",
        "contact_ended(1)",
        "contact_sensor(1)",
        "contact_other(1)",
        "contact_other_on(1, \"walker\")",
        "contact_point(1, 0)",
        "contact_normal(0, 3)",
        "contact_point(0, -1)",
    ] {
        let failed = run_call(call);
        let code = "ATL-SCR-0014".to_owned();
        assert_eq!(failed, [(Some(b), code.clone()), (Some(d), code)], "{call}");
    }
    for call in [
        "contact_impulse(0.5)",
        "contact_impulse(\"0\")",
        "contact_impulse()",
        "contact_point(0, nil)",
        "contact_point(0, 1.5)",
        "contact_other_on(0, 3)",
        "contact_other_on(0)",
        "contact_began(true)",
    ] {
        let failed = run_call(call);
        let code = "ATL-LUA-0010".to_owned();
        assert_eq!(failed, [(Some(b), code.clone()), (Some(d), code)], "{call}");
    }
    // An integral float is an index.
    assert!(run_call("contact_point(0.0, 2.0)").is_empty());
}
