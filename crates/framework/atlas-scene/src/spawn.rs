//! Spawning a flattened scene into a world.

use atlas_core::Result;
use atlas_ecs::{Bundle, Entity, World};

use crate::flatten::{Flat, FlatEntity};

/// Spawns one entity per row of `flat`, in table order, with the bundle `build` makes of each,
/// in one batch ([`World::spawn_bulk`]). The result is the same as spawning the rows one by one.
/// Every bundle is built before anything is spawned, so a failure leaves the world untouched.
///
/// # Errors
/// The first error of `build`, or the error of a bundle that repeats a component.
pub fn spawn_flat<B: Bundle>(
    world: &mut World,
    flat: &Flat,
    build: impl FnMut(&FlatEntity) -> Result<B>,
) -> Result<Vec<Entity>> {
    let bundles = flat
        .entities
        .iter()
        .map(build)
        .collect::<Result<Vec<B>>>()?;
    world.spawn_bulk(bundles)
}
