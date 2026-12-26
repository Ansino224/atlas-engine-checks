//! Tests of `ecs`.

use atlas_core::AtlasError;
use atlas_ecs::World;

use crate::{reflect, TypeRegistry, Value};

#[derive(Debug, Default, PartialEq, Clone)]
struct Tower {
    height: f64,
    floors: u8,
}
reflect!(Tower {
    height: f64,
    floors: u8
});

#[derive(Debug, Default, PartialEq, Clone)]
struct Wall {
    largo: f64,
}
reflect!(Wall { largo: f64 });

#[derive(Debug, Default)]
struct Oculto {
    x: u8,
}
reflect!(Oculto { x: u8 });

fn setup() -> (World, TypeRegistry, atlas_ecs::Entity) {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Tower>().unwrap();
    registry.register_component::<Wall>().unwrap();
    registry.register::<Oculto>().unwrap();
    let mut world = World::new();
    let e = world
        .spawn((Tower {
            height: 2.0,
            floors: 3,
        },))
        .unwrap();
    (world, registry, e)
}

#[test]
fn component_value_reads_a_registered_component() {
    let (world, registry, e) = setup();
    let v = registry.component_value(&world, e, "Tower").unwrap();
    assert_eq!(v.field("height"), Some(&Value::Float(2.0)));
    assert_eq!(v.field("floors"), Some(&Value::UInt(3)));
}

#[test]
fn set_component_path_edits_the_world() {
    let (mut world, registry, e) = setup();
    registry
        .set_component_path(&mut world, e, "Tower", "height", &Value::Float(9.0))
        .unwrap();
    assert_eq!(
        world.get::<Tower>(e),
        Some(&Tower {
            height: 9.0,
            floors: 3
        })
    );
}

#[test]
fn apply_component_replaces_named_fields() {
    let (mut world, registry, e) = setup();
    let v = Value::Struct(vec![("floors".into(), Value::UInt(8))]);
    registry
        .apply_component(&mut world, e, "Tower", &v)
        .unwrap();
    assert_eq!(
        world.get::<Tower>(e),
        Some(&Tower {
            height: 2.0,
            floors: 8
        })
    );
}

#[test]
fn unknown_names_and_missing_components_are_not_found() {
    let (mut world, registry, e) = setup();
    assert!(matches!(
        registry.component_value(&world, e, "Nada"),
        Err(AtlasError::NotFound(_))
    ));
    assert!(matches!(
        registry.component_value(&world, e, "Wall"),
        Err(AtlasError::NotFound(_))
    ));
    assert!(matches!(
        registry.component_value(&world, e, "Oculto"),
        Err(AtlasError::NotFound(_))
    ));
    let missing = registry.set_component_path(&mut world, e, "Wall", "largo", &Value::Float(1.0));
    assert!(matches!(missing, Err(AtlasError::NotFound(_))));
}

#[test]
fn add_and_remove_components_by_name() {
    let (mut world, registry, e) = setup();
    registry
        .add_component_default(&mut world, e, "Wall")
        .unwrap();
    assert_eq!(world.get::<Wall>(e), Some(&Wall::default()));
    registry.remove_component(&mut world, e, "Wall").unwrap();
    assert!(!world.contains::<Wall>(e));
    assert!(registry
        .add_component_default(&mut world, e, "Oculto")
        .is_err());
    world.despawn(e);
    assert!(matches!(
        registry.add_component_default(&mut world, e, "Wall"),
        Err(AtlasError::NotFound(_))
    ));
}

#[test]
fn chunk_columns_give_the_same_components_as_the_entity_by_entity_walk() {
    let (mut world, registry, e) = setup();
    registry
        .add_component_default(&mut world, e, "Wall")
        .unwrap();
    let more = world
        .spawn_batch((0..500_u32).map(|i| {
            (Tower {
                height: f64::from(i),
                floors: 3,
            },)
        }))
        .unwrap();
    let mut seen = 0;
    registry.for_each_chunk(&world, |entities, columns| {
        assert!(
            columns.windows(2).all(|w| w[0].name < w[1].name),
            "name order"
        );
        for (row, entity) in entities.iter().enumerate() {
            let mut by_chunk = Vec::new();
            for column in columns {
                by_chunk.push((column.name, column.get(row).unwrap().to_value()));
            }
            let mut by_entity = Vec::new();
            registry.for_each_component(&world, *entity, |name, component| {
                by_entity.push((name, component.to_value()));
            });
            assert_eq!(by_chunk, by_entity, "entity {entity:?}");
            seen += 1;
        }
    });
    assert_eq!(seen, 1 + more.len());
}

#[test]
fn unregistered_components_do_not_appear_in_chunk_columns() {
    let (mut world, registry, e) = setup();
    world.insert(e, Hidden(7));
    registry.for_each_chunk(&world, |_, columns| {
        assert!(columns.iter().all(|c| c.name != "Hidden"));
        assert!(!columns.is_empty());
    });
    assert_eq!(world.get::<Hidden>(e), Some(&Hidden(7)));
}

#[derive(Debug, PartialEq)]
struct Hidden(u8);

#[test]
fn for_each_component_visits_the_same_components_in_the_same_order() {
    let (mut world, registry, e) = setup();
    registry
        .add_component_default(&mut world, e, "Wall")
        .unwrap();
    let mut seen = Vec::new();
    registry.for_each_component(&world, e, |name, component| {
        seen.push((name, component.to_value()));
    });
    let expected: Vec<_> = registry
        .components_of(&world, e)
        .into_iter()
        .map(|name| (name, registry.component_value(&world, e, name).unwrap()))
        .collect();
    assert_eq!(seen, expected);
    assert_eq!(seen.len(), 2);
    assert_eq!(registry.component_count(&world, e), 2);
    let mut none = 0;
    world.despawn(e);
    registry.for_each_component(&world, e, |_, _| none += 1);
    assert_eq!(none, 0, "a dead entity has no components");
    assert_eq!(registry.component_count(&world, e), 0);
}

#[test]
fn components_of_lists_the_registered_components_present() {
    let (mut world, registry, e) = setup();
    assert_eq!(registry.components_of(&world, e), ["Tower"]);
    registry
        .add_component_default(&mut world, e, "Wall")
        .unwrap();
    assert_eq!(registry.components_of(&world, e), ["Tower", "Wall"]);
}

#[test]
fn edits_through_the_registry_mark_the_chunk_as_changed() {
    let (mut world, registry, e) = setup();
    for _ in 0..4 {
        world.advance_tick();
    }
    registry
        .set_component_path(&mut world, e, "Tower", "floors", &Value::UInt(5))
        .unwrap();
    let mut seen = 0;
    world
        .for_each_chunk_changed::<(&Tower,), Tower>(4, |_, _| seen += 1)
        .unwrap();
    assert_eq!(seen, 1);
}

#[test]
fn components_are_enabled_by_name_and_chunk_columns_report_the_marks() {
    let (mut world, registry, e) = setup();
    assert!(registry.is_component_enabled(&world, e, "Tower").unwrap());
    let mut before = Vec::new();
    registry.for_each_chunk(&world, |_, columns| {
        before.extend(columns.iter().map(|c| c.is_enabled(0)));
    });
    assert_eq!(before, [true]);
    registry
        .set_component_enabled(&mut world, e, "Tower", false)
        .unwrap();
    assert!(!registry.is_component_enabled(&world, e, "Tower").unwrap());
    assert_eq!(world.is_enabled::<Tower>(e), Some(false));
    let mut seen = Vec::new();
    registry.for_each_chunk(&world, |entities, columns| {
        for column in columns {
            for row in 0..entities.len() {
                seen.push((column.name, column.is_enabled(row)));
            }
        }
    });
    assert_eq!(seen, [("Tower", false)]);
    // The entity has no `Wall`; `Oculto` is not a component; `Nope` is not registered.
    for name in ["Wall", "Oculto", "Nope"] {
        assert!(registry
            .set_component_enabled(&mut world, e, name, false)
            .is_err());
        assert!(registry.is_component_enabled(&world, e, name).is_err());
    }
    registry
        .set_component_enabled(&mut world, e, "Tower", true)
        .unwrap();
    assert_eq!(world.disabled_count(), 0);
}

/// A field of every number type, `bool`, and values without bits, one struct inside another.
#[derive(Debug, Default, PartialEq, Clone)]
struct Inner {
    a: u8,
    b: i8,
    c: u16,
    d: i16,
    e: u32,
    f: i32,
}
reflect!(Inner {
    a: u8,
    b: i8,
    c: u16,
    d: i16,
    e: u32,
    f: i32
});

#[derive(Debug, Default, PartialEq, Clone)]
struct Outer {
    first: u64,
    inner: Inner,
    long: i64,
    single: f32,
    real: f64,
    text: String,
    list: Vec<u32>,
    maybe: Option<u32>,
    last: bool,
}
reflect!(Outer {
    first: u64,
    inner: Inner,
    long: i64,
    single: f32,
    real: f64,
    text: String,
    list: Vec<u32>,
    maybe: Option<u32>,
    last: bool
});

#[test]
fn bits_read_and_write_every_number_by_its_path() {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Outer>().unwrap();
    let handle = registry.get("Outer").unwrap();
    let mut world = World::new();
    let e = world.spawn((Outer::default(),)).unwrap();
    // The bits of the field's own type, zero-extended.
    let cases: [(&[&str], u64, Value); 11] = [
        (&["first"], u64::MAX, Value::UInt(u64::MAX)),
        (&["inner", "a"], 0xfe, Value::UInt(254)),
        (&["inner", "b"], 0xfe, Value::Int(-2)),
        (&["inner", "c"], 0xfffe, Value::UInt(65534)),
        (&["inner", "d"], 0xfffe, Value::Int(-2)),
        (&["inner", "e"], 0xffff_fffe, Value::UInt(4_294_967_294)),
        (&["inner", "f"], 0xffff_fffe, Value::Int(-2)),
        (&["long"], u64::MAX - 1, Value::Int(-2)),
        (&["single"], 0xbf00_0000, Value::Float(-0.5)),
        (&["real"], (-0.5_f64).to_bits(), Value::Float(-0.5)),
        (&["last"], 1, Value::Bool(true)),
    ];
    let mut paths = Vec::new();
    for (steps, bits, value) in &cases {
        let (path, _) = handle.bits_path(steps).unwrap();
        assert_eq!(
            handle.component_bits(&world, e, &path),
            Some(0),
            "{steps:?}"
        );
        assert!(handle.set_component_bits(&mut world, e, &path, *bits));
        let component = handle.component(&world, e).unwrap();
        let read = crate::get_path(component, &steps.join(".")).unwrap();
        assert_eq!(&read, value, "{steps:?}");
        paths.push(path);
    }
    // Read at the end: no write reached another field.
    for ((steps, bits, _), path) in cases.iter().zip(&paths) {
        assert_eq!(
            handle.component_bits(&world, e, path),
            Some(*bits),
            "{steps:?}"
        );
    }
    assert_eq!(world.get::<Outer>(e).unwrap().text, "");
}

#[test]
fn a_path_to_no_number_has_no_bits_and_changes_nothing() {
    use std::any::TypeId;
    let mut registry = TypeRegistry::new();
    registry.register_component::<Outer>().unwrap();
    registry.register_component::<Wall>().unwrap();
    registry.register::<Tower>().unwrap();
    let handle = registry.get("Outer").unwrap();
    let steps: [&[&str]; 7] = [
        &[],
        &["none"],
        &["inner"],
        &["inner", "none"],
        &["text"],
        &["list"],
        &["maybe"],
    ];
    for steps in steps {
        assert!(handle.bits_path(steps).is_none(), "{steps:?}");
    }
    let (path, of) = handle.bits_path(&["single"]).unwrap();
    assert_eq!((path.as_slice(), of), ([3].as_slice(), TypeId::of::<f32>()));

    let mut world = World::new();
    let e = world.spawn((Outer::default(),)).unwrap();
    for path in [&[][..], &[1], &[1, 6], &[3, 0], &[5], &[9], &[usize::MAX]] {
        assert_eq!(handle.component_bits(&world, e, path), None, "{path:?}");
        assert!(
            !handle.set_component_bits(&mut world, e, path, 1),
            "{path:?}"
        );
    }
    assert_eq!(world.get::<Outer>(e), Some(&Outer::default()));
    // An entity without the component, and a type that is not one.
    for name in ["Wall", "Tower"] {
        let other = registry.get(name).unwrap();
        assert_eq!(other.component_bits(&world, e, &[0]), None);
        assert!(!other.set_component_bits(&mut world, e, &[0], 1));
    }
}

#[test]
fn a_write_of_bits_marks_the_component_changed_and_a_read_does_not() {
    use std::any::TypeId;
    let (mut world, registry, e) = setup();
    let handle = registry.get("Tower").unwrap();
    let (path, _) = handle.bits_path(&["height"]).unwrap();
    let changed = |world: &World| world.changed_tick_id(e, TypeId::of::<Tower>()).unwrap();
    let before = changed(&world);
    world.advance_tick();
    assert_eq!(
        handle.component_bits(&world, e, &path),
        Some(2.0_f64.to_bits())
    );
    assert_eq!(changed(&world), before);
    assert!(handle.set_component_bits(&mut world, e, &path, 3.0_f64.to_bits()));
    assert_eq!(changed(&world), world.tick());
}

/// A component with every number type, and one that rounds what it is given.
#[derive(Clone, Debug, Default, PartialEq)]
struct Kinds {
    a: u8,
    b: u16,
    c: u32,
    d: u64,
    e: i8,
    f: i16,
    g: i32,
    h: i64,
    i: f32,
    j: f64,
    k: bool,
}
reflect!(Kinds {
    a: u8,
    b: u16,
    c: u32,
    d: u64,
    e: i8,
    f: i16,
    g: i32,
    h: i64,
    i: f32,
    j: f64,
    k: bool
});

/// Bits that fit, that do not, and those of the numbers equality is wrong about.
const BITS: [u64; 10] = [
    0,
    1,
    256,
    u64::MAX,
    0x8000_0000,
    0x8000_0000_0000_0000,
    0x7fc0_0001,
    0x7ff8_0000_0000_0001,
    0x3ff0_0000_0000_0000,
    0x1_0000_0000,
];

#[test]
fn a_row_of_a_column_and_the_entity_store_the_same_bits_and_say_the_same() {
    use std::any::TypeId;
    let mut registry = TypeRegistry::new();
    registry.register_component::<Kinds>().unwrap();
    let handle = registry.get("Kinds").unwrap();
    let mut world = World::new();
    let e = world.spawn((Kinds::default(),)).unwrap();
    let mut column = vec![Kinds::default(), Kinds::default()];
    let changed = |world: &World| world.changed_tick_id(e, TypeId::of::<Kinds>()).unwrap();
    for field in 0..11 {
        for bits in BITS {
            // Twice: the second write of the same bits changes nothing.
            for again in [false, true] {
                world.advance_tick();
                let before = handle.component_bits(&world, e, &[field]);
                let said = handle.write_component_bits(&mut world, e, &[field], bits);
                let after = handle.component_bits(&world, e, &[field]);
                assert_eq!(said, Some(before != after), "{field} {bits:#x}");
                assert_eq!(changed(&world) == world.tick(), before != after);
                assert!(!(again && before != after), "{field} {bits:#x}");
                let rows = handle.rows_mut(&mut column).unwrap();
                assert_eq!(rows.write_bits(1, &[field], bits), said);
                assert_eq!(rows.bits(1, &[field]), after);
                assert_eq!(rows.bits(0, &[field]), Some(0), "another row");
            }
        }
    }
    // Compared by bits: the two hold a number that is none.
    let words = |k: &Kinds| (k.i.to_bits(), k.j.to_bits(), k.a, k.b, k.c, k.d, k.g, k.h);
    assert_eq!(words(world.get::<Kinds>(e).unwrap()), words(&column[1]));

    let rows = handle.rows_mut(&mut column).unwrap();
    assert_eq!(rows.write_bits(2, &[0], 1), None, "no such row");
    assert_eq!(rows.write_bits(0, &[11], 1), None, "no such field");
    assert_eq!(handle.write_component_bits(&mut world, e, &[11], 1), None);
    assert!(rows.row(2).is_none() && rows.row_mut(2).is_none());
    let by_name = rows.row_mut(0).unwrap().field_mut("b").unwrap();
    by_name.apply(&Value::UInt(7)).unwrap();
    assert_eq!(handle.rows(&column).unwrap().bits(0, &[1]), Some(7));
    assert_eq!(rows_name(handle.rows(&column).unwrap().row(0)), Some(7));
}

/// The field `b` of a row, by name.
fn rows_name(row: Option<&dyn crate::Reflect>) -> Option<u64> {
    row.and_then(|r| r.field("b")).and_then(|b| b.bits(&[]))
}

#[test]
fn a_column_of_another_type_is_refused() {
    let (_, registry, _) = setup();
    let mut walls = vec![Wall::default()];
    let refused = |error: AtlasError, name: &str| {
        assert!(matches!(error, AtlasError::InvalidArgument(_)), "{error:?}");
        assert!(error.to_string().contains(name), "{error}");
    };
    // `Oculto` is registered, and not as a component.
    for name in ["Tower", "Oculto"] {
        let other = registry.get(name).unwrap();
        refused(other.rows(&walls).err().unwrap(), name);
        refused(other.rows_mut(&mut walls).err().unwrap(), name);
    }
    let wall = registry.get("Wall").unwrap();
    // The value itself is not a column of it.
    refused(wall.rows(&walls[0]).err().unwrap(), "Wall");
    assert!(wall.rows(&walls).is_ok() && wall.rows_mut(&mut walls).is_ok());
}

#[test]
fn a_component_is_marked_only_when_the_edit_says_it_changed() {
    use std::any::TypeId;
    let (mut world, registry, e) = setup();
    let handle = registry.get("Tower").unwrap();
    world.advance_tick();
    for says in [false, true] {
        let mut seen = 0;
        let edit = handle.modify_component(&mut world, e, &mut |tower| {
            seen += 1;
            assert!(tower.field("height").is_some());
            says
        });
        assert_eq!((edit, seen), (Some(says), 1));
        let changed = world.changed_tick_id(e, TypeId::of::<Tower>()).unwrap();
        assert_eq!(changed == world.tick(), says);
    }
    let missing = registry.get("Wall").unwrap();
    assert_eq!(missing.modify_component(&mut world, e, &mut |_| true), None);
    let hidden = registry.get("Oculto").unwrap();
    assert_eq!(hidden.modify_component(&mut world, e, &mut |_| true), None);
}
