//! Tests of `trace`: the hashes of a run are those of `hash_world`, whatever the run does to its
//! world, and a world the kept cache cannot follow stops the check.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_core::Result;
use atlas_ecs::World;
use atlas_jobs::Perturbation;
use atlas_reflect::{reflect, Describe, Reflect, TypeInfo, TypeRegistry, Value};
use atlas_replay::hash_world;
use atlas_sim::{SimConfig, Simulation, System};

use super::{trace, Granularity, TracePoint};
use crate::{check, Plan};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Counter {
    value: u64,
}
reflect!(Counter { value: u64 });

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

fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Counter>().unwrap();
    registry.register_component::<Gauge>().unwrap();
    registry
}

fn simulation(threads: usize) -> Result<Simulation> {
    Simulation::new(SimConfig {
        threads,
        ..SimConfig::default()
    })
}

/// Counters over two chunks: one is written every third tick, one is despawned and one spawned
/// every fifth.
fn churning(threads: usize) -> Result<Simulation> {
    let mut sim = simulation(threads)?;
    sim.world
        .spawn_batch((0..5000).map(|value| (Counter { value },)))?;
    sim.add(
        System::new("write", |ctx| {
            let first = ctx.world.iter_entities().min();
            if let Some(counter) = first.and_then(|e| ctx.world.get_mut::<Counter>(e)) {
                counter.value += 1;
            }
            Ok(())
        })
        .every(3),
    );
    sim.add(
        System::new("churn", |ctx| {
            if let Some(last) = ctx.world.iter_entities().max() {
                ctx.commands.despawn(last);
            }
            ctx.commands.spawn((Counter { value: ctx.tick },));
            Ok(())
        })
        .every(5),
    );
    Ok(sim)
}

/// The counters of `world` in a fresh world, every change of it at tick 0 and its clock at `now`.
fn copy(world: &World, now: u64) -> Result<World> {
    let mut new = World::new();
    for e in new.restore_allocator(world.allocator_state())? {
        if let Some(counter) = world.get::<Counter>(e) {
            new.insert(e, *counter);
        }
    }
    new.set_tick(now);
    Ok(new)
}

const TICKS: u64 = 40;

#[test]
fn a_trace_equals_hash_world_through_spawns_despawns_and_a_rollback() {
    let registry = registry();
    for granularity in [Granularity::Tick, Granularity::System] {
        let saved = RefCell::new(None);
        let expected = RefCell::new(Vec::new());
        // The script sees the world every tick left, before it changes it: a save at 10, put
        // back by assignment at 20, and at 30 a write at the tick of the save.
        let script = |tick: u64, sim: &mut Simulation| {
            if tick > 0 {
                expected
                    .borrow_mut()
                    .push(hash_world(&sim.world, &registry));
            }
            let clock = sim.world.tick();
            match tick {
                10 => *saved.borrow_mut() = Some(copy(&sim.world, clock)?),
                20 => {
                    if let Some(world) = saved.borrow_mut().take() {
                        sim.world = world;
                        sim.world.set_tick(clock);
                    }
                }
                30 => {
                    let first = sim.world.iter_entities().min();
                    sim.world.set_tick(0);
                    if let Some(c) = first.and_then(|e| sim.world.get_mut::<Counter>(e)) {
                        c.value = 1_000_000;
                    }
                    sim.world.set_tick(clock);
                }
                _ => {}
            }
            Ok(())
        };
        let points = trace(
            &churning,
            &registry,
            2,
            Perturbation::None,
            TICKS,
            &script,
            granularity,
        )
        .unwrap();
        // The last point of each tick (a quiet tick of the system granularity has none).
        let ends: Vec<TracePoint> = (0..TICKS - 1)
            .filter_map(|tick| points.iter().rfind(|p| p.tick == tick).copied())
            .collect();
        assert!(ends.len() >= 18, "{}", ends.len());
        for point in ends {
            let tick = usize::try_from(point.tick).unwrap();
            assert_eq!(
                point.hash,
                expected.borrow()[tick],
                "{granularity:?}, tick {tick}"
            );
        }
    }
}

#[test]
fn a_trace_is_the_same_at_one_and_four_threads() {
    // Enough counters that the hash uses the threads (`hash_world_on`).
    let build = |threads| {
        let mut sim = churning(threads)?;
        sim.world
            .spawn_batch((0..200_000).map(|value| (Counter { value },)))?;
        Ok(sim)
    };
    let registry = registry();
    let points = |threads, granularity| {
        let quiet = |_: u64, _: &mut Simulation| Ok(());
        trace(
            &build,
            &registry,
            threads,
            Perturbation::None,
            6,
            &quiet,
            granularity,
        )
        .unwrap()
    };
    for granularity in [Granularity::Tick, Granularity::System] {
        assert_eq!(points(1, granularity), points(4, granularity));
    }
}

#[test]
fn a_change_the_cache_cannot_see_stops_the_check() {
    let registry = registry();
    let build = |threads| {
        let mut sim = simulation(threads)?;
        sim.world.spawn((Gauge::default(),))?;
        sim.add(System::new("shared", |ctx| {
            let tick = ctx.tick;
            ctx.world.for_each::<(&Gauge,)>(|_, (gauge,)| {
                gauge.0.store(tick, Ordering::Relaxed);
            })
        }));
        Ok(sim)
    };
    let quiet = |_: u64, _: &mut Simulation| Ok(());
    let error = check(&build, &registry, &Plan::new(&[1, 2], 1, 10), &quiet).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-CORE-0007");
    for granularity in [Granularity::Tick, Granularity::System] {
        let ran = Cell::new(0);
        let count = |tick: u64, _: &mut Simulation| {
            ran.set(tick);
            Ok(())
        };
        let error = trace(
            &build,
            &registry,
            1,
            Perturbation::None,
            10,
            &count,
            granularity,
        )
        .unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-CORE-0007");
        assert!(
            (1..9).contains(&ran.get()),
            "stopped at once: {}",
            ran.get()
        );
    }
}
