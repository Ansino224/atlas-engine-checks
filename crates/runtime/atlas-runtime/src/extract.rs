//! Extraction from an `atlas-ecs` world: the world matrices and renderables of the entities that
//! have them, copied into a [`Snapshot`]. The matrix goes to the renderer as it is (a shear from
//! a non-uniform parent scale is kept).

use std::any::TypeId;

use atlas_ecs::{ChunkView, Entity, World};
use atlas_math::Mat4;
use atlas_render::{Camera, DrawItem, Light};
use atlas_scene::{Links, WorldMatrix};
use atlas_scene_render::Part;

use crate::{Snapshot, SnapshotItem};

/// Marks an entity as drawable: which mesh (an id from `Renderer::add_mesh`) and what colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Renderable {
    /// Mesh id.
    pub mesh: usize,
    /// Linear RGBA colour.
    pub color: [f32; 4],
}

/// What a scene entity draws: the parts its `Look` or `Mesh` resolved to at load, each with
/// renderer ids and a matrix relative to the entity (see `atlas-scene-render`). An entity with
/// no world matrix yet is drawn at the origin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawable(pub Vec<Part>);

/// Marks an entity as moved by a cut (a teleport, a respawn): the picture of tick `.0` shows
/// it only at its new place, with no blend from the earlier picture ([`Snapshot::cut`]). The
/// tick is the one the simulation reaches when the tick that made the cut ends (the world's
/// tick plus one, during a system); `Physics::teleport` sets it. It is run state, not saved
/// and not in the world hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterpolationCut(pub u64);

/// The longest parent chain followed.
const MAX_DEPTH: usize = 1024; // fixed: far deeper than any scene; a guard against cycles

/// Whether `entity`, or a parent in `links` (those of `world`) that carries it, is moved by a cut
/// in the picture of `tick`.
pub(crate) fn is_cut(world: &World, links: Links<'_>, entity: Entity, tick: u64) -> bool {
    let mut next = Some(entity);
    for _ in 0..MAX_DEPTH {
        let Some(entity) = next else {
            return false;
        };
        if world
            .get::<InterpolationCut>(entity)
            .is_some_and(|cut| cut.0 == tick)
        {
            return true;
        }
        next = links.parent(entity);
    }
    false
}

/// Something that copies what rendering needs out of a world (the extract step for ECS worlds).
pub trait Extract {
    /// The picture of `world` at `tick`. It must not depend on the storage order of the world.
    fn extract(&self, tick: u64, world: &World) -> Snapshot;
}

/// The key of an entity in a snapshot: its generation and index, so a reused slot is a new thing
/// and is not blended with the entity that had it before.
#[must_use]
pub fn entity_key(entity: Entity) -> u64 {
    (u64::from(entity.generation()) << 32) | u64::from(entity.index())
}

/// Extracts every entity that has a [`WorldMatrix`] and a [`Renderable`], and every entity with a
/// [`Drawable`] (one item per part, told apart by the part index, after the renderable's item
/// when it has both), sorted by key then part (so
/// the result is the same whatever the storage order or the number of threads that built the
/// world).
#[derive(Clone, Copy, Debug)]
pub struct WorldExtract {
    /// The camera of every snapshot.
    pub camera: Camera,
    /// The light of every snapshot.
    pub light: Light,
    /// The clear colour of every snapshot.
    pub clear: [f64; 4],
}

impl WorldExtract {
    /// An extractor with the given camera, light and clear colour.
    #[must_use]
    pub fn new(camera: Camera, light: Light, clear: [f64; 4]) -> Self {
        Self {
            camera,
            light,
            clear,
        }
    }
}

/// Column `T` of a chunk, when its archetype has one.
fn column<'w, T: 'static>(chunk: &ChunkView<'w>) -> Option<&'w [T]> {
    chunk
        .column(TypeId::of::<T>())?
        .downcast_ref::<Vec<T>>()
        .map(Vec::as_slice)
}

/// The draw items of one chunk, pushed to `items` with their keys and parts, and the keys
/// of its entities cut in `cut_in` (the world, its links and the tick of a picture with a cut),
/// pushed to `cuts`.
fn extract_chunk(
    chunk: &ChunkView<'_>,
    cut_in: Option<(&World, Links<'_>, u64)>,
    items: &mut Vec<SnapshotItem>,
    cuts: &mut Vec<u64>,
) {
    let renderables = column::<Renderable>(chunk);
    let drawables = column::<Drawable>(chunk);
    if renderables.is_none() && drawables.is_none() {
        return;
    }
    let matrices = column::<WorldMatrix>(chunk);
    for (row, entity) in chunk.entities().iter().enumerate() {
        let key = entity_key(*entity);
        if cut_in.is_some_and(|(world, links, tick)| is_cut(world, links, *entity, tick)) {
            cuts.push(key);
        }
        let matrix = matrices.and_then(|m| m.get(row)).map(|m| m.0);
        let mut next = 0_u32;
        if let (Some(matrix), Some(renderable)) = (matrix, renderables.and_then(|r| r.get(row))) {
            next = 1;
            items.push(SnapshotItem {
                key,
                part: 0,
                item: DrawItem {
                    mesh: renderable.mesh,
                    matrix,
                    color: renderable.color,
                    texture: None,
                    material: None,
                },
            });
        }
        let Some(drawable) = drawables.and_then(|d| d.get(row)) else {
            continue;
        };
        let world_matrix = matrix.unwrap_or(Mat4::IDENTITY);
        for (part, p) in (next..).zip(&drawable.0) {
            items.push(SnapshotItem {
                key,
                part,
                item: DrawItem {
                    mesh: p.mesh,
                    matrix: world_matrix * p.matrix,
                    color: p.color,
                    texture: p.texture,
                    material: p.material,
                },
            });
        }
    }
}

impl Extract for WorldExtract {
    /// Reads the chunks that hold a [`Renderable`] or a [`Drawable`] column only, row by row
    /// (no lookup per entity), into one buffer sized up front, sorts it by key and part (one
    /// pass when it is in order already) and hands it to the snapshot without a copy; an
    /// entity whose [`InterpolationCut`] is of `tick`, or that such an entity carries, is marked
    /// cut.
    fn extract(&self, tick: u64, world: &World) -> Snapshot {
        let mut rows = 0;
        let mut cut_now = false;
        world.for_each_chunk_view(|chunk| {
            if column::<Renderable>(&chunk).is_some() {
                rows += chunk.entities().len();
            }
            cut_now |= column::<InterpolationCut>(&chunk)
                .is_some_and(|cuts| cuts.iter().any(|cut| cut.0 == tick));
        });
        // The parents are read only in the picture of a cut.
        let cut_in = cut_now.then(|| (world, Links::new(world), tick));
        let mut items: Vec<SnapshotItem> = Vec::with_capacity(rows);
        let mut cuts = Vec::new();
        world.for_each_chunk_view(|chunk| extract_chunk(&chunk, cut_in, &mut items, &mut cuts));
        items.sort_by_key(|i| (i.key, i.part));
        let mut snapshot = Snapshot::new(tick, self.camera, self.light, self.clear);
        snapshot.set_items(items);
        for key in cuts {
            snapshot.cut(key);
        }
        snapshot
    }
}
