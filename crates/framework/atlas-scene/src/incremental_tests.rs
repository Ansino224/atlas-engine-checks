//! Tests of `incremental`: the updates of `propagate_if_changed` give exactly the matrices of the
//! full pass, and touch only what changed.

#![expect(
    clippy::float_cmp,
    reason = "the compared values are sums of small integers, exact in f64"
)]

use atlas_ecs::{Entity, World};
use atlas_math::{Quat, Transform, Vec3};
use proptest::prelude::*;

use crate::{
    propagate, propagate_if_changed, HierarchyCache, HierarchyReport, LocalTransform, Parent,
    WorldMatrix,
};

fn at(x: f64, y: f64, z: f64) -> LocalTransform {
    LocalTransform(Transform {
        translation: Vec3::new(x, y, z),
        ..Transform::default()
    })
}

fn x_of(world: &World, entity: Entity) -> f64 {
    world
        .get::<WorldMatrix>(entity)
        .unwrap()
        .0
        .transform_point3(Vec3::ZERO)
        .x
}

/// Runs the incremental pass until the first call and the move that adds the matrices are behind,
/// then moves on one tick so that the next change is the only one in sight.
fn settle(world: &mut World, cache: &mut HierarchyCache) {
    for _ in 0..3 {
        let _ = propagate_if_changed(world, cache).unwrap();
        world.advance_tick();
    }
}

/// Three chains `root - mid - leaf`, settled.
fn chains() -> (World, HierarchyCache, Vec<[Entity; 3]>) {
    let mut world = World::new();
    let mut all = Vec::new();
    for k in 0..3 {
        let base = f64::from(k) * 100.0;
        let root = world.spawn((at(base, 0.0, 0.0),)).unwrap();
        let mid = world.spawn((at(1.0, 0.0, 0.0), Parent(root))).unwrap();
        let leaf = world.spawn((at(1.0, 0.0, 0.0), Parent(mid))).unwrap();
        all.push([root, mid, leaf]);
    }
    let mut cache = HierarchyCache::default();
    settle(&mut world, &mut cache);
    (world, cache, all)
}

fn run(world: &mut World, cache: &mut HierarchyCache) -> HierarchyReport {
    propagate_if_changed(world, cache)
        .unwrap()
        .expect("something changed")
}

#[test]
fn a_moved_entity_recomputes_only_its_own_subtree() {
    let (mut world, mut cache, chains) = chains();
    world
        .get_mut::<LocalTransform>(chains[1][1])
        .unwrap()
        .0
        .translation
        .x = 5.0;
    let report = run(&mut world, &mut cache);
    // The middle entity and its leaf: not the other chains, not the root above.
    assert_eq!(report.updated, 2);
    assert_eq!(x_of(&world, chains[1][1]), 105.0);
    assert_eq!(x_of(&world, chains[1][2]), 106.0);
    assert_eq!(x_of(&world, chains[0][2]), 2.0);
    assert_eq!(report.depth, 2);
}

#[test]
fn a_write_that_leaves_the_value_alone_updates_no_matrix() {
    let (mut world, mut cache, chains) = chains();
    world
        .get_mut::<LocalTransform>(chains[0][0])
        .unwrap()
        .0
        .translation
        .x = 0.0;
    let report = run(&mut world, &mut cache);
    assert_eq!(report.updated, 0);
}

#[test]
fn negative_zero_is_a_change() {
    // `0.0 == -0.0`, but the full pass would write `-0.0`: the comparison is by bits.
    let mut world = World::new();
    let root = world.spawn((at(0.0, 0.0, 0.0),)).unwrap();
    let child = world.spawn((at(0.0, 0.0, 0.0), Parent(root))).unwrap();
    let mut cache = HierarchyCache::default();
    settle(&mut world, &mut cache);
    world
        .get_mut::<LocalTransform>(root)
        .unwrap()
        .0
        .translation
        .x = -0.0;
    let report = run(&mut world, &mut cache);
    assert!(report.updated >= 1);
    let kept = world.get::<WorldMatrix>(child).unwrap().0;
    propagate(&mut world).unwrap();
    assert_eq!(
        kept.to_cols_array().map(f64::to_bits),
        world
            .get::<WorldMatrix>(child)
            .unwrap()
            .0
            .to_cols_array()
            .map(f64::to_bits)
    );
}

#[test]
fn moving_a_subtree_to_another_parent_places_it_there() {
    let (mut world, mut cache, chains) = chains();
    world.get_mut::<Parent>(chains[0][1]).unwrap().0 = chains[2][2];
    let report = run(&mut world, &mut cache);
    assert_eq!(x_of(&world, chains[0][1]), 202.0 + 1.0);
    assert_eq!(x_of(&world, chains[0][2]), 204.0);
    assert_eq!(report.updated, 2);
    assert!(report.orphans.is_empty());
}

#[test]
fn a_despawned_parent_orphans_its_children_in_an_incremental_pass() {
    let (mut world, mut cache, chains) = chains();
    world.despawn(chains[1][0]);
    let report = run(&mut world, &mut cache);
    assert_eq!(report.orphans, [chains[1][1]]);
    assert_eq!(x_of(&world, chains[1][1]), 1.0);
    assert_eq!(x_of(&world, chains[1][2]), 2.0);
    assert_eq!(report.updated, 2);
}

#[test]
fn a_despawn_balanced_by_a_spawn_elsewhere_is_not_missed() {
    // The count of placed entities stays the same and the despawned slot is not reused: only the
    // count of arrivals against the count tells that somebody left.
    let mut world = World::new();
    let bare = world.spawn((1_u8,)).unwrap();
    let parent = world.spawn((at(50.0, 0.0, 0.0),)).unwrap();
    let child = world.spawn((at(1.0, 0.0, 0.0), Parent(parent))).unwrap();
    let mut cache = HierarchyCache::default();
    settle(&mut world, &mut cache);
    world.despawn(parent);
    world.despawn(bare); // freed last, so the spawn below takes this slot, not the parent's
    let newcomer = world.spawn((at(7.0, 0.0, 0.0), 2_u16)).unwrap();
    assert_eq!(newcomer.index(), bare.index());
    let report = run(&mut world, &mut cache);
    assert_eq!(report.orphans, [child]);
    assert_eq!(x_of(&world, child), 1.0);
    assert_eq!(x_of(&world, newcomer), 7.0);
    // The child and the newcomer only: the departure was found without a full pass (which would
    // have written the matrices of every entity, `updated` counting those that changed).
    assert_eq!(report.updated, 2);
}

#[test]
fn a_parent_slot_taken_by_a_stranger_does_not_adopt_the_child() {
    let mut world = World::new();
    let parent = world.spawn((at(50.0, 0.0, 0.0),)).unwrap();
    let child = world.spawn((at(1.0, 0.0, 0.0), Parent(parent))).unwrap();
    let mut cache = HierarchyCache::default();
    settle(&mut world, &mut cache);
    world.despawn(parent);
    let stranger = world.spawn((at(500.0, 0.0, 0.0),)).unwrap();
    assert_eq!(stranger.index(), parent.index());
    let report = run(&mut world, &mut cache);
    assert_eq!(report.orphans, [child]);
    assert_eq!(x_of(&world, child), 1.0);
    assert_eq!(x_of(&world, stranger), 500.0);
    // The orphan is a root (level 0): the stranger's slot does not make it a child.
    assert_eq!((report.updated, report.depth), (2, 0));
}

#[test]
fn a_parent_that_loses_its_transform_makes_its_child_an_orphan_and_gaining_it_back_heals() {
    let (mut world, mut cache, chains) = chains();
    world.remove::<LocalTransform>(chains[0][0]);
    let report = run(&mut world, &mut cache);
    assert_eq!(report.orphans, [chains[0][1]]);
    assert_eq!(x_of(&world, chains[0][2]), 2.0);
    world.advance_tick();
    world.insert(chains[0][0], at(9.0, 0.0, 0.0));
    let report = run(&mut world, &mut cache);
    assert!(report.orphans.is_empty());
    assert_eq!(x_of(&world, chains[0][2]), 11.0);
}

#[test]
fn a_cycle_made_by_an_edit_is_the_coded_error_and_the_cache_recovers() {
    let (mut world, mut cache, chains) = chains();
    world.insert(chains[0][0], Parent(chains[0][2]));
    let error = propagate_if_changed(&mut world, &mut cache)
        .unwrap_err()
        .to_string();
    assert!(error.contains("SCENE-0001"), "{error}");
    world.advance_tick();
    world.remove::<Parent>(chains[0][0]);
    let report = run(&mut world, &mut cache);
    assert!(report.orphans.is_empty());
    assert_eq!(x_of(&world, chains[0][2]), 2.0);
}

#[test]
fn spawning_many_into_a_settled_scene_places_them_all() {
    let (mut world, mut cache, chains) = chains();
    let mut added = Vec::new();
    for k in 0..10 {
        added.push(
            world
                .spawn((at(f64::from(k), 0.0, 0.0), Parent(chains[2][2])))
                .unwrap(),
        );
    }
    let report = run(&mut world, &mut cache);
    assert_eq!(report.updated, 10);
    for (k, e) in added.iter().enumerate() {
        assert_eq!(x_of(&world, *e), 202.0 + k as f64);
    }
}

#[test]
fn child_lists_stay_whole_through_reparenting_despawns_and_slot_reuse() {
    let mut world = World::new();
    // Another set of components puts the parent in a chunk of its own: when only it changes, the
    // children are reached by the walk down, not because their chunk was marked.
    let parent = world.spawn((at(0.0, 0.0, 0.0), 1_u8)).unwrap();
    let other = world.spawn((at(1000.0, 0.0, 0.0), 1_u8)).unwrap();
    let kids: Vec<Entity> = (0..5)
        .map(|k| {
            world
                .spawn((at(f64::from(k + 1), 0.0, 0.0), Parent(parent)))
                .unwrap()
        })
        .collect();
    let mut cache = HierarchyCache::default();
    settle(&mut world, &mut cache);
    // Take children out of the middle of the list, one by relinking and one by despawning whose
    // slot a newcomer under another parent then takes.
    world.insert(kids[2], Parent(other));
    world.despawn(kids[1]);
    let newcomer = world.spawn((at(1.0, 0.0, 0.0), Parent(other))).unwrap();
    assert_eq!(newcomer.index(), kids[1].index());
    // Let the marks of these edits age (a mark is seen again until a later pass has run).
    settle(&mut world, &mut cache);
    world
        .get_mut::<LocalTransform>(parent)
        .unwrap()
        .0
        .translation
        .x = 50.0;
    let report = run(&mut world, &mut cache);
    // The three children that stayed, and nothing else.
    assert_eq!(report.updated, 4);
    for k in [0, 3, 4] {
        assert_eq!(x_of(&world, kids[k]), 50.0 + (k + 1) as f64, "child {k}");
    }
    assert_eq!(x_of(&world, kids[2]), 1003.0);
    assert_eq!(x_of(&world, newcomer), 1001.0);
}

#[test]
fn seeds_are_computed_parents_first_so_each_matrix_is_written_once() {
    // The leaf is created first, so it comes first in every storage order and in the sorted list
    // of touched entities; the root and the leaf change together.
    let mut world = World::new();
    let leaf = world.spawn((at(1.0, 0.0, 0.0),)).unwrap();
    let mid = world.spawn((at(1.0, 0.0, 0.0),)).unwrap();
    let root = world.spawn((at(0.0, 0.0, 0.0),)).unwrap();
    world.insert(leaf, Parent(mid));
    world.insert(mid, Parent(root));
    let mut cache = HierarchyCache::default();
    settle(&mut world, &mut cache);
    world
        .get_mut::<LocalTransform>(root)
        .unwrap()
        .0
        .translation
        .x = 10.0;
    world
        .get_mut::<LocalTransform>(leaf)
        .unwrap()
        .0
        .translation
        .x = 5.0;
    let report = run(&mut world, &mut cache);
    assert_eq!(report.updated, 3);
    assert_eq!(x_of(&world, leaf), 16.0);
}

#[test]
fn a_parent_turned_off_makes_a_root_and_turned_on_again_a_child() {
    let (mut world, mut cache, chains) = chains();
    let [_, mid, leaf] = chains[1];
    assert!(world.set_enabled::<Parent>(mid, false));
    let report = run(&mut world, &mut cache);
    assert_eq!((x_of(&world, mid), x_of(&world, leaf)), (1.0, 2.0));
    assert_eq!((report.updated, report.orphans), (2, Vec::new()));
    world.advance_tick();
    world.advance_tick();
    assert!(world.set_enabled::<Parent>(mid, true));
    assert_eq!(run(&mut world, &mut cache).updated, 2);
    assert_eq!((x_of(&world, mid), x_of(&world, leaf)), (101.0, 102.0));
}

#[test]
fn a_transform_turned_off_while_another_is_turned_on_is_seen() {
    // The number of placed entities stays, so only the marks tell.
    let (mut world, mut cache, chains) = chains();
    let (first, second) = (chains[0], chains[1]);
    assert!(world.set_enabled::<LocalTransform>(first[0], false));
    assert_eq!(run(&mut world, &mut cache).orphans, [first[1]]);
    world.advance_tick();
    assert!(world.set_enabled::<LocalTransform>(first[0], true));
    assert!(world.set_enabled::<LocalTransform>(second[0], false));
    assert_eq!(run(&mut world, &mut cache).orphans, [second[1]]);
    assert_eq!(x_of(&world, second[2]), 2.0);
}

/// One edit of a random sequence. Indices pick from the entities created so far (dead ones too).
#[derive(Clone, Debug)]
enum Op {
    Spawn(Option<usize>, [i8; 3], u8, u8),
    SpawnBare,
    SetLocal(usize, [i8; 3], u8),
    SetParent(usize, usize),
    RemoveParent(usize),
    Despawn(usize),
    RemoveLocal(usize),
    AddLocal(usize, [i8; 3], u8),
    /// The transform (`true`) or the parent, and whether it is on.
    Enable(usize, bool, bool),
}

fn op() -> impl Strategy<Value = Op> {
    let xyz = proptest::array::uniform3(-2_i8..3);
    let turn = 0_u8..4;
    prop_oneof![
        3 => (proptest::option::of(0_usize..16), xyz.clone(), turn.clone(), 0_u8..3)
            .prop_map(|(p, t, r, k)| Op::Spawn(p, t, r, k)),
        1 => Just(Op::SpawnBare),
        4 => (0_usize..16, xyz.clone(), turn.clone()).prop_map(|(i, t, r)| Op::SetLocal(i, t, r)),
        3 => (0_usize..16, 0_usize..16).prop_map(|(i, p)| Op::SetParent(i, p)),
        1 => (0_usize..16).prop_map(Op::RemoveParent),
        2 => (0_usize..16).prop_map(Op::Despawn),
        1 => (0_usize..16).prop_map(Op::RemoveLocal),
        1 => (0_usize..16, xyz, turn).prop_map(|(i, t, r)| Op::AddLocal(i, t, r)),
        2 => (0_usize..16, any::<bool>(), any::<bool>())
            .prop_map(|(i, transform, on)| Op::Enable(i, transform, on)),
    ]
}

fn local_of(t: [i8; 3], turns: u8) -> LocalTransform {
    LocalTransform(Transform {
        translation: Vec3::new(f64::from(t[0]), f64::from(t[1]), f64::from(t[2])),
        rotation: Quat::from_rotation_z(f64::from(turns) * std::f64::consts::FRAC_PI_2),
        scale: Vec3::new(1.0 + f64::from(turns % 2), 1.0, 1.0),
    })
}

/// Whether linking `child` below `parent` would close a cycle in the links as written (a
/// conservative test: links through entities without a transform count too).
pub(crate) fn would_cycle(world: &World, child: Entity, parent: Entity) -> bool {
    let mut at = parent;
    for _ in 0..1000 {
        if at == child {
            return true;
        }
        match world.get::<Parent>(at) {
            Some(next) => at = next.0,
            None => return false,
        }
    }
    true
}

fn apply(world: &mut World, pool: &mut Vec<Entity>, op: &Op) {
    let pick = |i: usize, pool: &Vec<Entity>| (!pool.is_empty()).then(|| pool[i % pool.len()]);
    match *op {
        Op::Spawn(parent, t, r, kind) => {
            let parent = parent.and_then(|p| pick(p, pool));
            let local = local_of(t, r);
            // The extra component only gives the entity another archetype, hence another chunk.
            let e = match (parent, kind) {
                (Some(p), 0) => world.spawn((local, Parent(p))),
                (Some(p), 1) => world.spawn((local, Parent(p), 1_u8)),
                (Some(p), _) => world.spawn((local, Parent(p), 1_u16)),
                (None, 0) => world.spawn((local,)),
                (None, 1) => world.spawn((local, 1_u8)),
                (None, _) => world.spawn((local, 1_u16)),
            }
            .unwrap();
            pool.push(e);
        }
        Op::SpawnBare => pool.push(world.spawn((0_u32,)).unwrap()),
        Op::SetLocal(i, t, r) => {
            if let Some(e) = pick(i, pool) {
                if let Some(l) = world.get_mut::<LocalTransform>(e) {
                    *l = local_of(t, r);
                }
            }
        }
        Op::SetParent(i, p) => {
            if let (Some(e), Some(p)) = (pick(i, pool), pick(p, pool)) {
                if world.is_alive(e) && !would_cycle(world, e, p) {
                    world.insert(e, Parent(p));
                }
            }
        }
        Op::RemoveParent(i) => {
            if let Some(e) = pick(i, pool) {
                world.remove::<Parent>(e);
            }
        }
        Op::Despawn(i) => {
            if let Some(e) = pick(i, pool) {
                world.despawn(e);
            }
        }
        Op::RemoveLocal(i) => {
            if let Some(e) = pick(i, pool) {
                world.remove::<LocalTransform>(e);
            }
        }
        Op::AddLocal(i, t, r) => {
            if let Some(e) = pick(i, pool) {
                world.insert(e, local_of(t, r));
            }
        }
        Op::Enable(i, transform, on) => {
            if let Some(e) = pick(i, pool) {
                if transform {
                    world.set_enabled::<LocalTransform>(e, on);
                } else {
                    world.set_enabled::<Parent>(e, on);
                }
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// After every batch of random edits, the incremental pass leaves exactly the matrices (bit
    /// for bit) and the orphans that the full pass computes from the same world.
    #[test]
    fn incremental_equals_the_full_pass_after_any_edits(
        batches in proptest::collection::vec(
            (proptest::collection::vec(op(), 0..6), any::<bool>()),
            1..14,
        ),
    ) {
        let mut world = World::new();
        let mut cache = HierarchyCache::default();
        let mut pool: Vec<Entity> = Vec::new();
        for (ops, advance) in &batches {
            for o in ops {
                apply(&mut world, &mut pool, o);
            }
            if *advance {
                world.advance_tick();
            }
            let incremental = propagate_if_changed(&mut world, &mut cache).unwrap();
            let mut seen: Vec<(Entity, [u64; 16])> = Vec::new();
            world
                .for_each::<(&LocalTransform, &WorldMatrix)>(|e, (_, m)| {
                    seen.push((e, m.0.to_cols_array().map(f64::to_bits)));
                })
                .unwrap();
            let full = propagate(&mut world).unwrap();
            prop_assert_eq!(seen.len(), full.updated, "every placed entity has a matrix");
            for (e, bits) in seen {
                let want = world.get::<WorldMatrix>(e).unwrap().0.to_cols_array().map(f64::to_bits);
                prop_assert_eq!(bits, want);
            }
            if let Some(report) = incremental {
                prop_assert_eq!(report.orphans, full.orphans);
            }
        }
    }
}
