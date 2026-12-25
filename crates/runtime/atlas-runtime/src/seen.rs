//! The items of a frame that its cameras see or its sun's shadow needs: the one place that decides
//! it, for the window, the interface layer and the frames read back. What is left out is never
//! blended, copied or sorted; the frame has the bytes it would have with every item.

use atlas_math::Real;
use atlas_render::{DrawItem, PictureCull, Renderer, SunShadow, MAX_VIEW_SIDE};
use atlas_rhi::Gpu;
use atlas_scene_render::GpuObjects;

use crate::Snapshot;

/// The draw items of one frame with the renderer's ids, their buffers kept from frame to frame.
#[derive(Debug, Default)]
pub(crate) struct SeenItems {
    items: Vec<DrawItem>,
    /// The layers of each item (empty: all on layer 0).
    layers: Vec<u32>,
}

impl SeenItems {
    /// Fills it with the items of `s` that a frame of `size` drawn by `renderer` needs.
    pub(crate) fn fill(
        &mut self,
        gpu: &Gpu,
        (renderer, objects): (&Renderer, &GpuObjects),
        s: &Snapshot,
        size: (u32, u32),
    ) {
        atlas_profile::zone!("runtime.seen");
        let cull = cull_of(s, size, (gpu.max_texture_side(), renderer.sun_shadow()));
        let bounds = |mesh| renderer.mesh_bounds(objects.mesh(mesh)?);
        s.fill_seen(&cull, &bounds, &mut self.items, &mut self.layers);
        self.map(objects);
    }

    /// These items, already with the renderer's ids, and their layers.
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn of(items: &[DrawItem], layers: &[u32]) -> Self {
        Self {
            items: items.to_vec(),
            layers: layers.to_vec(),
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
