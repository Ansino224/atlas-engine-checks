//! Loads a `.atl` scene into a world, steps it and hashes it.

use atlas_core::Result;
use atlas_ecs::World;
use atlas_math::{Quat, Seed};
use atlas_reflect::{reflect, TypeRegistry};
use atlas_replay::{check_hash_registry, hash_world};
use atlas_scene::{
    add_propagation, spawn_flat_registered, FlattenCache, FlattenLimits, LocalTransform, Prefab,
    PrefabLibrary, Registry,
};
use atlas_sim::{SimConfig, Simulation, System};

/// The prefab the scene instances.
pub const HOUSE: &str = include_str!("../scenes/house.prefab.atl");
/// The scene.
pub const TOWN: &str = include_str!("../scenes/town.scene.atl");

/// Simulation ticks per second.
pub const RATE_HZ: u32 = 60; // fixed: the step rate of the example, part of the golden hash
/// Metres between two house roots in the grid of the scene (the scene data uses the same); only the
/// tests read it.
#[cfg(test)]
pub const CELL: f64 = 12.0; // fixed: the spacing of the grid, part of the scene data

/// A house root turns about the vertical axis: `angle` (radians) is its yaw, `rate` its turn in
/// radians per second. The world hash covers both, so the motion is part of the golden values.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spin {
    /// Turn, radians per second.
    pub rate: f64,
    /// Yaw, radians.
    pub angle: f64,
}
reflect!(Spin {
    rate: f64,
    angle: f64
});

/// What a piece of the town looks like: its colour (linear, `0..=1`) and its size in metres.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    /// Red.
    pub r: f64,
    /// Green.
    pub g: f64,
    /// Blue.
    pub b: f64,
    /// Width (x), metres, before the transform of the entity.
    pub sx: f64,
    /// Height (y), metres.
    pub sy: f64,
    /// Depth (z), metres.
    pub sz: f64,
}
reflect!(Look {
    r: f64,
    g: f64,
    b: f64,
    sx: f64,
    sy: f64,
    sz: f64
});

/// The scene identifier of an entity.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Label {
    /// The flattened identifier.
    pub id: String,
}
reflect!(Label { id: String });

/// The components of the example by the names a scene document uses.
///
/// # Errors
/// If a name is taken.
pub fn registry() -> Result<Registry> {
    let mut registry = Registry::new();
    registry.register::<Spin>()?;
    registry.register::<Look>()?;
    registry.id_component(|id| Label {
        id: id.as_str().to_owned(),
    });
    Ok(registry)
}

/// Turns a house root by its rate and faces its transform at the new yaw.
fn turn(spin: &mut Spin, local: &mut LocalTransform, dt: f64) {
    spin.angle += spin.rate * dt;
    local.0.rotation = Quat::from_rotation_y(spin.angle);
}

/// Builds a simulation of `threads` workers holding `scene`, which instances the prefab `house`.
/// Transform propagation is a system of the simulation (`add_propagation`): the world matrices
/// are placed inside every tick, after the houses turn, so there are none before the first tick.
///
/// # Errors
/// If a document does not read, flatten or spawn, or the hierarchy cannot be placed.
pub fn build(scene: &str, house: &str, threads: usize) -> Result<Simulation> {
    let mut library = PrefabLibrary::new();
    library.insert("house", Prefab::from_text("house.prefab.atl", house)?);
    let root = Prefab::from_text("town.scene.atl", scene)?;
    let mut cache = FlattenCache::new();
    let flat = cache.flatten(&root, &library, &FlattenLimits::default())?;
    let mut sim = Simulation::new(SimConfig {
        seed: Seed::new(1),
        rate_hz: RATE_HZ,
        threads,
    })?;
    spawn_flat_registered(&mut sim.world, flat, &registry()?)?;
    sim.world
        .for_each::<(&Spin, &mut LocalTransform)>(|_, (spin, local)| {
            local.0.rotation = Quat::from_rotation_y(spin.angle);
        })?;
    sim.add(System::new("turn", |ctx| {
        let dt = ctx.dt;
        ctx.world
            .par_for_each_chunk::<(&mut Spin, &mut LocalTransform)>(
                ctx.jobs,
                move |_, (spins, locals)| {
                    for (spin, local) in spins.iter_mut().zip(locals.iter_mut()) {
                        turn(spin, local, dt);
                    }
                },
            )
    }));
    add_propagation(&mut sim)?;
    Ok(sim)
}

/// One tick of the simulation: the houses turn, then propagation places every piece.
///
/// # Errors
/// If a system fails.
pub fn advance(sim: &mut Simulation) -> Result<()> {
    sim.step()
}

/// The world hash (version 5) of `world`.
///
/// # Errors
/// If the components of the example cannot be registered for hashing.
pub fn world_hash(world: &World) -> Result<u64> {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Spin>()?;
    registry.register_component::<Look>()?;
    registry.register_component::<Label>()?;
    check_hash_registry(&registry)?;
    Ok(hash_world(world, &registry))
}

/// Loads the town on `threads` workers, runs `ticks` ticks and returns the entity count and the
/// world hash.
///
/// # Errors
/// If loading or a tick fails.
pub fn run(threads: usize, ticks: u32) -> Result<(usize, u64)> {
    let mut sim = build(TOWN, HOUSE, threads)?;
    for _ in 0..ticks {
        advance(&mut sim)?;
    }
    Ok((sim.world.len(), world_hash(&sim.world)?))
}

#[cfg(test)]
#[path = "load_tests.rs"]
mod tests;
