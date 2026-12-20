//! Spawning a flattened or a cooked scene into a world, and the copy of a flattened prefab a spawn
//! in a run makes.

use std::collections::BTreeMap;

use atlas_core::Result;
use atlas_ecs::{Bundle, Component, Entity, World};
use atlas_format::StableId;

use crate::cooked::CookedScene;
use crate::flatten::{remap_refs, Flat, FlatEntity, FlatRelation};
use crate::hierarchy::{LocalTransform, Parent, WorldMatrix};
use crate::registry::Bare;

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
                remap_refs(field, value, &scope);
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

/// The most rows spawned in one batch: their bundles are in memory twice until it ends.
const BATCH: usize = 16_384; // fixed: 4 MB of bundles of 240 bytes; speed only, never the result

/// The rows of a cooked scene and the entities they will be, in table order.
pub(crate) struct Rows<'s, 'a> {
    /// The scene.
    pub(crate) scene: &'s CookedScene<'a>,
    /// The first entity is [`World::next_entity`] of 0, and so on.
    pub(crate) entities: Vec<Entity>,
}

impl Rows<'_, '_> {
    fn local(&self, row: usize) -> LocalTransform {
        self.scene.local(row)
    }

    fn matrix(&self, row: usize) -> WorldMatrix {
        self.scene.matrix(row)
    }

    fn parent(&self, row: usize) -> Parent {
        let parent = self.scene.parent(row).unwrap_or(row);
        Parent(self.entities[parent])
    }

    /// Spawns every row, the consecutive ones of one shape in one batch (of [`BATCH`] at most): `spawn` gets the world,
    /// the rows of a batch and whether they have a transform and a parent.
    fn in_runs(
        &self,
        world: &mut World,
        mut spawn: impl FnMut(&mut World, std::ops::Range<usize>, (bool, bool)) -> Result<()>,
    ) -> Result<()> {
        let shape = |row| (self.scene.is_placed(row), self.scene.parent(row).is_some());
        let mut start = 0;
        while start < self.entities.len() {
            let here = shape(start);
            let mut end = start + 1;
            let last = self.entities.len().min(start + BATCH);
            while end < last && shape(end) == here {
                end += 1;
            }
            spawn(world, start..end, here)?;
            start = end;
        }
        Ok(())
    }
}

/// Spawns one batch, the bundle of each row made by `make`.
fn batch<B: Bundle>(
    world: &mut World,
    rows: std::ops::Range<usize>,
    make: impl Fn(usize) -> B,
) -> Result<()> {
    world.spawn_bulk(rows.map(make).collect()).map(drop)
}

/// Spawns the rows of a cooked scene, each with the component `name` makes of its identifier.
pub(crate) fn spawn_named<T: Component>(
    world: &mut World,
    rows: &Rows<'_, '_>,
    name: fn(&StableId) -> T,
) -> Result<()> {
    let t = |row: usize| name(rows.scene.id(row));
    let (l, m, p) = (|r| rows.local(r), |r| rows.matrix(r), |r| rows.parent(r));
    let placed = rows.scene.has_matrices();
    rows.in_runs(world, |world, run, (local, parent)| {
        match (local, parent, placed) {
            (true, true, true) => batch(world, run, |r| (t(r), l(r), p(r), m(r))),
            (true, true, false) => batch(world, run, |r| (t(r), l(r), p(r))),
            (true, false, true) => batch(world, run, |r| (t(r), l(r), m(r))),
            (true, false, false) => batch(world, run, |r| (t(r), l(r))),
            (false, true, _) => batch(world, run, |r| (t(r), p(r))),
            (false, false, _) => batch(world, run, |r| (t(r),)),
        }
    })
}

/// Spawns the rows of a cooked scene; one without a transform gets [`Bare`], since an entity needs a
/// component to exist.
pub(crate) fn spawn_unnamed(world: &mut World, rows: &Rows<'_, '_>) -> Result<()> {
    let (l, m, p) = (|r| rows.local(r), |r| rows.matrix(r), |r| rows.parent(r));
    let placed = rows.scene.has_matrices();
    rows.in_runs(world, |world, run, (local, parent)| {
        match (local, parent, placed) {
            (true, true, true) => batch(world, run, |r| (l(r), p(r), m(r))),
            (true, true, false) => batch(world, run, |r| (l(r), p(r))),
            (true, false, true) => batch(world, run, |r| (l(r), m(r))),
            (true, false, false) => batch(world, run, |r| (l(r),)),
            (false, true, _) => batch(world, run, |r| (Bare, p(r))),
            (false, false, _) => batch(world, run, |_| (Bare,)),
        }
    })
}
