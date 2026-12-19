//! Spawning a flattened scene into a world, and the copy of a flattened prefab a spawn in a run
//! makes.

use std::collections::BTreeMap;

use atlas_core::Result;
use atlas_ecs::{Bundle, Entity, World};
use atlas_format::StableId;

use crate::flatten::{remap_field, Flat, FlatEntity, FlatRelation};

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

/// A copy of `flat` for one spawn of it in a run: each identifier `id` becomes the one
/// [`StableId::derive`] gives for its prefix and `"<key>/<id>"`, and the relations and the
/// `{ ref: id }` values and the entities its engine components name inside the copy follow; a ref to an entity outside the copy stays. The
/// same `flat` and `key` always give the same copy.
///
/// # Errors
/// `ATL-FORMAT-0018` for an identifier whose prefix cannot be derived from (none that reads).
pub fn spawn_copy(flat: &Flat, key: &str) -> Result<Flat> {
    let mut scope = BTreeMap::new();
    for entity in &flat.entities {
        let seed = format!("{key}/{}", entity.id.as_str());
        let id = StableId::derive(entity.id.prefix(), seed.as_bytes())?;
        scope.insert(entity.id.clone(), id);
    }
    let rename = |id: &StableId| scope.get(id).cloned().unwrap_or_else(|| id.clone());
    let entities = flat
        .entities
        .iter()
        .map(|entity| {
            let mut fields = entity.fields.clone();
            for (field, value) in &mut fields {
                remap_field(field, value, &scope);
            }
            FlatEntity {
                id: rename(&entity.id),
                origin: entity.origin.clone(),
                fields,
            }
        })
        .collect();
    let relations = |list: &[FlatRelation]| {
        let mut out: Vec<FlatRelation> = list
            .iter()
            .map(|r| FlatRelation {
                from: rename(&r.from),
                kind: r.kind.clone(),
                to: rename(&r.to),
            })
            .collect();
        out.sort();
        out
    };
    Ok(Flat {
        entities,
        relations: relations(&flat.relations),
        dropped_relations: relations(&flat.dropped_relations),
    })
}
