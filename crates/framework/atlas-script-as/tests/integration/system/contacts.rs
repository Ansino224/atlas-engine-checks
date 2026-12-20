//! The contact calls of a script (GS-3b, game-script-calls section 4.3): `contact_count`,
//! `contact_began`, `contact_ended`, `contact_sensor`, `contact_other`, `contact_other_on`,
//! `contact_point`, `contact_normal` and `contact_impulse` read the contacts of the entity the
//! call runs for; an index or an axis out of range fails the call with `ATL-SCR-0014`.

use std::collections::BTreeMap;

use super::{get, load, load_error, mover, types};
use atlas_ecs::{Entity, World};
use atlas_script_as::{entity_id, Contact, Contacts, EntitySinks, Frame, CONTACT_CALLS};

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
        actions: &super::at_rest,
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

/// Reads every contact into the mover: `count` holds the count times 1000 plus 1 per began, 10
/// per ended and 100 per sensor contact; `speed` the sum of the impulses and the other ids, and
/// 1000 per other on the layer `walker`; `offset` the sums of the points and normals.
const READ_ALL: &str = "void tick(Mover& m) {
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
        i += 1;
    }
}";

fn contact(other: Entity, began: bool, ended: bool, sensor: bool, impulse: f64) -> Contact {
    Contact {
        other,
        began,
        ended,
        sensor,
        point: [1.0, 2.0, 4.0],
        normal: [0.0, 1.0, 0.0],
        impulse,
    }
}

/// Three movers: `a` touches `b` (began) and `c` (a sensor that stays), `b` touches `a`
/// (began), `c` touches nothing; `c` was spawned again, so its id has a generation.
fn touching_world() -> (World, [Entity; 3], Touching) {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let gone = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    assert!(world.despawn(gone));
    let c = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut touching = Touching::default();
    touching.lists.insert(
        a,
        vec![
            contact(b, true, false, false, 2.5),
            contact(c, false, false, true, 0.0),
        ],
    );
    touching
        .lists
        .insert(b, vec![contact(a, true, false, false, 2.5)]);
    touching.layers.insert(c, vec!["walker"]);
    (world, [a, b, c], touching)
}

#[test]
fn contact_calls_read_the_list_of_the_entity_the_call_runs_for() {
    let (mut world, [a, b, c], touching) = touching_world();
    assert_eq!(c.generation(), 1, "the id of c carries its generation");
    let mut system = load(READ_ALL);
    let failures = system.run_with_sinks(&mut world, &types(), &frame(), sinks(&touching));
    assert!(failures.is_empty(), "{failures:?}");
    let id = |e: Entity| entity_id(e) as f64;
    assert_eq!(get(&world, a).count, 2000 + 1 + 100);
    assert_eq!(get(&world, a).speed, 2.5 + id(b) + 1000.0 + id(c));
    assert_eq!(get(&world, a).offset.x, 2.0);
    assert_eq!(get(&world, a).offset.y, 6.0);
    assert_eq!(get(&world, a).offset.z, 8.0);
    assert_eq!(get(&world, b).count, 1000 + 1);
    assert_eq!(get(&world, b).speed, 2.5 + id(a));
    assert_eq!(get(&world, c).count, 0, "c touches nothing");
    assert_eq!(get(&world, c).speed, 0.0);
    // Without contacts every entity counts none.
    let (mut world, [a, ..], _) = touching_world();
    assert!(system.run(&mut world, &types(), &frame()).is_empty());
    assert_eq!(get(&world, a).count, 0);
}

#[test]
fn an_entity_id_is_its_generation_times_two_to_the_32_plus_its_index() {
    let (_, [a, _, c], _) = touching_world();
    assert_eq!(entity_id(a), i64::from(a.index()));
    assert_eq!(entity_id(c), (1_i64 << 32) + i64::from(c.index()));
}

#[test]
fn an_ended_contact_is_neither_began_nor_stays() {
    let (mut world, [a, b, _], mut touching) = touching_world();
    touching
        .lists
        .insert(a, vec![contact(b, false, true, false, 0.0)]);
    let mut system = load(READ_ALL);
    assert!(system
        .run_with_sinks(&mut world, &types(), &frame(), sinks(&touching))
        .is_empty());
    assert_eq!(get(&world, a).count, 1000 + 10);
}

#[test]
fn a_contact_index_out_of_range_fails_the_call() {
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
        let (mut world, [a, b, c], touching) = touching_world();
        // b has one contact: the call fails for b only, after it set count.
        let text = format!(
            "void tick(Mover& m) {{ m.count = 7; if (contact_count() == 1) {{ {call}; }} }}"
        );
        let mut system = load(&text);
        let failures = system.run_with_sinks(&mut world, &types(), &frame(), sinks(&touching));
        assert_eq!(failures.len(), 1, "{call}");
        assert_eq!(failures[0].entity, Some(b), "{call}");
        assert_eq!(
            failures[0].error.code().to_string(),
            "ATL-SCR-0014",
            "{call}"
        );
        assert_eq!(
            get(&world, b).count,
            0,
            "{call}: the failed call wrote nothing"
        );
        assert_eq!(get(&world, a).count, 7, "{call}: the others ran");
        assert_eq!(get(&world, c).count, 7, "{call}");
    }
}

#[test]
fn contact_calls_take_numbers_and_a_layer_name_in_quotes() {
    assert_eq!(CONTACT_CALLS.len(), 9);
    let error = load_error("void tick() { contact_other_on(0, 3); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0011");
    let error = load_error("void tick() { contact_point(0); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0014");
    let error = load_error("void tick() { contact_impulse(true); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0011");
    // A layer named by its number is a name in quotes too.
    let (mut world, [a, b, c], mut touching) = touching_world();
    touching.layers.insert(c, vec!["3"]);
    let mut system =
        load("void tick(Mover& m) { m.count = 0; if (contact_count() == 2 && contact_other_on(1, \"3\")) m.count = 1; }");
    assert!(system
        .run_with_sinks(&mut world, &types(), &frame(), sinks(&touching))
        .is_empty());
    assert_eq!(get(&world, a).count, 1);
    assert_eq!(get(&world, b).count, 0);
}
