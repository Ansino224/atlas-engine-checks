//! The renderer's materials and the sun's shadow (render-core V1-7, LG-3a): adding materials,
//! the shadow settings, fitting the cascades to the frame and drawing each cascade's casters
//! into its tile of the atlas.

use atlas_core::{AtlasError, Result};
use atlas_math::Real;
use atlas_rhi::{Frame, Gpu, PassTiming, Texture};

use super::Renderer;
use crate::ao::AoMode;
use crate::behind::{Behind, Pending, PipelineMaker, PipelineStats};
use crate::lit::{texture_group, Shared};
use crate::shadow::{fit_cascades_with, Cascades, Casters, ShadowView, SunShadow, MAX_CASCADES};
use crate::{Camera, Light, Material, SurfaceMaterial};

/// The shadow of one frame: the cascades, the settings and the atlas side.
pub(super) type FrameShadow = (Cascades, SunShadow, u32);

impl Renderer {
    /// Adds a standard PBR material and returns its id for [`crate::DrawItem::material`]. Its
    /// textures must have been added before it.
    ///
    /// # Errors
    /// `ATL-RENDER-0014` if a value is outside its range or a texture id is unknown.
    pub fn add_material(&mut self, gpu: &Gpu, material: &Material) -> Result<usize> {
        material.validate(&|id| self.textures.contains(id))?;
        let material = material.of_standard(self.materials.standard());
        self.materials.add(gpu, &material)
    }

    /// Adds a material of a type with its own surface ([`crate::Surface`]) and returns its id
    /// for [`crate::DrawItem::material`]. Its textures must have been added before it. The first
    /// material of a type makes the pipelines of the type, which costs milliseconds; one whose
    /// values differ costs a small buffer.
    ///
    /// # Errors
    /// `ATL-RENDER-0014` if it does not have the parameters and slots of its type, a value is
    /// not finite or a texture id is unknown; the errors of making the pipelines.
    pub fn add_surface_material(&mut self, gpu: &Gpu, material: &SurfaceMaterial) -> Result<usize> {
        material.validate(&|id| self.textures.contains(id))?;
        self.materials.add(gpu, material)
    }

    /// How many material types there are pipelines of: the standard one and each with a
    /// material in the renderer.
    #[must_use]
    pub fn surface_count(&self) -> usize {
        self.materials.kind_count()
    }

    /// How many sets of pipelines this renderer made on the thread that draws: the standard
    /// type's, and each type's whose pipelines were not made ahead ([`crate::Surface::prepare`]).
    #[must_use]
    pub fn surfaces_made(&self) -> usize {
        self.materials.made()
    }

    /// Makes the pipelines of the materials added from now on away from the thread that draws: a
    /// worker builds them and `pending` says what is drawn until then, so no frame waits for one.
    /// Without this call (a capture, a test) the first material of a variant makes them, and
    /// every picture is whole.
    pub fn make_pipelines_behind(&mut self, gpu: &Gpu, pending: Pending) {
        let behind = Behind::new(gpu, self.materials.target(), pending);
        self.materials.behind = Some(behind);
    }

    /// How the pipelines made away from the frame are doing; all 0 without
    /// [`Renderer::make_pipelines_behind`].
    #[must_use]
    pub fn pipeline_stats(&self) -> PipelineStats {
        let behind = self.materials.behind.as_ref();
        behind.map(Behind::stats).unwrap_or_default()
    }

    /// Makes pipelines this renderer takes, on whatever thread it is given to.
    #[must_use]
    pub fn pipeline_maker(&self, gpu: &Gpu) -> PipelineMaker {
        PipelineMaker {
            gpu: gpu.for_worker(),
            target: self.materials.target(),
        }
    }

    /// What builds the pipelines away from the frame.
    #[cfg(test)]
    pub(crate) fn behind(&mut self) -> Option<&mut Behind> {
        self.materials.behind.as_mut()
    }

    /// Draws the standard materials added from now on with `source`.
    #[cfg(test)]
    pub(crate) fn draw_standard_with(&mut self, gpu: &Gpu, source: &str) -> Result<()> {
        self.materials.draw_standard_with(gpu, source)
    }

    /// How many materials there are.
    #[must_use]
    pub fn material_count(&self) -> usize {
        self.materials.len()
    }

    /// Sets the sun's shadow drawn from now on (`None`, the default, draws no shadow and exactly
    /// as before shadows existed). The sun is the [`Light`] passed to each render; settings that
    /// are not usable ([`SunShadow::is_usable`]) draw no shadow. Cascade values out of range or
    /// inconsistent are clamped ([`SunShadow::resolved`]); their warnings wait for
    /// [`Renderer::take_shadow_warnings`].
    pub fn set_sun_shadow(&mut self, shadow: Option<SunShadow>) {
        self.sun_shadow = shadow.map(|s| {
            let (used, warnings) = s.resolved();
            self.shadow_map.warnings = warnings;
            used
        });
    }

    /// The sun's shadow settings in use (after the cascade values were clamped).
    #[must_use]
    pub fn sun_shadow(&self) -> Option<SunShadow> {
        self.sun_shadow
    }

    /// The warnings (`ATL-RENDER-0017`) of the settings last given to
    /// [`Renderer::set_sun_shadow`]: each cascade value that was clamped. Empty after the first
    /// call.
    pub fn take_shadow_warnings(&mut self) -> Vec<AtlasError> {
        std::mem::take(&mut self.shadow_map.warnings)
    }

    /// The light's view of the first cascade of the last frame that drew the sun's shadow
    /// (`None` when it drew none).
    #[must_use]
    pub fn last_shadow_view(&self) -> Option<ShadowView> {
        self.last_shadow
    }

    /// The cascades of the last frame that drew the sun's shadow (`None` when it drew none).
    #[must_use]
    pub fn last_cascades(&self) -> Option<Cascades> {
        self.last_shadow.and(self.shadow_map.last)
    }

    /// How many instances the last frame drew into each cascade (zero past the count).
    #[must_use]
    pub fn cascade_instances(&self) -> [u32; MAX_CASCADES] {
        self.shadow_map.counts
    }

    /// Turns the texel snapping of the cascades off or on (the flicker test's switch).
    #[cfg(test)]
    pub(crate) fn set_shadow_snapping(&mut self, on: bool) {
        self.shadow_map.snap = on;
    }

    /// The uploads of a frame that come before its passes: the shadow fitted, the globals and
    /// the instances written, the bind group of every material the runs use made.
    pub(super) fn prepare_frame(
        &mut self,
        gpu: &Gpu,
        target: &Texture,
        (camera, light): (&Camera, &Light),
    ) -> Result<Option<FrameShadow>> {
        let shadow = self.prepare_shadow(gpu, target, camera, light)?;
        self.prepare_prepass(gpu, target, shadow.is_some())?;
        self.upload_globals(gpu, target, camera, light, shadow.as_ref());
        self.upload_instances(gpu);
        if let Some((cascades, _, _)) = &shadow {
            let casters = std::mem::take(&mut self.casters);
            self.shadow_map
                .collect(gpu, (&self.batch, &casters), cascades, camera.position);
            self.casters = casters;
        }
        self.prepare_materials(gpu)?;
        Ok(shadow)
    }

    /// Sets the ambient occlusion drawn from now on ([`crate::ao`]): [`AoMode::Off`], the
    /// default, draws none and exactly as before it. The main camera of a frame has it; the cameras
    /// of its stack and the views do not. A device that refuses its pass draws without it
    /// ([`Renderer::take_warnings`]).
    pub fn set_ambient_occlusion(&mut self, mode: AoMode) {
        self.ao.mode = mode;
    }

    /// The ambient occlusion asked for.
    #[must_use]
    pub fn ambient_occlusion(&self) -> AoMode {
        self.ao.mode
    }

    /// The texture of the ambient occlusion; `None` while no frame draws it.
    #[cfg(test)]
    pub(crate) fn occlusion_term(&self) -> Option<&Texture> {
        self.ao.term()
    }

    /// Draws the ambient occlusion with `source` from now on.
    #[cfg(test)]
    pub(crate) fn draw_occlusion_with(&mut self, gpu: &Gpu, source: &str) -> Result<()> {
        self.ao.draw_with(gpu, source)
    }

    /// Whether what is drawn now has the ambient occlusion: only what has a prepass of its own.
    pub(super) fn draws_occlusion(&self) -> bool {
        self.prepass_size.is_some() && self.ao.term().is_some()
    }

    /// Whether this frame draws the depth prepass: for the contact shadows (they are on and the
    /// frame draws the sun's shadow, `shadow`) or for the ambient occlusion. If so the prepass, and
    /// the texture of the occlusion, are sized to the scene's size for `target`; every bind group is
    /// made again when a texture it reads was replaced or freed.
    fn prepare_prepass(&mut self, gpu: &Gpu, target: &Texture, shadow: bool) -> Result<()> {
        self.prepass_size = None;
        let works = self.prepass.works();
        let occlusion = works && self.ao.ready(gpu, &mut self.off)?;
        let mut replaced = !occlusion && self.ao.release();
        if occlusion || (works && shadow && self.contact.is_some()) {
            let display = (target.width(), target.height());
            let size = if self.post.is_some() {
                crate::aa::render_size(display, self.aa.scale)
            } else {
                display
            };
            let moved = self.prepass.resize(gpu, size)?;
            replaced |= moved;
            if occlusion {
                let read = (&self.globals, &self.prepass.depth, moved);
                replaced |= self.ao.fit(gpu, size, read)?;
            }
            self.prepass_size = Some(size);
        }
        if replaced {
            self.rebind_textures(gpu)?;
        }
        Ok(())
    }

    /// Makes the bind group of every material the runs use.
    pub(super) fn prepare_materials(&mut self, gpu: &Gpu) -> Result<()> {
        let shared = Shared {
            globals: &self.globals,
            offsets: &self.still.offsets,
            shadow_map: &self.shadow_map.map,
            shadow_sampler: &self.shadow_map.sampler,
            contact_depth: &self.prepass.depth,
            occlusion: self.ao.term(),
        };
        let textures = (&self.textures, &self.white, &self.samplers);
        self.materials
            .prepare(gpu, self.batch.runs(), shared, textures)
    }

    /// Makes the plain bind group of every texture again (the shadow map, the depth prepass
    /// or the ambient occlusion was replaced).
    pub(super) fn rebind_textures(&mut self, gpu: &Gpu) -> Result<()> {
        let missing =
            || atlas_core::AtlasError::Internal("a texture's sampler was not made".into());
        let shared = Shared {
            globals: &self.globals,
            offsets: &self.still.offsets,
            shadow_map: &self.shadow_map.map,
            shadow_sampler: &self.shadow_map.sampler,
            contact_depth: &self.prepass.depth,
            occlusion: self.ao.term(),
        };
        let views = self.views.live.values_mut().map(|v| &mut v.own);
        for t in std::iter::once(&mut self.white)
            .chain(self.textures.values_mut())
            .chain(views)
        {
            let sampler = self.samplers.existing(t.sampler).ok_or_else(missing)?;
            t.bind_group = texture_group(gpu, &self.layout, shared, &t.texture, sampler)?;
        }
        self.materials.clear_groups();
        Ok(())
    }

    /// The shadow of this frame: `None` without usable settings or without a caster (an opaque
    /// or masked run, in the camera's view or not); otherwise the atlas is sized and the
    /// cascades fitted to the camera and the casters (one bounding sphere per instance of the
    /// opaque and masked runs, in run order, kept for the per-cascade lists).
    fn prepare_shadow(
        &mut self,
        gpu: &Gpu,
        target: &Texture,
        camera: &Camera,
        light: &Light,
    ) -> Result<Option<FrameShadow>> {
        self.last_shadow = None;
        self.shadow_map.last = None;
        self.shadow_map.counts = [0; MAX_CASCADES];
        let Some(settings) = self.sun_shadow.filter(SunShadow::is_usable) else {
            return Ok(None);
        };
        if !self.shadow_map.works() || !self.batch.casts() {
            return Ok(None);
        }
        let side = settings.atlas_side(gpu.max_texture_side());
        let buffers = (&self.globals, &self.still.offsets);
        self.shadow_map
            .set_slope_bias(gpu, buffers, settings.slope_bias, &mut self.off)?;
        if !self.shadow_map.works() {
            return Ok(None);
        }
        if self.shadow_map.resize(gpu, side)? {
            self.rebind_textures(gpu)?;
        }
        let mut casters = std::mem::take(&mut self.casters);
        casters.clear();
        for run in self.batch.runs().iter().filter(|r| !r.blend && !r.still) {
            let bounds = self
                .meshes
                .get(run.mesh)
                .map_or((atlas_math::Vec3::ZERO, 0.0), |m| (m.centre, m.radius));
            for m in self.batch.matrices(run) {
                let scale = [m.x_axis, m.y_axis, m.z_axis]
                    .iter()
                    .map(|c| c.truncate().length())
                    .fold(0.0, Real::max);
                let centre = m.transform_point3(bounds.0) + camera.position;
                casters.push((centre, bounds.1 * scale));
            }
        }
        let aspect = (f64::from(target.width()) / f64::from(target.height().max(1))) as Real;
        let cascades = fit_cascades_with(
            camera,
            aspect,
            light.direction,
            (&settings, side),
            Casters {
                spheres: &casters,
                still: Some((&self.batch.still, self.batch.mask())),
            },
            self.shadow_map.snap,
        );
        self.casters = casters;
        self.last_shadow = cascades.map(|c| c.views()[0]);
        Ok(cascades.map(|c| (c, settings, side)))
    }

    /// Draws each cascade's casters into its tile of the atlas, the shadow-only ones included,
    /// timed into `timing` when given.
    pub(super) fn draw_shadow(
        &self,
        gpu: &Gpu,
        frame: &mut Frame,
        timing: Option<&PassTiming<'_>>,
    ) -> Result<()> {
        let draw = |pass: &mut atlas_rhi::RenderPass<'_>, mesh: usize, range| {
            if let Some(mesh) = self.meshes.get(mesh) {
                pass.set_vertex_buffer(0, &mesh.vertices);
                pass.set_index_buffer(&mesh.indices);
                pass.draw_indexed(mesh.index_count, range);
            }
        };
        let from = (gpu, &self.still.instances);
        self.shadow_map.render(from, frame, timing, &draw)
    }
}
