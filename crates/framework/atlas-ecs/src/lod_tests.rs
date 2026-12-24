//! Tests of `lod`.

use super::{LevelWriter, SimLod};
use crate::{Commands, Entity, World, CHUNK_CAPACITY};

#[derive(Debug, PartialEq, Clone, Copy)]
struct Pos(f64);
#[derive(Debug, PartialEq, Clone, Copy)]
struct Vel(f64);

#[test]
fn new_entities_start_active() {
    let mut w = World::new();
    let e = w.spawn((Pos(0.0),)).unwrap();
    assert_eq!(w.lod_of(e), Some(SimLod::Active));
}

#[test]
fn set_lod_moves_the_entity_and_keeps_its_data() {
    let mut w = World::new();
    let a = w.spawn((Pos(1.0), Vel(2.0))).unwrap();
    let b = w.spawn((Pos(3.0), Vel(4.0))).unwrap();
    assert!(w.set_lod(&LevelWriter::claim(), a, SimLod::Dormant));
    assert_eq!(w.lod_of(a), Some(SimLod::Dormant));
    assert_eq!(w.lod_of(b), Some(SimLod::Active));
    assert_eq!(w.get::<Pos>(a), Some(&Pos(1.0)));
    assert_eq!(w.get::<Vel>(a), Some(&Vel(2.0)));
    assert_eq!(w.get::<Pos>(b), Some(&Pos(3.0)));
    assert_eq!(w.len(), 2);
}

#[test]
fn different_levels_live_in_different_chunks() {
    let mut w = World::new();
    let a = w.spawn((Pos(1.0),)).unwrap();
    w.spawn((Pos(2.0),)).unwrap();
    w.set_lod(&LevelWriter::claim(), a, SimLod::Statistical);
    let mut chunks = 0;
    w.for_each_chunk::<(&Pos,)>(|_, _| chunks += 1).unwrap();
    assert_eq!(chunks, 2);
}

#[test]
fn set_lod_on_dead_entity_or_same_level_is_a_no_op() {
    let mut w = World::new();
    let e = w.spawn((Pos(0.0),)).unwrap();
    assert!(w.set_lod(&LevelWriter::claim(), e, SimLod::Active));
    w.despawn(e);
    assert!(!w.set_lod(&LevelWriter::claim(), e, SimLod::Dormant));
}

#[test]
fn insert_and_remove_preserve_the_level() {
    let mut w = World::new();
    let e = w.spawn((Pos(0.0),)).unwrap();
    w.set_lod(&LevelWriter::claim(), e, SimLod::Dormant);
    w.insert(e, Vel(1.0));
    assert_eq!(w.lod_of(e), Some(SimLod::Dormant));
    w.remove::<Vel>(e);
    assert_eq!(w.lod_of(e), Some(SimLod::Dormant));
    assert_eq!(w.get::<Pos>(e), Some(&Pos(0.0)));
}

#[test]
fn due_iteration_follows_the_period_of_each_level() {
    let mut w = World::new();
    let active = w.spawn((Pos(0.0),)).unwrap();
    let simplified = w.spawn((Pos(1.0),)).unwrap();
    let frozen = w.spawn((Pos(2.0),)).unwrap();
    w.set_lod(&LevelWriter::claim(), simplified, SimLod::Simplified);
    w.set_lod(&LevelWriter::claim(), frozen, SimLod::Frozen);
    w.set_lod_period(SimLod::Simplified, 4);
    let (mut a, mut s, mut f) = (0, 0, 0);
    for _ in 0..8 {
        w.for_each_due::<(&Pos,)>(|e, _| {
            if e == active {
                a += 1;
            } else if e == simplified {
                s += 1;
            } else if e == frozen {
                f += 1;
            }
        })
        .unwrap();
        w.advance_tick();
    }
    assert_eq!((a, s, f), (8, 2, 0));
}

#[test]
fn plain_iteration_ignores_levels() {
    let mut w = World::new();
    let e = w.spawn((Pos(0.0),)).unwrap();
    w.set_lod(&LevelWriter::claim(), e, SimLod::Frozen);
    let mut seen = 0;
    w.for_each::<(&Pos,)>(|_, _| seen += 1).unwrap();
    assert_eq!(seen, 1);
}

#[test]
fn due_chunks_of_the_same_level_are_spread_over_ticks() {
    let mut w = World::new();
    let n = CHUNK_CAPACITY * 4;
    let ids = w.spawn_batch((0..n).map(|i| (Pos(i as f64),))).unwrap();
    for e in &ids {
        w.set_lod(&LevelWriter::claim(), *e, SimLod::Simplified);
    }
    w.set_lod_period(SimLod::Simplified, 4);
    let mut per_tick = Vec::new();
    for _ in 0..4 {
        let mut visited = 0;
        w.for_each_chunk_due::<(&Pos,)>(|_, (p,)| visited += p.len())
            .unwrap();
        per_tick.push(visited);
        w.advance_tick();
    }
    assert_eq!(per_tick.iter().sum::<usize>(), n);
    assert!(per_tick.iter().all(|v| *v == CHUNK_CAPACITY));
}

#[test]
fn changed_filter_sees_only_modified_chunks() {
    let mut w = World::new();
    let e = w.spawn((Pos(0.0), Vel(1.0))).unwrap();
    for _ in 0..5 {
        w.advance_tick();
    }
    let mut seen = 0;
    w.for_each_chunk_changed::<(&Pos,), Pos>(5, |_, _| seen += 1)
        .unwrap();
    assert_eq!(seen, 0, "nothing changed since tick 5");
    w.get_mut::<Pos>(e).unwrap().0 = 9.0;
    w.for_each_chunk_changed::<(&Pos,), Pos>(5, |_, _| seen += 1)
        .unwrap();
    assert_eq!(seen, 1);
    w.for_each_chunk_changed::<(&Pos,), Vel>(5, |_, _| seen += 1)
        .unwrap();
    assert_eq!(seen, 1, "the Vel column did not change");
    w.advance_tick();
    w.for_each_chunk_changed::<(&Pos,), Pos>(6, |_, _| seen += 1)
        .unwrap();
    assert_eq!(seen, 1);
}

#[test]
fn mutable_queries_mark_their_columns_as_changed() {
    let mut w = World::new();
    w.spawn((Pos(0.0), Vel(1.0))).unwrap();
    for _ in 0..3 {
        w.advance_tick();
    }
    w.for_each::<(&mut Pos, &Vel)>(|_, (p, v)| p.0 += v.0)
        .unwrap();
    let (mut pos_changed, mut vel_changed) = (0, 0);
    w.for_each_chunk_changed::<(&Pos,), Pos>(3, |_, _| pos_changed += 1)
        .unwrap();
    w.for_each_chunk_changed::<(&Pos,), Vel>(3, |_, _| vel_changed += 1)
        .unwrap();
    assert_eq!((pos_changed, vel_changed), (1, 0));
}

/// What a system can do with a world and its commands leaves the level alone; `World::set_lod`,
/// the only way to another one, asks for the writer that a `World` does not give.
#[test]
fn only_the_level_arbiter_sets_a_level() {
    let set: fn(&mut World, &LevelWriter, Entity, SimLod) -> bool = World::set_lod;
    let mut w = World::new();
    let ids = w.spawn_batch((0..4).map(|i| (Pos(f64::from(i)),))).unwrap();
    let all: Vec<SimLod> = vec![SimLod::Statistical, SimLod::Active, SimLod::Active];
    assert!(set(&mut w, &LevelWriter::claim(), ids[0], all[0]));
    let levels = |w: &World| -> Vec<SimLod> {
        let of = |e: &Entity| w.lod_of(*e);
        ids[..3].iter().filter_map(of).collect()
    };
    assert_eq!(levels(&w), all);
    let mut commands = Commands::new();
    commands.insert(ids[0], Vel(1.0));
    commands.insert(ids[1], Vel(1.0));
    commands.remove::<Pos>(ids[2]);
    commands.despawn(ids[3]);
    commands.spawn((Pos(9.0), Vel(9.0)));
    commands.apply(&mut w);
    assert_eq!(levels(&w), all, "commands move no entity to another level");
    w.set_lod_period(SimLod::Active, 2);
    w.set_enabled::<Vel>(ids[0], false);
    w.get_mut::<Vel>(ids[1]).unwrap().0 = 2.0;
    w.advance_tick();
    assert_eq!(levels(&w), all, "nor do writes and the tick");
}
