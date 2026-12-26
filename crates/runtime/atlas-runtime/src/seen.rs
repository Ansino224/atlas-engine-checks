//! The items of a frame that its cameras see or its sun's shadow needs: the one place that decides
//! it, for the window, the interface layer and the frames read back. What is left out is never
//! blended, copied or sorted; the frame has the bytes it would have with every item.
//!
//! The things of a chunk of the world nobody writes are handed over to the renderer once
//! ([`Renderer::set_still`], SCL-2) and are not in the items of the frames after, whatever the
//! cameras do, until the chunk is written. A picture drawn once never gets that far.

use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

use atlas_math::Real;
use atlas_render::{DrawItem, PictureCull, Renderer, SunShadow, MAX_VIEW_SIDE};
use atlas_rhi::Gpu;
use atlas_scene_render::GpuObjects;

use crate::snapshot_list::Block;
use crate::Snapshot;

/// The frames in a row that must find a chunk as it was before it is handed over: cutting it
/// in blocks costs more than drawing it a few times.
const SETTLED: u32 = 8; // fixed: an eighth of a second at 60 frames a second
/// The fewest items of a chunk worth it: the renderer makes no block of fewer.
const FEWEST: usize = 8; // fixed: gpu-driven-culling section 5
/// The items handed over in one frame, at most, but for one chunk: a loaded scene does not
/// stop the frame it settles in.
const IN_A_FRAME: usize = 8192; // fixed: two chunks of the world

/// The draw items of one frame with the renderer's ids, their buffers kept from frame to frame.
#[derive(Debug, Default)]
pub(crate) struct SeenItems {
    items: Vec<DrawItem>,
    /// The layers of each item (empty: all on layer 0).
    layers: Vec<u32>,
    /// The chunks of the last picture, by the key of their first item.
    chunks: BTreeMap<u64, Chunk>,
}

/// What is known of a chunk of the world.
#[derive(Debug)]
struct Chunk {
    /// Its items in the last picture. The address is theirs alone while this is kept.
    block: Weak<Block>,
    /// How many pictures in a row had them.
    same: u32,
    /// The layers they were handed over with, while the renderer has them.
    given: Option<Vec<u32>>,
}

impl SeenItems {
    /// Fills it with the items of `s` that a frame of `size` drawn by `renderer` needs, but for
    /// those of the chunks that rest, which `renderer` keeps.
    pub(crate) fn fill(
        &mut self,
        gpu: &Gpu,
        (renderer, objects): (&mut Renderer, &GpuObjects),
        s: &Snapshot,
        size: (u32, u32),
    ) {
        atlas_profile::zone!("runtime.seen");
        let still = self.hand_over(gpu, (renderer, objects), s);
        let cull = cull_of(s, size, (gpu.max_texture_side(), renderer.sun_shadow()));
        let bounds = |mesh| renderer.mesh_bounds(objects.mesh(mesh)?);
        let (items, layers) = (&mut self.items, &mut self.layers);
        s.fill_moving((&cull, &bounds), &still, items, layers);
        self.map(objects);
    }

    /// Hands over the chunks of `s` that have settled and takes back those that were written.
    /// Which of its chunks the renderer draws by itself.
    fn hand_over(
        &mut self,
        gpu: &Gpu,
        (renderer, objects): (&mut Renderer, &GpuObjects),
        s: &Snapshot,
    ) -> Vec<bool> {
        let mut layers = s.layers_by_chunk().into_iter();
        let mut before = std::mem::take(&mut self.chunks);
        let mut left = IN_A_FRAME;
        let mut still = Vec::new();
        for (block, same) in s.chunks() {
            let layers = layers.next().unwrap_or_default();
            still.push(false);
            let Some(key) = block.items.first().map(|i| i.key) else {
                continue;
            };
            let known = before.remove(&key);
            let known =
                known.filter(|c| same && std::ptr::eq(c.block.as_ptr(), Arc::as_ptr(block)));
            let mut chunk = known.unwrap_or_else(|| Chunk {
                block: Arc::downgrade(block),
                same: 0,
                given: None,
            });
            chunk.same = chunk.same.saturating_add(1);
            // A new device, or an object of the chunk that went, leaves the renderer without it.
            let given = chunk.given.as_ref().is_some_and(|l| *l == layers);
            if !given || !renderer.has_still(key) {
                chunk.given = None;
                let count = block.items.len();
                let fits = count <= left || left == IN_A_FRAME;
                if chunk.same > SETTLED && count >= FEWEST && fits {
                    left = left.saturating_sub(count);
                    let mut items: Vec<DrawItem> = block.items.iter().map(|i| i.item).collect();
                    objects.map(&mut items);
                    // One that names something the renderer lacks stays with the frame, which
                    // leaves it out or says so.
                    let whole = items.len() == count;
                    if whole && renderer.set_still(gpu, key, &items, &layers).is_ok() {
                        chunk.given = Some(layers);
                    }
                }
            }
            if let Some(last) = still.last_mut() {
                *last = chunk.given.is_some();
            }
            if chunk.given.is_none() {
                renderer.remove_still(key);
            }
            self.chunks.insert(key, chunk);
        }
        for key in before.into_keys() {
            renderer.remove_still(key);
        }
        still
    }

    /// These items, already with the renderer's ids, and their layers.
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn of(items: &[DrawItem], layers: &[u32]) -> Self {
        Self {
            items: items.to_vec(),
            layers: layers.to_vec(),
            chunks: BTreeMap::new(),
        }
    }

    pub(crate) fn items(&self) -> &[DrawItem] {
        &self.items
    }

    pub(crate) fn layers(&self) -> &[u32] {
        &self.layers
    }

    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    /// Turns the ids of the run's table into the renderer's; an item with an id that is no longer
    /// there draws nothing and is left out, its layers with it.
    fn map(&mut self, objects: &GpuObjects) {
        if self.layers.is_empty() {
            objects.map(&mut self.items);
            return;
        }
        let there = |i: &DrawItem| {
            objects.mesh(i.mesh).is_some()
                && i.texture.is_none_or(|t| objects.texture(t).is_some())
                && i.material.is_none_or(|m| objects.material(m).is_some())
        };
        let mut items = self.items.iter();
        self.layers.retain(|_| items.next().is_some_and(there));
        objects.map(&mut self.items);
    }
}

/// Every camera of a frame of `size`: the main one and those over it with the fit of the picture,
/// those that draw into view textures with the cameras over them, and the shadow of the sun.
/// `limit` is the largest texture side of the device.
fn cull_of(
    s: &Snapshot,
    size: (u32, u32),
    (limit, shadow): (u32, Option<SunShadow>),
) -> PictureCull {
    let aspect =
        |(width, height): (u32, u32)| (f64::from(width) / f64::from(height.max(1))) as Real;
    let mut cull = PictureCull::default();
    let (main, over) = crate::bars::cameras(s, size);
    let layers = s.stack.base_layers;
    cull.add_view(&main, aspect(size), layers);
    for camera in &over {
        cull.add_view(&camera.camera, aspect(size), camera.layers);
    }
    for view in &s.stack.views {
        let aspect = aspect(view.size.resolve(size, limit.min(MAX_VIEW_SIDE)));
        cull.add_view(&view.camera, aspect, view.stack.base_layers);
        for camera in &view.stack.cameras {
            cull.add_view(&camera.camera, aspect, camera.layers);
        }
    }
    if let Some(shadow) = shadow.filter(SunShadow::is_usable) {
        let atlas = shadow.atlas_side(limit);
        cull.add_sun(
            &main,
            aspect(size),
            s.light.direction,
            (&shadow, atlas),
            layers,
        );
    }
    cull
}
