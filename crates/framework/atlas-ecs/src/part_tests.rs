//! Tests of splitting a world between systems that run at the same time.

use std::any::TypeId;
use std::sync::{Barrier, Mutex};

use crate::{Access, Entity, JobSystem, PartColumn, PartRoom, World, CHUNK_CAPACITY};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pos(f64);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Vel(f64);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hp(u32);

fn world() -> World {
    let mut w = World::new();
    let n = CHUNK_CAPACITY + 40; // two chunks of the first archetype
    w.spawn_batch((0..n).map(|i| (Pos(i as f64), Vel(1.0))))
        .unwrap();
    w.spawn_batch((0..30).map(|i| (Pos(1000.0 + f64::from(i)), Hp(100))))
        .unwrap();
    w.spawn_batch((0..10).map(|_| (Vel(5.0),))).unwrap();
    w
}

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

#[test]
fn two_parts_that_touch_different_components_run_at_the_same_time_and_agree_with_a_sequential_run()
{
    let mut parallel = world();
    let mut sequential = world();

    let barrier = Barrier::new(2);
    let accesses = [Access::new().writes::<Pos>(), Access::new().writes::<Hp>()];
    let mut parts = parallel.split(&accesses).unwrap();
    let (mut first, mut second) = (parts.remove(0), parts.remove(0));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            // Both threads must be inside their part at once to pass the barrier.
            barrier.wait();
            first.for_each::<(&mut Pos,)>(|_, (p,)| p.0 += 0.5).unwrap();
        });
        scope.spawn(|| {
            barrier.wait();
            second.for_each::<(&mut Hp,)>(|_, (h,)| h.0 -= 1).unwrap();
        });
    });

    sequential
        .for_each::<(&mut Pos,)>(|_, (p,)| p.0 += 0.5)
        .unwrap();
    sequential
        .for_each::<(&mut Hp,)>(|_, (h,)| h.0 -= 1)
        .unwrap();
    let snapshot = |w: &mut World| {
        let mut out = Vec::new();
        w.for_each::<(&Pos,)>(|e, (p,)| out.push((e, p.0, 0)))
            .unwrap();
        w.for_each::<(&Hp,)>(|e, (h,)| out.push((e, 0.0, h.0)))
            .unwrap();
        out.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.cmp(&b.2)));
        out
    };
    assert_eq!(snapshot(&mut parallel), snapshot(&mut sequential));
}

#[test]
fn a_component_written_by_one_part_cannot_be_touched_by_another() {
    let mut w = world();
    for (a, b, what) in [
        (
            Access::new().writes::<Pos>(),
            Access::new().writes::<Pos>(),
            "two writers",
        ),
        (
            Access::new().writes::<Pos>(),
            Access::new().reads::<Pos>(),
            "a writer and a reader",
        ),
        (
            Access::new().reads::<Vel>(),
            Access::new().writes::<Vel>().reads::<Hp>(),
            "a reader and a writer",
        ),
    ] {
        let error = w.split(&[a, b]).err().unwrap();
        assert_eq!(code(&error), "ATL-ECS-0005", "{what}");
        assert!(error.to_string().contains("Pos") || error.to_string().contains("Vel"));
    }
    // Readers never conflict, and a part may read what it also writes.
    assert!(w
        .split(&[
            Access::new().reads::<Pos>(),
            Access::new().reads::<Pos>().reads::<Vel>(),
            Access::new().writes::<Hp>().reads::<Hp>(),
        ])
        .is_ok());
}

#[test]
fn a_part_may_only_use_what_its_access_declares() {
    let mut w = world();
    let access = Access::new().reads::<Pos>().writes::<Hp>();
    let mut parts = w.split([&access]).unwrap();
    let part = &mut parts[0];
    let undeclared_read = part.for_each::<(&Vel,)>(|_, _| {}).unwrap_err();
    assert_eq!(code(&undeclared_read), "ATL-ECS-0006");
    assert!(undeclared_read.to_string().contains("Vel"));
    let write_of_a_read = part.for_each::<(&mut Pos,)>(|_, _| {}).unwrap_err();
    assert_eq!(code(&write_of_a_read), "ATL-ECS-0006");
    assert!(
        write_of_a_read.to_string().contains("write"),
        "{write_of_a_read}"
    );
    // What it declared works: a read, a write, and a read of what it writes.
    part.for_each::<(&Pos, &mut Hp)>(|_, (_, h)| h.0 += 1)
        .unwrap();
    part.for_each::<(&Hp,)>(|_, _| {}).unwrap();
    // The same component twice in one query is still refused.
    let aliasing = part.for_each::<(&Pos, &Pos)>(|_, _| {}).unwrap_err();
    assert_eq!(code(&aliasing), "ATL-ECS-0002");
}

#[test]
fn a_part_sees_only_the_archetypes_that_have_what_it_asks_for_and_in_the_world_order() {
    let mut w = world();
    let mut expected: Vec<Entity> = Vec::new();
    w.for_each::<(&Pos,)>(|e, _| expected.push(e)).unwrap();
    let access = Access::new().reads::<Pos>();
    let mut parts = w.split([&access]).unwrap();
    let mut seen = Vec::new();
    parts[0].for_each::<(&Pos,)>(|e, _| seen.push(e)).unwrap();
    assert_eq!(
        seen, expected,
        "the same entities in the same order as the world gives"
    );
    let mut chunks = Vec::new();
    parts[0]
        .for_each_chunk::<(&Pos,)>(|entities, (p,)| chunks.push((entities.len(), p.len())))
        .unwrap();
    assert!(chunks.iter().all(|(a, b)| a == b));
    assert_eq!(chunks.iter().map(|c| c.0).sum::<usize>(), expected.len());
}

#[test]
fn two_readers_of_one_column_see_the_same_values_at_once() {
    let mut w = world();
    let accesses = [
        Access::new().reads::<Pos>(),
        Access::new().reads::<Pos>().reads::<Vel>(),
    ];
    let mut parts = w.split(&accesses).unwrap();
    let (mut a, mut b) = (parts.remove(0), parts.remove(0));
    let sums = Mutex::new((0.0, 0.0));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut s = 0.0;
            a.for_each::<(&Pos,)>(|_, (p,)| s += p.0).unwrap();
            sums.lock().unwrap().0 = s;
        });
        scope.spawn(|| {
            let mut s = 0.0;
            b.for_each::<(&Pos, &Vel)>(|_, (p, _)| s += p.0).unwrap();
            sums.lock().unwrap().1 = s;
        });
    });
    let (first, second) = *sums.lock().unwrap();
    assert!(
        first > second,
        "the second reader only sees the chunks that also have a velocity"
    );
    assert!(first > 0.0 && second > 0.0);
}

#[test]
fn writing_through_a_part_marks_the_chunks_as_changed() {
    let mut w = world();
    w.advance_tick();
    w.advance_tick();
    let tick = w.tick();
    {
        let access = Access::new().writes::<Hp>();
        let mut parts = w.split([&access]).unwrap();
        parts[0].for_each::<(&mut Hp,)>(|_, (h,)| h.0 += 1).unwrap();
    }
    let (mut hp_chunks, mut pos_chunks) = (0, 0);
    w.for_each_chunk_changed::<(&Hp,), Hp>(tick, |_, _| hp_chunks += 1)
        .unwrap();
    w.for_each_chunk_changed::<(&Pos,), Pos>(tick, |_, _| pos_chunks += 1)
        .unwrap();
    assert_eq!(hp_chunks, 1, "the column that was written");
    assert_eq!(
        pos_chunks, 0,
        "a column that was only declared elsewhere is untouched"
    );
}

#[test]
fn a_part_with_no_access_and_a_world_with_nothing_are_fine() {
    let mut w = world();
    let access = Access::new();
    let parts = w.split([&access]).unwrap();
    assert_eq!(parts.len(), 1);
    assert!(w.split(&[]).unwrap().is_empty());
    let mut empty = World::new();
    let access = Access::new().writes::<Pos>();
    let mut parts = empty.split([&access]).unwrap();
    parts[0]
        .for_each::<(&mut Pos,)>(|_, _| panic!("no entities"))
        .unwrap();
}

#[test]
fn the_parts_can_be_dropped_and_the_world_used_again() {
    let mut w = world();
    {
        let access = Access::new().writes::<Pos>();
        let mut parts = w.split([&access]).unwrap();
        parts[0]
            .for_each::<(&mut Pos,)>(|_, (p,)| p.0 = 7.0)
            .unwrap();
    }
    let mut all_seven = true;
    w.for_each::<(&Pos,)>(|_, (p,)| all_seven &= (p.0 - 7.0).abs() < f64::EPSILON)
        .unwrap();
    assert!(all_seven);
}

#[test]
fn chunks_with_no_entities_left_are_not_visited_just_like_in_the_world() {
    let mut w = World::new();
    let all: Vec<Entity> = w
        .spawn_batch((0..CHUNK_CAPACITY + 10).map(|i| (Pos(i as f64),)))
        .unwrap();
    // Empty the first chunk completely; the second keeps its ten entities.
    for entity in all.iter().take(CHUNK_CAPACITY) {
        w.despawn(*entity);
    }
    let mut in_world = 0;
    w.for_each_chunk::<(&Pos,)>(|_, _| in_world += 1).unwrap();
    let access = Access::new().reads::<Pos>();
    let mut parts = w.split([&access]).unwrap();
    let mut in_part = 0;
    let mut seen = 0;
    parts[0]
        .for_each_chunk::<(&Pos,)>(|entities, _| {
            in_part += 1;
            seen += entities.len();
        })
        .unwrap();
    assert_eq!(in_part, in_world);
    assert!(seen > 0 && seen <= CHUNK_CAPACITY, "{seen}");
}

/// Adds `by` to every `Pos` of the part through its columns, and gives each chunk's entities.
fn add_by_chunk(world: &mut World, jobs: Option<&JobSystem>, by: f64) -> Vec<Vec<Entity>> {
    let access = Access::new().writes::<Pos>().reads::<Vel>();
    let mut parts = world.split([&access]).unwrap();
    parts[0].map_chunks(jobs, |mut chunk| {
        let Some(PartColumn::Read(vel)) = chunk.take(TypeId::of::<Vel>()) else {
            panic!("a read column is shared");
        };
        let Some(PartColumn::Write(pos, mut mark)) = chunk.take(TypeId::of::<Pos>()) else {
            panic!("a written column is owned");
        };
        assert!(chunk.take(TypeId::of::<Pos>()).is_none(), "taken once");
        assert!(chunk.take(TypeId::of::<Hp>()).is_none(), "not declared");
        let vel = vel.downcast_ref::<Vec<Vel>>().unwrap();
        let pos = pos.downcast_mut::<Vec<Pos>>().unwrap();
        assert_eq!((vel.len(), pos.len()), (chunk.entities().len(), vel.len()));
        for (p, v) in pos.iter_mut().zip(vel) {
            p.0 += v.0 * by;
        }
        if by != 0.0 {
            mark.mark();
        }
        chunk.entities().to_vec()
    })
}

#[test]
fn a_walk_of_chunks_gives_the_same_world_and_order_at_any_thread_count() {
    let mut one = world();
    let expected = add_by_chunk(&mut one, None, 0.5);
    // Only the chunks that have both components, in their order.
    let sizes: Vec<usize> = expected.iter().map(Vec::len).collect();
    assert_eq!(sizes, [CHUNK_CAPACITY, 40]);
    let read = |w: &mut World| {
        let mut out = Vec::new();
        w.for_each::<(&Pos,)>(|e, (p,)| out.push((e, p.0))).unwrap();
        out
    };
    let expected_world = read(&mut one);
    assert_eq!(expected_world[1].1.to_bits(), 1.5_f64.to_bits());
    for threads in [1, 4, 12] {
        let jobs = JobSystem::new(threads).unwrap();
        let mut many = world();
        assert_eq!(add_by_chunk(&mut many, Some(&jobs), 0.5), expected);
        assert_eq!(read(&mut many), expected_world, "{threads} threads");
    }
}

#[test]
fn a_walk_of_chunks_marks_only_what_it_says() {
    let mut w = world();
    let e = w.iter_entities().next().unwrap();
    let ticks = |w: &World| {
        let of = |id| w.changed_tick_id(e, id).unwrap();
        (of(TypeId::of::<Pos>()), of(TypeId::of::<Vel>()))
    };
    w.set_tick(3);
    add_by_chunk(&mut w, None, 0.0);
    assert_eq!(ticks(&w), (0, 0), "handed out, not marked");
    add_by_chunk(&mut w, None, 1.0);
    assert_eq!(ticks(&w), (3, 0));
}

#[test]
fn a_walk_of_chunks_runs_them_at_the_same_time() {
    let mut w = World::new();
    w.spawn_batch((0..2 * CHUNK_CAPACITY).map(|i| (Pos(i as f64),)))
        .unwrap();
    let jobs = JobSystem::new(2).unwrap();
    // Both chunks must be in the function at once to pass the barrier.
    let barrier = Barrier::new(2);
    let access = Access::new().reads::<Pos>();
    let mut parts = w.split([&access]).unwrap();
    let passed = parts[0].map_chunks(Some(&jobs), |chunk| {
        barrier.wait();
        chunk.entities().len()
    });
    assert_eq!(passed, [CHUNK_CAPACITY, CHUNK_CAPACITY]);
}

#[test]
fn a_small_walk_stays_on_the_thread_that_asked() {
    let mut w = World::new();
    w.spawn_batch((0..8).map(|i| (Pos(f64::from(i)),))).unwrap();
    w.spawn_batch((0..8).map(|_| (Pos(0.0), Hp(1)))).unwrap();
    let jobs = JobSystem::new(4).unwrap();
    let here = std::thread::current().id();
    let access = Access::new().reads::<Pos>();
    let mut parts = w.split([&access]).unwrap();
    let threads = parts[0].map_chunks(Some(&jobs), |_| std::thread::current().id());
    assert_eq!(threads, [here, here]);
    // A single chunk has nothing to share out, however full it is.
    let mut w = World::new();
    w.spawn_batch((0..CHUNK_CAPACITY).map(|i| (Pos(i as f64),)))
        .unwrap();
    let access = Access::new().reads::<Pos>();
    let mut parts = w.split([&access]).unwrap();
    let threads = parts[0].map_chunks(Some(&jobs), |_| std::thread::current().id());
    assert_eq!(threads, [here]);
}

#[test]
fn an_edit_that_changes_nothing_does_not_mark_its_chunk() {
    let mut w = World::new();
    let e = w.spawn((Pos(1.0),)).unwrap();
    let tick = |w: &World| w.changed_tick_id(e, TypeId::of::<Pos>()).unwrap();
    w.set_tick(5);
    assert_eq!(w.modify::<Pos>(e, |p| *p == Pos(2.0)), Some(false));
    assert_eq!(tick(&w), 0);
    let edit = w.modify::<Pos>(e, |p| {
        p.0 = 2.0;
        true
    });
    assert_eq!((edit, tick(&w)), (Some(true), 5));
    assert_eq!(w.get::<Pos>(e), Some(&Pos(2.0)));
    assert_eq!(w.modify::<Hp>(e, |_| true), None);
    w.despawn(e);
    assert_eq!(w.modify::<Pos>(e, |_| true), None);
}

/// Two accesses that see different columns of some archetypes, and one archetype that only the
/// second sees.
fn two_accesses() -> [Access; 2] {
    [
        Access::new().writes::<Pos>(),
        Access::new().reads::<Vel>().writes::<Hp>(),
    ]
}

/// The entities and the values each part sees, chunk by chunk: `(part, component, chunk)`.
type Seen = Vec<(usize, &'static str, Vec<(Entity, f64)>)>;

fn seen<'w>(
    world: &'w mut World,
    accesses: &'w [Access],
    rooms: Vec<PartRoom>,
) -> (Seen, Vec<PartRoom>) {
    let mut parts = Vec::new();
    world
        .split_in(accesses.iter().zip(rooms), &mut parts)
        .unwrap();
    let mut out = Vec::new();
    let mut rooms = Vec::new();
    for (index, mut part) in parts.into_iter().enumerate() {
        if index == 0 {
            part.for_each_chunk::<(&mut Pos,)>(|entities, (p,)| {
                assert_eq!(entities.len(), p.len());
                let rows = entities.iter().zip(p).map(|(e, p)| (*e, p.0));
                out.push((index, "Pos", rows.collect()));
            })
            .unwrap();
        } else {
            part.for_each_chunk::<(&Vel,)>(|entities, (v,)| {
                assert_eq!(entities.len(), v.len());
                let rows = entities.iter().zip(v).map(|(e, v)| (*e, v.0));
                out.push((index, "Vel", rows.collect()));
            })
            .unwrap();
            part.for_each_chunk::<(&mut Hp,)>(|entities, (h,)| {
                assert_eq!(entities.len(), h.len());
                let rows = entities.iter().zip(h).map(|(e, h)| (*e, f64::from(h.0)));
                out.push((index, "Hp", rows.collect()));
            })
            .unwrap();
        }
        rooms.push(part.into_room());
    }
    (out, rooms)
}

/// What [`seen`] must give, from the queries of the world itself.
fn seen_by_the_world(world: &mut World) -> Seen {
    let mut out: Seen = Vec::new();
    world
        .for_each_chunk::<(&Pos,)>(|entities, (p,)| {
            let rows = entities.iter().zip(p).map(|(e, p)| (*e, p.0));
            out.push((0, "Pos", rows.collect()));
        })
        .unwrap();
    world
        .for_each_chunk::<(&Vel,)>(|entities, (v,)| {
            let rows = entities.iter().zip(v).map(|(e, v)| (*e, v.0));
            out.push((1, "Vel", rows.collect()));
        })
        .unwrap();
    world
        .for_each_chunk::<(&Hp,)>(|entities, (h,)| {
            let rows = entities.iter().zip(h).map(|(e, h)| (*e, f64::from(h.0)));
            out.push((1, "Hp", rows.collect()));
        })
        .unwrap();
    out
}

/// Archetypes of one to three components, every value another one.
fn world_of_distinct_values(chunks: usize) -> World {
    let mut w = World::new();
    let n = chunks * CHUNK_CAPACITY + 7;
    w.spawn_batch((0..n).map(|i| (Pos(i as f64), Vel(-(i as f64)))))
        .unwrap();
    w.spawn_batch((0..20).map(|i| (Hp(i),))).unwrap();
    w.spawn_batch((20..n as u32).map(|i| (Hp(i), Vel(0.5 + f64::from(i)), Pos(0.25))))
        .unwrap();
    w
}

#[test]
fn a_part_gives_each_chunk_its_own_columns() {
    let mut w = world_of_distinct_values(2);
    let expected = seen_by_the_world(&mut w);
    // Three chunks, one and two: `Pos` and `Vel` are in five of them, `Hp` in three.
    assert_eq!(expected.len(), 5 + 5 + 3);
    let accesses = two_accesses();
    let rooms = vec![PartRoom::default(), PartRoom::default()];
    assert_eq!(seen(&mut w, &accesses, rooms).0, expected);

    // The chunks of a walk, twice on one part: what a walk takes comes back at its end.
    let of = |name| {
        let rows = expected.iter().filter(move |(_, of, _)| *of == name);
        rows.map(|(_, _, rows)| rows.clone())
    };
    let vel_of_both: Vec<_> = of("Vel").skip(3).collect();
    let mut parts = w.split(&accesses).unwrap();
    for jobs in [None, Some(JobSystem::new(4).unwrap())] {
        let walked = parts[1].map_chunks(jobs.as_ref(), |mut chunk| {
            assert!(chunk.take(TypeId::of::<Pos>()).is_none(), "not declared");
            let Some(PartColumn::Write(_, _)) = chunk.take(TypeId::of::<Hp>()) else {
                panic!("a written column is owned");
            };
            let Some(PartColumn::Read(vel)) = chunk.take(TypeId::of::<Vel>()) else {
                panic!("a read column is shared");
            };
            let vel = vel.downcast_ref::<Vec<Vel>>().unwrap();
            let rows = chunk.entities().iter().zip(vel);
            rows.map(|(e, v)| (*e, v.0)).collect::<Vec<_>>()
        });
        assert_eq!(walked, vel_of_both);
    }
}

#[test]
fn a_split_after_a_smaller_one_sees_every_chunk() {
    let accesses = two_accesses();
    let mut rooms = vec![PartRoom::default(), PartRoom::default()];
    // Larger, then smaller: nothing of a split is left for the next one.
    for chunks in [0, 3, 1, 0, 2] {
        let mut w = world_of_distinct_values(chunks);
        let expected = seen_by_the_world(&mut w);
        let (found, kept) = seen(&mut w, &accesses, rooms);
        assert_eq!(found, expected, "{chunks} chunks");
        rooms = kept;
    }
    // Rooms of another number of columns, and accesses in another order.
    rooms.reverse();
    let mut w = world_of_distinct_values(1);
    let expected = seen_by_the_world(&mut w);
    assert_eq!(seen(&mut w, &accesses, rooms).0, expected);
}

#[test]
fn a_part_gives_back_its_lists_empty_and_with_their_room() {
    let mut w = world_of_distinct_values(1);
    let accesses = two_accesses();
    let place = |room: &PartRoom| (room.chunks.as_ptr() as usize, room.slots.as_ptr() as usize);
    let mut parts = w.split(&accesses).unwrap();
    let undeclared = parts[1].access().check_query::<(&Pos,)>().unwrap_err();
    assert_eq!(code(&undeclared), "ATL-ECS-0006");
    parts[1].access().check_query::<(&Vel, &mut Hp)>().unwrap();
    let room = parts.remove(1).into_room();
    assert!(room.chunks.is_empty() && room.slots.is_empty());
    // One chunk of `Hp`, two of `Vel` and `Pos`, one of the three.
    assert!(room.chunks.capacity() >= 4 && room.slots.capacity() >= 1 + 4 + 3);
    let at = place(&room);
    let mut parts = Vec::new();
    w.split_in([(&accesses[1], room)], &mut parts).unwrap();
    assert_eq!(
        place(&parts.remove(0).into_room()),
        at,
        "the same two lists"
    );
}

#[test]
fn a_split_that_is_refused_leaves_no_parts() {
    let mut w = world();
    let [first, second] = [Access::new().reads::<Pos>(), Access::new().writes::<Pos>()];
    let mut parts = Vec::new();
    let accesses = [&first, &second].map(|access| (access, PartRoom::default()));
    let error = w.split_in(accesses, &mut parts).unwrap_err();
    assert_eq!((code(&error).as_str(), parts.len()), ("ATL-ECS-0005", 0));
}
