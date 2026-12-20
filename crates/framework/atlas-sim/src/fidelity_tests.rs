//! Tests of `fidelity`.

use atlas_ecs::{SimLod, World};
use atlas_math::{Real, Vec3};

use super::{update_fidelity, FidelityPolicy, Pinned, Position};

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
    use super::apply_fidelity;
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
    use super::apply_fidelity;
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
