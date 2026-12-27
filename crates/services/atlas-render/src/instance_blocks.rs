//! Things that stay where they are, in blocks the GPU keeps (SCL-2): the caller hands them over by
//! group ([`crate::Renderer::set_still`]), and they are sent once, however the camera moves.
//!
//! The items of a group are sorted by what draws them and by place and cut in blocks of
//! [`BLOCK`]. A block has an anchor in `f64`; its matrices are relative to it, in `f32`. A frame
//! sends only the anchor minus the camera for each block, which the vertex stage adds, and tests
//! the sphere of a block before those of its instances. The two roundings leave an instance
//! within one `f32` step of where a camera-relative matrix puts it, at any distance from the
//! origin of the world.
//!
//! What cannot be kept this way is **loose** and drawn with the moving things of every frame: a
//! blended item (sorted from the camera), a skinned mesh (its palette moves its bounds), a place
//! that is not a finite number, and a block of fewer than [`LONELY`] instances, which would cost
//! more than it gives. Where the vertex stage cannot read a storage buffer everything is loose.

use std::collections::BTreeMap;

use atlas_math::{Mat4, Real, ToGpu, Vec3};

use crate::cull::item_sphere;
use crate::instances::{
    facing, relative, write, DrawItem, Facing, MeshInfo, INSTANCE_BYTES, INSTANCE_FLOATS,
};
use crate::AlphaMode;

/// Instances of a full block, and the places of one in the buffer.
pub(crate) const BLOCK: usize = 64; // fixed: gpu-driven-culling section 2, the unit of culling
/// The fewest instances a block is worth.
const LONELY: usize = 8; // fixed: gpu-driven-culling section 5
/// The side of the cells of the world no block crosses, metres: in a block a place is good to
/// 15 micrometres.
const WIDE: Real = 256.0; // fixed: half of it times the f32 epsilon is the error of a place
/// Steps of a cell on each axis in the order of its instances.
const STEPS: Real = 1024.0; // fixed: the ten bits of `spread`
/// Bytes of one block's offset: a `vec4<f32>`.
pub(crate) const OFFSET_BYTES: usize = 16; // fixed: GPU layout of `block_offsets` in shader.wgsl
/// The blocks the buffers hold when the first is made.
const FIRST_CAPACITY: usize = 16; // fixed: grows to the next power of two

/// What the draws of a block have in common: facing, mesh, texture and material.
pub(crate) type Bucket = (Facing, usize, Option<usize>, Option<usize>);

/// A bounding sphere.
type Sphere = (Vec3, Real);

/// What the renderer sent for the instances of its last frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InstanceWrites {
    /// The instances written: the moving ones, and the still ones that are new or changed.
    pub instances: usize,
    /// The bytes sent: the instances and the offset of each block.
    pub bytes: usize,
}

/// Up to [`BLOCK`] instances drawn alike.
#[derive(Debug)]
struct Block {
    bucket: Bucket,
    anchor: Vec3,
    /// What holds the spheres of its instances, relative to the anchor.
    sphere: Sphere,
    /// The sphere of each instance relative to the anchor, and its layers.
    items: Vec<(Sphere, u32)>,
    /// The layers one of its instances is on, and those all are on.
    layers: (u32, u32),
}

impl Block {
    /// Finds the sphere and the layers of the whole again.
    fn bound(&mut self) {
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        self.layers = (0, u32::MAX);
        for ((centre, radius), layers) in &self.items {
            low = low.min(*centre - Vec3::splat(*radius));
            high = high.max(*centre + Vec3::splat(*radius));
            self.layers = (self.layers.0 | layers, self.layers.1 & layers);
        }
        let middle = (low + high) * 0.5;
        let reach = |((c, r), _): &(Sphere, u32)| (*c - middle).length() + r;
        self.sphere = (middle, self.items.iter().map(reach).fold(0.0, Real::max));
    }
}

/// Where an item of a group is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// The block and the row in it.
    Kept(usize, usize),
    /// Its place in the group's own loose items.
    Loose(usize),
}

/// The items of one key.
#[derive(Debug, Default)]
struct Group {
    /// The place of each item, in the order they were given.
    places: Vec<Place>,
    blocks: Vec<usize>,
    loose: Vec<(DrawItem, u32)>,
}

/// A run of instances of one block, in the buffer of the blocks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece {
    pub(crate) bucket: Bucket,
    pub(crate) first: u32,
    pub(crate) count: u32,
}

/// The groups, their blocks, and what the GPU has not been sent yet.
#[derive(Debug, Default)]
pub(crate) struct InstanceBlocks {
    groups: BTreeMap<u64, Group>,
    /// By their place in the buffer.
    blocks: Vec<Option<Block>>,
    /// The blocks by bucket, then by place, so that neighbours are drawn in one call.
    order: Vec<usize>,
    /// The instances as the GPU has them, [`BLOCK`] places a block.
    bytes: Vec<u8>,
    /// How many blocks the GPU buffers hold.
    capacity: usize,
    /// The blocks to send, those emptied since among them: a block that comes there and has the
    /// bytes that are here already must still reach the GPU.
    changed: Vec<usize>,
    /// No place of a block before this one is empty.
    free: usize,
    /// Every loose item with its layers.
    loose: (Vec<DrawItem>, Vec<u32>),
    /// One item of each bucket: what the checks of a frame read.
    samples: Vec<DrawItem>,
    /// Everything is loose.
    off: bool,
}

/// Appends the instance bytes of `item` relative to `anchor` in block `at`.
fn encode(out: &mut Vec<u8>, item: &DrawItem, (anchor, at): (Vec3, usize), info: &MeshInfo) {
    write(out, item, anchor, info);
    #[expect(clippy::cast_precision_loss, reason = "blocks are far fewer than 2^24")]
    let block = (at + 1) as f32;
    // The last float, the w of the third normal-matrix column. The first offset is that of what
    // is relative to the camera already.
    let last = out.len().saturating_sub(4);
    if let Some(to) = out.get_mut(last..) {
        to.copy_from_slice(&block.to_ne_bytes());
    }
}

/// The sphere of `item` relative to `anchor`.
fn sphere_of(item: &DrawItem, anchor: Vec3, info: &MeshInfo) -> Sphere {
    item_sphere(&relative(item.matrix, anchor), info)
}

fn place_of(item: &DrawItem) -> Vec3 {
    item.matrix.w_axis.truncate()
}

fn bucket_of(item: &DrawItem, info: &MeshInfo) -> Bucket {
    let facing = facing(&item.matrix, info);
    (facing, item.mesh, item.texture, item.material)
}

/// The low ten bits of `v`, two apart.
fn spread(v: u64) -> u64 {
    let v = v & 0x3ff;
    let v = (v | (v << 16)) & 0x0300_00ff;
    let v = (v | (v << 8)) & 0x0300_f00f;
    let v = (v | (v << 4)) & 0x030c_30c3;
    (v | (v << 2)) & 0x0924_9249
}

/// The cell of the world `place` is in, and its place on the curve through the cell that keeps
/// neighbours together (Morton).
fn cell(place: Vec3) -> ([i64; 3], u64) {
    let corner = (place / WIDE).floor();
    let inside = (place / WIDE - corner) * STEPS;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a cell past the integers is the last one, and the steps are 0 to 1024"
    )]
    let (corner, [x, y, z]) = (
        corner.to_array().map(|v| v as i64),
        inside.to_array().map(|v| spread(v as u64)),
    );
    (corner, x | (y << 1) | (z << 2))
}

impl InstanceBlocks {
    /// Gives the group `key` these items and their layers (one past the end is on layer 0), in
    /// place of those it had. An item in the place of one drawn alike and close to its block
    /// changes that block alone; otherwise the group is cut again, and only the blocks that
    /// differ are sent. `info` is `None` for a mesh that cannot stay in a block.
    pub(crate) fn set(
        &mut self,
        key: u64,
        items: &[DrawItem],
        layers: &[u32],
        info: &dyn Fn(usize) -> Option<MeshInfo>,
    ) {
        let layers_of = |i: usize| layers.get(i).copied().unwrap_or(1);
        // Skinned, unknown and blended meshes and places without a number have no block.
        let kept = |item: &DrawItem| {
            info(item.mesh).filter(|m| m.alpha != AlphaMode::Blend && item.matrix.is_finite())
        };
        if !self.change(key, items, &layers_of, &kept) {
            self.cut(key, items, &layers_of, &kept);
        }
        self.list();
    }

    /// Takes the group `key` out; `false` when there is none.
    pub(crate) fn remove(&mut self, key: u64) -> bool {
        let had = self.release(key);
        if had {
            self.list();
        }
        had
    }

    pub(crate) fn has(&self, key: u64) -> bool {
        self.groups.contains_key(&key)
    }

    /// Takes out the groups that draw with something `gone`.
    pub(crate) fn forget(&mut self, gone: impl Fn(&DrawItem) -> bool) {
        if !self.samples.iter().any(&gone) {
            return;
        }
        let drawn = |at: &usize| {
            let block = self.blocks.get(*at).and_then(Option::as_ref);
            block.is_some_and(|b| gone(&sample(b.bucket)))
        };
        let of = |g: &Group| g.blocks.iter().any(drawn) || g.loose.iter().any(|(i, _)| gone(i));
        let groups = self.groups.iter().filter(|(_, group)| of(group));
        let keys: Vec<u64> = groups.map(|(key, _)| *key).collect();
        for key in keys {
            self.release(key);
        }
        self.list();
    }

    /// Makes everything loose, or cuts no longer so.
    pub(crate) fn set_off(&mut self, off: bool) {
        if self.off != off {
            self.off = off;
            self.list();
        }
    }

    /// Changes the items of `key` where they are; `false`, with nothing changed, when they do
    /// not all fit there.
    fn change(
        &mut self,
        key: u64,
        items: &[DrawItem],
        layers_of: &dyn Fn(usize) -> u32,
        kept: &dyn Fn(&DrawItem) -> Option<MeshInfo>,
    ) -> bool {
        let Some(group) = self.groups.get_mut(&key) else {
            return false;
        };
        let fits = |(item, place): (&DrawItem, &Place)| match place {
            Place::Kept(at, _) => {
                let block = self.blocks.get(*at).and_then(Option::as_ref);
                block.zip(kept(item)).is_some_and(|(block, info)| {
                    let away = (place_of(item) - block.anchor).abs().max_element();
                    bucket_of(item, &info) == block.bucket && away <= WIDE
                })
            }
            Place::Loose(at) => {
                let alike = |old: &DrawItem| {
                    (old.mesh, old.texture, old.material)
                        == (item.mesh, item.texture, item.material)
                };
                group.loose.get(*at).is_some_and(|(old, _)| alike(old))
            }
        };
        if group.places.len() != items.len() || !items.iter().zip(&group.places).all(fits) {
            return false;
        }
        let mut bytes = Vec::with_capacity(INSTANCE_BYTES);
        for (i, (item, place)) in items.iter().zip(&group.places).enumerate() {
            match *place {
                Place::Loose(at) => {
                    if let Some(old) = group.loose.get_mut(at) {
                        *old = (*item, layers_of(i));
                    }
                }
                Place::Kept(at, row) => {
                    let block = self.blocks.get_mut(at).and_then(Option::as_mut);
                    let (Some(block), Some(info)) = (block, kept(item)) else {
                        continue;
                    };
                    bytes.clear();
                    encode(&mut bytes, item, (block.anchor, at), &info);
                    let first = (at * BLOCK + row) * INSTANCE_BYTES;
                    if let Some(old) = self.bytes.get_mut(first..first + INSTANCE_BYTES) {
                        if old != bytes.as_slice() {
                            old.copy_from_slice(&bytes);
                            self.changed.push(at);
                        }
                    }
                    if let Some(old) = block.items.get_mut(row) {
                        *old = (sphere_of(item, block.anchor, &info), layers_of(i));
                    }
                }
            }
        }
        for at in &group.blocks {
            if let Some(block) = self.blocks.get_mut(*at).and_then(Option::as_mut) {
                block.bound();
            }
        }
        true
    }

    /// Cuts the items of `key` in blocks.
    fn cut(
        &mut self,
        key: u64,
        items: &[DrawItem],
        layers_of: &dyn Fn(usize) -> u32,
        kept: &dyn Fn(&DrawItem) -> Option<MeshInfo>,
    ) {
        self.release(key);
        let mut group = Group {
            places: vec![Place::Loose(0); items.len()],
            ..Group::default()
        };
        let mut sorted = Vec::with_capacity(items.len());
        let mut loose = Vec::new();
        for (i, item) in items.iter().enumerate() {
            match kept(item) {
                Some(info) => sorted.push((bucket_of(item, &info), cell(place_of(item)), i)),
                None => loose.push(i),
            }
        }
        sorted.sort_unstable();
        let alike = |a: &(Bucket, ([i64; 3], u64), usize), b: &(Bucket, ([i64; 3], u64), usize)| {
            (a.0, a.1 .0) == (b.0, b.1 .0)
        };
        for part in sorted.chunk_by(alike).flat_map(|cell| cell.chunks(BLOCK)) {
            if part.len() < LONELY {
                loose.extend(part.iter().map(|(_, _, i)| *i));
                continue;
            }
            let of = || {
                part.iter()
                    .filter_map(|(_, _, i)| Some((*i, items.get(*i)?)))
            };
            let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            for (_, item) in of() {
                low = low.min(place_of(item));
                high = high.max(place_of(item));
            }
            // Whole metres: a small move in the group does not move the anchor.
            let anchor = ((low + high) * 0.5).round();
            let at = self.free_place();
            let mut block = Block {
                bucket: part[0].0,
                anchor,
                sphere: (Vec3::ZERO, 0.0),
                items: Vec::with_capacity(part.len()),
                layers: (0, 0),
            };
            let mut bytes = Vec::with_capacity(part.len() * INSTANCE_BYTES);
            for (row, (i, item)) in of().enumerate() {
                let Some(info) = kept(item) else { continue };
                encode(&mut bytes, item, (anchor, at), &info);
                let sphere = sphere_of(item, anchor, &info);
                block.items.push((sphere, layers_of(i)));
                if let Some(place) = group.places.get_mut(i) {
                    *place = Place::Kept(at, row);
                }
            }
            block.bound();
            let first = at * BLOCK * INSTANCE_BYTES;
            if let Some(old) = self.bytes.get_mut(first..first + bytes.len()) {
                if old != bytes.as_slice() {
                    old.copy_from_slice(&bytes);
                    self.changed.push(at);
                }
            }
            if let Some(slot) = self.blocks.get_mut(at) {
                *slot = Some(block);
            }
            group.blocks.push(at);
        }
        loose.sort_unstable();
        for i in loose {
            if let (Some(item), Some(place)) = (items.get(i), group.places.get_mut(i)) {
                *place = Place::Loose(group.loose.len());
                group.loose.push((*item, layers_of(i)));
            }
        }
        self.groups.insert(key, group);
    }

    /// The first empty place of a block, the buffers grown when there is none. It is taken when
    /// a block is put there.
    fn free_place(&mut self) -> usize {
        let mut places = self.free..self.blocks.len();
        let empty = |at: &usize| self.blocks.get(*at).is_some_and(Option::is_none);
        let at = places.find(empty).unwrap_or(self.blocks.len());
        self.free = at;
        if at >= self.capacity {
            self.capacity = (at + 1).next_power_of_two().max(FIRST_CAPACITY);
            self.blocks.resize_with(self.capacity, || None);
            self.bytes.resize(self.capacity * BLOCK * INSTANCE_BYTES, 0);
            // New buffers hold nothing.
            self.changed = (0..self.capacity).collect();
        }
        at
    }

    /// Empties the places of the group `key`; `false` when there is none.
    fn release(&mut self, key: u64) -> bool {
        let Some(group) = self.groups.remove(&key) else {
            return false;
        };
        for at in group.blocks {
            if let Some(block) = self.blocks.get_mut(at) {
                *block = None;
            }
            self.free = self.free.min(at);
        }
        true
    }

    /// Finds the lists of a frame again: the order of the blocks, the loose items, a sample of
    /// each bucket.
    fn list(&mut self) {
        let blocks = &self.blocks;
        let bucket = |at: usize| Some(blocks.get(at)?.as_ref()?.bucket);
        self.changed.sort_unstable();
        self.changed.dedup();
        let places = (0..blocks.len()).filter_map(|at| Some((bucket(at)?, at)));
        let mut order: Vec<(Bucket, usize)> = places.collect();
        order.sort_unstable();
        self.order = order.iter().map(|(_, at)| *at).collect();
        order.dedup_by_key(|(bucket, _)| *bucket);
        let mut loose: Vec<(DrawItem, u32)> = Vec::new();
        for group in self.groups.values() {
            loose.extend_from_slice(&group.loose);
            if self.off {
                for at in &group.blocks {
                    loose.extend(self.decode(*at));
                }
            }
        }
        self.loose = loose.into_iter().unzip();
        self.samples = order.into_iter().map(|(b, _)| sample(b)).collect();
        self.samples.extend_from_slice(&self.loose.0);
    }

    /// The items of block `at` as they were given, their places within the `f32` step of the
    /// block.
    fn decode(&self, at: usize) -> Vec<(DrawItem, u32)> {
        let Some(block) = self.blocks.get(at).and_then(Option::as_ref) else {
            return Vec::new();
        };
        let first = at * BLOCK * INSTANCE_BYTES;
        let bytes = self.bytes.get(first..).unwrap_or(&[]);
        let instances = bytes.chunks_exact(INSTANCE_BYTES);
        let read = |(instance, (_, layers)): (&[u8], &(Sphere, u32))| {
            let mut floats = [0.0; INSTANCE_FLOATS];
            for (value, b) in floats.iter_mut().zip(instance.chunks_exact(4)) {
                *value = f32::from_ne_bytes([b[0], b[1], b[2], b[3]]);
            }
            let mut columns: [Real; 16] = [0.0; 16];
            for (to, from) in columns.iter_mut().zip(floats) {
                *to = Real::from(from);
            }
            let item = DrawItem {
                matrix: relative(Mat4::from_cols_array(&columns), -block.anchor),
                color: [floats[16], floats[17], floats[18], floats[19]],
                ..sample(block.bucket)
            };
            (item, *layers)
        };
        instances.zip(&block.items).map(read).collect()
    }

    /// The items drawn with those of the frame, and their layers.
    pub(crate) fn loose(&self) -> (&[DrawItem], &[u32]) {
        (&self.loose.0, &self.loose.1)
    }

    /// Items that name every object the groups draw with.
    pub(crate) fn samples(&self) -> &[DrawItem] {
        &self.samples
    }

    /// Whether a frame of the layers `mask` has a block to draw.
    pub(crate) fn any(&self, mask: u32) -> bool {
        self.blocks().any(|(_, b)| b.layers.0 & mask != 0)
    }

    /// The blocks in the order they are drawn; none while everything is loose.
    fn blocks(&self) -> impl Iterator<Item = (usize, &Block)> {
        let order = if self.off { &[] } else { self.order.as_slice() };
        order
            .iter()
            .filter_map(|at| Some((*at, self.blocks.get(*at)?.as_ref()?)))
    }

    /// Calls `draw` with the instances on the layers of `mask` that `sees` (their anchor, and
    /// their sphere relative to it), by bucket. A block it does not see is left out whole, one
    /// that `holds` goes whole, and the instances of the others are tested one by one.
    pub(crate) fn walk(
        &self,
        mask: u32,
        sees: &dyn Fn(Vec3, Sphere) -> bool,
        holds: &dyn Fn(Vec3, Sphere) -> bool,
        draw: &mut dyn FnMut(Piece),
    ) {
        for (at, block) in self.blocks() {
            if block.layers.0 & mask == 0 || !sees(block.anchor, block.sphere) {
                continue;
            }
            let mut piece = |from: usize, to: usize| {
                let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
                draw(Piece {
                    bucket: block.bucket,
                    first: count(at * BLOCK + from),
                    count: count(to - from),
                });
            };
            if block.layers.1 & mask != 0 && holds(block.anchor, block.sphere) {
                piece(0, block.items.len());
                continue;
            }
            let mut from = None;
            for (row, (sphere, layers)) in block.items.iter().enumerate() {
                let drawn = layers & mask != 0 && sees(block.anchor, *sphere);
                match from {
                    None if drawn => from = Some(row),
                    Some(first) if !drawn => {
                        piece(first, row);
                        from = None;
                    }
                    _ => {}
                }
            }
            if let Some(first) = from {
                piece(first, block.items.len());
            }
        }
    }

    /// Calls `cast` with the world sphere of each block on the layers of `mask`; where it says
    /// so, with those of its instances.
    pub(crate) fn spheres(&self, mask: u32, cast: &mut dyn FnMut(Sphere, bool) -> bool) {
        for (_, block) in self.blocks().filter(|(_, b)| b.layers.0 & mask != 0) {
            let world = |(centre, radius): Sphere| (block.anchor + centre, radius);
            if cast(world(block.sphere), true) {
                for (sphere, _) in block.items.iter().filter(|(_, l)| l & mask != 0) {
                    cast(world(*sphere), false);
                }
            }
        }
    }

    /// Writes into `out` the offsets a frame seen from `camera` sends: zero, then the anchor
    /// minus the camera of each block, up to the last one.
    pub(crate) fn offsets(&self, camera: Vec3, out: &mut Vec<u8>) {
        out.clear();
        let Some(last) = self.blocks().map(|(at, _)| at).max() else {
            return;
        };
        out.resize((last + 2) * OFFSET_BYTES, 0);
        for (at, block) in self.blocks() {
            let offset = (block.anchor - camera).to_gpu().to_array();
            let first = (at + 1) * OFFSET_BYTES;
            if let Some(slot) = out.get_mut(first..first + OFFSET_BYTES) {
                for (to, value) in slot.chunks_exact_mut(4).zip(offset) {
                    to.copy_from_slice(&value.to_ne_bytes());
                }
            }
        }
    }

    /// How many blocks the GPU buffers hold (0: none was made).
    pub(crate) fn capacity(&self) -> usize {
        self.capacity
    }

    /// The instances and bytes a frame has to send now.
    pub(crate) fn waiting(&self) -> InstanceWrites {
        let rows = |at: &usize| {
            let block = self.blocks.get(*at).and_then(Option::as_ref);
            block.map_or(0, |b| b.items.len())
        };
        let instances = self.changed.iter().map(rows).sum();
        InstanceWrites {
            instances,
            bytes: self.changed.len() * BLOCK * INSTANCE_BYTES,
        }
    }

    /// Hands `to` the bytes of the changed blocks with their place in the buffer, neighbours
    /// together; from then on they are sent.
    pub(crate) fn send(&mut self, mut to: impl FnMut(usize, &[u8])) {
        const SIZE: usize = BLOCK * INSTANCE_BYTES; // fixed: the bytes of a block
        for part in self.changed.chunk_by(|a, b| a + 1 == *b) {
            let (Some(first), Some(last)) = (part.first(), part.last()) else {
                continue;
            };
            if let Some(bytes) = self.bytes.get(first * SIZE..(last + 1) * SIZE) {
                to(first * SIZE, bytes);
            }
        }
        self.changed.clear();
    }

    /// The anchor, the bytes and the bucket of every block, for the tests.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> Vec<(Vec3, Bucket, &[u8])> {
        let bytes = |at: usize, block: &Block| {
            let first = at * BLOCK * INSTANCE_BYTES;
            &self.bytes[first..first + block.items.len() * INSTANCE_BYTES]
        };
        self.blocks()
            .map(|(at, b)| (b.anchor, b.bucket, bytes(at, b)))
            .collect()
    }
}

/// An item that is drawn as `bucket` is.
fn sample((_, mesh, texture, material): Bucket) -> DrawItem {
    DrawItem {
        mesh,
        matrix: Mat4::IDENTITY,
        color: [1.0; 4],
        texture,
        material,
    }
}
