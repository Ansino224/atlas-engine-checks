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
