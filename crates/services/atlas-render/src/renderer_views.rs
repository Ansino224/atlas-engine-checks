//! The views of a frame (SCP-6): each camera that draws into a named texture is drawn before
//! the frame that shows it, through its own compiled graph and transients, with the reduced
//! chain of a secondary view: the anti-aliasing of the renderer, and no sun shadow, contact
//! shadow, grid, line, outline or overlay.

use atlas_core::{err, AtlasError, Result};
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};

use super::{Renderer, Scene};
use crate::errors::{UNKNOWN_TEXTURE, VIEW_READS_ITSELF};
use crate::lit::{gpu_texture, GpuTexture, Shared};
use crate::plan::FrameStats;
use crate::views::{LiveView, MAX_VIEW_SIDE, VIEW_SAMPLER};
use crate::{DrawItem, Light, Slots, ViewRect, ViewTexture};

impl Renderer {
    /// Draws `views` in order, each into its own texture, for the frame rendered next into
    /// `target` (its format and size): an item whose texture is the view's shows it, and
    /// [`Renderer::lay_views`] lays it into the target. A view must come after the views its
    /// items show. Textures are kept from frame to frame by name; one of another size is made
    /// again, and one that is not in `views` is freed, its texture id back to what it was. With
    /// no views, before and now, this does nothing.
    ///
    /// # Errors
    /// `ATL-RENDER-0018` when an item of a view shows the view itself; `ATL-RENDER-0011` for an
    /// unknown texture id; as [`Renderer::render_stack`].
    pub fn render_views(
        &mut self,
        gpu: &Gpu,
        target: &Texture,
        views: &[ViewTexture<'_>],
        light: &Light,
        items: &[DrawItem],
        clear: [f64; 4],
    ) -> Result<()> {
        self.views.stats = FrameStats::default();
        self.views.timings.clear();
        if views.is_empty() && self.views.live.is_empty() {
            return Ok(());
        }
        atlas_profile::zone!("render.views");
        self.free_views(views);
        let window = (target.width(), target.height());
        let limit = gpu.max_texture_side().min(MAX_VIEW_SIDE);
        // Skinned vertices first, as in the main frame.
        self.prepare_skins(gpu)?;
        for view in views {
            let size = view.size.resolve(window, limit);
            let scene = Scene {
                camera: &view.camera,
                light,
                items,
                stack: &view.stack,
                clear,
            };
            self.make_view(gpu, view, size, target.format())?;
            self.render_view(gpu, view.name, &scene)?;
        }
        Ok(())
    }

    /// Lays the last picture of each named view into `target`, over what is there, in order: a
    /// host calls it between the scene and an interface that leaves those places transparent.
    /// A name without a view and a rectangle with nothing to show are left out.
    ///
    /// # Errors
    /// An error of the graphics layer.
    pub fn lay_views(&mut self, gpu: &Gpu, target: &Texture, rects: &[ViewRect]) -> Result<()> {
        self.views
            .lay(gpu, target, rects, &self.textures, &mut self.off)
    }

    /// Clears `target` to black and lays `picture` in it at its own size, its top left corner at
    /// the pixel `at`: the frame of a window wider or taller than the picture a game draws.
    ///
    /// # Errors
    /// An error of the graphics layer.
    pub fn lay_in_black(
        &mut self,
        gpu: &Gpu,
        target: &Texture,
        picture: &Texture,
        at: (u32, u32),
    ) -> Result<()> {
        self.views.lay_in_black(gpu, target, picture, at)
    }

    /// The size of the texture of the view `name`, while it is alive.
    #[must_use]
    pub fn view_size(&self, name: &str) -> Option<(u32, u32)> {
        self.views.live.get(name).map(|v| v.size)
    }

    /// How many view textures are alive.
    #[must_use]
    pub fn view_count(&self) -> usize {
        self.views.live.len()
    }

    /// The bytes of the view textures that are alive (their pictures, four bytes a pixel).
    #[must_use]
    pub fn view_bytes(&self) -> u64 {
        let bytes = |v: &LiveView| u64::from(v.size.0) * u64::from(v.size.1) * 4;
        self.views.live.values().map(bytes).sum()
    }

    /// Frees the live views that are not in `views` or have another texture id there.
    fn free_views(&mut self, views: &[ViewTexture<'_>]) {
        let kept = |name: &str, view: &LiveView| {
            let same = |v: &&ViewTexture<'_>| v.name == name;
            views
                .iter()
                .find(same)
                .is_some_and(|v| v.texture == view.slot)
        };
        let live = std::mem::take(&mut self.views.live);
        for (name, view) in live {
            if kept(&name, &view) {
                self.views.live.insert(name, view);
            } else if let Some(at) = view.slot.and_then(|slot| self.textures.get_mut(slot)) {
                *at = view.own;
                self.materials.clear_groups();
            }
        }
    }

    /// The texture of `view` alive at `size`, in the place of its texture id.
    fn make_view(
        &mut self,
        gpu: &Gpu,
        view: &ViewTexture<'_>,
        size: (u32, u32),
        format: TextureFormat,
    ) -> Result<()> {
        let live = self.views.live.get(view.name);
        if live.is_some_and(|v| v.size == size) {
            return Ok(());
        }
        if let Some(id) = view.texture.filter(|id| !self.textures.contains(*id)) {
            let count = self.textures.len();
            return Err(err!(UNKNOWN_TEXTURE, texture = id, count = count));
        }
        let mut made = self.view_texture(gpu, size, format)?;
        if let Some(at) = view.texture.and_then(|id| self.textures.get_mut(id)) {
            std::mem::swap(at, &mut made);
            self.materials.clear_groups();
        }
        if let Some(old) = self.views.live.get_mut(view.name) {
            // Another size: what the texture id showed before the view stays with the view.
            old.size = size;
            if old.slot.is_none() {
                old.own = made;
            }
            return Ok(());
        }
        let live = LiveView {
            own: made,
            slot: view.texture,
            size,
            plan: crate::plan::PlanCache::default(),
            pool: crate::pool::TexturePool::default(),
        };
        self.views.live.insert(view.name.to_owned(), live);
        Ok(())
    }

    /// An empty texture a view is drawn into and sampled from.
    fn view_texture(
        &mut self,
        gpu: &Gpu,
        (width, height): (u32, u32),
        format: TextureFormat,
    ) -> Result<GpuTexture> {
        let usage = TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED | TextureUsage::COPY_SRC;
        let texture = gpu.create_texture("view texture", width, height, format, usage)?;
        let shared = Shared {
            globals: &self.globals,
            offsets: &self.still.offsets,
            shadow_map: &self.shadow_map.map,
            shadow_sampler: &self.shadow_map.sampler,
            contact_depth: &self.prepass.depth,
            occlusion: self.ao.term(),
        };
        let sampler = (VIEW_SAMPLER, self.samplers.get(gpu, VIEW_SAMPLER));
        gpu_texture(gpu, &self.layout, shared, sampler, texture)
    }

    /// Draws `scene` into the live view `name`. Its texture is taken out of the place of its
    /// texture id meanwhile, and its graph and transients take the place of the main picture's.
    fn render_view(&mut self, gpu: &Gpu, name: &str, scene: &Scene<'_>) -> Result<()> {
        let missing = || AtlasError::Internal(format!("the view {name} was not made"));
        let mut view = self.views.live.remove(name).ok_or_else(missing)?;
        let swap = |textures: &mut Slots<GpuTexture>, view: &mut LiveView| {
            if let Some(at) = view.slot.and_then(|slot| textures.get_mut(slot)) {
                std::mem::swap(at, &mut view.own);
            }
        };
        swap(&mut self.textures, &mut view);
        std::mem::swap(&mut self.plan, &mut view.plan);
        std::mem::swap(&mut self.pool, &mut view.pool);
        self.views.drawing = view.slot.map(|slot| (name.to_owned(), slot));
        let before = self.views.timings.len();
        let done = self.draw_view(gpu, &view.own.texture, scene);
        self.views.drawing = None;
        std::mem::swap(&mut self.plan, &mut view.plan);
        std::mem::swap(&mut self.pool, &mut view.pool);
        swap(&mut self.textures, &mut view);
        self.views.live.insert(name.to_owned(), view);
        done?;
        self.views.stats.add(self.last_stats);
        // The frame starts its list with the times of the views drawn so far.
        self.views.timings = std::mem::take(&mut self.timings);
        for (pass, _) in self.views.timings.iter_mut().skip(before) {
            *pass = format!("{name}:{pass}");
        }
        Ok(())
    }

    /// The uploads and the passes of one view into `target`.
    fn draw_view(&mut self, gpu: &Gpu, target: &Texture, scene: &Scene<'_>) -> Result<()> {
        let (camera, stack) = (scene.camera, scene.stack);
        self.build_instances(
            target,
            camera,
            scene.items,
            (stack, stack.base_layers, false),
        )?;
        self.prepass_size = None;
        self.upload_globals(gpu, target, camera, scene.light, None);
        self.upload_instances(gpu);
        self.prepare_materials(gpu)?;
        self.plan_frame(
            target.format(),
            (false, None),
            0,
            (false, false),
            (stack.cameras.len(), stack.sharing()),
        )?;
        self.record_planned(gpu, target, scene, (None, (0, 0)))
    }

    /// Refuses the items built last when one shows the view being drawn.
    pub(super) fn check_view_reads(&self) -> Result<()> {
        let Some((name, slot)) = &self.views.drawing else {
            return Ok(());
        };
        let reads = self.batch.runs().iter().any(|run| {
            run.texture == Some(*slot)
                || run.material.is_some_and(|m| self.materials.uses(m, *slot))
        });
        if reads {
            return Err(err!(VIEW_READS_ITSELF, view = name));
        }
        Ok(())
    }
}
