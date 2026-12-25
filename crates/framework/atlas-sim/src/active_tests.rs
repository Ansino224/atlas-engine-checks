//! Tests of `active`.

use std::sync::{Arc, Mutex};

use atlas_ecs::{Entity, JobSystem, LevelWriter, SimLod, World, CHUNK_CAPACITY};
use atlas_math::Pcg32;
use atlas_reflect::{reflect, TypeRegistry};
use atlas_replay::hash_world;
use atlas_save::{capture_world, restore_world};

use super::{ActiveSet, Asleep};
use crate::{SimConfig, Simulation, System};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Walker {
    steps: u32,
}
reflect!(Walker { steps: u32 });

fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Walker>().unwrap();
    crate::register_components(&mut registry).unwrap();
    registry
}

fn walkers(n: u32) -> (World, Vec<Entity>) {
    let mut world = World::new();
    let ids = world
        .spawn_batch((0..n).map(|steps| (Walker { steps },)))
        .unwrap();
    (world, ids)
}

/// The world as a save gives it back.
fn saved(world: &World) -> World {
    let registry = registry();
    let bytes = capture_world(world, &registry, &[]).unwrap();
    restore_world("slot", &bytes, &registry, &[]).unwrap().world
}

fn listed(set: &ActiveSet) -> Vec<Entity> {
    set.iter().collect()
}

/// A simulation whose one system counts the steps of the active walkers and puts each to sleep
/// for 10 ticks after its third step; `ran` gets every tick a walker ran at.
fn resting(world: World, ran: &Arc<Mutex<Vec<u64>>>) -> Simulation {
    let config = SimConfig {
        threads: 1,
        ..SimConfig::default()
    };
    let mut sim = Simulation::new(config).unwrap();
    sim.world = world;
    let (ran, mut set) = (Arc::clone(ran), ActiveSet::of::<Walker>());
    sim.add(System::new("walk", move |ctx| {
        set.advance(ctx.world, ctx.tick);
        for entity in listed(&set) {
            let walker = ctx.world.get_mut::<Walker>(entity).unwrap();
            walker.steps += 1;
            if walker.steps == 3 {
                set.sleep(ctx.world, entity, Asleep::for_ticks(ctx.tick, 10));
            }
            ran.lock().unwrap().push(ctx.tick);
        }
        Ok(())
    }));
    sim
}

#[test]
fn sleep_survives_a_save_in_the_middle() {
    let registry = registry();
    let whole = Arc::new(Mutex::new(Vec::new()));
    let mut sim = resting(walkers(1).0, &whole);
    let mut hashes = Vec::new();
    for _ in 0..20 {
        sim.step().unwrap();
        hashes.push(hash_world(&sim.world, &registry));
    }
    // Three steps, asleep at tick 2 for 10 ticks, and on from tick 12.
    let expected: Vec<u64> = (0..3).chain(12..20).collect();
    assert_eq!(*whole.lock().unwrap(), expected);
    for at in [2, 3, 7, 12, 13] {
        // Loaded by another run, whose system starts with a new set, and by the same run.
        for same in [false, true] {
            let parts = Arc::new(Mutex::new(Vec::new()));
            let mut sim = resting(walkers(1).0, &parts);
            for _ in 0..at {
                sim.step().unwrap();
            }
            let (world, clock) = (saved(&sim.world), sim.clock());
            if same {
                for _ in 0..5 {
                    sim.step().unwrap();
                }
                let _ = sim.world.replace(world);
                parts.lock().unwrap().retain(|tick| *tick < at);
            } else {
                sim = resting(world, &parts);
            }
            sim.restore_clock(&clock).unwrap();
            for tick in at..20 {
                sim.step().unwrap();
                assert_eq!(
                    hash_world(&sim.world, &registry),
                    hashes[tick as usize],
                    "tick {tick} after a save at {at}, same run: {same}"
                );
            }
            assert_eq!(*parts.lock().unwrap(), expected, "a save at {at}");
        }
    }
}

#[test]
fn asleep_is_in_the_world_hash() {
    let types = registry();
    let (mut world, ids) = walkers(3);
    let mut without = TypeRegistry::new();
    without.register_component::<Walker>().unwrap();
    let awake = hash_world(&world, &types);
    assert_eq!(
        awake,
        hash_world(&world, &without),
        "a world where nobody sleeps hashes as before"
    );
    let mut set = ActiveSet::of::<Walker>();
    let mut seen = vec![awake];
    for until in [None, Some(0), Some(7), Some(8), Some(u64::MAX)] {
        assert!(set.sleep(&mut world, ids[1], Asleep { until }));
        let hash = hash_world(&world, &types);
        assert!(!seen.contains(&hash), "asleep until {until:?}");
        seen.push(hash);
        assert_eq!(hash_world(&saved(&world), &types), hash);
    }
    assert!(set.wake(&mut world, ids[1]));
    assert_eq!(hash_world(&world, &types), awake);
}

#[test]
fn the_active_index_is_rebuilt_from_components() {
    let (mut world, ids) = walkers(6);
    let other = world.spawn((1_u8,)).unwrap();
    let mut set = ActiveSet::of::<Walker>();
    set.refresh(&world);
    assert_eq!(listed(&set), ids, "an entity is active until it sleeps");
    set.sleep(&mut world, ids[1], Asleep { until: Some(4) });
    set.sleep(&mut world, ids[2], Asleep { until: None });
    set.sleep(&mut world, ids[4], Asleep { until: Some(9) });
    world.despawn(ids[5]);
    let mut world = saved(&world);
    let mut rebuilt = ActiveSet::of::<Walker>();
    rebuilt.refresh(&world);
    set.refresh(&world);
    for set in [&mut set, &mut rebuilt] {
        assert_eq!(listed(set), [ids[0], ids[3]]);
        assert_eq!((set.len(), set.next_wake(&world)), (2, Some(4)));
        assert!(!set.contains(other) && !set.contains(ids[5]) && !set.contains(ids[1]));
    }
    assert_eq!(rebuilt.advance(&mut world, 3), 0);
    assert_eq!(rebuilt.advance(&mut world, 4), 1);
    assert_eq!(listed(&rebuilt), [ids[0], ids[1], ids[3]]);
    assert_eq!(rebuilt.next_wake(&world), Some(9));
    assert!(!world.contains::<Asleep>(ids[1]));
}

/// The set as the components say it is, without an index.
fn expected(world: &World) -> (Vec<Entity>, Option<u64>) {
    let mut members: Vec<Entity> = world
        .iter_entities()
        .filter(|e| world.contains::<Walker>(*e))
        .collect();
    members.sort_unstable();
    let until = |e: &Entity| world.get::<Asleep>(*e).and_then(|a| a.until);
    let first = members.iter().filter_map(until).min();
    members.retain(|e| !world.contains::<Asleep>(*e));
    (members, first)
}

#[test]
fn a_kept_index_follows_whatever_happens_to_the_world() {
    let mut rng = Pcg32::new(11, 1);
    let (mut world, mut ids) = walkers(40);
    let (mut set, mut other) = (ActiveSet::of::<Walker>(), ActiveSet::of::<Walker>());
    let mut tick = 0;
    for step in 0..6000 {
        let entity = ids[(rng.next_u32() % (ids.len() as u32)) as usize];
        let until =
            [None, Some(tick + u64::from(rng.next_u32() % 6))][usize::from(rng.next_f64() < 0.75)];
        let op = rng.next_u32() % 20;
        match op {
            0..=3 => {
                let done = set.sleep(&mut world, entity, Asleep { until });
                assert_eq!(done, world.is_alive(entity));
            }
            4 => {
                let asleep = world.contains::<Asleep>(entity);
                assert_eq!(set.wake(&mut world, entity), asleep);
            }
            // The same without the set, as commands and other sets do.
            5 => _ = world.insert(entity, Asleep { until }),
            6 => _ = world.remove::<Asleep>(entity),
            7 => _ = other.sleep(&mut world, entity, Asleep { until }),
            8 => {
                if let Some(asleep) = world.get_mut::<Asleep>(entity) {
                    asleep.until = until;
                }
            }
            9 => _ = world.despawn(entity),
            10 | 11 => ids.push(world.spawn((Walker::default(),)).unwrap()),
            12 => ids.push(world.spawn((Walker::default(), Asleep { until })).unwrap()),
            13 => _ = world.remove::<Walker>(entity),
            14 => _ = world.insert(entity, Walker::default()),
            15 => {
                let level = SimLod::ALL[(rng.next_u32() % 5) as usize];
                _ = world.set_lod(&LevelWriter::claim(), entity, level);
            }
            16 if step % 7 == 0 => {
                let back = saved(&world);
                if step % 2 == 0 {
                    world = back;
                } else {
                    _ = world.replace(back);
                }
            }
            17 if step % 5 == 0 => {
                tick = tick.saturating_sub(3);
                world.set_tick(tick);
            }
            _ => {
                tick += 1;
                world.advance_tick();
                let due = |e: &&Entity| {
                    let until = world.get::<Asleep>(**e).and_then(|a| a.until);
                    world.contains::<Walker>(**e) && until.is_some_and(|until| until <= tick)
                };
                let mut asleep = ids.clone();
                asleep.sort_unstable();
                asleep.dedup();
                let due = asleep.iter().filter(due).count();
                assert_eq!(set.advance(&mut world, tick), due, "step {step}");
                assert!(set.next_wake(&world).is_none_or(|next| next > tick));
            }
        }
        if step % 3 == 0 {
            set.refresh(&world);
            let (active, first) = expected(&world);
            assert_eq!(listed(&set), active, "step {step}, operation {op}");
            assert_eq!((set.len(), set.next_wake(&world)), (active.len(), first));
            assert_eq!(set.is_empty(), active.is_empty());
        }
    }
}

#[test]
fn a_slot_used_again_leaves_nothing_of_the_one_that_slept() {
    let (mut world, ids) = walkers(2);
    let mut set = ActiveSet::of::<Walker>();
    set.sleep(&mut world, ids[0], Asleep { until: Some(1) });
    set.sleep(&mut world, ids[1], Asleep { until: Some(1) });
    world.despawn(ids[0]);
    world.despawn(ids[1]);
    let again = world.spawn((Walker::default(),)).unwrap();
    assert_eq!(again.index(), ids[1].index());
    assert_eq!(set.advance(&mut world, 1), 0, "nobody of before wakes");
    assert_eq!(listed(&set), [again]);
    assert!(set.contains(again) && !set.contains(ids[1]));
    assert_eq!(set.next_wake(&world), None);
    assert!(!set.sleep(&mut world, ids[1], Asleep { until: None }));
    assert!(!set.wake(&mut world, ids[1]));
    assert_eq!(listed(&set), [again]);
}

#[test]
fn an_entity_wakes_on_its_tick_and_not_before() {
    let (mut world, ids) = walkers(1);
    let mut set = ActiveSet::of::<Walker>();
    assert_eq!(Asleep::for_ticks(10, 4), Asleep { until: Some(14) });
    let never = Asleep::for_ticks(u64::MAX - 1, 5);
    assert_eq!(never.until, Some(u64::MAX), "no overflow");
    set.sleep(&mut world, ids[0], Asleep::for_ticks(10, 4));
    assert!(set.is_empty() && !set.contains(ids[0]));
    assert_eq!(set.next_wake(&world), Some(14));
    assert_eq!(set.advance(&mut world, 13), 0);
    assert!(set.is_empty());
    assert_eq!(set.advance(&mut world, 14), 1);
    assert!(set.contains(ids[0]));
    assert_eq!(set.next_wake(&world), None);
    // Asleep with no tick, only `wake` brings it back; the last sleep counts.
    set.sleep(&mut world, ids[0], Asleep::for_ticks(14, 1));
    set.sleep(&mut world, ids[0], Asleep { until: None });
    assert_eq!(set.advance(&mut world, u64::MAX), 0);
    assert!(set.wake(&mut world, ids[0]));
    assert!(!set.wake(&mut world, ids[0]), "already awake");
    assert_eq!(listed(&set), ids);
}

#[test]
fn a_set_leaves_the_sleep_of_other_entities_alone() {
    let (mut world, ids) = walkers(1);
    let other = world.spawn((1_u8,)).unwrap();
    let mut set = ActiveSet::of::<Walker>();
    set.sleep(&mut world, other, Asleep { until: Some(1) });
    assert_eq!(set.next_wake(&world), None);
    assert_eq!(listed(&set), ids);
    assert_eq!(set.advance(&mut world, 5), 0);
    assert!(world.contains::<Asleep>(other), "not a walker");
    assert!(set.wake(&mut world, other));
    assert_eq!(listed(&set), ids, "awake, and still not a walker");
    set.refresh(&world);
    assert_eq!(listed(&set), ids);
}

#[test]
fn the_index_is_the_same_on_any_number_of_threads() {
    let run = |threads: usize| {
        let (mut world, _) = walkers(3 * CHUNK_CAPACITY as u32);
        let jobs = JobSystem::new(threads).unwrap();
        let mut set = ActiveSet::of::<Walker>();
        let mut trace = Vec::new();
        for tick in 1..6 {
            world.advance_tick();
            let commands = world
                .par_for_each_chunk_commands::<(&Walker,)>(&jobs, |entities, _, commands| {
                    for entity in entities {
                        if u64::from(entity.index()) % 7 == tick {
                            commands.set_origin(*entity);
                            commands.insert(*entity, Asleep::for_ticks(tick, 2));
                        }
                    }
                })
                .unwrap();
            commands.apply(&mut world);
            let woken = set.advance(&mut world, tick);
            trace.push((woken, set.next_wake(&world), listed(&set)));
        }
        trace
    };
    let one = run(1);
    assert!(one.iter().any(|(woken, ..)| *woken > 0));
    for threads in [2, 4, 8] {
        assert_eq!(run(threads), one, "{threads} threads");
    }
}

/// What the level arbiter reads is state too: a save keeps a pin and a request not yet taken.
#[test]
fn a_pin_and_a_pending_request_survive_a_save() {
    use crate::{apply_fidelity, FidelityPolicy, LevelRequest, Pinned};
    let types = registry();
    let (mut world, ids) = walkers(2);
    let plain = hash_world(&world, &types);
    world.insert(ids[0], Pinned);
    let pinned = hash_world(&world, &types);
    world.insert(ids[1], LevelRequest(SimLod::Dormant));
    let asked = hash_world(&world, &types);
    assert!(plain != pinned && pinned != asked);
    let mut world = saved(&world);
    assert_eq!(hash_world(&world, &types), asked);
    let policy = FidelityPolicy::new(vec![], SimLod::Frozen, 0.0).unwrap();
    apply_fidelity(&mut world, &policy, &[(ids[0], 1.0)]);
    let levels = ids.iter().map(|e| world.lod_of(*e).unwrap());
    assert_eq!(
        levels.collect::<Vec<_>>(),
        [SimLod::Active, SimLod::Dormant]
    );
}

#[test]
fn a_value_that_is_no_pin_and_no_level_is_refused() {
    use crate::{LevelRequest, Pinned};
    use atlas_reflect::{Reflect, Value};
    let mut request = LevelRequest::default();
    assert!(request.apply(&Value::UInt(4)).is_ok());
    assert_eq!(request, LevelRequest(SimLod::Frozen));
    for bad in [Value::UInt(5), Value::UInt(u64::MAX), Value::Null] {
        assert!(request.apply(&bad).is_err());
    }
    assert_eq!(request, LevelRequest(SimLod::Frozen), "kept");
    assert!(Pinned.apply(&Value::Struct(vec![])).is_ok());
    let field = ("x".to_owned(), Value::Null);
    for bad in [Value::Struct(vec![field]), Value::Null] {
        assert!(Pinned.apply(&bad).is_err());
    }
}

/// What the index spares: a chunk nobody wrote is not read again, and the sleeps and wakes of the
/// set itself do not make it read the awake entities again.
#[test]
fn what_nobody_wrote_is_not_read_again() {
    let (mut world, ids) = walkers(130);
    let mut set = ActiveSet::of::<Walker>();
    set.sleep(&mut world, ids[0], Asleep { until: Some(9) });
    world.advance_tick();
    set.refresh(&world);
    assert_eq!(set.active.len(), 3, "a bit for each slot");
    let read = |set: &ActiveSet| set.asleep.iter().map(|c| c.read).collect::<Vec<_>>();
    assert_eq!(read(&set), [1]);
    for tick in 2..5 {
        world.advance_tick();
        assert_eq!(set.advance(&mut world, tick), 0);
        assert_eq!(read(&set), [1], "tick {tick}");
    }
    world.get_mut::<Asleep>(ids[0]).unwrap().until = Some(7);
    assert_eq!(set.next_wake(&world), Some(7));
    assert_eq!(read(&set), [world.tick()]);
    set.sleep(&mut world, ids[1], Asleep { until: None });
    assert!(set.is_of(&world));
    set.wake(&mut world, ids[1]);
    assert!(set.is_of(&world));
    world.despawn(ids[2]);
    assert!(!set.is_of(&world) && !set.is_of(&saved(&world)));
}
