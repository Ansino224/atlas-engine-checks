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
    w.set_lod_period(SimLod::Simplified, 4).unwrap();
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
    w.set_lod_period(SimLod::Simplified, 4).unwrap();
    let mut per_tick = Vec::new();
    for _ in 0..4 {
        let mut visited = 0;
        w.for_each_chunk_due::<(&Pos,)>(|_, (p,)| visited += p.len())
            .unwrap();
        per_tick.push(visited);
        w.advance_tick();
    }
    assert_eq!(per_tick.iter().sum::<usize>(), n);
    let share = CHUNK_CAPACITY / 10;
    assert!(
        per_tick.iter().all(|v| v.abs_diff(CHUNK_CAPACITY) < share),
        "{per_tick:?}"
    );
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
    w.set_lod_period(SimLod::Dormant, 2).unwrap();
    w.set_enabled::<Vel>(ids[0], false);
    w.get_mut::<Vel>(ids[1]).unwrap().0 = 2.0;
    w.advance_tick();
    assert_eq!(levels(&w), all, "nor do writes and the tick");
}

/// The entities due in this tick, in entity order; the queries and `is_due` agree on them.
fn due(w: &mut World) -> Vec<Entity> {
    let mut due = Vec::new();
    w.for_each_due::<(&Pos,)>(|e, _| due.push(e)).unwrap();
    due.sort_unstable();
    let mut said: Vec<Entity> = w.iter_entities().filter(|e| w.is_due(*e)).collect();
    said.sort_unstable();
    assert_eq!(due, said);
    due
}

/// Runs `steps` steps and gives who was due in each.
fn run(w: &mut World, steps: u32) -> Vec<Vec<Entity>> {
    let of = |w: &mut World| {
        let due = due(w);
        w.advance_tick();
        due
    };
    (0..steps).map(|_| of(w)).collect()
}

/// Entities at `level`, the first of each `parts` that a prefab makes; the parts stay `Active`.
fn roots(w: &mut World, count: usize, parts: usize, level: SimLod) -> Vec<Entity> {
    let all = w
        .spawn_batch((0..count * parts).map(|i| (Pos(i as f64),)))
        .unwrap();
    let roots: Vec<Entity> = all.iter().copied().step_by(parts).collect();
    for e in &roots {
        assert!(w.set_lod(&LevelWriter::claim(), *e, level));
    }
    roots
}

#[test]
fn every_entity_has_one_turn_in_a_period() {
    for level in [SimLod::Simplified, SimLod::Statistical, SimLod::Dormant] {
        let mut w = World::new();
        w.set_tick(37);
        let ids = roots(&mut w, 1000, 1, level);
        let period = level.default_period();
        let steps = run(&mut w, period);
        let mut seen: Vec<Entity> = steps.concat();
        seen.sort_unstable();
        assert_eq!(seen, ids, "{level:?}: once each");
        // A level has 16 turns at most, so at a 64th they are in one step of four.
        let turns = period.min(16) as usize;
        let sizes: Vec<usize> = steps.iter().map(Vec::len).filter(|n| *n > 0).collect();
        assert_eq!(sizes.len(), turns, "{level:?}");
        let most = 2 * 1000 / turns;
        assert!(sizes.iter().all(|n| *n <= most), "{level:?}: {sizes:?}");
        let every = period as usize / turns;
        let first = steps.iter().position(|due| !due.is_empty()).unwrap();
        let on_time = |step: usize| step % every == first;
        assert!((0..steps.len()).all(|s| steps[s].is_empty() != on_time(s)));
        assert_eq!(run(&mut w, period), steps, "the next period is the same");
    }
}

/// A period longer than the places a level keeps apart still gives one turn to each.
#[test]
fn a_long_period_has_its_turns_spread_over_it() {
    let mut w = World::new();
    w.set_lod_period(SimLod::Dormant, 1000).unwrap();
    let ids = roots(&mut w, 1000, 1, SimLod::Dormant);
    let steps = run(&mut w, 1000);
    let mut seen = steps.concat();
    seen.sort_unstable();
    assert_eq!(seen, ids);
    let at: Vec<usize> = (0..1000).filter(|s| !steps[*s].is_empty()).collect();
    assert_eq!(at.len(), 16);
    let gaps: Vec<usize> = at.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(gaps.iter().all(|gap| [62, 63].contains(gap)), "{gaps:?}");
}

#[test]
fn a_regular_prefab_does_not_share_one_turn() {
    for parts in [2, 3, 4, 7, 8, 10, 16, 21, 32, 64] {
        for level in [SimLod::Simplified, SimLod::Statistical] {
            let mut w = World::new();
            let ids = roots(&mut w, 1000, parts, level);
            let period = level.default_period();
            for due in run(&mut w, period) {
                let due = due.iter().filter(|e| ids.binary_search(e).is_ok()).count();
                let most = 2 * 1000 / period as usize;
                assert!(due <= most, "{due} roots of {parts} parts, {level:?}");
            }
        }
    }
}

/// The step of a period of 16 in which each entity is due.
fn turns(w: &mut World, ids: &[Entity]) -> Vec<Option<usize>> {
    let steps = run(w, 16);
    let of = |e: &Entity| steps.iter().position(|due| due.contains(e));
    ids.iter().map(of).collect()
}

#[test]
fn removing_a_neighbour_changes_no_turn() {
    let mut w = World::new();
    let ids = roots(&mut w, 600, 1, SimLod::Statistical);
    let before = turns(&mut w, &ids);
    assert!(before.iter().all(Option::is_some));
    let mut kept: Vec<usize> = (0..ids.len()).collect();
    for i in (0..ids.len()).step_by(3) {
        w.despawn(ids[i]);
        kept.retain(|k| *k != i);
    }
    for i in kept.iter().copied().step_by(4) {
        w.insert(ids[i], Vel(1.0));
        if i % 8 == 1 {
            w.remove::<Vel>(ids[i]);
        }
    }
    let ids: Vec<Entity> = kept.iter().map(|k| ids[*k]).collect();
    let expected: Vec<_> = kept.iter().map(|k| before[*k]).collect();
    assert_eq!(turns(&mut w, &ids), expected);
    // The world of a save: the same entities, put in in another order.
    let mut copy = World::new();
    copy.restore_allocator(w.allocator_state()).unwrap();
    copy.set_tick(w.tick());
    for e in ids.iter().rev() {
        copy.insert(*e, Pos(0.0));
        copy.set_lod(&LevelWriter::claim(), *e, SimLod::Statistical);
    }
    assert_eq!(turns(&mut copy, &ids), expected);
}

/// A world that nobody gives a step counts its ticks; one that has its step given counts those,
/// and in a tick without one nobody is due.
#[test]
fn a_world_whose_steps_are_counted_has_no_turn_in_a_tick_without_one() {
    let mut alone = World::new();
    let mut counted = World::new();
    let ids = roots(&mut alone, 100, 2, SimLod::Simplified);
    assert_eq!(roots(&mut counted, 100, 2, SimLod::Simplified), ids);
    let mut expected = Vec::new();
    for tick in 0..8 {
        assert_eq!((alone.step(), alone.runs_step()), (tick, true));
        expected.push(due(&mut alone));
        alone.advance_tick();
    }
    let mut got = Vec::new();
    // Paused before its first step.
    counted.count_steps();
    counted.advance_tick();
    assert_eq!((counted.step(), counted.runs_step()), (0, false));
    assert_eq!(due(&mut counted), []);
    for step in 0..8 {
        counted.set_step(step);
        assert_eq!((counted.step(), counted.runs_step()), (step, true));
        got.push(due(&mut counted));
        counted.advance_tick();
        // Paused: the ticks go on and the step stays.
        for _ in 0..3 {
            assert_eq!((counted.step(), counted.runs_step()), (step, false));
            assert_eq!(due(&mut counted), []);
            counted.advance_tick();
        }
    }
    assert_eq!(got, expected);
    // A world that comes in its place has no step until it is given one, whatever its tick.
    let mut loaded = World::new();
    loaded.set_tick(counted.tick());
    loaded.spawn((Pos(0.0),)).unwrap();
    counted.set_step(8);
    counted.count_steps();
    assert_eq!((counted.step(), counted.runs_step()), (8, true), "kept");
    drop(counted.replace(loaded));
    assert!(!counted.runs_step());
    assert_eq!((counted.step(), due(&mut counted)), (0, vec![]));
    counted.set_step(5);
    assert_eq!(due(&mut counted).len(), 1);
    drop(alone.replace(World::new()));
    assert!(alone.runs_step(), "nobody counted there");
}

#[test]
fn a_period_does_not_change_under_an_entity_that_has_it() {
    let code = |r: atlas_core::Result<()>| r.unwrap_err().to_string();
    let mut w = World::new();
    let e = w.spawn((Pos(0.0),)).unwrap();
    w.set_lod_period(SimLod::Statistical, 8).unwrap();
    w.set_lod(&LevelWriter::claim(), e, SimLod::Statistical);
    w.set_lod_period(SimLod::Statistical, 8).unwrap();
    let refused = code(w.set_lod_period(SimLod::Statistical, 9));
    assert!(refused.contains("ATL-ECS-0008"), "{refused}");
    assert!(refused.contains("Statistical"), "{refused}");
    w.set_lod_period(SimLod::Dormant, 9).unwrap();
    w.set_lod(&LevelWriter::claim(), e, SimLod::Dormant);
    assert!(w.set_lod_period(SimLod::Statistical, 9).is_ok(), "nobody");
    // These two are a rate in themselves: always, and never.
    for (level, same, other) in [(SimLod::Active, 1, 2), (SimLod::Frozen, 0, 2)] {
        assert!(World::new().set_lod_period(level, same).is_ok());
        let refused = code(World::new().set_lod_period(level, other));
        assert!(refused.contains("ATL-ECS-0008"), "{refused}");
    }
    assert_eq!(w.lod_periods(), [1, 4, 9, 9, 0]);
    let mut never = World::new();
    // A save leaves these out, so another default would change what an old one means.
    assert_eq!(never.lod_periods(), [1, 4, 16, 64, 0]);
    never.set_lod_period(SimLod::Simplified, 0).unwrap();
    roots(&mut never, 10, 1, SimLod::Simplified);
    assert_eq!(run(&mut never, 8).concat(), []);
}
