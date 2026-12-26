//! Tests of `fidelity`.

use atlas_ecs::{Commands, Entity, SimLod, World};
use atlas_math::{Real, Vec3};
use atlas_reflect::{reflect, TypeRegistry};
use atlas_replay::hash_world;
use atlas_save::{capture_world, restore_world};

use super::{
    add_world_steps, apply_fidelity, request_level, steps_since_turn, update_fidelity,
    FidelityPolicy, LastTurn, LevelRequest, Pinned, Position,
};
use crate::{ActiveSet, Asleep, SimConfig, SimContext, Simulation, System, SystemGroup};

fn policy(hysteresis: Real) -> FidelityPolicy {
    FidelityPolicy::new(
        vec![
            (10.0, SimLod::Active),
            (50.0, SimLod::Simplified),
            (200.0, SimLod::Statistical),
        ],
        SimLod::Dormant,
        hysteresis,
    )
    .unwrap()
}

#[test]
fn invalid_policies_are_rejected() {
    let l = SimLod::Active;
    assert!(FidelityPolicy::new(vec![(10.0, l), (10.0, l)], SimLod::Dormant, 0.0).is_err());
    assert!(FidelityPolicy::new(vec![(10.0, l), (5.0, l)], SimLod::Dormant, 0.0).is_err());
    assert!(FidelityPolicy::new(vec![(-1.0, l)], SimLod::Dormant, 0.0).is_err());
    assert!(FidelityPolicy::new(vec![(Real::NAN, l)], SimLod::Dormant, 0.0).is_err());
    assert!(FidelityPolicy::new(vec![(10.0, l)], SimLod::Dormant, -1.0).is_err());
    assert!(FidelityPolicy::new(vec![], SimLod::Dormant, 0.0).is_ok());
}

#[test]
fn levels_follow_the_distance_bands() {
    let p = policy(0.0);
    let level = |d| p.level_for(d, None);
    assert_eq!(level(0.0), SimLod::Active);
    assert_eq!(level(10.0), SimLod::Active, "band limits are inclusive");
    assert_eq!(level(10.5), SimLod::Simplified);
    assert_eq!(level(50.0), SimLod::Simplified);
    assert_eq!(level(51.0), SimLod::Statistical);
    assert_eq!(level(200.0), SimLod::Statistical);
    assert_eq!(level(201.0), SimLod::Dormant);
    assert_eq!(level(Real::INFINITY), SimLod::Dormant);
}

#[test]
fn hysteresis_keeps_the_current_level_near_a_boundary() {
    let p = policy(5.0);
    assert_eq!(p.level_for(12.0, Some(SimLod::Active)), SimLod::Active);
    assert_eq!(p.level_for(16.0, Some(SimLod::Active)), SimLod::Simplified);
    assert_eq!(
        p.level_for(8.0, Some(SimLod::Simplified)),
        SimLod::Simplified
    );
    assert_eq!(p.level_for(4.0, Some(SimLod::Simplified)), SimLod::Active);
    let mut level = SimLod::Active;
    for distance in [9.0, 11.0, 9.5, 12.0, 10.5, 14.0, 9.0] {
        level = p.level_for(distance, Some(level));
        assert_eq!(level, SimLod::Active, "no flip at distance {distance}");
    }
}

fn world_with_entities(xs: &[Real]) -> (World, Vec<atlas_ecs::Entity>) {
    let mut world = World::new();
    let ids = world
        .spawn_batch(xs.iter().map(|x| (Position(Vec3::new(*x, 0.0, 0.0)),)))
        .unwrap();
    (world, ids)
}

#[test]
fn update_assigns_levels_by_distance_to_the_focus() {
    let (mut world, e) = world_with_entities(&[0.0, 30.0, 100.0, 500.0]);
    let report = update_fidelity(&mut world, &policy(0.0), &[Vec3::ZERO]).unwrap();
    let levels: Vec<_> = e.iter().map(|&id| world.lod_of(id).unwrap()).collect();
    assert_eq!(
        levels,
        [
            SimLod::Active,
            SimLod::Simplified,
            SimLod::Statistical,
            SimLod::Dormant
        ]
    );
    assert_eq!((report.examined, report.changed), (4, 3));
    let again = update_fidelity(&mut world, &policy(0.0), &[Vec3::ZERO]).unwrap();
    assert_eq!(again.changed, 0, "the update is idempotent");
}

#[test]
fn the_nearest_focus_wins() {
    let (mut world, e) = world_with_entities(&[100.0]);
    update_fidelity(
        &mut world,
        &policy(0.0),
        &[Vec3::ZERO, Vec3::new(95.0, 0.0, 0.0)],
    )
    .unwrap();
    assert_eq!(world.lod_of(e[0]), Some(SimLod::Active));
}

#[test]
fn pinned_entities_and_entities_without_position_are_left_alone() {
    let (mut world, e) = world_with_entities(&[500.0, 500.0]);
    world.insert(e[0], Pinned);
    let bare = world.spawn((1_u8,)).unwrap();
    let report = update_fidelity(&mut world, &policy(0.0), &[Vec3::ZERO]).unwrap();
    assert_eq!(world.lod_of(e[0]), Some(SimLod::Active));
    assert_eq!(world.lod_of(e[1]), Some(SimLod::Dormant));
    assert_eq!(world.lod_of(bare), Some(SimLod::Active));
    assert_eq!(report.examined, 1);
}

#[test]
fn without_any_focus_nothing_changes() {
    let (mut world, e) = world_with_entities(&[500.0]);
    let report = update_fidelity(&mut world, &policy(0.0), &[]).unwrap();
    assert_eq!((report.examined, report.changed), (0, 0));
    assert_eq!(world.lod_of(e[0]), Some(SimLod::Active));
}

#[test]
fn the_update_uses_hysteresis_with_the_entity_current_level() {
    let (mut world, e) = world_with_entities(&[12.0]);
    update_fidelity(&mut world, &policy(5.0), &[Vec3::ZERO]).unwrap();
    assert_eq!(
        world.lod_of(e[0]),
        Some(SimLod::Active),
        "inside the margin, stays Active"
    );
    world.get_mut::<Position>(e[0]).unwrap().0.x = 20.0;
    update_fidelity(&mut world, &policy(5.0), &[Vec3::ZERO]).unwrap();
    assert_eq!(world.lod_of(e[0]), Some(SimLod::Simplified));
}

#[test]
fn any_metric_can_drive_the_levels_not_only_space() {
    // Distance in graph hops, time steps, anything: the policy only sees a number.
    let mut world = World::new();
    let ids = world.spawn_batch((0..4_u32).map(|i| (i,))).unwrap();
    let hops = [0.0, 5.0, 40.0, 300.0];
    let distances: Vec<_> = ids.iter().copied().zip(hops).collect();
    let report = apply_fidelity(&mut world, &policy(0.0), &distances);
    let levels: Vec<_> = ids.iter().map(|&e| world.lod_of(e).unwrap()).collect();
    assert_eq!(
        levels,
        [
            SimLod::Active,
            SimLod::Active,
            SimLod::Simplified,
            SimLod::Dormant
        ]
    );
    assert_eq!((report.examined, report.changed), (4, 2));
}

#[test]
fn apply_fidelity_skips_pinned_and_dead_entities() {
    let mut world = World::new();
    let ids = world.spawn_batch((0..3_u32).map(|i| (i,))).unwrap();
    world.insert(ids[0], Pinned);
    world.despawn(ids[2]);
    let distances: Vec<_> = ids.iter().map(|&e| (e, 1000.0)).collect();
    let report = apply_fidelity(&mut world, &policy(0.0), &distances);
    assert_eq!(world.lod_of(ids[0]), Some(SimLod::Active));
    assert_eq!(world.lod_of(ids[1]), Some(SimLod::Dormant));
    assert_eq!((report.examined, report.changed), (1, 1));
}

/// Asks for a level as a system does.
fn ask(world: &mut World, entity: Entity, level: SimLod) {
    let mut commands = Commands::new();
    request_level(&mut commands, entity, level);
    commands.apply(world);
}

#[test]
fn a_pinned_entity_keeps_its_level_under_every_band() {
    let (mut world, e) = world_with_entities(&[0.0]);
    world.insert(e[0], Pinned);
    for level in SimLod::ALL {
        // Pinned, a request is the one thing that moves it.
        ask(&mut world, e[0], level);
        let report = apply_fidelity(&mut world, &policy(0.0), &[(e[0], 0.0)]);
        assert_eq!(world.lod_of(e[0]), Some(level));
        let moved = usize::from(level != SimLod::Active);
        assert_eq!((report.examined, report.changed), (0, moved));
        for distance in [0.0, 30.0, 100.0, 500.0] {
            let report = apply_fidelity(&mut world, &policy(0.0), &[(e[0], distance)]);
            assert_eq!(world.lod_of(e[0]), Some(level), "at distance {distance}");
            assert_eq!(report.changed, 0);
        }
    }
    world.remove::<Pinned>(e[0]);
    apply_fidelity(&mut world, &policy(0.0), &[(e[0], 30.0)]);
    assert_eq!(world.lod_of(e[0]), Some(SimLod::Simplified), "free again");
}

#[test]
fn a_level_request_is_an_input_to_the_policy() {
    let (mut world, e) = world_with_entities(&[12.0]);
    let foci = [Vec3::ZERO];
    let p = policy(5.0);
    // Asking changes nothing by itself: the arbiter takes the request once.
    ask(&mut world, e[0], SimLod::Simplified);
    assert_eq!(world.lod_of(e[0]), Some(SimLod::Active));
    assert!(world.contains::<LevelRequest>(e[0]));
    // At 12 both bands hold within the margin, so the request decides.
    let report = update_fidelity(&mut world, &p, &foci).unwrap();
    assert_eq!(world.lod_of(e[0]), Some(SimLod::Simplified));
    assert_eq!((report.examined, report.changed), (1, 1));
    assert!(!world.contains::<LevelRequest>(e[0]), "taken");
    // A request the band contradicts loses, and leaves the hysteresis as it was.
    for level in [SimLod::Statistical, SimLod::Dormant, SimLod::Frozen] {
        ask(&mut world, e[0], level);
        let report = update_fidelity(&mut world, &p, &foci).unwrap();
        assert_eq!(world.lod_of(e[0]), Some(SimLod::Simplified), "{level:?}");
        assert_eq!(report.changed, 0);
    }
    ask(&mut world, e[0], SimLod::Active);
    update_fidelity(&mut world, &p, &foci).unwrap();
    ask(&mut world, e[0], SimLod::Dormant);
    update_fidelity(&mut world, &p, &foci).unwrap();
    assert_eq!(world.lod_of(e[0]), Some(SimLod::Active));
}

#[test]
fn a_request_decides_where_no_band_speaks() {
    let mut world = World::new();
    let bare = world.spawn((1_u8,)).unwrap();
    let dead = world.spawn((2_u8,)).unwrap();
    ask(&mut world, bare, SimLod::Active);
    ask(&mut world, bare, SimLod::Dormant);
    ask(&mut world, dead, SimLod::Dormant);
    world.despawn(dead);
    ask(&mut world, dead, SimLod::Dormant);
    // No position and no focus: the last request holds until another one.
    for changed in [1, 0] {
        let report = update_fidelity(&mut world, &policy(0.0), &[]).unwrap();
        assert_eq!((report.examined, report.changed), (0, changed));
        assert_eq!(world.lod_of(bare), Some(SimLod::Dormant));
    }
}

/// What an entity counted in its turns.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Thought {
    /// How many turns it had.
    turns: u64,
    /// The steps of time they were given.
    steps: u64,
    /// Those of its last turn.
    last: u64,
}
reflect!(Thought {
    turns: u64,
    steps: u64,
    last: u64
});

fn types() -> TypeRegistry {
    let mut types = TypeRegistry::new();
    types.register_component::<Thought>().unwrap();
    crate::register_components(&mut types).unwrap();
    types
}

const WORLD: &str = "world";

/// Gives each entity due the time since its last turn, as a script gets it.
fn think(ctx: &mut SimContext<'_>) -> atlas_core::Result<()> {
    let mut due = Vec::new();
    ctx.world
        .for_each_due::<(&Thought,)>(|entity, _| due.push(entity))?;
    due.retain(|entity| !ctx.world.contains::<Asleep>(*entity));
    for entity in due {
        let steps = steps_since_turn(ctx.world, entity);
        let thought = ctx.world.get_mut::<Thought>(entity).unwrap();
        thought.turns += 1;
        thought.steps += steps;
        thought.last = steps;
    }
    Ok(())
}

/// `count` thinkers in a game whose world counts its steps; the distance of the `n`-th in a step
/// is `far(step, n)`. Asleep ones wake by themselves.
fn game(count: usize, threads: usize, far: fn(u64, usize) -> Real) -> (Simulation, Vec<Entity>) {
    let config = SimConfig {
        threads,
        ..SimConfig::default()
    };
    let mut sim = Simulation::new(config).unwrap();
    sim.add_group(SystemGroup::new(WORLD)).unwrap();
    let ids = sim
        .world
        .spawn_batch((0..count).map(|_| (Thought::default(),)))
        .unwrap();
    let mut set = ActiveSet::of::<Thought>();
    sim.add(System::new("always", |ctx| {
        // Outside the group it runs in a pause too, and finds nobody due there.
        let runs = ctx.world.runs_step();
        ctx.world
            .for_each_due::<(&Thought,)>(|_, _| assert!(runs, "a turn in a pause"))
    }));
    sim.add(System::new("think", think).in_group(WORLD));
    sim.add(
        System::new("wake", move |ctx| {
            let step = ctx.world.step();
            set.advance(ctx.world, step);
            Ok(())
        })
        .priority(1),
    );
    let distances = ids.clone();
    let arbiter = move |ctx: &mut SimContext<'_>| {
        let step = ctx.world.step();
        let of = |(n, e): (usize, &Entity)| (*e, far(step, n));
        let distances: Vec<_> = distances.iter().enumerate().map(of).collect();
        apply_fidelity(ctx.world, &policy(0.0), &distances);
        Ok(())
    };
    sim.add(System::new("arbiter", arbiter).priority(-1));
    // Added last on purpose: it is first whatever the order they were added in.
    add_world_steps(&mut sim, WORLD);
    (sim, ids)
}

fn thought(sim: &Simulation, entity: Entity) -> Thought {
    *sim.world.get::<Thought>(entity).unwrap()
}

fn steps(sim: &mut Simulation, count: u32) {
    for _ in 0..count {
        sim.step().unwrap();
    }
}

/// The time an entity was given, and what it has yet to be given after `ran` steps.
fn accounted(sim: &Simulation, entity: Entity, ran: u64) -> u64 {
    let last = sim.world.get::<LastTurn>(entity).and_then(|t| t.step);
    thought(sim, entity).steps + last.map_or(0, |last| ran - 1 - last)
}

#[test]
fn the_time_of_all_turns_is_the_time_that_passed() {
    // Each at one distance, so at one level: full rate, a quarter, a sixteenth, a 64th.
    let (mut sim, ids) = game(400, 1, |_, n| [0.0, 30.0, 100.0, 500.0][n % 4]);
    steps(&mut sim, 200);
    for (n, e) in ids.iter().enumerate() {
        let period = [1, 4, 16, 64][n % 4];
        let thought = thought(&sim, *e);
        assert_eq!(accounted(&sim, *e, 200), 200, "entity {n}: {thought:?}");
        assert_eq!(thought.last, period, "entity {n}");
        // Up to two more than its share: the first step, at full rate, and a part of a period.
        let share = 200 / period;
        assert!((share..=share + 2).contains(&thought.turns), "{thought:?}");
    }
}

/// An entity that comes and goes, each at a pace of its own.
fn wander(step: u64, n: usize) -> Real {
    [0.0, 30.0, 100.0, 500.0, 30.0, 0.0, 100.0][((step / 9 + n as u64) % 7) as usize]
}

#[test]
fn a_change_of_level_loses_no_time() {
    let (mut sim, ids) = game(300, 1, wander);
    for ran in 1..=300 {
        steps(&mut sim, 1);
        for e in &ids {
            assert_eq!(accounted(&sim, *e, ran), ran, "after {ran} steps");
        }
    }
    let turns: Vec<u64> = ids.iter().map(|e| thought(&sim, *e).turns).collect();
    assert!(turns.iter().all(|t| (60..290).contains(t)), "{turns:?}");
}

#[test]
fn a_paused_game_moves_no_turn_and_no_sleep() {
    let trace = |pauses: &[(u64, u32)]| {
        let (mut sim, ids) = game(200, 1, wander);
        let mut trace = Vec::new();
        for ran in 0..120_u64 {
            if ran == 20 {
                for (n, e) in ids.iter().enumerate().step_by(5) {
                    let asleep = Asleep::for_ticks(sim.world.step(), 10 + n as u64 % 30);
                    sim.world.insert(*e, asleep);
                }
            }
            for (_, ticks) in pauses.iter().filter(|(at, _)| *at == ran) {
                sim.set_group_enabled(WORLD, false);
                let before = hash_world(&sim.world, &types());
                steps(&mut sim, *ticks);
                assert_eq!(hash_world(&sim.world, &types()), before, "paused at {ran}");
                sim.set_group_enabled(WORLD, true);
            }
            steps(&mut sim, 1);
            assert_eq!(sim.world.step(), ran);
            trace.push(hash_world(&sim.world, &types()));
        }
        assert!(ids.iter().all(|e| !sim.world.contains::<Asleep>(*e)));
        trace
    };
    let whole = trace(&[]);
    assert_eq!(trace(&[(0, 3), (7, 1), (21, 50), (64, 64)]), whole);
}

#[test]
fn a_save_changes_no_turn_and_no_time() {
    let types = types();
    let (mut whole, _) = game(200, 1, wander);
    steps(&mut whole, 40);
    // A pause before the save: the ticks and the steps are not the same number.
    let (mut sim, _) = game(200, 1, wander);
    sim.set_group_enabled(WORLD, false);
    steps(&mut sim, 5);
    sim.set_group_enabled(WORLD, true);
    steps(&mut sim, 40);
    let bytes = capture_world(&sim.world, &types, &[]).unwrap();
    let clock = sim.clock();
    let (mut loaded, _) = game(200, 1, wander);
    steps(&mut loaded, 3);
    let world = restore_world("slot", &bytes, &types, &[]).unwrap().world;
    drop(loaded.world.replace(world));
    loaded.restore_clock(&clock).unwrap();
    // Loaded while paused: nothing moves before the world runs.
    loaded.set_group_enabled(WORLD, false);
    steps(&mut loaded, 4);
    loaded.set_group_enabled(WORLD, true);
    for step in 40..160 {
        steps(&mut whole, 1);
        steps(&mut loaded, 1);
        assert_eq!(loaded.world.step(), step);
        let hashes = [&whole, &loaded].map(|sim| hash_world(&sim.world, &types));
        assert_eq!(hashes[0], hashes[1], "step {step}");
    }
}

#[test]
fn the_first_turn_after_a_sleep_has_one_step() {
    // The sleep starts by a component, ends by its time or by another hand.
    // It wakes at every place of its period, its turn among them.
    for (rest, by_hand) in (17..33).flat_map(|rest| [(rest, false), (rest, true)]) {
        let (mut sim, ids) = game(64, 1, |_, _| 100.0);
        steps(&mut sim, 40);
        let sleeper = ids[9];
        let until = (!by_hand).then_some(40 + u64::from(rest));
        sim.world.insert(sleeper, Asleep { until });
        steps(&mut sim, rest);
        let before = thought(&sim, sleeper);
        if by_hand {
            sim.world.remove::<Asleep>(sleeper);
        }
        let mut waited = 0;
        while thought(&sim, sleeper).turns == before.turns {
            steps(&mut sim, 1);
            waited += 1;
            assert!(waited <= 16, "its turn comes within a period");
        }
        assert_eq!(thought(&sim, sleeper).last, 1, "{rest} steps, {by_hand}");
        steps(&mut sim, 16);
        assert_eq!(thought(&sim, sleeper).last, 16, "and then as before");
        assert_eq!(thought(&sim, ids[8]).last, 16, "the others go on");
    }
}

#[test]
fn an_entity_without_a_rate_has_no_last_turn() {
    let (mut sim, ids) = game(
        10,
        1,
        |step, n| {
            if step >= 20 && n < 5 {
                30.0
            } else {
                0.0
            }
        },
    );
    steps(&mut sim, 20);
    let has = |sim: &Simulation, n: usize| sim.world.contains::<LastTurn>(ids[n]);
    for e in &ids {
        assert_eq!((thought(&sim, *e).turns, thought(&sim, *e).steps), (20, 20));
    }
    assert!((0..10).all(|n| !has(&sim, n)));
    steps(&mut sim, 20);
    assert!((0..5).all(|n| has(&sim, n)));
    assert!((5..10).all(|n| !has(&sim, n)));
    assert_eq!(steps_since_turn(&sim.world, ids[7]), 1);
}

/// Who asks for full rate has its turn in the next step, whatever its band, and then goes back.
#[test]
fn a_request_for_full_rate_holds_for_one_turn() {
    let (mut sim, ids) = game(32, 1, |_, _| 500.0);
    steps(&mut sim, 70);
    let entity = ids[3];
    let next = |sim: &Simulation| {
        let phase = LastTurn::default();
        assert_ne!(sim.world.get::<LastTurn>(entity), Some(&phase));
        sim.world.get::<LastTurn>(entity).unwrap().step.unwrap() + 64
    };
    while next(&sim) < 70 + 20 {
        steps(&mut sim, 1);
    }
    let due = next(&sim);
    ask(&mut sim.world, entity, SimLod::Active);
    let before = thought(&sim, entity);
    steps(&mut sim, 1);
    assert_eq!(thought(&sim, entity), before, "from the next step on");
    assert_eq!(sim.world.lod_of(entity), Some(SimLod::Active));
    steps(&mut sim, 1);
    let woken = thought(&sim, entity);
    assert_eq!(woken.turns, before.turns + 1);
    assert_eq!(woken.steps, sim.world.step() + 1, "no time lost");
    assert_eq!(sim.world.lod_of(entity), Some(SimLod::Dormant));
    while sim.world.step() < due {
        steps(&mut sim, 1);
    }
    let after = thought(&sim, entity);
    assert_eq!(after.turns, woken.turns + 1, "its own turn is where it was");
    assert_eq!(after.steps, due + 1);
}

#[test]
fn the_hash_is_the_same_at_one_and_eight_threads() {
    let run = |threads: usize| {
        let (mut sim, ids) = game(6000, threads, wander);
        for e in ids.iter().step_by(7) {
            sim.world.insert(*e, Position(Vec3::ZERO));
        }
        sim.add(
            System::new("beside", |ctx| {
                let step = ctx.world.step();
                ctx.world
                    .par_for_each_chunk_due::<(&mut Thought, &LastTurn)>(
                        ctx.jobs,
                        |_, (thoughts, turns)| {
                            for (thought, turn) in thoughts.iter_mut().zip(turns) {
                                thought.last += step - turn.step.unwrap_or(step);
                            }
                        },
                    )
            })
            .in_group(WORLD),
        );
        let types = types();
        let mut hash = |_| {
            steps(&mut sim, 1);
            hash_world(&sim.world, &types)
        };
        (0..80).map(&mut hash).collect::<Vec<_>>()
    };
    assert_eq!(run(1), run(8));
}
