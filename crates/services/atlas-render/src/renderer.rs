//! Forward renderer: lit pipelines per facing drawing instanced meshes with camera-relative
//! positions, the opaque and masked ones first, then the blended ones farthest first, with up to
//! [`crate::MAX_LIGHTS`] point and spot lights, under reverse-Z (depth cleared to 0, every test
//! `GreaterEqual`). Items with a material are shaded with the standard PBR model, and the sun
//! casts one shadow when [`Renderer::set_sun_shadow`] is on (render-core V1-7).

use atlas_core::{err, AtlasError, Result};
use atlas_math::{Real, Vec3};
use atlas_rhi::{
    BindGroup, BindLayout, BlendMode, Buffer, BufferUsage, CullMode, DepthMode, Gpu, PassTimer,
    PipelineDesc, PrimitiveTopology, RenderPipeline, SamplerDesc, StepMode, Texture, TextureFormat,
    VertexAttribute, VertexFormat, VertexLayout,
};

use crate::aa::{resolve_aa, RenderSettings, ResolvedAa, ShadowFilter, SCENE_FORMAT};
use crate::contact::{contact_floats, ContactShadow, DepthPrepass, UNIFORM_FLOATS};
use crate::cull::Frustum;
use crate::instances::{Instances, MeshInfo, View, INSTANCE_BYTES};
use crate::layers::{GridDrawer, OverlayDrawer};
use crate::lighting::{globals, sky_floats, SceneLighting, GLOBALS_FLOATS};
use crate::lit::{gpu_texture, instance_bytes, GpuTexture, LitPipelines, Shared};
use crate::mesh::{mesh_centre, mesh_radius};
use crate::outline::OutlineDrawer;
use crate::pbr::{lit_bindings, Materials, ShadowMap};
use crate::plan::{check_items, check_texture, reversed, FrameStats, PlanCache, DEPTH_FORMAT};
use crate::pool::TexturePool;
use crate::post::PostChain;
use crate::shadow::{shadow_floats, ShadowView, SunShadow, SHADOW_FLOATS};
use crate::skin::{interleave, Skins};
use crate::sky::SkyDrawer;
use crate::textures::{upload, upload_levels, Mips, SamplerCache};
use crate::ShaderWatcher;
use crate::{
    select_lights, AlphaMode, Camera, CameraStack, Grade, Light, LocalLight, MeshData, Slots,
};

const SHADER: &str = include_str!("shader.wgsl");
const DEBUG_SHADER: &str = include_str!("debug.wgsl");
/// Bytes of the globals uniform (see `lighting::globals`), the contact shadows' and the
/// sky's floats last.
// fixed: GPU uniform layout
const GLOBALS_SIZE: usize = UNIFORM_FLOATS * 4;
// tunable: render.initial_instances (planned)
const INITIAL_INSTANCES: u64 = 256;
/// Most render-pass groups whose GPU time is measured in one frame.
// tunable: render.timing.max_groups (planned)
const MAX_TIMED_GROUPS: u32 = 8;
/// Floats of one debug-line vertex: camera-relative position (3) and colour (4).
// fixed: GPU line vertex layout
pub(crate) const LINE_VERTEX_FLOATS: usize = 7;
/// Bytes of one debug-line vertex.
// fixed: GPU line vertex layout
pub(crate) const LINE_VERTEX_STRIDE: u64 = 28;
// tunable: render.initial_line_vertices (planned)
pub(crate) const INITIAL_LINE_VERTICES: u64 = 512;

pub use crate::instances::DrawItem;

#[path = "renderer_frame.rs"]
mod frame;
use frame::Scene;
#[path = "renderer_layers.rs"]
mod layers_impl;
#[path = "renderer_outline.rs"]
mod outline_impl;
#[path = "renderer_remove.rs"]
mod remove_impl;
#[path = "renderer_skin.rs"]
mod skin_impl;
#[path = "renderer_sun.rs"]
mod sun;
#[path = "renderer_views.rs"]
mod views_impl;

/// A line queued for the next frame, in world space.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DebugLine {
    pub(crate) from: Vec3,
    pub(crate) to: Vec3,
    pub(crate) color: [f32; 4],
}

/// The pipeline and buffers that draw debug lines.
struct LineDrawer {
    pipeline: RenderPipeline,
    bind_group: BindGroup,
    vertices: Buffer,
    capacity: u64,
}

impl LineDrawer {
    /// The debug-line pipeline drawing into `color_format` with `samples`, and its first buffer.
    fn new(gpu: &Gpu, globals: &Buffer, color_format: TextureFormat, samples: u32) -> Result<Self> {
        let shader = gpu.create_shader("atlas-render debug lines", DEBUG_SHADER)?;
        let pipeline = reversed(
            gpu,
            &PipelineDesc {
                label: "atlas-render debug lines",
                shader: &shader,
                vertex_entry: "vs",
                fragment_entry: "fs",
                vertex_buffers: &[VertexLayout {
                    stride: LINE_VERTEX_STRIDE,
                    step: StepMode::Vertex,
                    attributes: vec![
                        attribute(0, 0, VertexFormat::Float32x3),
                        attribute(12, 1, VertexFormat::Float32x4),
                    ],
                }],
                color_format,
                depth_format: Some(DEPTH_FORMAT),
                topology: PrimitiveTopology::LineList,
                cull: CullMode::None,
                uniform_buffers: 1,
                bind_layout: None,
                blend: BlendMode::Opaque,
                samples,
            },
            DepthMode::Write,
        )?;
        let bind_group = gpu.create_bind_group(&pipeline, &[globals]);
        Ok(Self {
            pipeline,
            bind_group,
            vertices: line_buffer(gpu, INITIAL_LINE_VERTICES),
            capacity: INITIAL_LINE_VERTICES,
        })
    }
}

struct GpuMesh {
    vertices: Buffer,
    indices: Buffer,
    index_count: u32,
    double_sided: bool,
    alpha: AlphaMode,
    /// The centre of its bounds, where a blended item is sorted from.
    centre: Vec3,
    /// The distance from the centre to its farthest vertex (a caster's bounding sphere).
    radius: atlas_math::Real,
}

/// Draws lit, instanced meshes into colour targets.
pub struct Renderer {
    pipelines: LitPipelines,
    globals: Buffer,
    /// Group 0 of the lit pipeline: the globals, a texture and its sampler.
    layout: BindLayout,
    samplers: SamplerCache,
    /// What an item without a texture draws with: one white texel.
    white: GpuTexture,
    textures: Slots<GpuTexture>,
    meshes: Slots<GpuMesh>,
    instances: Buffer,
    instance_capacity: u64,
    /// Samples per pixel (1, 2, 4 or 8); above 1, a multisampled colour target is resolved
    /// before the picture reaches the target of each `render` call.
    samples: u32,
    /// The anti-aliasing the renderer draws with.
    aa: ResolvedAa,
    /// The warnings of the settings resolved when it was made, until taken.
    aa_warnings: Vec<AtlasError>,
    /// The format the lit pipelines draw into: the target's, or 16-bit float with the post
    /// chain.
    scene_format: TextureFormat,
    /// The passes after the scene, with the post chain.
    post: Option<PostChain>,
    shadow_filter: ShadowFilter,
    pool: TexturePool,
    /// The compiled frame graph, kept while frames keep its format, samples and layers.
    plan: PlanCache,
    /// The instance runs and bytes of the last frame, their buffers reused.
    batch: Instances,
    /// The shadow casters' bounding spheres of the last frame, the buffer reused.
    casters: Vec<(Vec3, atlas_math::Real)>,
    last_stats: FrameStats,
    /// The timestamp queries for per-group GPU timings, when switched on.
    timer: Option<PassTimer>,
    timings: Vec<(String, f64)>,
    /// How many shader sources were applied after the built-in one.
    shader_generation: u32,
    shader_error: Option<String>,
    grade: Grade,
    lighting: Option<SceneLighting>,
    lines: LineDrawer,
    pub(crate) pending_lines: Vec<DebugLine>,
    grid: GridDrawer,
    overlay: OverlayDrawer,
    /// The selection and hover outlines of editors.
    outline: OutlineDrawer,
    sky: SkyDrawer,
    lights: Vec<LocalLight>,
    light_warning: Option<AtlasError>,
    materials: Materials,
    sun_shadow: Option<SunShadow>,
    /// The sun's contact shadows, drawn while the sun's shadow is, the warnings of their last
    /// settings until taken, their depth prepass and its size in this frame (`None`: not drawn).
    contact: Option<ContactShadow>,
    contact_warnings: Vec<AtlasError>,
    prepass: DepthPrepass,
    prepass_size: Option<(u32, u32)>,
    shadow_map: ShadowMap,
    /// The light's view of the last frame that drew the shadow.
    last_shadow: Option<ShadowView>,
    /// The skinned meshes and their palettes.
    skins: Skins,
    /// The cameras drawn into textures.
    views: crate::views::Views,
}

pub(crate) fn bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

pub(crate) fn attribute(offset: u64, location: u32, format: VertexFormat) -> VertexAttribute {
    VertexAttribute {
        location,
        offset,
        format,
    }
}

pub(crate) fn line_buffer(gpu: &Gpu, capacity: u64) -> Buffer {
    let size = usize::try_from(capacity * LINE_VERTEX_STRIDE).unwrap_or(usize::MAX);
    gpu.create_buffer_with("debug lines", BufferUsage::VERTEX, &vec![0; size])
}

fn instance_buffer(gpu: &Gpu, capacity: u64) -> Buffer {
    let size = usize::try_from(instance_bytes(capacity)).unwrap_or(usize::MAX);
    gpu.create_buffer_with("instances", BufferUsage::VERTEX, &vec![0; size])
}

impl Renderer {
    /// Creates a renderer drawing into targets of `color_format`, without anti-aliasing: the
    /// frame is drawn exactly as before anti-aliasing existed.
    ///
    /// # Errors
    /// `ATL-RHI-0003` or `ATL-RHI-0005` if the built-in shader or pipeline is rejected.
    pub fn new(gpu: &Gpu, color_format: TextureFormat) -> Result<Self> {
        Self::with_aa(gpu, color_format, ResolvedAa::OFF)
    }

    /// Creates a renderer with `samples` samples per pixel (1, or 2, 4 or 8 where the device has
    /// them). Above 1, the scene is drawn into multisampled buffers in linear light, resolved,
    /// then tone-mapped into the target given to `render`, which smooths the edges of meshes and
    /// lines.
    ///
    /// # Errors
    /// `ATL-RHI-0009` for a count the device does not have; `ATL-RHI-0003` or `ATL-RHI-0005` if
    /// the built-in shader or pipeline is rejected.
    pub fn with_samples(gpu: &Gpu, color_format: TextureFormat, samples: u32) -> Result<Self> {
        Self::with_aa(
            gpu,
            color_format,
            ResolvedAa {
                samples,
                ..ResolvedAa::OFF
            },
        )
    }

    /// Creates a renderer with a project's render settings, resolved against this device
    /// ([`crate::aa::resolve_aa`]): a choice the device cannot honour goes down a step, and its
    /// warning (`ATL-RENDER-0016`) waits in [`Renderer::take_aa_warnings`].
    ///
    /// # Errors
    /// `ATL-RHI-0003` or `ATL-RHI-0005` if the built-in shader or pipeline is rejected.
    pub fn with_settings(
        gpu: &Gpu,
        color_format: TextureFormat,
        settings: &RenderSettings,
    ) -> Result<Self> {
        let (aa, warnings) = resolve_aa(settings, gpu.capabilities(), color_format);
        let mut renderer = Self::with_aa(gpu, color_format, aa)?;
        renderer.aa_warnings = warnings;
        renderer.shadow_filter = settings.shadow_filter;
        Ok(renderer)
    }

    /// Creates a renderer that draws with `aa` as it is (no fallback): with
    /// [`ResolvedAa::OFF`] the frame of before anti-aliasing; otherwise the scene in linear
    /// light and the post chain after it (see `plan::plan_post`).
    ///
    /// # Errors
    /// `ATL-RHI-0009` for a sample count that a format of the frame lacks on this device;
    /// `ATL-RHI-0003` or `ATL-RHI-0005` if the built-in shader or pipeline is rejected.
    pub fn with_aa(gpu: &Gpu, color_format: TextureFormat, aa: ResolvedAa) -> Result<Self> {
        let samples = aa.samples;
        let scene_format = if aa.post_chain() {
            SCENE_FORMAT
        } else {
            color_format
        };
        let caps = gpu.capabilities();
        let formats = [scene_format, color_format, DEPTH_FORMAT];
        if !formats
            .iter()
            .all(|f| caps.format(*f).supports_samples(samples))
        {
            return Err(err!(
                atlas_rhi::errors::UNSUPPORTED,
                what = "renderer samples",
                detail = format!("{samples} samples (1, and 2, 4 or 8 where the device has them)")
            ));
        }
        let layout = gpu.create_bind_layout("atlas-render lit", &lit_bindings())?;
        let pipelines = LitPipelines::new(gpu, SHADER, scene_format, samples, &layout)?;
        let globals = gpu.create_buffer_with("globals", BufferUsage::UNIFORM, &[0; GLOBALS_SIZE]);
        let shadow_map = ShadowMap::new(gpu, &globals)?;
        let prepass = DepthPrepass::new(gpu, &globals)?;
        let materials = Materials::new(gpu, scene_format, samples)?;
        let mut sampler_cache = SamplerCache::default();
        let white = gpu_texture(
            gpu,
            &layout,
            Shared {
                globals: &globals,
                shadow_map: &shadow_map.map,
                shadow_sampler: &shadow_map.sampler,
                contact_depth: &prepass.depth,
            },
            (
                SamplerDesc::default(),
                sampler_cache.get(gpu, SamplerDesc::default()),
            ),
            upload(gpu, (1, 1), &[255; 4], false)?,
        )?;
        let lines = LineDrawer::new(gpu, &globals, color_format, samples)?;
        let grid = GridDrawer::new(gpu, &globals, color_format, samples)?;
        let overlay = OverlayDrawer::new(gpu, &globals, color_format, samples)?;
        let outline = OutlineDrawer::new(gpu, &globals, color_format, samples)?;
        let sky = SkyDrawer::new(gpu, &globals, scene_format, samples)?;
        let post = if aa.post_chain() {
            Some(PostChain::new(gpu, color_format, samples)?)
        } else {
            None
        };
        Ok(Self {
            pipelines,
            globals,
            layout,
            samplers: sampler_cache,
            white,
            textures: Slots::default(),
            meshes: Slots::default(),
            instances: instance_buffer(gpu, INITIAL_INSTANCES),
            instance_capacity: INITIAL_INSTANCES,
            samples,
            aa,
            aa_warnings: Vec::new(),
            scene_format,
            post,
            shadow_filter: ShadowFilter::default(),
            pool: TexturePool::default(),
            plan: PlanCache::default(),
            batch: Instances::default(),
            casters: Vec::new(),
            last_stats: FrameStats::default(),
            timer: None,
            timings: Vec::new(),
            shader_generation: 0,
            shader_error: None,
            grade: Grade::default(),
            lighting: None,
            lines,
            pending_lines: Vec::new(),
            grid,
            overlay,
            outline,
            sky,
            lights: Vec::new(),
            light_warning: None,
            materials,
            sun_shadow: None,
            contact: None,
            contact_warnings: Vec::new(),
            prepass,
            prepass_size: None,
            shadow_map,
            last_shadow: None,
            skins: Skins::default(),
            views: crate::views::Views::default(),
        })
    }

    /// The source of the built-in lit shader: a starting point for editing and what a rejected
    /// edit falls back to.
    #[must_use]
    pub fn default_shader_source() -> &'static str {
        SHADER
    }

    /// Replaces the lit shader. The new source is compiled into a complete pipeline first; if
    /// that fails the renderer keeps drawing with the last good one (so a typo while editing
    /// never blanks the screen) and the reason is kept in [`Renderer::shader_error`].
    ///
    /// # Errors
    /// `ATL-RHI-0003` if the source does not compile, `ATL-RHI-0005` if it does not fit the
    /// pipeline (it needs the entry points `vs` and `fs` and the bindings of the built-in one).
    pub fn set_shader_source(&mut self, gpu: &Gpu, wgsl: &str) -> Result<()> {
        match LitPipelines::new(gpu, wgsl, self.scene_format, self.samples, &self.layout) {
            Ok(pipelines) => {
                self.pipelines = pipelines;
                self.shader_generation += 1;
                self.shader_error = None;
                Ok(())
            }
            Err(error) => {
                self.shader_error = Some(error.to_string());
                Err(error)
            }
        }
    }

    /// Reads the watched file if it changed and applies it with
    /// [`Renderer::set_shader_source`]. Returns whether a new shader was applied. A text that
    /// was rejected is not tried again until the file changes.
    ///
    /// # Errors
    /// The file cannot be read (`ATL-RENDER-0010`) or the new source is rejected (the last good
    /// pipeline stays in use).
    pub fn poll_shader(&mut self, gpu: &Gpu, watcher: &mut ShaderWatcher) -> Result<bool> {
        match watcher.poll()? {
            Some(source) => self.set_shader_source(gpu, &source).map(|()| true),
            None => Ok(false),
        }
    }

    /// How many shader sources have been applied since the renderer was made (0 is the built-in
    /// one).
    #[must_use]
    pub fn shader_generation(&self) -> u32 {
        self.shader_generation
    }

    /// Why the last shader source was rejected, until a good one is applied.
    #[must_use]
    pub fn shader_error(&self) -> Option<&str> {
        self.shader_error.as_deref()
    }

    /// Sets the exposure and tone curve applied to everything drawn from now on (the default
    /// is no curve and 0 EV, which writes the lit colour unchanged).
    pub fn set_grade(&mut self, grade: Grade) {
        self.grade = grade;
    }

    /// Sets the sky, hemisphere ambient, sun colour and fog drawn from now on (see
    /// [`crate::lighting`]); `None`, the default, draws exactly as without them.
    pub fn set_lighting(&mut self, lighting: Option<SceneLighting>) {
        self.lighting = lighting;
    }

    /// Sets the point and spot lights drawn from now on (none by default, which draws exactly
    /// as without them). Each frame draws at most [`crate::MAX_LIGHTS`] of them, chosen by
    /// [`crate::select_lights`]; a light with an unusable value is skipped.
    pub fn set_lights(&mut self, lights: Vec<LocalLight>) {
        self.lights = lights;
    }

    /// The point and spot lights set.
    #[must_use]
    pub fn lights(&self) -> &[LocalLight] {
        &self.lights
    }

    /// The warning of the last frame that had more lights than its list holds
    /// (`ATL-RENDER-0013`), once.
    pub fn take_light_warning(&mut self) -> Option<AtlasError> {
        self.light_warning.take()
    }

    /// Sets the sun's contact shadows drawn from now on ([`crate::contact`]): `None`, the
    /// default, draws none and exactly as before them. They are drawn in frames that draw the
    /// sun's shadow ([`Renderer::set_sun_shadow`]). Values out of range are clamped
    /// ([`ContactShadow::resolved`]); their warnings wait for [`Renderer::take_contact_warnings`].
    pub fn set_contact_shadow(&mut self, contact: Option<ContactShadow>) {
        self.contact = contact.map(|c| {
            let (used, warnings) = c.resolved();
            self.contact_warnings = warnings;
            used
        });
    }

    /// The contact shadow settings in use (after the values were clamped).
    #[must_use]
    pub fn contact_shadow(&self) -> Option<ContactShadow> {
        self.contact
    }

    /// The warnings (`ATL-RENDER-0017`) of the settings last given to
    /// [`Renderer::set_contact_shadow`]: each value that was clamped. Empty after the first call.
    pub fn take_contact_warnings(&mut self) -> Vec<AtlasError> {
        std::mem::take(&mut self.contact_warnings)
    }

    /// Whether this frame draws the contact shadows (they are on and the frame draws the sun's
    /// shadow, `shadow`); if so the prepass is sized to the scene's size for `target` (every bind
    /// group made again when its texture was replaced).
    fn prepare_contact(&mut self, gpu: &Gpu, target: &Texture, shadow: bool) -> Result<()> {
        self.prepass_size = None;
        if self.contact.is_none() || !shadow {
            return Ok(());
        }
        let display = (target.width(), target.height());
        let size = if self.post.is_some() {
            crate::aa::render_size(display, self.aa.scale)
        } else {
            display
        };
        if self.prepass.resize(gpu, size)? {
            self.rebind_textures(gpu)?;
        }
        self.prepass_size = Some(size);
        Ok(())
    }

    /// The scene lighting in use.
    #[must_use]
    pub fn lighting(&self) -> Option<SceneLighting> {
        self.lighting
    }

    /// The exposure and tone curve in use.
    #[must_use]
    pub fn grade(&self) -> Grade {
        self.grade
    }

    /// What the last frame drew (see [`FrameStats`]), its views included.
    #[must_use]
    pub fn last_stats(&self) -> FrameStats {
        let mut stats = self.last_stats;
        stats.add(self.views.stats);
        stats
    }

    /// The compiled frame graph of the last [`Renderer::render`] as JSON (passes in execution
    /// order with their groups and attachments, culled passes, resources with lifetimes and
    /// pool slots); empty before the first frame.
    #[must_use]
    pub fn frame_graph_json(&self) -> &str {
        self.plan.json()
    }

    /// Switches per-pass GPU timing on or off. While it is on, each `render` waits for the GPU
    /// to finish the frame so the times can be read, which stalls: use it to measure, not in a
    /// shipped game.
    ///
    /// # Errors
    /// `ATL-RHI-0009` if the adapter has no timestamp queries.
    pub fn set_gpu_timing(&mut self, gpu: &Gpu, on: bool) -> Result<()> {
        self.timer = if on {
            Some(gpu.create_timer(MAX_TIMED_GROUPS)?)
        } else {
            None
        };
        self.timings.clear();
        Ok(())
    }

    /// The GPU time of each render-pass group of the last frame, in milliseconds, named after
    /// the passes in it joined with `+` (`"scene+debug-lines"`); empty when timing is off.
    #[must_use]
    pub fn gpu_timings(&self) -> &[(String, f64)] {
        &self.timings
    }

    /// Number of pool slots the last frame used.
    #[must_use]
    pub fn pool_slots(&self) -> usize {
        self.pool.slots.iter().flatten().count()
    }

    /// How many transient textures the renderer has made in all: a frame that finds the right
    /// texture in its slot makes none.
    #[must_use]
    pub fn pool_creations(&self) -> usize {
        self.pool.created
    }

    /// Uploads a mesh and returns its id for [`DrawItem::mesh`]. A mesh with a skin is one
    /// deformable copy (see [`Renderer::set_skin_palette`]).
    ///
    /// # Errors
    /// `ATL-RENDER-0001` if the mesh is invalid.
    pub fn add_mesh(&mut self, gpu: &Gpu, mesh: &MeshData) -> Result<usize> {
        mesh.validate()?;
        let interleaved = interleave(mesh);
        let indices: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_ne_bytes()).collect();
        // A skinned mesh's vertices are written by the skinning pre-pass (and read back in tests).
        let usage = if mesh.skin.is_some() {
            BufferUsage::VERTEX | BufferUsage::STORAGE | BufferUsage::COPY_SRC
        } else {
            BufferUsage::VERTEX
        };
        let bounds = (mesh_centre(mesh), mesh_radius(mesh));
        let skin = self.skins.make(gpu, mesh, bounds)?;
        let id = self.meshes.insert(GpuMesh {
            vertices: gpu.create_buffer_with("mesh vertices", usage, &bytes(&interleaved)),
            indices: gpu.create_buffer_with("mesh indices", BufferUsage::INDEX, &indices),
            index_count: u32::try_from(mesh.indices.len()).unwrap_or(u32::MAX),
            double_sided: mesh.double_sided,
            alpha: mesh.alpha,
            centre: bounds.0,
            radius: bounds.1,
        });
        if let Some(skin) = skin {
            self.skins.add(id, skin);
        }
        Ok(id)
    }

    /// Uploads an RGBA8 texture (`width * height * 4` bytes, rows from the top) and returns its
    /// id for [`DrawItem::texture`], sampled trilinearly and tiling outside `0..1`
    /// ([`SamplerDesc::default`]). See [`Renderer::add_texture_sampled`].
    ///
    /// # Errors
    /// `ATL-RENDER-0012` for a size of zero or data of the wrong length.
    pub fn add_texture(
        &mut self,
        gpu: &Gpu,
        width: u32,
        height: u32,
        rgba: &[u8],
        srgb: bool,
    ) -> Result<usize> {
        self.add_texture_sampled(gpu, width, height, rgba, srgb, SamplerDesc::default())
    }

    /// Uploads an RGBA8 texture with its whole mip chain and returns its id for
    /// [`DrawItem::texture`]; it is drawn with `sampler` (equal descriptions share one
    /// sampler). With `srgb` the bytes are colour-encoded, decoded to linear light when sampled
    /// and filtered into mips in linear light (use it for pictures); without it they are used
    /// and filtered as they are (use it for data such as masks). A texture larger than the
    /// device limit is uploaded from the first mip level that fits. The renderer keeps no
    /// copy of the pixels, so the caller may drop them after this call.
    ///
    /// # Errors
    /// `ATL-RENDER-0012` for a size of zero or data of the wrong length.
    pub fn add_texture_sampled(
        &mut self,
        gpu: &Gpu,
        width: u32,
        height: u32,
        rgba: &[u8],
        srgb: bool,
        sampler: SamplerDesc,
    ) -> Result<usize> {
        self.add_texture_ready(gpu, (width, height, rgba, srgb), sampler, None)
    }

    /// [`Renderer::add_texture_sampled`] of a picture `(width, height, rgba, srgb)` whose mips
    /// were made ahead ([`Mips::of`], on a worker): the frame only copies bytes (BL-1). Without
    /// them, or with a chain of another picture, they are made here.
    ///
    /// # Errors
    /// As [`Renderer::add_texture_sampled`].
    pub fn add_texture_ready(
        &mut self,
        gpu: &Gpu,
        (width, height, rgba, srgb): (u32, u32, &[u8], bool),
        sampler: SamplerDesc,
        mips: Option<&Mips>,
    ) -> Result<usize> {
        check_texture(width, height, rgba.len())?;
        let mips = mips.filter(|m| m.fits(width, height, srgb));
        let uploaded = match mips {
            Some(m) => upload_levels(gpu, (width, height), rgba, m.levels(), srgb)?,
            None => upload(gpu, (width, height), rgba, srgb)?,
        };
        let shared = Shared {
            globals: &self.globals,
            shadow_map: &self.shadow_map.map,
            shadow_sampler: &self.shadow_map.sampler,
            contact_depth: &self.prepass.depth,
        };
        let texture = gpu_texture(
            gpu,
            &self.layout,
            shared,
            (sampler, self.samplers.get(gpu, sampler)),
            uploaded,
        )?;
        Ok(self.textures.insert(texture))
    }

    /// The width, height and mip levels of texture `id` on the GPU (smaller than the picture
    /// when it was over the device limit); `None` for an unknown id.
    #[must_use]
    pub fn texture_size(&self, id: usize) -> Option<(u32, u32, u32)> {
        let t = &self.textures.get(id)?.texture;
        Some((t.width(), t.height(), t.mip_levels()))
    }

    /// How many samplers the textures share (one per distinct [`SamplerDesc`]).
    #[must_use]
    pub fn sampler_count(&self) -> usize {
        self.samplers.len()
    }

    /// Checks `items` and builds their camera-relative instance runs: the items on none of the
    /// `mask`'s layers are dropped, and so are those outside the camera's view of `target`,
    /// or kept for the shadow map only with `casters` while the sun's shadow is on.
    fn build_instances(
        &mut self,
        target: &Texture,
        camera: &Camera,
        items: &[DrawItem],
        (stack, mask, casters): (&CameraStack<'_>, u32, bool),
    ) -> Result<()> {
        check_items(items, &self.meshes, &self.textures, self.materials.all())?;
        let meshes = &self.meshes;
        let info = |mesh: usize| {
            meshes.get(mesh).map_or(MeshInfo::UNKNOWN, |m| MeshInfo {
                double_sided: m.double_sided,
                alpha: m.alpha,
                centre: m.centre,
                radius: m.radius,
            })
        };
        let aspect = (f64::from(target.width()) / f64::from(target.height().max(1))) as Real;
        let frustum = Frustum::new(camera, aspect);
        let view = View {
            camera: camera.position,
            frustum: frustum.as_ref(),
            keep_casters: casters && self.sun_shadow.is_some_and(|s| s.is_usable()),
            layers: (mask != u32::MAX).then_some((stack, mask)),
        };
        self.batch.build(items, view, &info);
        self.check_view_reads()
    }

    /// Writes the globals of the frame with the lights [`select_lights`] keeps for this camera,
    /// keeping its warning for [`Renderer::take_light_warning`].
    fn upload_globals(
        &mut self,
        gpu: &Gpu,
        target: &Texture,
        camera: &Camera,
        light: &Light,
        shadow: Option<&sun::FrameShadow>,
    ) {
        let (lights, warning) = select_lights(&self.lights, camera.position);
        if warning.is_some() {
            self.light_warning = warning;
        }
        let aspect = (f64::from(target.width()) / f64::from(target.height())) as Real;
        // With the post chain the scene stays in linear light: the tone-map pass grades it.
        let grade = if self.post.is_some() {
            Grade::default()
        } else {
            self.grade
        };
        let data = globals(
            camera,
            aspect,
            light,
            grade,
            self.lighting.as_ref(),
            &lights,
            &shadow.map_or([0.0; SHADOW_FLOATS], |(view, settings, side)| {
                shadow_floats(
                    Some(view),
                    (settings, self.shadow_filter),
                    *side,
                    camera.position,
                )
            }),
        );
        gpu.write_buffer(&self.globals, 0, &bytes(&data));
        let contact = self.prepass_size.and(self.contact);
        let mut floats = contact_floats(contact.as_ref(), camera).to_vec();
        floats.extend(sky_floats(camera, light, self.lighting.as_ref()));
        gpu.write_buffer(&self.globals, (GLOBALS_FLOATS * 4) as u64, &bytes(&floats));
    }

    fn upload_instances(&mut self, gpu: &Gpu) {
        let all = self.batch.bytes();
        let count = u64::try_from(all.len() / INSTANCE_BYTES).unwrap_or(0);
        if count > self.instance_capacity {
            self.instance_capacity = count.next_power_of_two();
            self.instances = instance_buffer(gpu, self.instance_capacity);
        }
        if !all.is_empty() {
            gpu.write_buffer(&self.instances, 0, all);
        }
    }
}
