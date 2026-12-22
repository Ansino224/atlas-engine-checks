//! Tests of transform propagation as a scheduled system.

#![expect(clippy::unwrap_used, reason = "a test helper may unwrap")]

use std::sync::{Arc, Mutex};

use atlas_ecs::{Entity, World};
use atlas_math::{Seed, Transform, Vec3};
use atlas_sim::{SimConfig, Simulation, System};

use super::{add_propagation, PROPAGATE_SYSTEM, TRANSFORM_GROUP};
use crate::{LocalTransform, Parent, WorldMatrix};

fn at(x: f64) -> LocalTransform {
    LocalTransform(Transform {
        translation: Vec3::new(x, 0.0, 0.0),
        ..Transform::default()
    })
}

fn world_x(world: &World, entity: Entity) -> Option<f64> {
    world
        .get::<WorldMatrix>(entity)
        .map(|m| m.0.transform_point3(Vec3::ZERO).x)
}

/// A simulation with a parent at x = 10 and a child one unit to its right, and a system that
/// moves the parent one unit along x every tick.
fn scene() -> (Simulation, Entity, Entity) {
    let mut sim = Simulation::new(SimConfig {
        seed: Seed::new(3),
        rate_hz: 64,
        threads: 1,
    })
    .unwrap();
    let parent = sim.world.spawn((at(10.0),)).unwrap();
    let child = sim.world.spawn((at(1.0), Parent(parent))).unwrap();
    sim.add(System::new("mover", move |ctx| {
        if let Some(local) = ctx.world.get_mut::<LocalTransform>(parent) {
            local.0.translation.x += 1.0;
        }
        Ok(())
    }));
    add_propagation(&mut sim).unwrap();
    (sim, parent, child)
}

#[test]
fn propagation_runs_as_a_system_in_the_same_tick() {
    let (mut sim, parent, child) = scene();
    sim.add(System::new("registered.later", |_| Ok(())));
    let order = sim.schedule().unwrap().order().to_vec();
    assert_eq!(
        order.last().map(AsRef::as_ref),
        Some(PROPAGATE_SYSTEM),
        "propagation ends the tick: {order:?}"
    );
    sim.step().unwrap();
    assert_eq!(world_x(&sim.world, parent), Some(11.0));
    assert_eq!(world_x(&sim.world, child), Some(12.0));
    assert!(sim.set_group_enabled(TRANSFORM_GROUP, false));
    sim.step().unwrap();
    assert_eq!(
        world_x(&sim.world, parent),
        Some(11.0),
        "a disabled transform group stops propagation"
    );
}

#[test]
fn child_world_transform_follows_parent_moved_by_system() {
    let (mut sim, _, child) = scene();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    sim.add(
        System::new("reader", move |ctx| {
            log.lock()
                .unwrap()
                .push((ctx.tick, world_x(ctx.world, child)));
            Ok(())
        })
        .after(PROPAGATE_SYSTEM),
    );
    for _ in 0..3 {
        sim.step().unwrap();
    }
    assert_eq!(
        *seen.lock().unwrap(),
        [(0, Some(12.0)), (1, Some(13.0)), (2, Some(14.0))],
        "a system after propagation sees the child where the moved parent put it, same tick"
    );
}

#[test]
fn adding_propagation_twice_is_an_error() {
    let (mut sim, _, _) = scene();
    assert!(add_propagation(&mut sim).is_err());
}
