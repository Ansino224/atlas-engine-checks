//! Tests of the flatten cache.

use atlas_format::StableId;
use atlas_reflect::Value;

use crate::{
    flatten, Entity, FlattenCache, FlattenLimits, Instance, Override, OverrideOp, Prefab,
    PrefabLibrary,
};

fn id(text: &str) -> StableId {
    StableId::parse(text).unwrap()
}

fn entity(name: &str, x: f64) -> Entity {
    Entity {
        id: id(name),
        fields: vec![("x".to_owned(), Value::Float(x))],
    }
}

fn library(leaf_x: f64) -> PrefabLibrary {
    let mut library = PrefabLibrary::new();
    let door = Prefab {
        entities: vec![entity("ent_frame", 1.0), entity("ent_leaf1", leaf_x)],
        ..Prefab::default()
    };
    library.insert("door", door);
    library
}

fn scene(override_x: f64) -> Prefab {
    Prefab {
        entities: vec![entity("ent_floor", 0.0)],
        instances: vec![Instance {
            id: id("ins_door1"),
            prefab: "door".to_owned(),
            overrides: vec![Override {
                target: vec![id("ent_leaf1")],
                path: vec!["x".to_owned()],
                op: OverrideOp::Set(Value::Float(override_x)),
            }],
        }],
        ..Prefab::default()
    }
}

#[test]
fn flatten_cache_reuses_unchanged_scene() {
    let (root, library, limits) = (scene(5.0), library(2.0), FlattenLimits::default());
    let mut cache = FlattenCache::new();
    let first = cache.flatten(&root, &library, &limits).unwrap().clone();
    let second = cache.flatten(&root, &library, &limits).unwrap().clone();
    assert_eq!(first, second);
    assert_eq!(first, flatten(&root, &library, &limits).unwrap());
    assert_eq!((cache.hits(), cache.misses()), (1, 1));
}

#[test]
fn flatten_cache_invalidates_on_override_change() {
    let (library, limits) = (library(2.0), FlattenLimits::default());
    let mut cache = FlattenCache::new();
    let before = cache
        .flatten(&scene(5.0), &library, &limits)
        .unwrap()
        .clone();
    let after = cache
        .flatten(&scene(6.0), &library, &limits)
        .unwrap()
        .clone();
    assert_ne!(before, after);
    assert_eq!(after, flatten(&scene(6.0), &library, &limits).unwrap());
    assert_eq!((cache.hits(), cache.misses()), (0, 2));
}

#[test]
fn flatten_cache_invalidates_on_prefab_change() {
    let (root, limits) = (scene(5.0), FlattenLimits::default());
    let mut cache = FlattenCache::new();
    let before = cache
        .flatten(&root, &library(2.0), &limits)
        .unwrap()
        .clone();
    let mut changed = library(2.0);
    let mut door = changed.get("door").unwrap().clone();
    door.entities.push(entity("ent_knob1", 9.0));
    changed.insert("door", door);
    let after = cache.flatten(&root, &changed, &limits).unwrap().clone();
    assert_eq!(after.entities.len(), before.entities.len() + 1);
    assert_eq!((cache.hits(), cache.misses()), (0, 2));
}

#[test]
fn flatten_cache_invalidates_on_limit_change() {
    let (root, library) = (scene(5.0), library(2.0));
    let mut cache = FlattenCache::new();
    let tight = FlattenLimits {
        max_entities: 2,
        ..FlattenLimits::default()
    };
    assert!(cache.flatten(&root, &library, &tight).is_err());
    assert!(cache
        .flatten(&root, &library, &FlattenLimits::default())
        .is_ok());
    assert_eq!((cache.hits(), cache.misses()), (0, 2));
}
