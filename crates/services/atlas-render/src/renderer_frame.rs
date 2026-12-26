//! One frame of the renderer: the transient textures sized and taken from the pool, the post
//! chain's uniform blocks and bind groups, then every render-pass group of the compiled graph in
//! order, each attachment cleared by its first group and kept by the later ones.

use atlas_core::{AtlasError, Result};
use atlas_rhi::{
    BindGroup, ColorAttachment, DepthAttachment, DepthLoad, Gpu, LoadOp, RenderPassDesc, Texture,
    TextureFormat,
};

use super::sun::FrameShadow;
use super::Renderer;
use crate::aa::{render_size, ResolvedAa, ShadowFilter};
use crate::behind::Behind;
use crate::graph::{Group, PassId, ResourceId, Size};
use crate::instance_blocks::InstanceWrites;
use crate::instances::Run;
use crate::plan::{FramePlan, FrameStats, Layers, PlanCache, PostKey, DEPTH_CLEAR};
use crate::pool::TexturePool;
use crate::post::{Stage, StageInput};
use crate::{Camera, CameraClear, CameraStack, DrawItem, Light, StackCamera};

/// What the passes of one frame draw besides the scene: the line vertices, the overlay
/// triangles and the post chain's bind groups.
struct Drawn<'a> {
    line_vertices: u32,
    overlay: u32,
    post: &'a [(Stage, BindGroup)],
    /// The outline pass's group reading the mask, when the frame has outlines.
    outline: Option<&'a BindGroup>,
    /// The scene pass draws the sky when the lighting has one.
    sky: bool,
}

/// What the passes of a frame are recorded from: the camera, the light, the items, the stack
/// and the colour the target is cleared to.
pub(super) struct Scene<'a> {
    pub(super) camera: &'a Camera,
    pub(super) light: &'a Light,
    pub(super) items: &'a [DrawItem],
    pub(super) stack: &'a CameraStack<'a>,
    pub(super) clear: [f64; 4],
}

/// Passes recorded into one render pass: those of a group of the graph, or one camera of the
/// stack, which needs its own uploads and may clear what it draws into.
struct Segment<'a> {
    group: &'a Group,
    passes: &'a [PassId],
    /// The camera's index in the stack.
    camera: Option<usize>,
}

/// The groups of `plan` in order, split around the cameras of the stack.
fn segments(plan: &FramePlan) -> Vec<Segment<'_>> {
    let mut out = Vec::new();
    for group in plan.compiled.groups() {
        let mut rest = group.passes();
        while !rest.is_empty() {
            let camera_of = |id: &PassId| plan.stack.iter().position(|c| c == id);
            let camera = camera_of(&rest[0]);
            let others = rest.iter().take_while(|id| camera_of(id).is_none()).count();
            let (passes, after) = rest.split_at(others.max(1));
            out.push(Segment {
                group,
                passes,
                camera,
            });
            rest = after;
        }
    }
    out
}

/// How a segment loads and stores its attachments.
#[derive(Clone, Copy)]
struct Loads {
    /// The colour the target is cleared to.
    clear: [f64; 4],
    /// The outline mask, cleared to nothing.
    mask: Option<ResourceId>,
    /// What the camera of the stack clears, when the segment is one.
    camera: Option<CameraClear>,
    /// Resolve the samples: no later segment draws into the same colour.
    resolve: bool,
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
/// far depth) by the first segment that writes it and kept by the later ones (`written`), except
/// what a camera of the stack clears. `None` without a colour attachment.
fn attachments<'t>(
    group: &Group,
    texture_of: &dyn Fn(ResourceId) -> Option<&'t Texture>,
    written: &[ResourceId],
    loads: Loads,
) -> Option<([ColorAttachment<'t>; 1], Option<DepthAttachment<'t>>)> {
    let first = *group.colors().first()?;
    let colors = [ColorAttachment {
        texture: texture_of(first)?,
        load: if written.contains(&first) && loads.camera != Some(CameraClear::Colour) {
            LoadOp::Load
        } else if loads.mask == Some(first) {
            LoadOp::Clear([0.0; 4])
        } else {
            LoadOp::Clear(loads.clear)
        },
        resolve: group
            .resolve()
            .filter(|_| loads.resolve)
            .and_then(texture_of),
    }];
    let depth = group.depth().and_then(|d| {
        texture_of(d).map(|texture| DepthAttachment {
            texture,
            load: if written.contains(&d) && loads.camera.is_none_or(|c| c == CameraClear::None) {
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

    /// What a host tells its user of this renderer, each once: the anti-aliasing that went down a
    /// step (`ATL-RENDER-0016`) and each pass the device refused, which is off
    /// (`ATL-RENDER-0020`), and each material type whose pipelines it refused away from the frame
    /// (`ATL-SHADER-0007`).
    pub fn take_warnings(&mut self) -> Vec<AtlasError> {
        let mut warnings = self.take_aa_warnings();
        warnings.extend(self.off.take());
        let behind = self.materials.behind.as_mut();
        warnings.extend(behind.map(Behind::take_warnings).unwrap_or_default());
        warnings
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
        self.render_stack(
            gpu,
            target,
            (camera, &CameraStack::default()),
            light,
            items,
            clear,
        )
    }

    /// Draws `items` as [`Renderer::render`] does, then the cameras of `stack` over the picture
    /// in their order, each with its own mask and clear: after the blended meshes, before the
    /// tone curve, the grid, the lines and the overlays, which stay the main camera's. With no
    /// camera and every layer drawn the frame is the one of [`Renderer::render`].
    ///
    /// # Errors
    /// As [`Renderer::render`].
    pub fn render_stack(
        &mut self,
        gpu: &Gpu,
        target: &Texture,
        (camera, stack): (&Camera, &CameraStack<'_>),
        light: &Light,
        items: &[DrawItem],
        clear: [f64; 4],
    ) -> Result<()> {
        atlas_profile::zone!("render.frame");
        let base = (stack, stack.base_layers, true);
        atlas_profile::zone!(
            "render.instances",
            self.build_instances(target, camera, items, base)?
        );
        let shadow = self.prepare_frame(gpu, target, (camera, light))?;
        atlas_profile::zone!("render.skin", self.prepare_skins(gpu)?);
        let line_vertices = self.upload_lines(gpu, camera);
        let grid = self.grid.as_mut().is_some_and(|g| g.upload(gpu, camera));
        let overlay = self.overlay.as_mut().map_or(0, |o| o.upload(gpu, camera));
        let outline = self.outline.as_mut();
        let outlines = outline.map_or(0, |o| o.upload(gpu, camera.position));
        self.plan_frame(
            target.format(),
            (grid, shadow.as_ref().map(|(_, _, side)| *side)),
            line_vertices,
            (overlay > 0, outlines > 0),
            (stack.cameras.len(), stack.sharing()),
        )?;
        let scene = Scene {
            camera,
            light,
            items,
            stack,
            clear,
        };
        let drawn = (shadow.as_ref(), (line_vertices, overlay));
        self.record_planned(gpu, target, &scene, drawn)?;
        self.writes = [InstanceWrites::default(), self.writes[0]];
        Ok(())
    }

    /// Records the frame of the current plan ([`Renderer::record`]). The plan and the pool are
    /// taken out meanwhile, because a camera of the stack builds and uploads its own instances
    /// on the way.
    pub(super) fn record_planned(
        &mut self,
        gpu: &Gpu,
        target: &Texture,
        scene: &Scene<'_>,
        drawn: (Option<&FrameShadow>, (u32, u32)),
    ) -> Result<()> {
        let plan = std::mem::take(&mut self.plan);
        let mut pool = std::mem::take(&mut self.pool);
        let done = self.record(gpu, target, (&plan, &mut pool), scene, drawn);
        self.plan = plan;
        self.pool = pool;
        done
    }

    /// Records and submits the passes of the current plan. The uploads of a camera of the stack
    /// replace those of the camera before it, so the passes recorded until then are submitted
    /// first.
    fn record(
        &mut self,
        gpu: &Gpu,
        target: &Texture,
        (plan, pool): (&PlanCache, &mut TexturePool),
        scene: &Scene<'_>,
        (shadow, (line_vertices, overlay)): (Option<&FrameShadow>, (u32, u32)),
    ) -> Result<()> {
        let plan = plan.current()?;
        let (compiled, out) = (&plan.compiled, plan.out);

        // Transient textures from the pool, one per slot, at the display or the render size.
        let display = (target.width(), target.height());
        let scaled = if self.post.is_some() {
            render_size(display, self.aa.scale)
        } else {
            display
        };
        acquire_transients(pool, gpu, plan, (display, scaled))?;
        let texture_of = |resource: ResourceId| -> Option<&Texture> {
            if resource == out {
                Some(target)
            } else {
                pool.get(compiled.slot(resource)?)
            }
        };

        let post_groups = self.post_bindings(gpu, plan, &texture_of, (display, scaled))?;
        let outline_group = match (plan.mask.and_then(&texture_of), &self.outline) {
            (Some(mask), Some(outline)) => Some(outline.group(gpu, mask)?),
            _ => None,
        };
        let drawn = Drawn {
            line_vertices,
            overlay,
            post: &post_groups,
            outline: outline_group.as_ref(),
            sky: scene.stack.sky,
        };

        let mut frame = gpu.begin_frame();
        // Skinned vertices first: every pass below reads them.
        self.skins.dispatch(&mut frame);
        let mut written: Vec<ResourceId> = Vec::new();
        let mut timed = Vec::new();
        let segments = segments(plan);
        for (at, segment) in segments.iter().enumerate() {
            let group = segment.group;
            let stacked = segment.camera.and_then(|n| scene.stack.cameras.get(n));
            if let Some(camera) = stacked {
                gpu.submit(std::mem::replace(&mut frame, gpu.begin_frame()));
                self.prepare_stacked(gpu, target, camera, scene)?;
            } else if at > 0 && segments[at - 1].camera.is_some() {
                // The main camera's own passes again (the grid, the lines, the overlays).
                gpu.submit(std::mem::replace(&mut frame, gpu.begin_frame()));
                self.upload_globals(gpu, target, scene.camera, scene.light, shadow);
            }
            let slot = u32::try_from(timed.len()).unwrap_or(u32::MAX);
            let timing = self.timer.as_ref().and_then(|timer| timer.slot(slot));
            // The sun's shadow atlas (each cascade drawn into its tile), the depth prepass and the
            // ambient occlusion over it: the renderer owns their textures.
            let owned = group
                .depth()
                .filter(|d| [plan.shadow, plan.prepass].contains(&Some(*d)));
            if let Some(depth) = owned {
                if plan.shadow == Some(depth) {
                    self.draw_shadow(gpu, &mut frame, timing.as_ref())?;
                } else {
                    self.draw_prepass(gpu, &mut frame, timing.as_ref())?;
                }
            } else if plan.occlusion.is_some() && group.colors().first() == plan.occlusion.as_ref()
            {
                self.ao.draw(gpu, &mut frame, timing.as_ref())?;
            } else {
                let later = &segments[at + 1..];
                let loads = Loads {
                    clear: scene.clear,
                    mask: plan.mask,
                    camera: stacked.map(|c| c.clear),
                    resolve: later.iter().all(|s| s.group.colors() != group.colors()),
                };
                let Some((colors, depth)) = attachments(group, &texture_of, &written, loads) else {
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
                if stacked.is_some() {
                    self.draw_scene(&mut pass, false);
                    self.draw_scene(&mut pass, true);
                } else {
                    for id in segment.passes {
                        self.draw_pass(&mut pass, compiled.pass_name(*id), &drawn);
                    }
                }
                drop(pass);
                written.extend(group.colors().iter().copied());
                written.extend(group.depth());
                written.extend(group.resolve());
            }
            if timing.is_some() {
                let names = segment.passes.iter().map(|id| compiled.pass_name(*id));
                timed.push(names.collect::<Vec<_>>().join("+"));
            }
        }
        self.finish(gpu, frame, timed)
    }

    /// Submits the last part of the frame and reads the times of its `timed` render passes back
    /// when the timing is on.
    fn finish(&mut self, gpu: &Gpu, mut frame: atlas_rhi::Frame, timed: Vec<String>) -> Result<()> {
        if let Some(timer) = &self.timer {
            frame.resolve_timer(timer, u32::try_from(timed.len()).unwrap_or(0));
        }
        gpu.submit(frame);
        // The views were drawn before: their times come first.
        self.timings = std::mem::take(&mut self.views.timings);
        if let Some(timer) = &self.timer {
            let elapsed = gpu.read_timer(timer, u32::try_from(timed.len()).unwrap_or(0))?;
            self.timings.extend(timed.into_iter().zip(elapsed));
        }
        Ok(())
    }

    /// The uploads of a camera of the stack: the instances of its layers, the globals seen from
    /// it without the sun's shadow, the contact shadows and the ambient occlusion (they belong to
    /// the main camera), and the bind groups of its materials. Counts what it draws.
    fn prepare_stacked(
        &mut self,
        gpu: &Gpu,
        target: &Texture,
        stacked: &StackCamera,
        scene: &Scene<'_>,
    ) -> Result<()> {
        let camera = &stacked.camera;
        let drawn = (scene.stack, stacked.layers, false);
        self.build_instances(target, camera, scene.items, drawn)?;
        let main = self.prepass_size.take();
        self.upload_globals(gpu, target, camera, scene.light, None);
        self.prepass_size = main;
        self.upload_instances(gpu);
        self.prepare_materials(gpu)?;
        let meshes = &self.meshes;
        let own = FrameStats::of_runs(self.batch.runs(), 0, |m| {
            meshes.get(m).map_or(0, |mesh| mesh.index_count)
        });
        self.last_stats.add(own);
        Ok(())
    }

    /// Records the pass called `name` into `pass`.
    fn draw_pass(&self, pass: &mut atlas_rhi::RenderPass<'_>, name: &str, drawn: &Drawn<'_>) {
        match name {
            "scene" => {
                let shown = drawn.sky && self.lighting.is_some_and(|l| l.sky);
                if let Some(sky) = self.sky.as_ref().filter(|_| shown) {
                    sky.draw(pass);
                }
                self.draw_scene(pass, false);
            }
            "grid" => {
                if let Some(grid) = &self.grid {
                    grid.draw(pass);
                }
            }
            "transparent" => self.draw_scene(pass, true),
            "overlay-hidden" | "overlay" => {
                if let Some(overlay) = &self.overlay {
                    overlay.draw(pass, drawn.overlay, name == "overlay-hidden");
                }
            }
            "debug-lines" => self.draw_lines(pass, drawn.line_vertices),
            "outline-mask" => self.draw_outline_mask(pass),
            "outline" => {
                if let (Some(outline), Some(group)) = (&self.outline, drawn.outline) {
                    outline.draw_edge(pass, group);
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

    /// Draws the depth prepass: the opaque runs in the camera's view (not the
    /// masked or blended ones), timed into `timing` when given.
    fn draw_prepass(
        &self,
        gpu: &Gpu,
        frame: &mut atlas_rhi::Frame,
        timing: Option<&atlas_rhi::PassTiming<'_>>,
    ) -> Result<()> {
        let draw = |pass: &mut atlas_rhi::RenderPass<'_>| {
            let mut bound = None;
            for run in self.batch.runs() {
                let Some(mesh) = self.meshes.get(run.mesh) else {
                    continue;
                };
                if run.blend || run.shadow_only || mesh.alpha != crate::AlphaMode::Opaque {
                    continue;
                }
                self.bind_instances(pass, run, &mut bound);
                pass.set_vertex_buffer(0, &mesh.vertices);
                pass.set_index_buffer(&mesh.indices);
                pass.draw_indexed(mesh.index_count, run.first..run.first + run.count);
            }
        };
        self.prepass.render(gpu, frame, timing, &draw)
    }

    /// Binds the buffer that has the instances of `run`, unless it is the one `bound`.
    fn bind_instances(
        &self,
        pass: &mut atlas_rhi::RenderPass<'_>,
        run: &Run,
        bound: &mut Option<bool>,
    ) {
        if *bound != Some(run.still) {
            *bound = Some(run.still);
            let still = run.still.then_some(&self.still.instances);
            pass.set_vertex_buffer(1, still.unwrap_or(&self.instances));
        }
    }

    /// Draws the runs that are `blend` (or not) and in the camera's view.
    fn draw_scene(&self, pass: &mut atlas_rhi::RenderPass<'_>, blend: bool) {
        let mut bound = None;
        let mut facing = None;
        for run in self.batch.runs() {
            if run.blend != blend || run.shadow_only {
                continue;
            }
            let own = |m: &usize| !self.materials.placeholder(*m);
            let pipeline = if let Some(m) = run.material.filter(own) {
                let Some(group) = self.materials.group(m, run.texture) else {
                    continue;
                };
                let Some((pipeline, key)) = self.materials.pipeline(m, run.facing, blend) else {
                    continue;
                };
                pass.set_bind_group(group);
                (pipeline, Some(key))
            } else {
                let Some(drawn_with) = run
                    .texture
                    .map_or(Some(&self.white), |t| self.textures.get(t))
                else {
                    continue;
                };
                pass.set_bind_group(&drawn_with.bind_group);
                (self.pipelines.get(run.facing, blend), None)
            };
            if facing != Some((run.facing, pipeline.1)) {
                pass.set_pipeline(pipeline.0);
                facing = Some((run.facing, pipeline.1));
            }
            let Some(gpu_mesh) = self.meshes.get(run.mesh) else {
                continue;
            };
            self.bind_instances(pass, run, &mut bound);
            pass.set_vertex_buffer(0, &gpu_mesh.vertices);
            pass.set_index_buffer(&gpu_mesh.indices);
            pass.draw_indexed(gpu_mesh.index_count, run.first..run.first + run.count);
        }
    }

    /// Counts what the frame draws and makes its plan current (shared with the null renderer),
    /// planned again only when its format, samples, layers or post chain changed. `shadow` is
    /// the side of the sun's shadow atlas when the frame draws it.
    pub(super) fn plan_frame(
        &mut self,
        format: TextureFormat,
        (grid, shadow): (bool, Option<u32>),
        line_vertices: u32,
        (overlay, outline): (bool, bool),
        stack: (usize, usize),
    ) -> Result<()> {
        let meshes = &self.meshes;
        self.last_stats = FrameStats::of_runs(self.batch.runs(), line_vertices, |m| {
            meshes.get(m).map_or(0, |mesh| mesh.index_count)
        });
        let layers = Layers {
            grid,
            transparent: self.batch.runs().iter().any(|run| run.blend),
            lines: line_vertices > 0,
            overlay,
            outline,
            shadow,
            prepass: self.prepass_size,
            occlusion: self.draws_occlusion(),
            stack,
        };
        self.plan
            .prepare(format, self.samples, layers, PostKey::of(&self.aa))
    }
}
