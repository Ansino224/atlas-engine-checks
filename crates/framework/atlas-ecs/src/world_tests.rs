//! Tests of `world`.

use super::{World, CHUNK_CAPACITY};

#[derive(Debug, PartialEq, Clone, Copy)]
struct Pos(f64, f64);
#[derive(Debug, PartialEq, Clone, Copy)]
struct Vel(f64, f64);
#[derive(Debug, PartialEq, Clone, Copy)]
struct Tag(u8);

#[test]
fn spawn_and_read_back_components() {
    let mut w = World::new();
    let e = w.spawn((Pos(1.0, 2.0), Vel(3.0, 4.0))).unwrap();
    assert_eq!(w.get::<Pos>(e), Some(&Pos(1.0, 2.0)));
    assert_eq!(w.get::<Vel>(e), Some(&Vel(3.0, 4.0)));
    assert_eq!(w.get::<Tag>(e), None);
    assert_eq!(w.len(), 1);
}

#[test]
fn get_mut_changes_the_stored_value() {
    let mut w = World::new();
    let e = w.spawn((Pos(0.0, 0.0),)).unwrap();
    w.get_mut::<Pos>(e).unwrap().0 = 9.0;
    assert_eq!(w.get::<Pos>(e), Some(&Pos(9.0, 0.0)));
}

#[test]
fn bundle_order_does_not_create_new_archetypes() {
    let mut w = World::new();
    w.spawn((Pos(0.0, 0.0), Vel(0.0, 0.0))).unwrap();
    w.spawn((Vel(1.0, 1.0), Pos(1.0, 1.0))).unwrap();
    assert_eq!(w.archetype_count(), 1);
}

#[test]
fn duplicate_component_type_in_bundle_is_an_error() {
    let mut w = World::new();
    let error = w.spawn((Pos(0.0, 0.0), Pos(1.0, 1.0))).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-ECS-0001");
    assert!(error.to_string().contains("Pos"), "{error}");
    assert_eq!(w.len(), 0);
}

#[test]
fn despawn_keeps_the_other_entities_intact() {
    let mut w = World::new();
    let a = w.spawn((Pos(1.0, 0.0),)).unwrap();
    let b = w.spawn((Pos(2.0, 0.0),)).unwrap();
    let c = w.spawn((Pos(3.0, 0.0),)).unwrap();
    assert!(w.despawn(a));
    assert!(!w.despawn(a));
    assert_eq!(w.get::<Pos>(a), None);
    assert_eq!(w.get::<Pos>(b), Some(&Pos(2.0, 0.0)));
    assert_eq!(w.get::<Pos>(c), Some(&Pos(3.0, 0.0)));
    assert_eq!(w.len(), 2);
}

#[test]
fn insert_moves_entity_to_a_new_archetype_without_touching_others() {
    let mut w = World::new();
    let a = w.spawn((Pos(1.0, 0.0),)).unwrap();
    let b = w.spawn((Pos(2.0, 0.0),)).unwrap();
    assert!(w.insert(a, Vel(5.0, 5.0)));
    assert_eq!(w.get::<Pos>(a), Some(&Pos(1.0, 0.0)));
    assert_eq!(w.get::<Vel>(a), Some(&Vel(5.0, 5.0)));
    assert_eq!(w.get::<Pos>(b), Some(&Pos(2.0, 0.0)));
    assert_eq!(w.get::<Vel>(b), None);
}

#[test]
fn insert_of_an_existing_component_replaces_it() {
    let mut w = World::new();
    let e = w.spawn((Pos(1.0, 0.0),)).unwrap();
    assert!(w.insert(e, Pos(7.0, 7.0)));
    assert_eq!(w.get::<Pos>(e), Some(&Pos(7.0, 7.0)));
    assert_eq!(w.archetype_count(), 1);
}

#[test]
fn remove_drops_only_that_component() {
    let mut w = World::new();
    let e = w.spawn((Pos(1.0, 0.0), Vel(2.0, 0.0), Tag(1))).unwrap();
    assert!(w.remove::<Vel>(e));
    assert!(!w.remove::<Vel>(e));
    assert_eq!(w.get::<Vel>(e), None);
    assert_eq!(w.get::<Pos>(e), Some(&Pos(1.0, 0.0)));
    assert_eq!(w.get::<Tag>(e), Some(&Tag(1)));
}

#[test]
fn operations_on_dead_entities_do_nothing() {
    let mut w = World::new();
    let e = w.spawn((Pos(0.0, 0.0),)).unwrap();
    w.despawn(e);
    assert!(!w.insert(e, Vel(0.0, 0.0)));
    assert!(!w.remove::<Pos>(e));
    assert!(!w.contains::<Pos>(e));
}

#[test]
fn many_entities_span_several_chunks_and_survive_despawns() {
    let mut w = World::new();
    let n = CHUNK_CAPACITY * 2 + 5;
    let ids: Vec<_> = (0..n)
        .map(|i| w.spawn((Pos(i as f64, 0.0),)).unwrap())
        .collect();
    for (i, e) in ids.iter().enumerate().filter(|(i, _)| i % 3 == 0) {
        assert!(w.despawn(*e), "despawn {i}");
    }
    for (i, e) in ids.iter().enumerate() {
        let expected = (i % 3 != 0).then_some(Pos(i as f64, 0.0));
        assert_eq!(w.get::<Pos>(*e).copied(), expected, "entity {i}");
    }
}

#[test]
fn iter_entities_lists_every_living_entity_once() {
    let mut w = World::new();
    let a = w.spawn((Pos(0.0, 0.0),)).unwrap();
    let b = w.spawn((Pos(1.0, 0.0), Vel(0.0, 0.0))).unwrap();
    let c = w.spawn((Tag(1),)).unwrap();
    w.despawn(b);
    let mut listed: Vec<_> = w.iter_entities().collect();
    listed.sort();
    assert_eq!(listed, vec![a, c]);
    assert_eq!(w.iter_entities().count(), w.len());
}

#[test]
fn spawn_batch_creates_all_entities() {
    let mut w = World::new();
    let ids = w
        .spawn_batch((0..10_000).map(|i| (Pos(f64::from(i), 0.0), Vel(1.0, 1.0))))
        .unwrap();
    assert_eq!(ids.len(), 10_000);
    assert_eq!(w.len(), 10_000);
    assert_eq!(w.get::<Pos>(ids[9_999]), Some(&Pos(9_999.0, 0.0)));
}

#[test]
fn restoring_the_allocator_recreates_the_same_ids_and_the_same_next_spawn() {
    let mut original = World::new();
    let ids: Vec<_> = (0..5).map(|i| original.spawn((Tag(i),)).unwrap()).collect();
    original.despawn(ids[1]);
    original.despawn(ids[3]);
    let mut copy = World::new();
    let placed = copy.restore_allocator(original.allocator_state()).unwrap();
    assert_eq!(placed, [ids[0], ids[2], ids[4]]);
    assert!(copy.is_alive(ids[0]) && !copy.is_alive(ids[1]));
    assert_eq!(copy.len(), 3);
    assert_eq!(
        copy.get::<Tag>(ids[0]),
        None,
        "restored entities start without components"
    );
    // Components can be added to them like to any other entity.
    assert!(copy.insert(ids[0], Tag(5)));
    assert_eq!(copy.get::<Tag>(ids[0]), Some(&Tag(5)));
    // The next entity created is the same as in the original, and so is the one after.
    for _ in 0..3 {
        assert_eq!(
            copy.spawn((Tag(9),)).unwrap(),
            original.spawn((Tag(9),)).unwrap()
        );
    }
}

#[test]
fn restoring_into_a_used_world_is_refused_and_inconsistent_state_too() {
    let mut used = World::new();
    used.spawn((Tag(1),)).unwrap();
    let state = used.allocator_state();
    let err = used
        .restore_allocator(state.clone())
        .unwrap_err()
        .to_string();
    assert!(err.contains("ATL-ECS-0003"), "{err}");
    let mut fresh = World::new();
    let mut broken = state;
    broken.free = vec![99];
    let err = fresh.restore_allocator(broken).unwrap_err().to_string();
    assert!(err.contains("ATL-ECS-0004"), "{err}");
    assert!(fresh.is_empty());
}

#[test]
fn set_tick_changes_the_clock() {
    let mut w = World::new();
    w.set_tick(41);
    w.advance_tick();
    assert_eq!(w.tick(), 42);
}

#[test]
fn world_generation_bumps_on_restore() {
    let mut original = World::new();
    assert_eq!(original.generation(), 0, "a new world is generation 0");
    original.spawn((Tag(1),)).unwrap();
    original.advance_tick();
    original.set_tick(7);
    assert_eq!(original.generation(), 0, "ticks and spawns keep it");
    let mut copy = World::new();
    copy.restore_allocator(original.allocator_state()).unwrap();
    assert_eq!(copy.generation(), 1, "a restore bumps it");
    // A swap gives the incoming world a generation above both, even a fresh one.
    let old = original.replace(World::new());
    assert_eq!((old.generation(), original.generation()), (0, 1));
    let old = original.replace(copy);
    assert_eq!((old.generation(), original.generation()), (1, 2));
    let mut later = World::new();
    for _ in 0..3 {
        let _ = later.replace(World::new());
    }
    assert_eq!(later.generation(), 3);
    let _ = original.replace(later);
    assert_eq!(original.generation(), 4, "above the incoming one too");
}

#[test]
fn a_world_keeps_its_timeline_until_its_tick_goes_back() {
    let mut w = World::new();
    let start = w.timeline();
    assert_ne!(start, World::new().timeline(), "every world has its own");
    w.spawn((Tag(1),)).unwrap();
    w.advance_tick();
    w.set_tick(7);
    w.set_tick(7);
    assert_eq!(w.timeline(), start, "forward or nowhere keeps it");
    w.set_tick(6);
    let rewound = w.timeline();
    assert_ne!(rewound, start, "a step back is another one");
    w.set_tick(7);
    assert_eq!(
        w.timeline(),
        rewound,
        "and forward again does not give the old one back"
    );
    // It moves with its world, whatever way the world is put over another one.
    let mut other = World::new();
    let others = other.timeline();
    std::mem::swap(&mut w, &mut other);
    assert_eq!(
        (w.timeline(), other.timeline()),
        (others.clone(), rewound.clone())
    );
    let old = w.replace(other);
    assert_eq!((w.timeline(), old.timeline()), (rewound, others));
}

#[test]
fn changed_tick_id_follows_get_mut_queries_and_moves() {
    use std::any::TypeId;
    let pos = TypeId::of::<Pos>();
    let vel = TypeId::of::<Vel>();
    let mut w = World::new();
    w.set_tick(2);
    let e = w.spawn((Pos(0.0, 0.0), Vel(0.0, 0.0))).unwrap();
    let other = w.spawn((Pos(0.0, 0.0), Vel(0.0, 0.0))).unwrap();
    assert_eq!(
        w.changed_tick_id(e, pos),
        Some(2),
        "a spawn stamps its chunk"
    );
    w.set_tick(3);
    w.get_mut::<Pos>(e).unwrap().0 = 1.0;
    assert_eq!(
        w.changed_tick_id(e, pos),
        Some(3),
        "get_mut stamps its column"
    );
    assert_eq!(w.changed_tick_id(e, vel), Some(2), "and only its column");
    let _ = w.get::<Vel>(e);
    assert_eq!(w.changed_tick_id(e, vel), Some(2), "a read stamps nothing");
    w.set_tick(5);
    w.for_each::<(&mut Vel,)>(|_, _| {}).unwrap();
    assert_eq!(w.changed_tick_id(e, vel), Some(5), "a mutable query stamps");
    w.set_tick(6);
    w.for_each::<(&Vel,)>(|_, _| {}).unwrap();
    assert_eq!(
        w.changed_tick_id(e, vel),
        Some(5),
        "a read-only query does not"
    );
    w.set_tick(7);
    w.get_mut::<Pos>(other).unwrap().0 = 2.0;
    assert_eq!(
        w.changed_tick_id(e, pos),
        Some(7),
        "chunk granularity: another row moves it"
    );
    w.set_tick(8);
    assert!(w.insert(e, Tag(1)));
    assert_eq!(
        w.changed_tick_id(e, pos),
        Some(8),
        "a move stamps the new chunk"
    );
    assert_eq!(w.changed_tick_id(e, vel), Some(8));
    assert_eq!(w.changed_tick_id(e, TypeId::of::<Tag>()), Some(8));
    w.set_tick(9);
    assert!(w.remove::<Vel>(e));
    assert_eq!(w.changed_tick_id(e, pos), Some(9));
    assert_eq!(w.changed_tick_id(e, vel), None, "no such component");
    assert!(w.despawn(e));
    assert_eq!(w.changed_tick_id(e, pos), None, "a dead entity");
    assert_eq!(
        w.changed_tick_id(other, pos),
        Some(8),
        "the move out of the chunk stamped it too"
    );
}

#[test]
fn next_entities_are_those_the_next_spawns_make() {
    let mut w = World::new();
    let first: Vec<_> = (0..5).map(|i| w.spawn((Tag(i),)).unwrap()).collect();
    assert!(w.despawn(first[1]));
    assert!(w.despawn(first[3]));
    let told = w.next_entities(4);
    assert_eq!(w.len(), 3, "telling makes nothing");
    assert_eq!(w.next_entities(4), told, "and changes nothing");
    let made: Vec<_> = (0..4)
        .map(|i| w.spawn((Pos(f64::from(i), 0.0),)).unwrap())
        .collect();
    assert_eq!(
        made, told,
        "the freed slots last freed first, then new ones"
    );
    assert_eq!(made[0].index(), first[3].index());
    assert_eq!(made[0].generation(), first[3].generation() + 1);
    assert_eq!(made[2].index(), 5);
    assert!(w.next_entities(0).is_empty());
}
