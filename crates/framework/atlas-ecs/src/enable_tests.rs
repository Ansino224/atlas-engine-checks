//! Tests of `enable`.

use crate::{Access, World, CHUNK_CAPACITY};

#[derive(Debug, Clone, Copy, PartialEq)]
struct Pos(f64);
#[derive(Debug, Clone, Copy, PartialEq)]
struct Vel(f64);

fn world(n: u32) -> (World, Vec<crate::Entity>) {
    let mut w = World::new();
    let e = w
        .spawn_batch((0..n).map(|i| (Pos(f64::from(i)), Vel(1.0))))
        .unwrap();
    (w, e)
}

#[test]
fn disabled_component_is_skipped_by_default_query() {
    let (mut w, e) = world(6);
    assert_eq!(w.is_enabled::<Pos>(e[1]), Some(true));
    assert!(w.set_enabled::<Pos>(e[1], false));
    assert!(w.set_enabled::<Pos>(e[4], false));
    assert_eq!(w.is_enabled::<Pos>(e[1]), Some(false));
    // Disabled, not removed: the value is still there.
    assert_eq!(w.get::<Pos>(e[1]), Some(&Pos(1.0)));
    assert!(w.contains::<Pos>(e[1]));
    // An entity without the component cannot disable it.
    let bare = w.spawn((Vel(0.0),)).unwrap();
    assert!(!w.set_enabled::<Pos>(bare, false));
    assert_eq!(w.is_enabled::<Pos>(bare), None);

    let mut seen = Vec::new();
    w.for_each::<(&Pos,)>(|_, (p,)| seen.push(p.0)).unwrap();
    assert_eq!(seen, vec![0.0, 2.0, 3.0, 5.0]);

    // Chunk queries get the enabled runs, each with aligned slices; writes reach only them.
    let mut runs = Vec::new();
    w.for_each_chunk::<(&mut Pos, &Vel)>(|entities, (p, v)| {
        assert_eq!(entities.len(), p.len());
        assert_eq!(p.len(), v.len());
        runs.push(entities.iter().map(|x| x.index()).collect::<Vec<_>>());
        for p in p.iter_mut() {
            p.0 += 10.0;
        }
    })
    .unwrap();
    assert_eq!(runs, vec![vec![0], vec![2, 3], vec![5]]);
    assert_eq!(w.get::<Pos>(e[1]), Some(&Pos(1.0)));
    assert_eq!(w.get::<Pos>(e[2]), Some(&Pos(12.0)));

    // A query that does not name `Pos` still sees the entity.
    let mut count = 0;
    w.for_each::<(&Vel,)>(|_, _| count += 1).unwrap();
    assert_eq!(count, 7);

    // Parallel queries and world parts skip it too.
    let jobs = atlas_jobs::JobSystem::new(2).unwrap();
    let sums = w
        .par_map_chunks::<(&Pos,), usize>(&jobs, |entities, _| entities.len())
        .unwrap();
    assert_eq!(sums.iter().sum::<usize>(), 4);
    let access = Access::new().reads::<Pos>();
    let mut parts = w.split([&access]).unwrap();
    let mut in_part = 0;
    parts[0].for_each::<(&Pos,)>(|_, _| in_part += 1).unwrap();
    assert_eq!(in_part, 4);
    drop(parts);

    // Enabling again, removing or despawning clears the mark.
    assert!(w.set_enabled::<Pos>(e[1], true));
    assert!(w.remove::<Pos>(e[4]));
    assert!(w.insert(e[4], Pos(4.0)));
    assert_eq!(w.is_enabled::<Pos>(e[4]), Some(true));
    let mut all = 0;
    w.for_each::<(&Pos,)>(|_, _| all += 1).unwrap();
    assert_eq!(all, 6);
    assert!(w.set_enabled::<Pos>(e[0], false));
    assert!(w.despawn(e[0]));
    assert_eq!(w.disabled_count(), 0);
}

#[test]
fn disabled_component_survives_a_move_to_another_archetype_and_chunk() {
    let n = u32::try_from(CHUNK_CAPACITY).unwrap() + 2;
    let (mut w, e) = world(n);
    let last = e[e.len() - 1];
    assert!(w.set_enabled::<Pos>(last, false));
    assert!(w.remove::<Vel>(last));
    assert!(w.set_lod(&crate::LevelWriter::claim(), last, crate::SimLod::Dormant));
    assert_eq!(w.is_enabled::<Pos>(last), Some(false));
    let mut count = 0;
    w.for_each::<(&Pos,)>(|_, _| count += 1).unwrap();
    assert_eq!(count, CHUNK_CAPACITY + 1);
}

#[test]
fn query_can_opt_in_to_disabled_components() {
    let (mut w, e) = world(4);
    assert!(w.set_enabled::<Pos>(e[2], false));
    let mut seen = Vec::new();
    w.for_each_with_disabled::<(&Pos,)>(|_, (p,)| seen.push(p.0))
        .unwrap();
    assert_eq!(seen, vec![0.0, 1.0, 2.0, 3.0]);
    let mut runs = 0;
    w.for_each_chunk_with_disabled::<(&mut Pos,)>(|entities, (p,)| {
        runs += 1;
        assert_eq!(entities.len(), 4);
        p[2].0 = 20.0;
    })
    .unwrap();
    assert_eq!(runs, 1);
    assert_eq!(w.get::<Pos>(e[2]), Some(&Pos(20.0)));
}

#[test]
fn despawn_clears_only_the_marks_of_that_entity() {
    let (mut w, e) = world(3);
    assert!(w.set_enabled::<Pos>(e[0], false));
    assert!(w.set_enabled::<Vel>(e[0], false));
    assert!(w.set_enabled::<Pos>(e[1], false));
    assert_eq!(w.disabled_count(), 3);
    assert!(w.despawn(e[0]));
    assert_eq!(w.disabled_count(), 1);
    assert_eq!(w.is_enabled::<Pos>(e[1]), Some(false));
}

#[test]
fn marks_are_reachable_by_type_id_and_in_chunk_views() {
    use std::any::TypeId;
    let (mut w, e) = world(4);
    let pos = TypeId::of::<Pos>();
    let vel = TypeId::of::<Vel>();
    assert_eq!(w.is_enabled_id(e[2], pos), Some(true));
    assert!(w.set_enabled_id(e[2], pos, false));
    assert_eq!(w.is_enabled::<Pos>(e[2]), Some(false));
    assert_eq!(w.is_enabled_id(e[2], pos), Some(false));
    assert_eq!(w.is_enabled_id(e[2], vel), Some(true));
    let bare = w.spawn((Vel(0.0),)).unwrap();
    assert!(!w.set_enabled_id(bare, pos, false));
    assert_eq!(w.is_enabled_id(bare, pos), None);
    assert_eq!(w.disabled_count(), 1);
    let mut off = Vec::new();
    let mut rows = 0;
    w.for_each_chunk_view(|view| {
        for (row, entity) in view.entities().iter().enumerate() {
            rows += 1;
            if view.is_disabled(pos, row) {
                off.push(*entity);
            }
            assert!(!view.is_disabled(vel, row));
        }
        assert!(
            !view.is_disabled(pos, view.entities().len()),
            "past the end"
        );
    });
    assert_eq!(rows, 5);
    assert_eq!(off, vec![e[2]]);
    assert!(w.set_enabled_id(e[2], pos, true));
    assert_eq!(w.disabled_count(), 0);
}

#[test]
fn turning_a_component_on_or_off_marks_its_column_and_repeating_it_does_not() {
    use std::any::TypeId;
    let (mut w, e) = world(3);
    let ticks = |w: &World| {
        [TypeId::of::<Pos>(), TypeId::of::<Vel>()].map(|id| w.changed_tick_id(e[0], id).unwrap())
    };
    w.set_tick(5);
    assert!(w.set_enabled::<Pos>(e[1], true));
    assert_eq!(ticks(&w), [0, 0], "it was on");
    assert!(w.set_enabled::<Pos>(e[1], false));
    assert_eq!(ticks(&w), [5, 0]);
    w.set_tick(6);
    assert!(w.set_enabled::<Pos>(e[1], false));
    assert_eq!(ticks(&w), [5, 0], "it was off");
    assert!(w.set_enabled::<Pos>(e[1], true));
    assert_eq!(ticks(&w), [6, 0]);
}
