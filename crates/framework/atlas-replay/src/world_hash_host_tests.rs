//! Tests of the world hash as a host uses it: one [`HashCache`] kept over restores, worlds put
//! over one another and ticks set back, and compared with [`hash_world`].

use std::any::Any;
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_core::Result;
use atlas_ecs::{Entity, World, CHUNK_CAPACITY};
use atlas_math::Pcg32;
use atlas_reflect::{Describe, Reflect, TypeInfo, TypeRegistry, Value};

use super::{
    build, check, random_edit, random_specs, registry, stats, warm_world, Hp, Mana, Pos, Secret,
};
use crate::{hash_world, HashCache, Recorder};

/// The same entities and components in a fresh world whose changes are all of the tick
/// `written` and whose clock is at `now`: what a restore makes.
fn copy(world: &World, written: u64, now: u64) -> World {
    let mut new = World::new();
    new.set_tick(written);
    let entities = new.restore_allocator(world.allocator_state()).unwrap();
    for e in entities {
        if let Some(c) = world.get::<Pos>(e) {
            new.insert(e, c.clone());
        }
        if let Some(c) = world.get::<Hp>(e) {
            new.insert(e, c.clone());
        }
        if let Some(c) = world.get::<Mana>(e) {
            new.insert(e, c.clone());
        }
        if let Some(c) = world.get::<Secret>(e) {
            new.insert(e, c.clone());
        }
        new.set_enabled::<Hp>(e, world.is_enabled::<Hp>(e) != Some(false));
        new.set_enabled::<Mana>(e, world.is_enabled::<Mana>(e) != Some(false));
    }
    new.set_tick(now);
    new
}

/// A world of two chunks and a half at tick 1, spawned at tick 0, with `value` in every `Hp`.
fn filled(value: u32) -> (World, Vec<Entity>) {
    let mut w = World::new();
    let rows = 2 * CHUNK_CAPACITY + CHUNK_CAPACITY / 2;
    let ids = w
        .spawn_batch((0..rows).map(|_| (Pos::default(), Hp { value })))
        .unwrap();
    w.advance_tick();
    (w, ids)
}

#[test]
fn a_restored_or_rewound_world_is_hashed_again() {
    let r = registry();
    // A restore assigned over the world, with the ticks of the one that was hashed.
    let (mut w, ids, mut cache) = warm_world(&r);
    let saved = copy(&w, 0, 1);
    let at_save = check(&mut cache, &w, &r, "before the save");
    w.get_mut::<Hp>(ids[0]).unwrap().value = 50;
    for _ in 0..3 {
        w.advance_tick();
        check(&mut cache, &w, &r, "after the write");
    }
    assert_eq!(cache.stats(), stats(0, 3));
    w = saved;
    w.set_tick(4);
    assert_eq!(check(&mut cache, &w, &r, "restored"), at_save);
    assert_eq!(
        cache.stats(),
        stats(3, 0),
        "nothing of the old world is used"
    );
    check(&mut cache, &w, &r, "settled");
    assert_eq!(
        cache.stats(),
        stats(0, 3),
        "the cache follows the new world"
    );

    // A tick set back, with a write there, and forward again.
    w.set_tick(0);
    w.get_mut::<Hp>(ids[0]).unwrap().value = 51;
    w.set_tick(4);
    assert_ne!(check(&mut cache, &w, &r, "rewound"), at_save);
    assert_eq!(cache.stats(), stats(3, 0));
}

#[test]
fn a_world_assigned_over_another_one_is_hashed_again() {
    let r = registry();
    let (mut w, _) = filled(1);
    let mut cache = HashCache::new();
    let one = check(&mut cache, &w, &r, "one");
    check(&mut cache, &w, &r, "one, settled");
    assert_eq!(cache.stats(), stats(0, 3));
    // The same entities, chunks, ticks and generation: only the values are others.
    let (mut other, _) = filled(2);
    assert_eq!(
        (w.tick(), w.generation()),
        (other.tick(), other.generation())
    );
    std::mem::swap(&mut w, &mut other);
    assert_ne!(check(&mut cache, &w, &r, "swapped"), one);
    assert_eq!(cache.stats(), stats(3, 0));
    w = other;
    assert_eq!(check(&mut cache, &w, &r, "and back"), one);
    assert_eq!(cache.stats(), stats(3, 0));
}

#[test]
fn a_write_at_an_old_tick_between_two_set_ticks_is_seen() {
    let r = registry();
    let (mut w, ids, mut cache) = warm_world(&r);
    let before = check(&mut cache, &w, &r, "before");
    // The write lands on the tick of the spawns, so the change ticks are the ones already read.
    w.set_tick(0);
    w.get_mut::<Hp>(ids[CHUNK_CAPACITY]).unwrap().value = 77;
    w.set_tick(1);
    assert_ne!(check(&mut cache, &w, &r, "back and forward"), before);
    // Only a step back costs a full hash: forward, or to the same tick, the chunks are kept.
    w.advance_tick();
    check(&mut cache, &w, &r, "settled");
    w.set_tick(2);
    w.set_tick(40);
    check(&mut cache, &w, &r, "forward");
    assert_eq!(cache.stats(), stats(0, 3));
}

#[test]
fn property_the_cache_equals_hash_world_after_edits_restores_and_set_ticks() {
    let r = registry();
    let (mut reused, mut hashes) = (0, 0);
    for seed in 0..80_u64 {
        let mut rng = Pcg32::new(seed, 29);
        let specs = random_specs(&mut rng, 40);
        let mut world = build(&specs, false, false);
        // A second living world, edited and swapped in, and a restore point.
        let mut other = copy(&world, 0, 0);
        let mut saved = copy(&world, 0, 0);
        let mut cache = HashCache::new();
        for step in 0..60 {
            // Few ticks, so restored and rewound ones meet the ticks the cache has read.
            let (written, now) = (u64::from(rng.next_u32() % 4), u64::from(rng.next_u32() % 6));
            match rng.next_u32() % 16 {
                0 => world = copy(&saved, written.min(now), now),
                1 => drop(world.replace(copy(&saved, written.min(now), now))),
                2 => std::mem::swap(&mut world, &mut other),
                3 => saved = copy(&world, 0, 0),
                4 | 5 => world.set_tick(now),
                6 => {
                    // A write at an old tick between two hashes, and the clock as it was.
                    let clock = world.tick();
                    world.set_tick(written);
                    random_edit(&mut world, &r, &mut rng);
                    world.set_tick(clock);
                }
                7 => cache.clear(),
                8..=11 => random_edit(&mut world, &r, &mut rng),
                _ => world.advance_tick(),
            }
            if !rng.next_u32().is_multiple_of(4) {
                check(&mut cache, &world, &r, &format!("seed {seed}, step {step}"));
                reused += cache.stats().reused;
                hashes += 1;
            }
        }
    }
    assert!(
        hashes > 3000 && reused > 1000,
        "{hashes} hashes, {reused} reused"
    );
}

/// A component that changes through a shared reference, which no change tick tells.
#[derive(Debug, Default)]
struct Gauge(AtomicU64);

impl Reflect for Gauge {
    fn to_value(&self) -> Value {
        Value::UInt(self.0.load(Ordering::Relaxed))
    }

    fn apply(&mut self, value: &Value) -> Result<()> {
        self.0.get_mut().apply(value)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl Describe for Gauge {
    fn type_info() -> TypeInfo {
        TypeInfo::new("Gauge", Vec::new())
    }
}

#[test]
fn a_change_the_cache_cannot_see_is_refused_by_the_compared_hash() {
    let mut r = TypeRegistry::new();
    r.register_component::<Gauge>().unwrap();
    let mut w = World::new();
    let e = w.spawn((Gauge::default(),)).unwrap();
    w.advance_tick();
    let mut cache = HashCache::new();
    let zero = cache.hash_compared(&w, &r).unwrap();
    assert_eq!(zero, hash_world(&w, &r));
    assert_eq!(cache.hash_compared(&w, &r).unwrap(), zero);
    assert_eq!(
        cache.stats(),
        stats(0, 1),
        "the compared hash is the cached one"
    );

    w.get::<Gauge>(e).unwrap().0.store(7, Ordering::Relaxed);
    assert_eq!(cache.hash(&w, &r), zero, "invisible to the cache alone");
    let error = cache.hash_compared(&w, &r).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-CORE-0007");
    let text = error.to_string();
    let full = hash_world(&w, &r);
    for part in ["tick 1", &format!("{zero:#018x}"), &format!("{full:#018x}")] {
        assert!(text.contains(part), "{part}: {text}");
    }
    // The cache starts again after it was caught.
    assert_eq!(cache.hash(&w, &r), full);
}

/// The cost of one recorded checkpoint with `hash_world`, with the cache and with the compared
/// cache, taken in turn over the same world.
/// `cargo test --release -p atlas-replay --lib -- --ignored --nocapture checkpoint_cost`
#[test]
#[ignore = "a measurement, run by hand"]
fn checkpoint_cost_of_a_small_and_a_large_world() {
    type Edit = fn(&mut World, &[Entity], usize);
    fn write(w: &mut World, e: Entity) {
        w.get_mut::<Pos>(e).unwrap().x += 1.0;
    }
    let edits: [(&str, Edit); 4] = [
        ("no change", |_, _, _| {}),
        ("1 percent in whole chunks", |w, ids, round| {
            let first = round * CHUNK_CAPACITY % ids.len();
            for e in ids[first..].iter().take(ids.len() / 100) {
                write(w, *e);
            }
        }),
        ("1 percent spread", |w, ids, _| {
            for e in ids.iter().step_by(100) {
                write(w, *e);
            }
        }),
        ("every entity", |w, ids, _| {
            for e in ids {
                write(w, *e);
            }
        }),
    ];
    let r = registry();
    for count in [300, 100_000] {
        for (name, edit) in edits {
            let mut w = World::new();
            let ids = w
                .spawn_bulk(
                    (0..count)
                        .map(|_| (Pos::default(), Hp::default()))
                        .collect(),
                )
                .unwrap();
            let (mut cache, mut compared) = (HashCache::new(), HashCache::new());
            let mut recorders = [(); 3].map(|()| Recorder::new(1, 64));
            let mut times = [(); 3].map(|()| Vec::new());
            for round in 0..210 {
                edit(&mut w, &ids, round);
                w.advance_tick();
                for turn in 0..3 {
                    let way = (turn + round) % 3;
                    let started = std::time::Instant::now();
                    let hash = match way {
                        0 => hash_world(&w, &r),
                        1 => cache.hash(&w, &r),
                        _ => compared.hash_compared(&w, &r).unwrap(),
                    };
                    recorders[way].checkpoint(w.tick(), hash).unwrap();
                    times[way].push(started.elapsed());
                }
            }
            let [full, cached, checked] = recorders.map(Recorder::finish);
            assert_eq!(full.checkpoints, cached.checkpoints);
            assert_eq!(full.checkpoints, checked.checkpoints);
            for (way, mut t) in ["hash_world", "cache", "compared"].iter().zip(times) {
                // The first rounds fill the cache and the processor's.
                t.drain(..10);
                t.sort_unstable();
                println!(
                    "{count} entities, {name}, {way}: fastest {:?}, median {:?}",
                    t[0],
                    t[t.len() / 2]
                );
            }
        }
    }
}
