//! Tests of `bulk`: the pass by chunks leaves the bits, the marks and the report of the pass that
//! walks the changed subtrees, at every thread count, and is taken only from its limits on.

use std::any::TypeId;

use atlas_ecs::{Entity, World, CHUNK_CAPACITY};
use atlas_jobs::{JobSystem, Perturbation};
use atlas_math::{Pcg32, Quat, Transform, Vec3};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};

use crate::bulk::{look, Look};
use crate::incremental_tests::would_cycle;
use crate::{
    propagate_if_changed, propagate_if_changed_on, BulkLimits, HierarchyCache, HierarchyReport,
    LocalTransform, Parent, WorldMatrix,
};

/// The pass by chunks whenever anything changed.
const ALWAYS: BulkLimits = BulkLimits {
    min_entities: 0,
    one_in: usize::MAX,
};

/// One, two, four and eight threads, and four that start from the last piece of the work.
fn pools() -> Vec<JobSystem> {
    let mut pools: Vec<JobSystem> = [1, 2, 4, 8]
        .into_iter()
        .map(|threads| JobSystem::new(threads).unwrap())
        .collect();
    pools.push(JobSystem::with_perturbation(4, Perturbation::Reverse).unwrap());
    pools
}

fn bits(world: &World, entity: Entity) -> Option<[u64; 16]> {
    let matrix = world.get::<WorldMatrix>(entity)?;
    Some(matrix.0.to_cols_array().map(f64::to_bits))
}

fn at(x: f64) -> LocalTransform {
    LocalTransform(Transform {
        translation: Vec3::new(x, 0.0, 0.0),
        ..Transform::default()
    })
}

/// Local transforms with turns about two axes, scales of every sort (even, uneven, mirrored,
/// flat) and, for `bad` from 1 to 3, a number that is not finite.
fn local(xyz: [i8; 3], turns: u8, scale: u8, bad: u8) -> LocalTransform {
    let [x, y, z] = xyz.map(|v| f64::from(v) * 1.1);
    let turn = f64::from(turns) * 0.7;
    let mut t = Transform {
        translation: Vec3::new(x, y, z),
        rotation: Quat::from_rotation_z(turn) * Quat::from_rotation_x(turn * 0.5),
        scale: match scale {
            0 => Vec3::new(1.0, 1.0, 1.0),
            1 => Vec3::new(2.0, 0.5, 1.5),
            2 => Vec3::new(-1.0, 1.0, 1.0),
            3 => Vec3::new(1.0, -0.3, -2.0),
            _ => Vec3::new(1.0, 0.0, 1.0),
        },
    };
    match bad {
        1 => t.translation.y = f64::NAN,
        2 => t.rotation = Quat::from_xyzw(0.0, f64::INFINITY, 0.0, 1.0),
        3 => t.scale.z = f64::NEG_INFINITY,
        _ => {}
    }
    LocalTransform(t)
}

/// One edit; indices pick from the entities made so far, dead ones too.
#[derive(Clone, Debug)]
enum Op {
    Spawn(Option<usize>, LocalTransform, u8),
    Set(usize, LocalTransform),
    MoveAll(i8),
    SetParent(usize, usize),
    RemoveParent(usize),
    Despawn(usize),
    RemoveLocal(usize),
    AddLocal(usize, LocalTransform),
    RemoveMatrix(usize),
    /// The component (transform, parent, matrix) and whether it is on.
    Enable(usize, u8, bool),
}

fn op() -> impl Strategy<Value = Op> {
    let one = 0_usize..24;
    let place = (
        proptest::array::uniform3(-2_i8..3),
        0_u8..4,
        0_u8..5,
        0_u8..24,
    )
        .prop_map(|(xyz, turns, scale, bad)| local(xyz, turns, scale, bad));
    prop_oneof![
        6 => (proptest::option::of(one.clone()), place.clone(), 0_u8..3)
            .prop_map(|(p, l, kind)| Op::Spawn(p, l, kind)),
        4 => (one.clone(), place.clone()).prop_map(|(i, l)| Op::Set(i, l)),
        3 => (-2_i8..3).prop_map(Op::MoveAll),
        4 => (one.clone(), one.clone()).prop_map(|(i, p)| Op::SetParent(i, p)),
        1 => one.clone().prop_map(Op::RemoveParent),
        2 => one.clone().prop_map(Op::Despawn),
        1 => one.clone().prop_map(Op::RemoveLocal),
        1 => (one.clone(), place).prop_map(|(i, l)| Op::AddLocal(i, l)),
        1 => one.clone().prop_map(Op::RemoveMatrix),
        1 => (one, 0_u8..3, any::<bool>()).prop_map(|(i, what, on)| Op::Enable(i, what, on)),
    ]
}

/// A world that gets the edits, what it made, and the cache of the pass it takes.
struct Side {
    world: World,
    made: Vec<Entity>,
    cache: HierarchyCache,
}

impl Side {
    fn new(limits: BulkLimits) -> Self {
        Self {
            world: World::new(),
            made: Vec::new(),
            cache: HierarchyCache::with_limits(limits),
        }
    }

    fn pick(&self, i: usize) -> Option<Entity> {
        (!self.made.is_empty()).then(|| self.made[i % self.made.len()])
    }

    fn apply(&mut self, op: &Op) {
        match *op {
            Op::Spawn(parent, local, kind) => {
                let parent = parent.and_then(|p| self.pick(p)).map(Parent);
                // The extra component gives the entity another archetype, so another chunk.
                let world = &mut self.world;
                let made = match (parent, kind) {
                    (Some(p), 0) => world.spawn((local, p)),
                    (Some(p), _) => world.spawn((local, p, kind)),
                    (None, 0) => world.spawn((local,)),
                    (None, _) => world.spawn((local, kind)),
                };
                self.made.push(made.unwrap());
            }
            Op::MoveAll(x) => self
                .world
                .for_each::<(&mut LocalTransform,)>(|_, (l,)| l.0.translation.x += f64::from(x))
                .unwrap(),
            Op::SetParent(i, p) => {
                if let (Some(e), Some(p)) = (self.pick(i), self.pick(p)) {
                    if self.world.is_alive(e) && !would_cycle(&self.world, e, p) {
                        self.world.insert(e, Parent(p));
                    }
                }
            }
            Op::Set(i, _)
            | Op::RemoveParent(i)
            | Op::Despawn(i)
            | Op::RemoveLocal(i)
            | Op::AddLocal(i, _)
            | Op::RemoveMatrix(i)
            | Op::Enable(i, ..) => {
                if let Some(e) = self.pick(i) {
                    self.edit(e, op);
                }
            }
        }
    }

    fn edit(&mut self, e: Entity, op: &Op) {
        let world = &mut self.world;
        match *op {
            Op::Set(_, local) => {
                if let Some(l) = world.get_mut::<LocalTransform>(e) {
                    *l = local;
                }
            }
            Op::AddLocal(_, local) => {
                world.insert(e, local);
            }
            Op::RemoveParent(_) => {
                world.remove::<Parent>(e);
            }
            Op::Despawn(_) => {
                world.despawn(e);
            }
            Op::RemoveLocal(_) => {
                world.remove::<LocalTransform>(e);
            }
            Op::RemoveMatrix(_) => {
                world.remove::<WorldMatrix>(e);
            }
            Op::Enable(_, 0, on) => {
                world.set_enabled::<LocalTransform>(e, on);
            }
            Op::Enable(_, 1, on) => {
                world.set_enabled::<Parent>(e, on);
            }
            Op::Enable(_, _, on) => {
                world.set_enabled::<WorldMatrix>(e, on);
            }
            _ => {}
        }
        // Turning a component on or off moves no change mark (L-scene-20), so neither pass
        // would see it: mark the chunk by hand.
        if matches!(op, Op::Enable(..)) {
            world.get_mut::<LocalTransform>(e);
        }
    }

    /// Every entity with the bits of its world matrix and the tick its chunk was marked at.
    fn state(&self) -> Vec<(Entity, Option<[u64; 16]>, Option<u64>)> {
        let id = TypeId::of::<WorldMatrix>();
        let mut all: Vec<_> = self
            .world
            .iter_entities()
            .map(|e| (e, bits(&self.world, e), self.world.changed_tick_id(e, id)))
            .collect();
        all.sort_unstable();
        all
    }
}

/// What both passes must say alike: the matrices written and the orphans. The pass by chunks may
/// look at more entities, so it may be deeper and name more of the refused ones.
fn agree(walked: Option<&HierarchyReport>, chunks: Option<&HierarchyReport>) -> bool {
    match (walked, chunks) {
        (None, None) => true,
        (Some(w), Some(c)) => {
            w.updated == c.updated
                && w.orphans == c.orphans
                && w.depth <= c.depth
                && w.non_finite.iter().all(|e| c.non_finite.contains(e))
        }
        _ => false,
    }
}

#[test]
fn the_pass_by_chunks_leaves_the_bits_and_marks_of_the_walk_after_any_edits() {
    let pools = pools();
    let batches = proptest::collection::vec(
        (proptest::collection::vec(op(), 0..8), any::<bool>()),
        1..12,
    );
    let config = Config {
        failure_persistence: None,
        ..Config::with_cases(256)
    };
    TestRunner::new(config)
        .run(&batches, |batches| {
            let mut walk = Side::new(BulkLimits::default());
            let mut chunks: Vec<Side> = pools.iter().map(|_| Side::new(ALWAYS)).collect();
            for (ops, advance) in &batches {
                for side in std::iter::once(&mut walk).chain(&mut chunks) {
                    for op in ops {
                        side.apply(op);
                    }
                    if *advance {
                        side.world.advance_tick();
                    }
                }
                let walked = propagate_if_changed(&mut walk.world, &mut walk.cache).unwrap();
                let want = walk.state();
                for (side, jobs) in chunks.iter_mut().zip(&pools) {
                    let report =
                        propagate_if_changed_on(&mut side.world, &mut side.cache, jobs).unwrap();
                    prop_assert!(
                        agree(walked.as_ref(), report.as_ref()),
                        "{walked:?} {report:?}"
                    );
                    prop_assert_eq!(&side.state(), &want);
                }
            }
            Ok(())
        })
        .unwrap();
}

/// A number below `below`.
fn draw(rng: &mut Pcg32, below: usize) -> usize {
    rng.next_u32() as usize % below
}

fn random_local(rng: &mut Pcg32) -> LocalTransform {
    let mut near = || draw(rng, 9) as i8 - 4;
    let xyz = [near(), near(), near()];
    let (turns, scale) = (draw(rng, 9) as u8, draw(rng, 4) as u8);
    local(xyz, turns, scale, draw(rng, 200) as u8)
}

/// The bits of every matrix after a tick, and its report.
type Tick = (Vec<Option<[u64; 16]>>, Option<HierarchyReport>);

/// Six ticks of a forest of `count` entities whose levels are far wider than one piece of work,
/// with edits drawn from `seed`, run by `pass`: the bits of every matrix and the report of each
/// tick.
fn forest(
    count: usize,
    limits: BulkLimits,
    mut pass: impl FnMut(&mut World, &mut HierarchyCache) -> Option<HierarchyReport>,
) -> Vec<Tick> {
    let mut rng = Pcg32::new(11, 5);
    let mut side = Side::new(limits);
    for i in 0..count {
        // A third are roots, the others hang anywhere above, so there are many levels.
        let parent = (i > 0 && draw(&mut rng, 3) > 0).then(|| draw(&mut rng, i));
        let place = random_local(&mut rng);
        side.apply(&Op::Spawn(parent, place, draw(&mut rng, 3) as u8));
    }
    let mut ticks = Vec::new();
    for tick in 0..6 {
        side.apply(&Op::MoveAll(tick));
        for _ in 0..40 {
            let (i, p) = (draw(&mut rng, count), draw(&mut rng, count));
            let place = random_local(&mut rng);
            side.apply(&match draw(&mut rng, 5) {
                0 => Op::SetParent(i, p),
                1 => Op::RemoveParent(i),
                2 => Op::Despawn(i),
                3 => Op::Spawn(Some(p), place, 0),
                _ => Op::Set(i, place),
            });
        }
        let report = pass(&mut side.world, &mut side.cache);
        let matrices = side.made.iter().map(|e| bits(&side.world, *e)).collect();
        ticks.push((matrices, report));
        side.world.advance_tick();
    }
    ticks
}

#[test]
fn a_wide_forest_has_the_same_bits_by_walk_and_by_chunks_at_every_thread_count() {
    let count = 3 * CHUNK_CAPACITY;
    let walk = forest(count, BulkLimits::default(), |world, cache| {
        propagate_if_changed(world, cache).unwrap()
    });
    let mut first: Option<Vec<Option<HierarchyReport>>> = None;
    for jobs in pools() {
        let chunks = forest(count, ALWAYS, |world, cache| {
            propagate_if_changed_on(world, cache, &jobs).unwrap()
        });
        for (tick, (want, got)) in walk.iter().zip(&chunks).enumerate() {
            assert!(
                want.0 == got.0,
                "tick {tick}, {} threads: another matrix",
                jobs.threads()
            );
            assert!(agree(want.1.as_ref(), got.1.as_ref()), "tick {tick}");
        }
        // The whole report is the same whatever the threads.
        let reports: Vec<_> = chunks.into_iter().map(|(_, report)| report).collect();
        assert_eq!(*first.get_or_insert_with(|| reports.clone()), reports);
    }
}

/// Runs the passes that follow a spawn, so the next change is the only one in sight.
fn settle(world: &mut World, cache: &mut HierarchyCache, jobs: &JobSystem) {
    for _ in 0..3 {
        propagate_if_changed_on(world, cache, jobs).unwrap();
        world.advance_tick();
    }
}

#[test]
fn a_chunk_whose_matrices_stay_is_not_marked() {
    let jobs = JobSystem::new(2).unwrap();
    let mut world = World::new();
    let still = world.spawn((at(1.0),)).unwrap();
    let moves = world.spawn((at(2.0), 1_u8)).unwrap();
    let below = world.spawn((at(3.0), Parent(still))).unwrap();
    let carried = world.spawn((at(4.0), Parent(moves), 1_u8)).unwrap();
    let mut cache = HierarchyCache::with_limits(ALWAYS);
    settle(&mut world, &mut cache, &jobs);
    // Every chunk is written, two of them with the value they have.
    world
        .for_each::<(&mut LocalTransform,)>(|e, (l,)| {
            if e == moves {
                l.0.translation.x = 7.0;
            }
        })
        .unwrap();
    let tick = world.tick();
    let report = propagate_if_changed_on(&mut world, &mut cache, &jobs)
        .unwrap()
        .unwrap();
    assert_eq!((report.updated, report.depth), (2, 1));
    let marked = |e| world.changed_tick_id(e, TypeId::of::<WorldMatrix>()) == Some(tick);
    assert!(marked(moves) && marked(carried));
    assert!(!marked(still) && !marked(below));
}

#[test]
fn children_are_not_looked_at_when_nothing_above_them_moved() {
    let jobs = JobSystem::new(2).unwrap();
    let mut world = World::new();
    let alone = world.spawn((at(1.0), 1_u8)).unwrap();
    let root = world.spawn((at(1.0),)).unwrap();
    let child = world.spawn((at(1.0), Parent(root))).unwrap();
    let mut cache = HierarchyCache::with_limits(ALWAYS);
    settle(&mut world, &mut cache, &jobs);
    world.get_mut::<LocalTransform>(alone).unwrap().0 = at(5.0).0;
    let report = propagate_if_changed_on(&mut world, &mut cache, &jobs)
        .unwrap()
        .unwrap();
    assert_eq!((report.updated, report.depth), (1, 0));
    world.advance_tick();
    world.advance_tick();
    // The chunk of the root is marked, not that of the child.
    world.get_mut::<LocalTransform>(root).unwrap().0 = at(9.0).0;
    let report = propagate_if_changed_on(&mut world, &mut cache, &jobs)
        .unwrap()
        .unwrap();
    assert_eq!((report.updated, report.depth), (2, 1));
    let x = world.get::<WorldMatrix>(child).unwrap().0.w_axis.x;
    assert_eq!(x.to_bits(), 10.0_f64.to_bits());
}

#[test]
fn a_cycle_is_the_coded_error_and_the_cache_keeps_its_limits() {
    let jobs = JobSystem::new(2).unwrap();
    let mut world = World::new();
    let top = world.spawn((at(1.0),)).unwrap();
    let below = world.spawn((at(1.0), Parent(top))).unwrap();
    let mut cache = HierarchyCache::with_limits(ALWAYS);
    settle(&mut world, &mut cache, &jobs);
    world.insert(top, Parent(below));
    let error = propagate_if_changed_on(&mut world, &mut cache, &jobs).unwrap_err();
    assert!(error.to_string().contains("SCENE-0001"), "{error}");
    world.remove::<Parent>(top);
    settle(&mut world, &mut cache, &jobs);
    assert_eq!(cache.limits(), ALWAYS);
    let x = world.get::<WorldMatrix>(below).unwrap().0.w_axis.x;
    assert_eq!(x.to_bits(), 2.0_f64.to_bits());
}

#[test]
fn the_pass_by_chunks_is_taken_from_its_limits_on() {
    let mut world = World::new();
    for _ in 0..4 {
        world.spawn((at(0.0),)).unwrap();
    }
    let marked = world.spawn((at(0.0), 1_u8)).unwrap();
    let other = world.spawn((at(0.0), 1_u8)).unwrap();
    world.set_tick(4);
    let limits = |min_entities, one_in| BulkLimits {
        min_entities,
        one_in,
    };
    let still = look(&mut world, limits(1, 3), 4, (6, 6)).unwrap();
    assert!(matches!(still, Look::Still));
    let gone = look(&mut world, limits(1, 3), 4, (7, 6)).unwrap();
    assert!(matches!(gone, Look::Few), "one left and nothing is marked");
    world.get_mut::<LocalTransform>(marked).unwrap();
    // Two of six entities sit in the marked chunk.
    let mut many = |limits| matches!(look(&mut world, limits, 4, (6, 6)).unwrap(), Look::Many);
    assert!(many(limits(6, 3)));
    assert!(!many(limits(7, 3)), "too few entities");
    assert!(!many(limits(6, 2)), "less than a half is marked");
    assert!(!many(limits(0, 0)), "zero turns it off");
    world.set_enabled::<LocalTransform>(other, false);
    let off = look(&mut world, ALWAYS, 4, (6, 6)).unwrap();
    assert!(matches!(off, Look::Few), "a disabled transform");
}

#[test]
fn a_warm_pass_keeps_its_buffers() {
    let jobs = JobSystem::new(2).unwrap();
    let mut world = World::new();
    let mut parent = world.spawn((at(0.0),)).unwrap();
    for i in 0..2_000 {
        let child = world.spawn((at(1.0), Parent(parent))).unwrap();
        if i % 100 == 0 {
            parent = child;
        }
    }
    let mut cache = HierarchyCache::with_limits(ALWAYS);
    settle(&mut world, &mut cache, &jobs);
    let rooms = |cache: &HierarchyCache| cache.table.order.room();
    assert!(rooms(&cache)[2] > 0, "the pass went by chunks");
    let mut warm = None;
    for _ in 0..4 {
        world
            .for_each::<(&mut LocalTransform,)>(|_, (l,)| l.0.translation.x += 1.0)
            .unwrap();
        propagate_if_changed_on(&mut world, &mut cache, &jobs).unwrap();
        world.advance_tick();
        assert_eq!(*warm.get_or_insert(rooms(&cache)), rooms(&cache));
    }
}

/// The scheduled system takes the pass by chunks in a scene above the limits: the run is the
/// same on one thread and on four, and what it leaves is what the full pass makes.
#[cfg(feature = "sim")]
#[test]
fn a_run_of_many_movers_is_the_same_at_every_thread_count() {
    let count = BulkLimits::default().min_entities + 10;
    let run = |threads: usize| {
        let mut sim = atlas_sim::Simulation::new(atlas_sim::SimConfig {
            seed: atlas_math::Seed::new(1),
            rate_hz: 60,
            threads,
        })
        .unwrap();
        let mut rng = Pcg32::new(3, 9);
        let mut made: Vec<Entity> = Vec::new();
        for i in 0..count {
            let place = random_local(&mut rng);
            made.push(if i % 4 == 3 {
                sim.world.spawn((place, Parent(made[i / 2]))).unwrap()
            } else {
                sim.world.spawn((place,)).unwrap()
            });
        }
        sim.add(atlas_sim::System::new("mover", |ctx| {
            ctx.world
                .for_each::<(&mut LocalTransform,)>(|_, (l,)| l.0.translation.x += 0.1)
        }));
        crate::add_propagation(&mut sim).unwrap();
        for _ in 0..4 {
            sim.step().unwrap();
        }
        let ran: Vec<_> = made.iter().map(|e| bits(&sim.world, *e)).collect();
        crate::propagate(&mut sim.world).unwrap();
        let full: Vec<_> = made.iter().map(|e| bits(&sim.world, *e)).collect();
        assert!(
            ran == full,
            "{threads} threads: not what the full pass makes"
        );
        ran
    };
    assert!(run(1) == run(4));
}
