//! Property tests: the world behaves like a naive model under random operations. Also the cases of
//! the `ecs` bench: they build and move what they say.
#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_ecs::{Entity, SimLod, World, CHUNK_CAPACITY};
use atlas_jobs::JobSystem;
use proptest::prelude::*;

#[path = "../benches/cases/mod.rs"]
mod cases;

use cases::{CopyCase, Mass, Number, Pos, Vel, UPDATE_BYTES};

#[derive(Clone, Copy, Debug, PartialEq)]
struct A(u32);
#[derive(Clone, Copy, Debug, PartialEq)]
struct B(u32);

#[derive(Clone, Debug)]
enum Op {
    SpawnA(u32),
    SpawnAB(u32, u32),
    SpawnMany(usize),
    Despawn(usize),
    InsertA(usize, u32),
    InsertB(usize, u32),
    RemoveA(usize),
    RemoveB(usize),
    SetLod(usize, usize),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        any::<u32>().prop_map(Op::SpawnA),
        (any::<u32>(), any::<u32>()).prop_map(|(a, b)| Op::SpawnAB(a, b)),
        (1_usize..6_000).prop_map(Op::SpawnMany),
        any::<usize>().prop_map(Op::Despawn),
        (any::<usize>(), any::<u32>()).prop_map(|(i, v)| Op::InsertA(i, v)),
        (any::<usize>(), any::<u32>()).prop_map(|(i, v)| Op::InsertB(i, v)),
        any::<usize>().prop_map(Op::RemoveA),
        any::<usize>().prop_map(Op::RemoveB),
        (any::<usize>(), 0..SimLod::COUNT).prop_map(|(i, l)| Op::SetLod(i, l)),
    ]
}

struct Row {
    entity: Entity,
    a: Option<u32>,
    b: Option<u32>,
    lod: SimLod,
}

fn pick(rows: &[Row], i: usize) -> Option<usize> {
    (!rows.is_empty()).then(|| i % rows.len())
}

fn apply(world: &mut World, rows: &mut Vec<Row>, op: &Op) {
    match *op {
        Op::SpawnA(a) => {
            let entity = world.spawn((A(a),)).unwrap();
            rows.push(Row {
                entity,
                a: Some(a),
                b: None,
                lod: SimLod::Active,
            });
        }
        Op::SpawnAB(a, b) => {
            let entity = world.spawn((A(a), B(b))).unwrap();
            rows.push(Row {
                entity,
                a: Some(a),
                b: Some(b),
                lod: SimLod::Active,
            });
        }
        Op::SpawnMany(n) => {
            let ids = world.spawn_batch((0..n).map(|i| (A(i as u32),))).unwrap();
            rows.extend(ids.into_iter().enumerate().map(|(i, entity)| Row {
                entity,
                a: Some(i as u32),
                b: None,
                lod: SimLod::Active,
            }));
        }
        Op::Despawn(i) => {
            if let Some(i) = pick(rows, i) {
                assert!(world.despawn(rows.swap_remove(i).entity));
            }
        }
        Op::InsertA(i, v) => {
            if let Some(i) = pick(rows, i) {
                assert!(world.insert(rows[i].entity, A(v)));
                rows[i].a = Some(v);
            }
        }
        Op::InsertB(i, v) => {
            if let Some(i) = pick(rows, i) {
                assert!(world.insert(rows[i].entity, B(v)));
                rows[i].b = Some(v);
            }
        }
        Op::RemoveA(i) => {
            if let Some(i) = pick(rows, i) {
                assert_eq!(world.remove::<A>(rows[i].entity), rows[i].a.is_some());
                rows[i].a = None;
            }
        }
        Op::RemoveB(i) => {
            if let Some(i) = pick(rows, i) {
                assert_eq!(world.remove::<B>(rows[i].entity), rows[i].b.is_some());
                rows[i].b = None;
            }
        }
        Op::SetLod(i, l) => {
            if let Some(i) = pick(rows, i) {
                assert!(world.set_lod(rows[i].entity, SimLod::ALL[l]));
                rows[i].lod = SimLod::ALL[l];
            }
        }
    }
}

fn check(world: &mut World, rows: &[Row]) {
    assert_eq!(world.len(), rows.len());
    for row in rows {
        assert_eq!(world.get::<A>(row.entity).map(|c| c.0), row.a);
        assert_eq!(world.get::<B>(row.entity).map(|c| c.0), row.b);
        assert_eq!(world.lod_of(row.entity), Some(row.lod));
    }
    let (mut with_a, mut sum_a) = (0_usize, 0_u64);
    world
        .for_each::<(&A,)>(|_, (a,)| {
            with_a += 1;
            sum_a += u64::from(a.0);
        })
        .unwrap();
    assert_eq!(with_a, rows.iter().filter(|r| r.a.is_some()).count());
    assert_eq!(
        sum_a,
        rows.iter().filter_map(|r| r.a).map(u64::from).sum::<u64>()
    );
    let mut with_both = 0_usize;
    world.for_each::<(&A, &B)>(|_, _| with_both += 1).unwrap();
    assert_eq!(
        with_both,
        rows.iter()
            .filter(|r| r.a.is_some() && r.b.is_some())
            .count()
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn world_matches_a_naive_model(ops in proptest::collection::vec(op(), 1..120)) {
        let mut world = World::new();
        let mut rows = Vec::new();
        for op in &ops {
            apply(&mut world, &mut rows, op);
        }
        check(&mut world, &rows);
    }
}

fn bodies(world: &World) -> Vec<(Entity, Pos, Vel, Mass)> {
    world
        .iter_entities()
        .map(|e| {
            (
                e,
                *world.get::<Pos>(e).unwrap(),
                *world.get::<Vel>(e).unwrap(),
                *world.get::<Mass>(e).unwrap(),
            )
        })
        .collect()
}

#[test]
fn three_component_spawn_bench_builds_the_same_world_as_the_iterator() {
    let count = CHUNK_CAPACITY * 2 + 17;
    let mut plain = World::new();
    for i in 0..count {
        plain.spawn(cases::body(i)).unwrap();
    }
    let expected = bodies(&plain);
    for mut built in [
        cases::spawn_batch(count).unwrap(),
        cases::spawn_bulk(count).unwrap(),
    ] {
        assert_eq!(built.len(), count);
        assert!(bodies(&built) == expected, "another world");
        let sum = (count * (count - 1) / 2) as u64;
        assert_eq!(cases::total_mass(&mut built).unwrap(), sum);
    }
}

#[test]
fn bandwidth_case_moves_the_bytes_it_reports() {
    let count = CHUNK_CAPACITY * 2 + 2;
    let mut case = CopyCase::new(count);
    assert_eq!(UPDATE_BYTES, 72, "two columns read, one written");
    assert_eq!(case.bytes(), count * UPDATE_BYTES);
    // Every byte read and every byte written counts once, and no word starts with its final value.
    assert_eq!((case.from.len() + case.to.len()) * 8, case.bytes());
    assert!(case
        .from
        .iter()
        .zip(&case.to)
        .all(|(a, b)| a.to_bits() != b.to_bits()));
    let jobs = JobSystem::new(4).unwrap();
    cases::copy(&jobs, &mut case.parts());
    assert!(case.from == case.to, "some bytes were not moved");
}

fn all_move<T: Number + PartialEq>() {
    // Over two rounds of the spawn, with a chunk that is not full.
    let count = (1 << 20) + 5;
    let mut world = cases::movers::<T>(count).unwrap();
    assert_eq!(world.len(), count);
    let asked = cases::movers_bytes::<T>(count);
    let used = world.memory_report().total_bytes() as u64;
    assert!(used <= asked, "{used} bytes used, {asked} asked for");
    let dt = T::from(0.5);
    world
        .for_each_chunk::<(&mut Pos<T>, &Vel<T>)>(|_, (p, v)| cases::step(p, v, dt))
        .unwrap();
    let mut moved = 0;
    world
        .for_each::<(&Pos<T>,)>(|_, (p,)| {
            moved += usize::from(p.0 == [T::from(0.5), T::from(1.0), T::from(1.5)]);
        })
        .unwrap();
    assert_eq!(moved, count);
}

#[test]
fn every_mover_of_the_large_case_moves_and_fits_in_the_memory_it_asks_for() {
    all_move::<f64>();
    all_move::<f32>();
}

#[test]
fn the_large_case_is_refused_without_enough_free_memory() {
    let spare = cases::SPARE_BYTES;
    assert_eq!(cases::refusal(Some(100 + spare), 100), None);
    let short = cases::refusal(Some(99 + spare), 100).unwrap();
    assert!(short.contains("not run"), "{short}");
    assert!(cases::refusal(None, 100).is_some(), "unknown is not enough");
}
