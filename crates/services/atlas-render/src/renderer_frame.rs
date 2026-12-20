//! One frame of the renderer: the transient textures sized and taken from the pool, the post
//! chain's uniform blocks and bind groups, then every render-pass group of the compiled graph in
//! order, each attachment cleared by its first group and kept by the later ones.

use atlas_core::{AtlasError, Result};
use atlas_rhi::{
    BindGroup, ColorAttachment, DepthAttachment, DepthLoad, Gpu, LoadOp, RenderPassDesc, Texture,
    TextureFormat,
};

use super::Renderer;
use crate::aa::{render_size, ResolvedAa, ShadowFilter};
use crate::graph::{Group, ResourceId, Size};
use crate::plan::{FramePlan, FrameStats, Layers, PostKey, DEPTH_CLEAR};
use crate::pool::TexturePool;
use crate::post::{Stage, StageInput};
use crate::{Camera, DrawItem, Light};

/// What the passes of one frame draw besides the scene: the line vertices, the overlay
/// triangles and the post chain's bind groups.
struct Drawn<'a> {
    line_vertices: u32,
    overlay: u32,
    post: &'a [(Stage, BindGroup)],
    /// The outline pass's group reading the mask, when the frame has outlines.
    outline: Option<&'a BindGroup>,
}

/// Takes a texture from `pool` for every transient of `plan` that has a slot, sized by its rule:
/// the display size, the render size (`sizes.1`) or a fixed size.
fn acquire_transients(
    pool: &mut TexturePool,
    gpu: &Gpu,
    plan: &FramePlan,
    (display, scaled): ((u32, u32), (u32, u32)),
) -> Result<()> {
    for (resource, desc) in &plan.transients {
        if let Some(slot) = plan.compiled.slot(*resource) {
            let (w, h) = match desc.size {
                Size::Target => display,
                Size::Scaled => scaled,
                Size::Fixed(w, h) => (w, h),
            };
            pool.acquire(gpu, slot, (desc.format, w, h, desc.samples))?;
        }
    }
    Ok(())
}

/// The attachments of `group`: each cleared (to `clear`, the outline mask to nothing, or to the
/// far depth) by the first group that writes it and kept by the later ones (`written`). `None`
/// without a colour attachment.
fn attachments<'t>(
    group: &Group,
    texture_of: &dyn Fn(ResourceId) -> Option<&'t Texture>,
    written: &[ResourceId],
    (clear, mask): ([f64; 4], Option<ResourceId>),
) -> Option<([ColorAttachment<'t>; 1], Option<DepthAttachment<'t>>)> {
    let first = *group.colors().first()?;
    let colors = [ColorAttachment {
        texture: texture_of(first)?,
        load: if written.contains(&first) {
            LoadOp::Load
        } else if mask == Some(first) {
            LoadOp::Clear([0.0; 4])
        } else {
            LoadOp::Clear(clear)
        },
        resolve: group.resolve().and_then(texture_of),
    }];
    let depth = group.depth().and_then(|d| {
        texture_of(d).map(|texture| DepthAttachment {
            texture,
            load: if written.contains(&d) {
                DepthLoad::Load
            } else {
                DepthLoad::Clear(DEPTH_CLEAR)
            },
        })
    });
    Some((colors, depth))
}

impl Renderer {
    /// The uniform blocks and bind groups of the post chain's passes for this frame: each reads
    /// the texture before it, all of them at the render size (`sizes.1`).
    fn post_bindings<'t>(
        &self,
        gpu: &Gpu,
        plan: &FramePlan,
        texture_of: &dyn Fn(ResourceId) -> Option<&'t Texture>,
        (display, scaled): ((u32, u32), (u32, u32)),
    ) -> Result<Vec<(Stage, BindGroup)>> {
        let mut groups = Vec::new();
        let Some(post) = &self.post else {
            return Ok(groups);
        };
        let last = plan.sources.len().saturating_sub(1);
        for (index, (name, source)) in plan.sources.iter().enumerate() {
            let (Some(stage), Some(texture)) = (Stage::from_pass(name), texture_of(*source)) else {
                continue;
            };
            let input = StageInput {
                grade: self.grade,
                source: scaled,
                same_size: stage == Stage::Tonemap || index < last || scaled == display,
                sharpen: self.aa.sharpen,
            };
            post.write(gpu, stage, input);
            groups.push((stage, post.group(gpu, stage, texture)?));
        }
        Ok(groups)
    }

    /// The anti-aliasing the renderer draws with.
    #[must_use]
    pub fn aa(&self) -> ResolvedAa {
        self.aa
    }

    /// The warnings (`ATL-RENDER-0016`) of the settings [`Renderer::with_settings`] resolved:
    /// each choice that went down a step. Empty after the first call.
    pub fn take_aa_warnings(&mut self) -> Vec<AtlasError> {
        std::mem::take(&mut self.aa_warnings)
    }

    /// Sets the filter of the sun's shadow edge drawn from now on ([`ShadowFilter::Pcf3x3`] by
    /// default).
    pub fn set_shadow_filter(&mut self, filter: ShadowFilter) {
        self.shadow_filter = filter;
    }

    /// The filter of the sun's shadow edge.
    #[must_use]
    pub fn shadow_filter(&self) -> ShadowFilter {
        self.shadow_filter
    }

    /// Draws `items` into `target`, clearing it to `clear` first. The frame is declared as a
    /// graph of passes, compiled, and drawn from the compiled result (see
    /// [`Renderer::frame_graph_json`]). With the post chain the 3D scene is drawn at the render
    /// size ([`crate::aa::render_size`]) and brought to the target's size by its last pass.
    ///
    /// # Errors
    /// `ATL-RENDER-0003` if an item names an unknown mesh; `ATL-RHI-0007` if the target size
    /// cannot be given a depth buffer.
    pub fn render(
        &mut self,
        gpu: &Gpu,
        target: &Texture,
        camera: &Camera,
        light: &Light,
        items: &[DrawItem],
        clear: [f64; 4],
    ) -> Result<()> {
        atlas_profile::zone!("render.frame");
        atlas_profile::zone!(
            "render.instances",
            self.build_instances(target, camera, items)?
        );
        let shadow = self.prepare_frame(gpu, target, (camera, light))?;
        atlas_profile::zone!("render.skin", self.prepare_skins(gpu)?);
        let line_vertices = self.upload_lines(gpu, camera);
        let grid = self.grid.upload(gpu, camera);
        let overlay = self.overlay.upload(gpu, camera);
        let outlines = self.outline.upload(gpu, camera.position);
        self.plan_frame(
            target.format(),
            (grid, shadow.as_ref().map(|(_, _, side)| *side)),
            line_vertices,
            (overlay > 0, outlines > 0),
        )?;
        let plan = self.plan.current()?;
        let (compiled, out) = (&plan.compiled, plan.out);

        // Transient textures from the pool, one per slot, at the display or the render size.
        let display = (target.width(), target.height());
        let scaled = if self.post.is_some() {
            render_size(display, self.aa.scale)
        } else {
            display
        };
        acquire_transients(&mut self.pool, gpu, plan, (display, scaled))?;
        let texture_of = |resource: ResourceId| -> Option<&Texture> {
            if resource == out {
                Some(target)
            } else {
                self.pool.get(compiled.slot(resource)?)
            }
        };

        let post_groups = self.post_bindings(gpu, plan, &texture_of, (display, scaled))?;
        let outline_group = match plan.mask.and_then(&texture_of) {
            Some(mask) => Some(self.outline.group(gpu, mask)?),
            None => None,
        };
        let drawn = Drawn {
            line_vertices,
            overlay,
            post: &post_groups,
            outline: outline_group.as_ref(),
        };

        let mut frame = gpu.begin_frame();
        // Skinned vertices first: every pass below reads them.
        self.skins.dispatch(&mut frame);
        let mut written: Vec<ResourceId> = Vec::new();
        let mut timed = Vec::new();
        for group in compiled.groups() {
            let slot = u32::try_from(timed.len()).unwrap_or(u32::MAX);
            let timing = self.timer.as_ref().and_then(|timer| timer.slot(slot));
            // The sun's shadow atlas (each cascade drawn into its tile) and the contact shadows'
            // depth prepass: the renderer owns their textures.
            let owned = group
                .depth()
                .filter(|d| [plan.shadow, plan.prepass].contains(&Some(*d)));
            if let Some(depth) = owned {
                if plan.shadow == Some(depth) {
                    self.draw_shadow(gpu, &mut frame, timing.as_ref())?;
                } else {
                    self.draw_prepass(gpu, &mut frame, timing.as_ref())?;
                }
            } else {
                let cleared = (clear, plan.mask);
                let Some((colors, depth)) = attachments(group, &texture_of, &written, cleared)
                else {
                    continue;
                };
                let desc = RenderPassDesc {
                    colors: &colors,
                    depth,
                };
                let mut pass = match &timing {
                    Some(timing) => frame.begin_pass_timed(gpu, &desc, timing)?,
                    None => frame.begin_pass(gpu, &desc)?,
                };
                for id in group.passes() {
                    self.draw_pass(&mut pass, compiled.pass_name(*id), &drawn);
                }
                drop(pass);
                written.extend(group.colors().iter().copied());
                written.extend(group.depth());
                written.extend(group.resolve());
            }
            if timing.is_some() {
                timed.push(compiled.group_names(group).join("+"));
            }
        }
        if let Some(timer) = &self.timer {
            frame.resolve_timer(timer, u32::try_from(timed.len()).unwrap_or(0));
        }
        gpu.submit(frame);
        self.timings.clear();
        if let Some(timer) = &self.timer {
            let elapsed = gpu.read_timer(timer, u32::try_from(timed.len()).unwrap_or(0))?;
            self.timings = timed.into_iter().zip(elapsed).collect();
        }
        Ok(())
    }

    /// Records the pass called `name` into `pass`.
    fn draw_pass(&self, pass: &mut atlas_rhi::RenderPass<'_>, name: &str, drawn: &Drawn<'_>) {
        match name {
            "scene" => {
                if self.lighting.is_some_and(|l| l.sky) {
                    self.sky.draw(pass);
                }
                self.draw_scene(pass, false);
            }
            "grid" => self.grid.draw(pass),
            "transparent" => self.draw_scene(pass, true),
            "overlay-hidden" => self.overlay.draw(pass, drawn.overlay, true),
            "overlay" => self.overlay.draw(pass, drawn.overlay, false),
            "debug-lines" => self.draw_lines(pass, drawn.line_vertices),
            "outline-mask" => self.draw_outline_mask(pass),
            "outline" => {
                if let Some(group) = drawn.outline {
                    self.outline.draw_edge(pass, group);
                }
            }
            name => {
                let stage = Stage::from_pass(name);
                let bound = drawn.post.iter().find(|(s, _)| Some(*s) == stage);
                if let (Some(post), Some((stage, bind))) = (&self.post, bound) {
                    post.draw(pass, *stage, bind);
                }
            }
        }
    }

    /// Draws the contact shadows' depth prepass: the opaque runs in the camera's view (not the
    /// masked or blended ones), timed into `timing` when given.
    fn draw_prepass(
        &self,
        gpu: &Gpu,
        frame: &mut atlas_rhi::Frame,
        timing: Option<&atlas_rhi::PassTiming<'_>>,
    ) -> Result<()> {
        let draw = |pass: &mut atlas_rhi::RenderPass<'_>| {
            pass.set_vertex_buffer(1, &self.instances);
            for run in self.batch.runs() {
                let Some(mesh) = self.meshes.get(run.mesh) else {
                    continue;
                };
                if run.blend || run.shadow_only || mesh.alpha != crate::AlphaMode::Opaque {
                    continue;
                }
                pass.set_vertex_buffer(0, &mesh.vertices);
                pass.set_index_buffer(&mesh.indices);
                pass.draw_indexed(mesh.index_count, run.first..run.first + run.count);
            }
        };
        self.prepass.render(gpu, frame, timing, &draw)
    }

    /// Draws the runs that are `blend` (or not) and in the camera's view.
    fn draw_scene(&self, pass: &mut atlas_rhi::RenderPass<'_>, blend: bool) {
        pass.set_vertex_buffer(1, &self.instances);
        let mut facing = None;
        for run in self.batch.runs() {
            if run.blend != blend || run.shadow_only {
                continue;
            }
            let pipeline = if let Some(m) = run.material {
                let Some(group) = self.materials.group(m, run.texture) else {
                    continue;
                };
                pass.set_bind_group(group);
                (self.materials.pipeline(run.facing, blend), true)
            } else {
                let drawn_with = run.texture.map_or(&self.white, |t| &self.textures[t]);
                pass.set_bind_group(&drawn_with.bind_group);
                (self.pipelines.get(run.facing, blend), false)
            };
            if facing != Some((run.facing, pipeline.1)) {
                pass.set_pipeline(pipeline.0);
                facing = Some((run.facing, pipeline.1));
            }
            let gpu_mesh = &self.meshes[run.mesh];
            pass.set_vertex_buffer(0, &gpu_mesh.vertices);
            pass.set_index_buffer(&gpu_mesh.indices);
            pass.draw_indexed(gpu_mesh.index_count, run.first..run.first + run.count);
        }
    }

    /// Counts what the frame draws and makes its plan current (shared with the null renderer),
    /// planned again only when its format, samples, layers or post chain changed. `shadow` is
    /// the side of the sun's shadow atlas when the frame draws it.
    fn plan_frame(
        &mut self,
        format: TextureFormat,
        (grid, shadow): (bool, Option<u32>),
        line_vertices: u32,
        (overlay, outline): (bool, bool),
    ) -> Result<()> {
        let (draw_calls, instances) = self.batch.stats();
        self.last_stats = FrameStats {
            draw_calls,
            instances,
            line_vertices,
        };
        let layers = Layers {
            grid,
            transparent: self.batch.runs().iter().any(|run| run.blend),
            lines: line_vertices > 0,
            overlay,
            outline,
            shadow,
            prepass: self.prepass_size,
        };
        self.plan
            .prepare(format, self.samples, layers, PostKey::of(&self.aa))
    }
}
