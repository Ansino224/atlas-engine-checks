//! Tests of `fidelity`.

use atlas_ecs::{Commands, Entity, SimLod, World};
use atlas_math::{Real, Vec3};

use super::{
    apply_fidelity, request_level, update_fidelity, FidelityPolicy, LevelRequest, Pinned, Position,
};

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
