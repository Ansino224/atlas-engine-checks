//! Fields by handle and the kept entity list (SRT-1): a script gives the results of the access
//! by path, whatever enters, leaves or changes between two ticks.

use std::cell::RefCell;

use atlas_core::Result;
use atlas_ecs::{Entity, World};
use atlas_math::Vec3;
use atlas_reflect::{get_path, reflect, Reflect, TypeRegistry, Value, WordDigest};
use atlas_script::{register_math, Bindings, EntitySinks, Frame, SpawnCall, Spawner};
use atlas_script_as::ScriptSystem;
use proptest::prelude::*;

use super::{at_rest, get, load, mover, run, types, Mover, Tag};

/// A field of every kind a script binds, one of them inside another.
#[derive(Clone, Debug, Default, PartialEq)]
struct Wide {
    real: f64,
    single: f32,
    small: i32,
    long: i64,
    count: u32,
    big: u64,
    flag: bool,
    place: Vec3,
}
reflect!(Wide {
    real: f64,
    single: f32,
    small: i32,
    long: i64,
    count: u32,
    big: u64,
    flag: bool,
    place: Vec3
});

/// The same fields, which the script writes.
#[derive(Clone, Debug, Default, PartialEq)]
struct Copied {
    real: f64,
    single: f32,
    small: i32,
    long: i64,
    count: u32,
    big: u64,
    flag: bool,
    place: Vec3,
}
reflect!(Copied {
    real: f64,
    single: f32,
    small: i32,
    long: i64,
    count: u32,
    big: u64,
    flag: bool,
    place: Vec3
});

/// The paths of the fields of [`Wide`] and [`Copied`].
const PATHS: [&str; 10] = [
    "real", "single", "small", "long", "count", "big", "flag", "place.x", "place.y", "place.z",
];

fn wide_types() -> TypeRegistry {
    let mut types = TypeRegistry::new();
    register_math(&mut types).unwrap();
    types.register_component::<Wide>().unwrap();
    types.register_component::<Copied>().unwrap();
    types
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

fn wide() -> impl Strategy<Value = Wide> {
    (
        any::<f64>(),
        any::<f32>(),
        any::<i32>(),
        any::<i64>(),
        any::<u32>(),
        any::<u64>(),
        any::<bool>(),
        [-1.0e6_f64..1.0e6, -1.0e6..1.0e6, -1.0e6..1.0e6],
    )
        .prop_map(
            |(real, single, small, long, count, big, flag, [x, y, z])| Wide {
                real,
                single,
                small,
                long,
                count,
                big,
                flag,
                place: Vec3::new(x, y, z),
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Over any values, a script that copies every field gives what reading and writing the
    /// same paths gives, and the handle of the component shows the same values.
    #[test]
    fn a_linked_field_reads_and_writes_like_the_path(rows in prop::collection::vec(wide(), 1..5)) {
        let types = wide_types();
        let copies = PATHS.map(|p| format!("to.{p} = from.{p};")).join("\n");
        let text = format!("void tick(const Wide& from, Copied& to) {{\n{copies}\n}}");
        let mut system =
            ScriptSystem::load("copy.as", &text, &Bindings::from_registry(&types)).unwrap();
        let (mut linked, mut by_path) = (World::new(), World::new());
        let mut entities = Vec::new();
        for row in rows {
            let e = linked.spawn((row.clone(), Copied::default())).unwrap();
            prop_assert_eq!(by_path.spawn((row, Copied::default())).unwrap(), e);
            entities.push(e);
        }
        prop_assert!(system.run(&mut linked, &types, &frame()).is_empty());
        let handle = types.get("Copied").unwrap();
        for e in entities {
            for path in PATHS {
                let value = get_path(types.component(&by_path, e, "Wide").unwrap(), path).unwrap();
                types.set_component_path(&mut by_path, e, "Copied", path, &value).unwrap();
            }
            let expected = by_path.get::<Copied>(e).unwrap();
            prop_assert_eq!(linked.get::<Copied>(e).unwrap(), expected);
            prop_assert_eq!(handle.component(&linked, e).unwrap().to_value(), expected.to_value());
        }
    }
}

#[test]
fn a_component_handle_misses_as_the_name_does() {
    let types = types();
    let mut world = World::new();
    let tagged = world.spawn((Tag { level: 1 },)).unwrap();
    let (tag, moved) = (types.get("Tag").unwrap(), types.get("Mover").unwrap());
    let component = tag.component_mut(&mut world, tagged).unwrap();
    component
        .field_mut("level")
        .unwrap()
        .apply(&Value::UInt(7))
        .unwrap();
    assert_eq!(world.get::<Tag>(tagged).unwrap().level, 7);
    assert!(moved.component(&world, tagged).is_none());
    assert!(moved.component_mut(&mut world, tagged).is_none());
    // A type that is not a component has no handle to one.
    assert!(types
        .get("Vec3")
        .unwrap()
        .component(&world, tagged)
        .is_none());
    world.despawn(tagged);
    assert!(tag.component(&world, tagged).is_none());
}

#[test]
fn the_structure_of_a_world_moves_with_its_entities_and_not_with_its_values() {
    let mut world = World::new();
    let mut last = world.structure();
    let e = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let mut moved = |world: &World, what: &str| {
        assert_ne!(world.structure(), last, "{what}");
        last = world.structure();
    };
    moved(&world, "a spawn");
    let more = world
        .spawn_batch((0..3).map(|i| (mover(0.0, 0.0, i),)))
        .unwrap();
    moved(&world, "a batch");
    world.spawn_bulk(vec![(Tag { level: 1 },)]).unwrap();
    moved(&world, "a bulk");
    assert!(world.insert(e, Tag { level: 2 }));
    moved(&world, "a component added");
    assert!(world.remove::<Tag>(e));
    moved(&world, "a component removed");
    assert!(world.despawn(more[2]), "the last row, so no entity moves");
    moved(&world, "a despawn");

    let before = world.structure();
    world.get_mut::<Mover>(e).unwrap().count = 9;
    assert!(world.insert(e, mover(2.0, 0.0, 1)), "a value replaced");
    assert!(!world.despawn(more[2]), "already gone");
    world.advance_tick();
    assert_eq!(world.structure(), before);
}

/// The counts of `entities`, `None` for a dead one or one without `Mover`.
fn counts(world: &World, entities: &[Entity]) -> Vec<Option<i32>> {
    entities
        .iter()
        .map(|e| world.get::<Mover>(*e).map(|m| m.count))
        .collect()
}

#[test]
fn a_despawned_entity_leaves_the_kept_list() {
    let mut system = load("void tick(Mover& m) { m.count += 1; }");
    let mut world = World::new();
    let e: Vec<Entity> = (0..3)
        .map(|_| world.spawn((mover(0.0, 0.0, 0),)).unwrap())
        .collect();
    assert!(run(&mut system, &mut world).is_empty());
    assert!(run(&mut system, &mut world).is_empty());
    assert_eq!(counts(&world, &e), [Some(2), Some(2), Some(2)]);
    world.despawn(e[1]);
    assert!(run(&mut system, &mut world).is_empty(), "no call for it");
    assert_eq!(counts(&world, &e), [Some(3), None, Some(3)]);
    // The next entity takes the freed slot: it is another one, and it enters the list.
    let reused = world.spawn((mover(0.0, 0.0, 10),)).unwrap();
    assert_eq!(reused.index(), e[1].index());
    assert!(run(&mut system, &mut world).is_empty());
    assert_eq!(get(&world, reused).count, 11);
    assert_eq!(counts(&world, &e), [Some(4), None, Some(4)]);
}

/// Despawns the entity whose place in its list a script names, and keeps what it was asked.
struct Remover {
    entities: Vec<Entity>,
    asked: RefCell<Vec<Vec<i64>>>,
}

impl Spawner for Remover {
    fn size(&self, _: &str, _: usize) -> Option<usize> {
        None
    }

    fn next_id(&self, _: usize) -> i64 {
        -1
    }

    fn has_scene(&self, _: &str) -> bool {
        false
    }

    fn change_scene(&self, _: String) {}

    fn carry_out(&self, world: &mut World, _: Vec<SpawnCall>, ids: Vec<i64>) -> Result<()> {
        for id in &ids {
            world.despawn(self.entities[usize::try_from(*id).unwrap()]);
        }
        self.asked.borrow_mut().push(ids);
        Ok(())
    }
}

/// Runs `text` over three entities with these counts and a [`Remover`]: the entities that
/// failed, the counts after and what the remover was asked.
fn run_removing(text: &str, start: [i32; 3]) -> (Vec<Entity>, Vec<Option<i32>>, Vec<Vec<i64>>) {
    let mut world = World::new();
    let remover = Remover {
        entities: start
            .iter()
            .map(|&count| world.spawn((mover(0.0, 0.0, count),)).unwrap())
            .collect(),
        asked: RefCell::default(),
    };
    let sinks = EntitySinks {
        spawns: Some(&remover),
        ..EntitySinks::default()
    };
    let failures = load(text).run_with_sinks(&mut world, &types(), &frame(), sinks);
    let failed = failures.iter().filter_map(|f| f.entity).collect();
    let after = counts(&world, &remover.entities);
    (failed, after, remover.asked.into_inner())
}

#[test]
fn an_entity_despawned_during_the_run_has_no_call() {
    let text = "void tick(Mover& m) { if (m.count == 5) { despawn(1); } m.count += 1; }";
    let (failed, after, asked) = run_removing(text, [5, 0, 0]);
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(after, [Some(6), None, Some(1)]);
    assert_eq!(asked, [[1]]);
}

#[test]
fn what_a_failed_call_asked_does_not_reach_the_next_call() {
    let text = "void tick(Mover& m) { despawn(int64(m.count)); m.count = 6 / (m.count - 2); }";
    let (failed, after, asked) = run_removing(text, [2, 1, 2]);
    assert_eq!(failed.len(), 2, "both divide by zero");
    assert_eq!(after, [Some(2), None, Some(2)]);
    assert_eq!(asked, [[1]], "only what the call that ended well asked");
}

#[test]
fn the_kept_list_follows_components_worlds_and_registries() {
    let mut system = load("void tick(Mover& m, const Tag& t) { m.count += int(t.level); }");
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(0.0, 0.0, 0), Tag { level: 1 })).unwrap();
    assert!(run(&mut system, &mut world).is_empty());
    assert_eq!(counts(&world, &[a, b]), [Some(0), Some(1)]);
    assert!(world.insert(a, Tag { level: 5 }));
    assert!(run(&mut system, &mut world).is_empty());
    assert_eq!(counts(&world, &[a, b]), [Some(5), Some(2)]);
    assert!(world.remove::<Tag>(b));
    assert!(run(&mut system, &mut world).is_empty());
    assert_eq!(counts(&world, &[a, b]), [Some(10), Some(2)]);

    // Two worlds made by the same steps have the same version, and each its own entities.
    let build = |tagged_first: bool| {
        let mut world = World::new();
        let mut e = Vec::new();
        for tagged in [tagged_first, !tagged_first] {
            e.push(if tagged {
                world.spawn((mover(0.0, 0.0, 0), Tag { level: 1 })).unwrap()
            } else {
                world.spawn((mover(0.0, 0.0, 0),)).unwrap()
            });
        }
        (world, e)
    };
    let (mut first, e) = build(true);
    let (mut second, f) = build(false);
    assert_eq!(first.structure(), second.structure());
    assert!(run(&mut system, &mut first).is_empty());
    assert!(run(&mut system, &mut second).is_empty());
    assert_eq!(counts(&first, &e), [Some(1), Some(0)]);
    assert_eq!(counts(&second, &f), [Some(0), Some(1)]);

    // A registry without one of the components runs no entity, and the full one runs them again.
    let mut partial = TypeRegistry::new();
    partial.register_component::<Mover>().unwrap();
    assert!(system.run(&mut second, &partial, &frame()).is_empty());
    assert_eq!(counts(&second, &f), [Some(0), Some(1)]);
    assert!(run(&mut system, &mut second).is_empty());
    assert_eq!(counts(&second, &f), [Some(0), Some(2)]);
}

/// Components as another build has them: `Real` is `f32`, and `Tag` is another Rust type.
mod other {
    use atlas_reflect::reflect;

    pub type Real = f32;

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Narrow {
        pub to: Real,
        pub from: Real,
    }
    reflect!(Narrow {
        to: Real,
        from: Real
    });

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Tag {
        pub level: u32,
    }
    reflect!(Tag { level: u32 });
}

#[test]
fn a_field_stored_narrower_than_the_script_sees_it_is_converted() {
    let mut types = TypeRegistry::new();
    types.register_component::<other::Narrow>().unwrap();
    let text = "void tick(Narrow& n) { n.to = n.from + 0.1; }";
    let bindings = Bindings::from_registry(&types);
    let mut system = ScriptSystem::load("narrow.as", text, &bindings).unwrap();
    let mut world = World::new();
    let row = other::Narrow { to: 0.0, from: 2.5 };
    let e = world.spawn((row,)).unwrap();
    assert!(system.run(&mut world, &types, &frame()).is_empty());
    let expected = (2.5_f64 + 0.1) as f32;
    assert_eq!(world.get::<other::Narrow>(e).unwrap().to, expected);
}

#[test]
fn the_kept_list_is_of_the_types_and_not_of_their_names() {
    let mut renamed = TypeRegistry::new();
    renamed.register_component::<other::Tag>().unwrap();
    let mut system = load("void tick(Tag& t) { t.level += 1; }");
    let mut world = World::new();
    let a = world.spawn((Tag { level: 0 },)).unwrap();
    let b = world.spawn((other::Tag { level: 0 },)).unwrap();
    assert!(run(&mut system, &mut world).is_empty());
    assert!(system.run(&mut world, &renamed, &frame()).is_empty());
    assert_eq!(world.get::<Tag>(a).unwrap().level, 1);
    assert_eq!(world.get::<other::Tag>(b).unwrap().level, 1);
}

/// The scripts of the hash test, in the forms the samples use: a platform that goes back and
/// forth on module variables, a follower turned round at its goal, bounds with a helper, and
/// more than one component.
const FORMS: [&str; 4] = [
    "const double FROM = 6.0;
     const double TO = 2.0;
     double along = 0.0;
     double way = 1.0;
     void tick(Mover& m, const Tag& t) {
         along += way * dt() / 4.0;
         if (along >= 1.0) { along = 2.0 - along; way = -1.0; }
         if (along <= 0.0) { along = -along; way = 1.0; }
         m.offset.z = FROM + (TO - FROM) * along;
     }",
    "void tick(Mover& m) {
         if (m.active) { m.offset.x = -m.offset.x; m.count += 1; }
         m.active = !m.active;
     }",
    "double apart(double a, double b) { return a > b ? a - b : b - a; }
     void tick(Mover& m) {
         m.offset.y += sin(m.speed) * dt();
         if (apart(m.offset.y, 0.0) > 1.5) { m.offset.y = 0.0; m.speed = m.speed * 0.75 + 0.1; }
     }",
    "void tick(const Tag& t, Mover& m) {
         m.speed += 1.0 / (1.0 + double(t.level));
         if (m.count > 3) { m.count = m.count / int(t.level); }
     }",
];

/// The digest of every entity's values, in entity order.
fn digest(world: &World, types: &TypeRegistry) -> u64 {
    let mut entities: Vec<Entity> = world.iter_entities().collect();
    entities.sort_unstable();
    let mut digest = WordDigest::new(0);
    for e in entities {
        digest.word(u64::from(e.index()));
        types.for_each_component(world, e, |_, value: &dyn Reflect| value.visit(&mut digest));
    }
    digest.finish()
}

#[test]
fn sample_hashes_are_unchanged_by_linked_fields() {
    let types = types();
    let mut systems: Vec<ScriptSystem> = FORMS.iter().map(|text| load(text)).collect();
    let mut world = World::new();
    let mut entities = Vec::new();
    for i in 0..40_u32 {
        let m = mover(f64::from(i) * 0.37, f64::from(i) - 11.5, 3);
        entities.push(if i % 3 == 0 {
            // Level 0 divides by zero once the count passes 3: those calls fail and write nothing.
            world.spawn((m, Tag { level: i % 4 })).unwrap()
        } else {
            world.spawn((m,)).unwrap()
        });
    }
    let mut failures = 0;
    for tick in 0..60_usize {
        for system in &mut systems {
            failures += run(system, &mut world).len();
        }
        if tick % 10 == 9 {
            assert!(world.despawn(entities[tick / 10]));
            entities.push(world.spawn((mover(1.0, 2.0, 0), Tag { level: 2 })).unwrap());
        }
        world.advance_tick();
    }
    // Written down with the access by path, before the fields were linked.
    assert_eq!(
        (failures, digest(&world, &types)),
        (186, 8_309_105_519_104_685_311)
    );
}
