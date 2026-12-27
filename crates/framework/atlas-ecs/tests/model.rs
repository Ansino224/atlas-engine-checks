//! Property tests: the world behaves like a naive model under random operations. Also the cases of
//! the `ecs` bench: they build and move what they say.
#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_ecs::{Entity, LevelWriter, SimLod, World, CHUNK_CAPACITY};
use atlas_jobs::JobSystem;
use proptest::prelude::*;

#[path = "../benches/cases/mod.rs"]
mod cases;

use cases::{CopyCase, Mass, Mover, Number, Plain, Pos, Vel, VelF32, UPDATE_BYTES};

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
                assert!(world.set_lod(&LevelWriter::claim(), rows[i].entity, SimLod::ALL[l]));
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

fn all_move<M: Mover>() {
    let count = MANY;
    let mut world = cases::movers::<M>(count).unwrap();
    assert_eq!(world.len(), count);
    let asked = cases::movers_bytes::<M>(count);
    let used = world.memory_report().total_bytes();
    assert!(used <= asked, "{used} bytes used, {asked} asked for");
    cases::move_world::<M>(&mut world, &JobSystem::new(4).unwrap(), dt::<M>(0.5)).unwrap();
    let places = places::<M>(&mut world);
    assert_eq!(places.len(), count);
    for (i, place) in places.into_iter().enumerate() {
        assert_eq!(place, bits(&Pos([i as f64 + 0.5, 1.0, 1.5])));
    }
}

fn dt<M: Mover>(seconds: f32) -> M::Place {
    <M::Place as From<f32>>::from(seconds)
}

/// A place as the bits of three `f64`: equal only when it is the same place.
fn bits<T: Number>(place: &Pos<T>) -> [u64; 3] {
    place.0.map(|x| Into::<f64>::into(x).to_bits())
}

/// The place of every entity, in the order they were spawned.
fn places<M: Mover>(world: &mut World) -> Vec<[u64; 3]> {
    let mut places = Vec::new();
    world
        .for_each::<(&Pos<M::Place>,)>(|_, (p,)| places.push(bits(p)))
        .unwrap();
    places
}

/// Movers of the cases: over two rounds of the spawn, the last chunk not full, and the last places
/// so far from the origin that an `f32` loses the steps of [`after_three_steps`].
const MANY: usize = (1 << 20) + 5;

/// The places after three steps of a 64th of a second.
fn after_three_steps<M: Mover>(threads: usize) -> Vec<[u64; 3]> {
    let jobs = JobSystem::new(threads).unwrap();
    let mut world = cases::movers::<M>(MANY).unwrap();
    for _ in 0..3 {
        cases::move_world::<M>(&mut world, &jobs, dt::<M>(1.0 / 64.0)).unwrap();
    }
    places::<M>(&mut world)
}

fn plain_equals_engine<M: Mover>() {
    let engine = after_three_steps::<M>(1);
    for threads in [1, 4, 12] {
        assert!(
            after_three_steps::<M>(threads) == engine,
            "the engine on {threads} threads"
        );
        let jobs = JobSystem::new(threads).unwrap();
        let mut plain = Plain::<M>::new(MANY);
        let mut parts = plain.parts();
        for _ in 0..3 {
            cases::move_plain::<M>(&mut parts, &jobs, dt::<M>(1.0 / 64.0));
        }
        let plain: Vec<[u64; 3]> = plain.pos.iter().map(bits).collect();
        assert!(plain == engine, "plain arrays on {threads} threads");
    }
}

#[test]
fn the_plain_case_moves_the_same_bodies_as_the_engine() {
    plain_equals_engine::<f64>();
    plain_equals_engine::<f32>();
    plain_equals_engine::<VelF32>();
}

#[test]
fn a_velocity_in_f32_moves_a_place_in_f64() {
    assert_eq!(cases::step_bytes::<f64>(1), UPDATE_BYTES);
    assert_eq!(cases::step_bytes::<VelF32>(1), 60);
    assert_eq!(cases::step_bytes::<f32>(1), 36);
    let exact = after_three_steps::<f64>(1);
    let last = (MANY - 1) as f64 + 3.0 / 64.0;
    assert_eq!(exact[MANY - 1][0], last.to_bits());
    assert!(after_three_steps::<VelF32>(1) == exact, "a place moved");
    assert!(after_three_steps::<f32>(1) != exact, "f32 cannot tell them");
}

#[test]
fn every_mover_of_the_large_case_moves_and_fits_in_the_memory_it_asks_for() {
    all_move::<f64>();
    all_move::<f32>();
    all_move::<VelF32>();
}

#[test]
fn the_large_case_is_refused_without_enough_free_memory() {
    let spare = cases::SPARE_BYTES;
    assert_eq!(cases::refusal(Some(100 + spare), 100), None);
    let short = cases::refusal(Some(99 + spare), 100).unwrap();
    assert!(short.contains("not run"), "{short}");
    assert!(cases::refusal(None, 100).is_some(), "unknown is not enough");
}
