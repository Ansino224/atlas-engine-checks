//! Extraction from an `atlas-ecs` world: the world matrices and renderables of the entities that
//! have them, copied into a [`Snapshot`]. The matrix goes to the renderer as it is (a shear from
//! a non-uniform parent scale is kept).
//!
//! What was read of a chunk is kept, and a chunk no one wrote since is not read again: its block
//! is shared by the pictures. The chunks that were written are read on every worker, each into a
//! block of its own.
//!
//! What has a turn once in several steps is drawn on its way to its pose (`slow_pose.rs`).

use std::any::TypeId;
use std::sync::{Arc, Mutex};

use atlas_ecs::{ChunkKey, ChunkView, Entity, JobSystem, Timeline, World};
use atlas_math::{Mat4, Transform};
use atlas_render::{Camera, DrawItem, Light};
use atlas_scene::{Links, LocalTransform, Parent, WorldMatrix};
use atlas_scene_render::Part;

use crate::slow_pose::{Left, Next, Rates, Slow};
use crate::snapshot::{decompose, root_pose};
use crate::snapshot_list::{Block, List, Order};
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
pub(crate) const MAX_DEPTH: usize = 1024; // fixed: far deeper than any scene; a guard against cycles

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
    /// The picture of `world` at `tick`, made on the threads of `jobs`. It must not depend on the
    /// storage order of the world or on the number of threads.
    fn extract(&self, tick: u64, world: &World, jobs: &JobSystem) -> Snapshot;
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
///
/// An entity whose level gives it a turn once in several steps goes to its new pose over that
/// period, from the pose of the last picture, and so does what it carries.
///
/// It keeps what it read, so the next picture of the same world reads only the chunks written
/// since; a clone starts with nothing kept.
#[derive(Clone, Debug)]
pub struct WorldExtract {
    /// The camera of every snapshot.
    pub camera: Camera,
    /// The light of every snapshot.
    pub light: Light,
    /// The clear colour of every snapshot.
    pub clear: [f64; 4],
    kept: Kept,
}

impl WorldExtract {
    /// An extractor with the given camera, light and clear colour.
    #[must_use]
    pub fn new(camera: Camera, light: Light, clear: [f64; 4]) -> Self {
        Self {
            camera,
            light,
            clear,
            kept: Kept::default(),
        }
    }

    /// How many chunks the last picture read.
    #[cfg(test)]
    pub(crate) fn chunks_read(&self) -> usize {
        self.kept
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .read
    }
}

/// Column `T` of a chunk, when its archetype has one.
pub(crate) fn column<'w, T: 'static>(chunk: &ChunkView<'w>) -> Option<&'w [T]> {
    chunk
        .column(TypeId::of::<T>())?
        .downcast_ref::<Vec<T>>()
        .map(Vec::as_slice)
}

/// Whether a column of one of the types `ids` in `chunk` may have been written since the world
/// was at `tick` (in the same [`Timeline`]): a mark of that very tick counts, since the write may
/// have come after the look at it. Everything that enters, leaves or moves within a chunk marks
/// all its columns.
pub(crate) fn written_since(chunk: &ChunkView<'_>, ids: &[TypeId], tick: u64) -> bool {
    let marks = chunk.type_ids().iter().zip(chunk.change_ticks());
    marks
        .into_iter()
        .any(|(id, mark)| *mark >= tick && ids.contains(id))
}

/// The most blocks kept to be filled again for one chunk: two pictures and the one drawn hold
/// the others.
const SPARE: usize = 3; // fixed: the pictures alive at once in a run

/// What a [`WorldExtract`] read, behind a lock because a picture is taken through `&self`.
#[derive(Default)]
struct Kept(Mutex<Reading>);

impl Clone for Kept {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Kept")
    }
}

/// The items of every chunk that draws something, as they were when the world was at `at`.
#[derive(Default)]
struct Reading {
    timeline: Option<Timeline>,
    at: u64,
    /// The tick and the step of the world ([`World::step`]) of the last picture.
    tick: u64,
    step: u64,
    /// By the place of the chunk in the world.
    chunks: Vec<KeptChunk>,
    /// The chunks that have items, by their first key: the blocks of a picture.
    places: Vec<usize>,
    order: Arc<Order>,
    /// How many chunks were read.
    read: usize,
}

struct KeptChunk {
    key: ChunkKey,
    /// What the last picture has of it.
    block: Arc<Block>,
    /// What is on its way in it, or was late.
    slow: Option<Slow>,
    /// Blocks of earlier pictures, whose buffers are filled again when no picture has them.
    spare: Vec<Arc<Block>>,
}

impl KeptChunk {
    /// A block to fill: one of a picture that is gone, or a new one.
    fn buffer(&mut self) -> Block {
        let free = self.spare.iter().position(|b| Arc::strong_count(b) == 1);
        let free = free.map(|at| self.spare.swap_remove(at));
        free.and_then(Arc::into_inner).unwrap_or_default()
    }

    /// Ends every way in it: the pictures have it as the world does.
    fn arrive(&mut self) {
        if let Some(slow) = self.slow.take() {
            self.block = Arc::clone(slow.truth());
        }
    }

    /// Keeps `block`, which no later picture has, to be filled again.
    fn retire(&mut self, block: Arc<Block>) {
        let is = |other: &Arc<Block>| Arc::ptr_eq(other, &block);
        let truth = self.slow.as_ref().map(Slow::truth);
        if block.items.capacity() == 0
            || is(&self.block)
            || truth.is_some_and(is)
            || self.spare.iter().any(is)
        {
            return;
        }
        self.spare.push(block);
        // One with things on their way has two blocks.
        let most = SPARE + if self.slow.is_some() { 2 } else { 0 };
        if self.spare.len() > most {
            self.spare.remove(0);
        }
    }
}

/// A chunk to read.
struct Work<'w> {
    chunk: ChunkView<'w>,
    /// Its index in [`Reading::chunks`].
    at: usize,
    before: Arc<Block>,
    block: Block,
    /// Whether the keys and parts are those of `before`.
    same_keys: bool,
}

impl Reading {
    /// Brings what is kept up to date with `world` and gives the items of the picture of `tick`.
    fn update(&mut self, tick: u64, world: &World, jobs: &JobSystem) -> List {
        let timeline = world.timeline();
        if self.timeline.as_ref() != Some(&timeline) {
            *self = Self {
                timeline: Some(timeline),
                ..Self::default()
            };
        }
        let ids = [
            TypeId::of::<Renderable>(),
            TypeId::of::<Drawable>(),
            TypeId::of::<WorldMatrix>(),
            TypeId::of::<LocalTransform>(),
        ];
        let step = world.step();
        let steps = (std::mem::replace(&mut self.step, step), step);
        if steps.1 < steps.0 {
            // The world went back: the picture starts at the poses it has.
            self.chunks.iter_mut().for_each(KeptChunk::arrive);
        }
        let rates = Rates::new(world, (std::mem::replace(&mut self.tick, tick), tick));
        let (mut next, mut left) = (Vec::new(), Left::new());
        let mut gone = |old: &KeptChunk| {
            if let Some(slow) = &old.slow {
                slow.leavers(&old.block, &Block::default(), &mut left);
            }
        };
        let mut work = Vec::new();
        let mut old = std::mem::take(&mut self.chunks).into_iter().peekable();
        let mut same_layout = true;
        for chunk in world.chunk_views() {
            if column::<Renderable>(&chunk).is_none() && column::<Drawable>(&chunk).is_none() {
                continue;
            }
            let key = chunk.key();
            // The chunks come by their place too: one that is passed over is gone.
            while let Some(old) = old.next_if(|o| o.key < key) {
                gone(&old);
                same_layout = false;
            }
            let known = old.next_if(|o| o.key == key);
            let read = known.is_none() || written_since(&chunk, &ids, self.at);
            let mut kept = known.unwrap_or_else(|| {
                same_layout = false;
                KeptChunk {
                    key,
                    block: Arc::default(),
                    slow: None,
                    spare: Vec::new(),
                }
            });
            if read {
                work.push(Work {
                    chunk,
                    at: self.chunks.len(),
                    before: Arc::clone(&kept.block),
                    block: kept.buffer(),
                    same_keys: false,
                });
            } else if let Some(slow) = kept
                .slow
                .take_if(|slow| steps.0 < steps.1 && slow.moves(steps.0))
            {
                next.push(Next {
                    chunk: None,
                    at: self.chunks.len(),
                    shown: Arc::clone(&kept.block),
                    truth: Arc::clone(slow.truth()),
                    slow: Some(slow),
                    same_keys: true,
                    out: kept.buffer(),
                    old: None,
                });
            } else {
                kept.spare.clear();
            }
            self.chunks.push(kept);
        }
        for old in old {
            gone(&old);
            same_layout = false;
        }
        self.at = world.tick();
        self.read = work.len();
        match work.as_mut_slice() {
            [one] => one.read(),
            all => jobs.parallel_for_each_mut(all, Work::read),
        }
        same_layout &= work.iter().all(|done| done.same_keys);
        self.take_read(work, &rates, (&mut next, &mut left));
        match next.as_mut_slice() {
            [] => {}
            [one] => one.run(&rates, &left, steps),
            all => jobs.parallel_for_each_mut(all, |n| n.run(&rates, &left, steps)),
        }
        self.take_next(next);
        if !same_layout {
            self.lay_out();
        }
        let blocks = self.places.iter().filter_map(|at| self.chunks.get(*at));
        let blocks = blocks.map(|kept| Arc::clone(&kept.block)).collect();
        List::extracted(blocks, Arc::clone(&self.order))
    }

    /// Takes the chunks that were read. Those in which something may go slowly are added to `next`,
    /// and what left its chunk on its way to `left`.
    fn take_read<'w>(
        &mut self,
        work: Vec<Work<'w>>,
        rates: &Rates<'_>,
        (next, left): (&mut Vec<Next<'w>>, &mut Left),
    ) {
        for done in work.iter().filter(|done| !done.same_keys) {
            let slow = self.chunks.get(done.at).and_then(|k| k.slow.as_ref());
            if let Some(slow) = slow {
                slow.leavers(&done.before, &done.block, left);
            }
        }
        for done in work {
            let Some(kept) = self.chunks.get_mut(done.at) else {
                continue;
            };
            let slowly = kept.slow.is_some()
                || rates.reaches(&done.chunk)
                || !done.same_keys && !left.is_empty();
            if slowly {
                next.push(Next {
                    chunk: Some(done.chunk),
                    at: done.at,
                    shown: done.before,
                    truth: Arc::new(done.block),
                    slow: kept.slow.take(),
                    same_keys: done.same_keys,
                    out: kept.buffer(),
                    old: None,
                });
                continue;
            }
            drop(done.before);
            let before = std::mem::replace(&mut kept.block, Arc::new(done.block));
            kept.retire(before);
        }
    }

    /// Takes the pictures of the chunks in which something may go slowly.
    fn take_next(&mut self, next: Vec<Next<'_>>) {
        for done in next {
            if let Some(kept) = self.chunks.get_mut(done.at) {
                let before = std::mem::replace(&mut kept.block, done.shown);
                kept.slow = done.slow;
                let unused = Arc::new(done.out);
                for block in [Some(before), done.old, Some(unused)].into_iter().flatten() {
                    kept.retire(block);
                }
            }
        }
    }

    /// Finds the order of the items again: some key came, went or moved.
    fn lay_out(&mut self) {
        let first = |kept: &KeptChunk| kept.block.items.first().map(|i| i.key);
        let chunks = self.chunks.iter().enumerate();
        let mut places: Vec<(u64, usize)> = chunks
            .filter_map(|(at, kept)| Some((first(kept)?, at)))
            .collect();
        places.sort_unstable();
        self.places = places.into_iter().map(|(_, at)| at).collect();
        let blocks = self.places.iter().filter_map(|at| self.chunks.get(*at));
        let blocks: Vec<_> = blocks.map(|kept| Arc::clone(&kept.block)).collect();
        self.order = Arc::new(Order::of(&blocks));
    }
}

impl Work<'_> {
    /// Reads the items of the chunk into the block, by key and part.
    fn read(&mut self) {
        // Filled in a local value: the lengths of the blocks of two workers lie side by side.
        let mut block = std::mem::take(&mut self.block);
        block.items.clear();
        block.poses.clear();
        read_chunk(&self.chunk, &mut block);
        let key = |i: &SnapshotItem| (i.key, i.part);
        let before = self.before.items.iter().map(key);
        self.same_keys = block.items.iter().map(key).eq(before);
        self.block = block;
    }
}

/// The rows of `entities` by key, or `None` when they are in that order already.
fn rows_by_key(entities: &[Entity]) -> Option<Vec<usize>> {
    if entities.is_sorted_by_key(|e| entity_key(*e)) {
        return None;
    }
    let mut keyed: Vec<(u64, usize)> = entities
        .iter()
        .enumerate()
        .map(|(row, entity)| (entity_key(*entity), row))
        .collect();
    keyed.sort_unstable();
    Some(keyed.into_iter().map(|(_, row)| row).collect())
}

/// The draw items of one chunk, pushed to `out` with their poses by key and part.
fn read_chunk(chunk: &ChunkView<'_>, out: &mut Block) {
    let renderables = column::<Renderable>(chunk);
    let drawables = column::<Drawable>(chunk);
    let matrices = column::<WorldMatrix>(chunk);
    // The matrix of an entity without a parent is that of its own transform.
    let locals = column::<LocalTransform>(chunk).filter(|_| column::<Parent>(chunk).is_none());
    let entities = chunk.entities();
    let rows = rows_by_key(entities);
    out.items.reserve(entities.len());
    out.poses.reserve(entities.len());
    for place in 0..entities.len() {
        let row = rows.as_ref().map_or(Some(place), |r| r.get(place).copied());
        let Some((row, entity)) = row.and_then(|row| Some((row, entities.get(row)?))) else {
            continue;
        };
        let key = entity_key(*entity);
        let matrix = matrices.and_then(|m| m.get(row)).map(|m| m.0);
        let world_matrix = matrix.unwrap_or(Mat4::IDENTITY);
        let pose = || match locals.and_then(|l| l.get(row)) {
            Some(local) => root_pose(&local.0, &world_matrix),
            None => decompose(&world_matrix),
        };
        let mut next = 0_u32;
        if let (Some(matrix), Some(renderable)) = (matrix, renderables.and_then(|r| r.get(row))) {
            next = 1;
            let item = DrawItem {
                mesh: renderable.mesh,
                matrix,
                color: renderable.color,
                texture: None,
                material: None,
            };
            out.push(SnapshotItem { key, part: 0, item }, pose());
        }
        let Some(drawable) = drawables.and_then(|d| d.get(row)) else {
            continue;
        };
        for (part, p) in (next..).zip(&drawable.0) {
            let matrix = world_matrix * p.matrix;
            let pose: Option<Transform> = if p.matrix == Mat4::IDENTITY {
                pose()
            } else {
                decompose(&matrix)
            };
            let item = DrawItem {
                mesh: p.mesh,
                matrix,
                color: p.color,
                texture: p.texture,
                material: p.material,
            };
            out.push(SnapshotItem { key, part, item }, pose);
        }
    }
}

/// The keys of the drawn entities that a cut moves in the picture of `tick`: their
/// [`InterpolationCut`] is of `tick`, or that of a parent that carries them is.
fn cuts(world: &World, tick: u64) -> Vec<u64> {
    let cut_now = world.chunk_views().any(|chunk| {
        column::<InterpolationCut>(&chunk).is_some_and(|cuts| cuts.iter().any(|cut| cut.0 == tick))
    });
    if !cut_now {
        // The parents are read only in the picture of a cut.
        return Vec::new();
    }
    let links = Links::new(world);
    let drawn = world.chunk_views().filter(|chunk| {
        column::<Renderable>(chunk).is_some() || column::<Drawable>(chunk).is_some()
    });
    let entities = drawn.flat_map(|chunk| chunk.entities());
    let cut = entities.filter(|entity| is_cut(world, links, **entity, tick));
    cut.map(|entity| entity_key(*entity)).collect()
}

impl Extract for WorldExtract {
    /// Reads the chunks with a [`Renderable`] or a [`Drawable`] that were written since the last
    /// picture, in parallel, and shares the items of the others with it.
    fn extract(&self, tick: u64, world: &World, jobs: &JobSystem) -> Snapshot {
        let mut snapshot = Snapshot::new(tick, self.camera, self.light, self.clear);
        let list = {
            let lock = self.kept.0.lock();
            // After a panic half of it may be kept: all is read again.
            let mut reading = lock.unwrap_or_else(|poisoned| {
                self.kept.0.clear_poison();
                let mut reading = poisoned.into_inner();
                *reading = Reading::default();
                reading
            });
            reading.update(tick, world, jobs)
        };
        snapshot.set_list(list);
        for key in cuts(world, tick) {
            snapshot.cut(key);
        }
        snapshot
    }
}
