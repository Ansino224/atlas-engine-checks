//! Tests of the level state in the world hash (EO-2): the level of each entity and the period of
//! each level decide which entities the next step runs, so they are part of the state.

use atlas_ecs::{LevelWriter, SimLod, World};
use atlas_jobs::JobSystem;

use super::{check, golden_world, registry, stats, warm_world, Hp, GOLDEN_V6};
use crate::{hash_world, hash_world_v4};

/// The golden world with its second entity at `Dormant`, by `reference/world_hash_v6.py`.
const DORMANT_V6: u64 = 0xca44_b14d_c587_7062;
/// The golden world with a period of 3 for `Simplified`, by the same reference.
const PERIOD_V6: u64 = 0x28c1_3b63_e31d_a421;

/// The golden world with these levels on its two entities.
fn with_levels(levels: [SimLod; 2]) -> World {
    let mut w = golden_world();
    let ids: Vec<_> = w.iter_entities().collect();
    for (id, lod) in ids.into_iter().zip(levels) {
        assert!(w.set_lod(&LevelWriter::claim(), id, lod));
    }
    w
}

#[test]
fn worlds_that_differ_only_in_level_hash_differently() {
    let r = registry();
    let mut seen = std::collections::BTreeSet::new();
    for first in SimLod::ALL {
        for second in SimLod::ALL {
            let w = with_levels([first, second]);
            assert!(seen.insert(hash_world(&w, &r)), "{first:?}, {second:?}");
            // The version 4 of old recordings goes on without them.
            assert_eq!(hash_world_v4(&w, &r), hash_world_v4(&golden_world(), &r));
        }
    }
    assert_eq!(seen.len(), SimLod::COUNT * SimLod::COUNT);
    let dormant = with_levels([SimLod::Active, SimLod::Dormant]);
    assert_eq!(hash_world(&dormant, &r), DORMANT_V6);
    let active = with_levels([SimLod::Active; 2]);
    assert_eq!(hash_world(&active, &r), GOLDEN_V6);
}

#[test]
fn worlds_that_differ_only_in_a_period_hash_differently() {
    let r = registry();
    let hash = |level, period| {
        let mut w = golden_world();
        w.set_lod_period(level, period).unwrap();
        hash_world(&w, &r)
    };
    assert_eq!(hash(SimLod::Simplified, 3), PERIOD_V6);
    let others = [
        PERIOD_V6,
        GOLDEN_V6,
        hash(SimLod::Statistical, 3),
        hash(SimLod::Dormant, 3),
        hash(SimLod::Dormant, 5),
    ];
    let distinct: std::collections::BTreeSet<u64> = others.into_iter().collect();
    assert_eq!(distinct.len(), others.len());
    assert_eq!(hash(SimLod::Simplified, 4), GOLDEN_V6, "the default one");
}

/// Rows of every level in chunks of their own, some without a component: the kept sums, the
/// threads and the plain pass give one value, and a new period needs no chunk read again.
#[test]
fn the_cache_and_the_threads_see_the_levels_and_the_periods() {
    let r = registry();
    let (mut w, ids, mut cache) = warm_world(&r);
    let bare = w.spawn((Hp { value: 1 },)).unwrap();
    assert!(w.remove::<Hp>(bare));
    let mut last = check(&mut cache, &w, &r, "all active");
    for (i, lod) in SimLod::ALL.into_iter().enumerate().skip(1) {
        for id in &ids[i * 10..i * 10 + 3] {
            assert!(w.set_lod(&LevelWriter::claim(), *id, lod));
        }
        assert!(w.set_lod(&LevelWriter::claim(), bare, lod));
        let now = check(&mut cache, &w, &r, "a level");
        assert_ne!(now, last, "{lod:?}");
        last = now;
        w.advance_tick();
    }
    let jobs = JobSystem::new(3).unwrap();
    assert_eq!(
        super::super::hash_world_from(Some((&jobs, 0)), &w, &r),
        last
    );
    let (mut w, _, mut cache) = warm_world(&r);
    let before = check(&mut cache, &w, &r, "before");
    w.set_lod_period(SimLod::Dormant, 7).unwrap();
    assert_ne!(check(&mut cache, &w, &r, "a period"), before);
    assert_eq!(cache.stats(), stats(0, 3));
}
