//! Tests of `commands`.

use super::Commands;
use crate::World;

#[derive(Debug, PartialEq, Clone, Copy)]
struct Pos(f64);
#[derive(Debug, PartialEq, Clone, Copy)]
struct Vel(f64);

#[derive(Debug, PartialEq, Clone, Copy)]
struct Child(u32);
#[derive(Debug, PartialEq, Clone, Copy)]
struct Tag;

fn parent_world() -> World {
    let mut w = World::new();
    let count = 3 * crate::CHUNK_CAPACITY + 7;
    w.spawn_batch((0..count).map(|i| (Pos(i as f64),))).unwrap();
    w
}

/// Spawns one child per parent from parallel chunk jobs and returns the children in the
/// order they were created.
fn spawn_children(world: &mut World, threads: usize, keyed: bool) -> Vec<u32> {
    let jobs = atlas_jobs::JobSystem::new(threads).unwrap();
    let commands = world
        .par_for_each_chunk_commands::<(&Pos,)>(&jobs, move |entities, (_,), cmds| {
            for entity in entities {
                if keyed {
                    cmds.set_origin(*entity);
                }
                cmds.spawn((Child(entity.index()),));
            }
        })
        .unwrap();
    commands.apply(world);
    let mut kids = Vec::new();
    world
        .for_each::<(&Child,)>(|_, (child,)| kids.push(child.0))
        .unwrap();
    kids
}

#[test]
fn merge_orders_by_origin_not_by_the_order_of_the_buffers() {
    let (a, b) = {
        let mut w = World::new();
        (w.spawn((Pos(0.0),)).unwrap(), w.spawn((Pos(1.0),)).unwrap())
    };
    let make = |entity, marks: [u32; 2]| {
        let mut c = Commands::new();
        c.set_origin(entity);
        c.spawn((Child(marks[0]),));
        c.spawn((Child(marks[1]),));
        c
    };
    let order = |buffers: Vec<Commands>| {
        let mut w = World::new();
        Commands::merge_canonical(buffers).apply(&mut w);
        let mut kids = Vec::new();
        w.for_each::<(&Child,)>(|_, (child,)| kids.push(child.0))
            .unwrap();
        kids
    };
    let forward = order(vec![make(a, [1, 2]), make(b, [3, 4])]);
    let backward = order(vec![make(b, [3, 4]), make(a, [1, 2])]);
    assert_eq!(
        forward,
        [1, 2, 3, 4],
        "origin a sorts before origin b; local order kept"
    );
    assert_eq!(forward, backward);
}

#[test]
fn commands_without_an_origin_follow_the_buffer_order_after_keyed_ones() {
    let mut w = World::new();
    let e = w.spawn((Pos(0.0),)).unwrap();
    let mut keyed = Commands::new();
    keyed.set_origin(e);
    keyed.spawn((Child(1),));
    let mut loose_a = Commands::new();
    loose_a.spawn((Child(2),));
    let mut loose_b = Commands::new();
    loose_b.spawn((Child(3),));
    let mut target = World::new();
    Commands::merge_canonical(vec![loose_a, keyed, loose_b]).apply(&mut target);
    let mut kids = Vec::new();
    target
        .for_each::<(&Child,)>(|_, (child,)| kids.push(child.0))
        .unwrap();
    assert_eq!(kids, [1, 2, 3]);
}

#[test]
fn parallel_commands_apply_in_entity_order_for_any_thread_count() {
    let expected: Vec<u32> = (0..(3 * crate::CHUNK_CAPACITY + 7) as u32).collect();
    for threads in [1, 2, 3, 8] {
        let mut w = parent_world();
        assert_eq!(
            spawn_children(&mut w, threads, true),
            expected,
            "{threads} threads"
        );
    }
}

#[test]
fn keyed_commands_do_not_depend_on_how_the_entities_are_stored() {
    let mut shuffled = parent_world();
    let ids: Vec<_> = shuffled.iter_entities().collect();
    // Moving every third entity to another archetype and back reorders the rows of its
    // chunk: same entities, different storage layout.
    for entity in ids.iter().step_by(3) {
        shuffled.insert(*entity, Tag);
    }
    for entity in ids.iter().step_by(3) {
        shuffled.remove::<Tag>(*entity);
    }
    let plain = spawn_children(&mut parent_world(), 2, true);
    let moved = spawn_children(&mut shuffled, 2, true);
    assert_eq!(plain, moved);
}

#[test]
fn unkeyed_parallel_commands_still_do_not_depend_on_the_thread_count() {
    let reference = spawn_children(&mut parent_world(), 1, false);
    for threads in [2, 3, 8] {
        assert_eq!(
            spawn_children(&mut parent_world(), threads, false),
            reference,
            "{threads} threads"
        );
    }
}

#[test]
fn queued_commands_do_nothing_until_applied() {
    let mut w = World::new();
    let e = w.spawn((Pos(1.0),)).unwrap();
    let mut c = Commands::new();
    c.despawn(e);
    c.spawn((Pos(2.0),));
    assert_eq!(c.len(), 2);
    assert_eq!(w.len(), 1);
    assert!(w.is_alive(e));
}

#[test]
fn apply_runs_commands_in_order() {
    let mut w = World::new();
    let a = w.spawn((Pos(1.0),)).unwrap();
    let b = w.spawn((Pos(2.0),)).unwrap();
    let mut c = Commands::new();
    c.insert(a, Vel(9.0));
    c.remove::<Pos>(b);
    c.despawn(b);
    c.spawn((Pos(3.0), Vel(4.0)));
    c.apply(&mut w);
    assert_eq!(w.get::<Vel>(a), Some(&Vel(9.0)));
    assert!(!w.is_alive(b));
    assert_eq!(w.len(), 2);
}

#[test]
fn append_keeps_the_order_of_both_queues() {
    let mut w = World::new();
    let e = w.spawn((Pos(0.0),)).unwrap();
    let mut first = Commands::new();
    first.insert(e, Pos(1.0));
    let mut second = Commands::new();
    second.insert(e, Pos(2.0));
    first.append(second);
    first.apply(&mut w);
    assert_eq!(w.get::<Pos>(e), Some(&Pos(2.0)));
}

#[test]
fn commands_on_dead_entities_are_ignored() {
    let mut w = World::new();
    let e = w.spawn((Pos(0.0),)).unwrap();
    w.despawn(e);
    let mut c = Commands::new();
    c.insert(e, Vel(1.0));
    c.despawn(e);
    c.apply(&mut w);
    assert!(w.is_empty());
}
