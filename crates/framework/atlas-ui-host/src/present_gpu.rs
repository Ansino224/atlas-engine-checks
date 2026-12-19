//! Shows a software surface in a window through `atlas-rhi`: one texture of the surface size, the
//! damaged part uploaded, one full-screen draw per presented frame. The texture always holds the
//! whole image, so every swapchain image that is drawn is complete. Layers (a 3D view rendered
//! into its own texture) are drawn first, into their rectangles, into a texture under the image
//! ([`crate::present::draw_order`]); the image is then laid over it by the painter's rule, in sRGB
//! values with integers (`out = image + under * (255 - alpha) / 255`, the `atlas-ui` colour
//! pipeline), so a translucent pixel shows what the software painter, the Studio's view and a
//! captured picture show: where the image is transparent the layer shows, and whatever the image
//! paints (a menu over the view) stays on top.

use std::time::{Duration, Instant};

use atlas_core::{AtlasError, Result};
use atlas_rhi::{
    AddressMode, BindGroup, BindLayout, Binding, BlendMode, BufferUsage, CullMode, FilterMode, Gpu,
    PassDesc, PipelineDesc, PrimitiveTopology, RenderPipeline, Resource, Sampler, SamplerDesc,
    Stages, Surface as WindowSurface, Texture, TextureFormat, TextureUsage,
};
use atlas_ui::layout::PhysRect;
use atlas_ui::paint::Surface;

use crate::present::{draw_order, drawable, layer_clip, plan_upload, Draw, Upload};

pub(crate) const SHADER: &str = "
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var under: texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}
fn encode(l: f32) -> f32 {
    if (l <= 0.0031308) { return l * 12.92; }
    return 1.055 * pow(l, 1.0 / 2.4) - 0.055;
}
fn decode(c: f32) -> f32 {
    if (c <= 0.04045) { return c / 12.92; }
    return pow((c + 0.055) / 1.055, 2.4);
}
fn bytes(v: vec4<f32>) -> vec4<u32> {
    return vec4<u32>(round(clamp(v, vec4<f32>(0.0), vec4<f32>(1.0)) * 255.0));
}
@fragment fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy);
    let s = bytes(textureLoad(image, p, 0));
    var b = textureLoad(under, p, 0);
    if (SRGB) { b = vec4<f32>(encode(b.r), encode(b.g), encode(b.b), b.a); }
    let d = bytes(b);
    let o = min(s + (d * (255u - s.a) + vec4<u32>(127u)) / 255u, vec4<u32>(255u));
    var c = vec4<f32>(o) / 255.0;
    if (SRGB) { c = vec4<f32>(decode(c.r), decode(c.g), decode(c.b), c.a); }
    return c;
}
"; // fixed: the image laid over the layers by the painter's rule, in sRGB bytes

pub(crate) const LAYER_SHADER: &str = "
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var pick: sampler;
@group(0) @binding(2) var<uniform> rect: vec4<f32>;
struct Out { @builtin(position) at: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> Out {
    var c = array<vec2<f32>, 6>(vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
                                vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0));
    let k = c[i];
    var o: Out;
    o.at = vec4<f32>(mix(rect.x, rect.z, k.x), mix(rect.y, rect.w, k.y), 0.0, 1.0);
    o.uv = k;
    return o;
}
@fragment fn fs(o: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSample(image, pick, o.uv).rgb, 1.0);
}
"; // fixed: a texture over its rectangle (the presenter layers)

/// A texture drawn into a rectangle under the image (in physical pixels of the image), such as
/// a 3D view rendered into its own texture; the image leaves a transparent hole over it. The texture needs the `SAMPLED` usage and holds the
/// same encoding as the image (sRGB bytes in an sRGB texture for an sRGB window).
#[derive(Clone, Copy)]
pub struct Layer<'a> {
    /// The picture.
    pub texture: &'a Texture,
    /// Where it goes.
    pub rect: PhysRect,
}

impl std::fmt::Debug for Layer<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Layer")
            .field("rect", &self.rect)
            .finish_non_exhaustive()
    }
}

/// What one presentation did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresentStats {
    /// A frame went to the display.
    pub presented: bool,
    /// The window could not take a frame now (zero size, hidden, outdated): call again.
    pub retry: bool,
    /// Pixels copied to the texture.
    pub uploaded_px: u64,
    /// Time of the upload.
    pub upload: Duration,
    /// Time to acquire, draw and present.
    pub present: Duration,
}

struct Target {
    /// The image.
    texture: Texture,
    /// The layers, drawn first.
    under: Texture,
    group: BindGroup,
}

/// The presenter of one window.
pub struct Presenter {
    pipeline: RenderPipeline,
    layout: BindLayout,
    layer_pipeline: RenderPipeline,
    layer_layout: BindLayout,
    sampler: Sampler,
    format: TextureFormat,
    target: Option<Target>,
}

impl Presenter {
    /// A presenter for a window surface of this format.
    ///
    /// # Errors
    /// The graphics layer refuses the shader or the pipeline (a bug of this crate).
    pub fn new(gpu: &Gpu, window: &WindowSurface) -> Result<Self> {
        Self::for_format(gpu, window.format())
    }

    /// A presenter drawing into targets of `format` ([`Presenter::draw_into`]): a window's
    /// format, or an off-screen texture's.
    ///
    /// # Errors
    /// As [`Presenter::new`].
    pub fn for_format(gpu: &Gpu, format: TextureFormat) -> Result<Self> {
        let layout = gpu.create_bind_layout(
            "ui image",
            &[
                Binding::texture(0).seen_by(Stages::FRAGMENT),
                Binding::texture(1).seen_by(Stages::FRAGMENT),
            ],
        )?;
        // An sRGB target decodes what the layers wrote and encodes what the shader gives: the
        // shader works on the encoded bytes either way.
        let source = format!("const SRGB: bool = {};{SHADER}", format.is_srgb());
        let shader = gpu.create_shader("ui present", &source)?;
        let pipeline = gpu.create_pipeline(&PipelineDesc {
            label: "ui present",
            shader: &shader,
            vertex_entry: "vs",
            fragment_entry: "fs",
            vertex_buffers: &[],
            color_format: format,
            depth_format: None,
            topology: PrimitiveTopology::TriangleList,
            cull: CullMode::None,
            uniform_buffers: 0,
            bind_layout: Some(&layout),
            // The shader reads the layers below and writes the result.
            blend: BlendMode::Opaque,
            samples: 1,
        })?;
        let layer_layout = gpu.create_bind_layout(
            "ui layer",
            &[
                Binding::texture(0).seen_by(Stages::FRAGMENT),
                Binding::sampler(1).seen_by(Stages::FRAGMENT),
                Binding::uniform(2).seen_by(Stages::VERTEX),
            ],
        )?;
        let layer_shader = gpu.create_shader("ui layer", LAYER_SHADER)?;
        let layer_pipeline = gpu.create_pipeline(&PipelineDesc {
            label: "ui layer",
            shader: &layer_shader,
            vertex_entry: "vs",
            fragment_entry: "fs",
            vertex_buffers: &[],
            color_format: format,
            depth_format: None,
            topology: PrimitiveTopology::TriangleList,
            cull: CullMode::None,
            uniform_buffers: 0,
            bind_layout: Some(&layer_layout),
            blend: BlendMode::Opaque,
            samples: 1,
        })?;
        let sampler =
            gpu.create_sampler(&SamplerDesc::new(FilterMode::Nearest, AddressMode::Clamp));
        Ok(Self {
            pipeline,
            layout,
            layer_pipeline,
            layer_layout,
            sampler,
            format,
            target: None,
        })
    }

    fn make_target(&self, gpu: &Gpu, width: u32, height: u32) -> Result<Target> {
        // The painter's bytes as they are (premultiplied sRGB values): the shader blends them.
        let texture = gpu.create_texture(
            "ui image",
            width,
            height,
            TextureFormat::Rgba8Unorm,
            TextureUsage::SAMPLED,
        )?;
        let under = gpu.create_texture(
            "ui under",
            width,
            height,
            self.format,
            TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED,
        )?;
        let group = gpu.create_bind_group_for(
            &self.layout,
            &[Resource::Texture(&texture), Resource::Texture(&under)],
        )?;
        Ok(Target {
            texture,
            under,
            group,
        })
    }

    /// Copies the damage of `image` to the texture and draws it into the window. `redraw` asks
    /// for a draw even when nothing changed (after a resize, or a frame that could not be shown).
    ///
    /// A zero-size window or image is `retry` without an error; a texture of another size is
    /// recreated and uploaded whole.
    ///
    /// # Errors
    /// The surface was lost (recreate the window surface and the presenter), or the graphics layer
    /// failed.
    pub fn present(
        &mut self,
        gpu: &Gpu,
        window: &mut WindowSurface,
        image: &Surface,
        damage: &[PhysRect],
        redraw: bool,
    ) -> Result<PresentStats> {
        self.present_layers(gpu, window, image, damage, redraw, &[])
    }

    /// [`Presenter::present`] with `layers` drawn under the image, in order: they show where
    /// the image is transparent. A layer that changed needs `redraw` (the damage of the image
    /// does not cover it).
    ///
    /// # Errors
    /// As [`Presenter::present`]; a layer texture without the `SAMPLED` usage.
    pub fn present_layers(
        &mut self,
        gpu: &Gpu,
        window: &mut WindowSurface,
        image: &Surface,
        damage: &[PhysRect],
        redraw: bool,
        layers: &[Layer<'_>],
    ) -> Result<PresentStats> {
        atlas_profile::zone!("ui.present");
        let mut stats = PresentStats::default();
        if !drawable((image.width, image.height)) || !drawable(window.size()) {
            stats.retry = true;
            return Ok(stats);
        }
        let plan = self.upload(gpu, image, damage, &mut stats)?;
        if plan == Upload::Nothing && !redraw {
            return Ok(stats);
        }
        let started = Instant::now();
        let Some(frame) = window.acquire(gpu)? else {
            stats.retry = true;
            return Ok(stats);
        };
        self.draw(gpu, frame.texture(), image, layers)?;
        gpu.present(frame);
        stats.presented = true;
        stats.present = started.elapsed();
        Ok(stats)
    }

    /// [`Presenter::present_layers`] into `target`, a texture of the presenter's format with the
    /// `RENDER_TARGET` usage and the image's size, instead of a window: the same upload and the
    /// same draws, nothing presented. A window frame and an off-screen frame (the Studio's
    /// view, a captured picture) are composed by this one path.
    ///
    /// # Errors
    /// A target of another format or size (`InvalidArgument`); as
    /// [`Presenter::present_layers`].
    pub fn draw_into(
        &mut self,
        gpu: &Gpu,
        target: &Texture,
        image: &Surface,
        damage: &[PhysRect],
        layers: &[Layer<'_>],
    ) -> Result<PresentStats> {
        atlas_profile::zone!("ui.present");
        let mut stats = PresentStats::default();
        if target.format() != self.format
            || (target.width(), target.height()) != (image.width, image.height)
        {
            return Err(AtlasError::InvalidArgument(format!(
                "the presenter draws into a {:?} target of {}x{}, not {:?} of {}x{}",
                self.format,
                image.width,
                image.height,
                target.format(),
                target.width(),
                target.height()
            )));
        }
        if !drawable((image.width, image.height)) {
            stats.retry = true;
            return Ok(stats);
        }
        self.upload(gpu, image, damage, &mut stats)?;
        let started = Instant::now();
        self.draw(gpu, target, image, layers)?;
        stats.presented = true;
        stats.present = started.elapsed();
        Ok(stats)
    }

    /// Copies the damage of `image` to the image texture (all of it into a new texture of a new
    /// size); the plan it followed.
    fn upload(
        &mut self,
        gpu: &Gpu,
        image: &Surface,
        damage: &[PhysRect],
        stats: &mut PresentStats,
    ) -> Result<Upload> {
        let same = self.target.as_ref().is_some_and(|t| {
            (t.texture.width(), t.texture.height()) == (image.width, image.height)
        });
        let started = Instant::now();
        let plan = if same {
            plan_upload(damage, image.width, image.height, false)
        } else {
            self.target = Some(self.make_target(gpu, image.width, image.height)?);
            Upload::Whole
        };
        let Some(target) = self.target.as_ref() else {
            return Ok(Upload::Nothing);
        };
        match &plan {
            Upload::Nothing => {}
            Upload::Whole => {
                gpu.write_texture(&target.texture, &image.data)?;
                stats.uploaded_px = u64::from(image.width) * u64::from(image.height);
            }
            Upload::Regions(rects) => {
                for r in rects {
                    let region = [r.x, r.y, r.w, r.h].map(|v| u32::try_from(v).unwrap_or(0));
                    gpu.write_texture_region(&target.texture, region, &image.data, image.stride)?;
                    stats.uploaded_px += u64::from(region[2]) * u64::from(region[3]);
                }
            }
        }
        stats.upload = started.elapsed();
        Ok(plan)
    }

    /// Draws the layers and the uploaded image over them into `color`.
    fn draw(
        &self,
        gpu: &Gpu,
        color: &Texture,
        image: &Surface,
        layers: &[Layer<'_>],
    ) -> Result<()> {
        let Some(target) = self.target.as_ref() else {
            return Ok(());
        };
        let mut groups = Vec::with_capacity(layers.len());
        for layer in layers {
            let Some(clip) = layer_clip(layer.rect, image.width, image.height) else {
                continue;
            };
            let bytes: Vec<u8> = clip.iter().flat_map(|v| v.to_le_bytes()).collect();
            let rect = gpu.create_buffer_with("ui layer rect", BufferUsage::UNIFORM, &bytes);
            groups.push(gpu.create_bind_group_for(
                &self.layer_layout,
                &[
                    Resource::Texture(layer.texture),
                    Resource::Sampler(&self.sampler),
                    Resource::Buffer(&rect),
                ],
            )?);
        }
        let mut commands = gpu.begin_frame();
        // The layers into the texture under the image, then the image over it into the target
        // (`draw_order` puts the image last).
        {
            let mut pass = commands.render_pass(&PassDesc {
                color: &target.under,
                clear: [0.0, 0.0, 0.0, 1.0],
                depth: None,
                resolve: None,
            });
            for draw in draw_order(groups.len()) {
                let Draw::Layer(i) = draw else { continue };
                let Some(group) = groups.get(i) else { continue };
                pass.set_pipeline(&self.layer_pipeline);
                pass.set_bind_group(group);
                pass.draw(6, 0..1);
            }
        }
        {
            let mut pass = commands.render_pass(&PassDesc {
                color,
                clear: [0.0, 0.0, 0.0, 1.0],
                depth: None,
                resolve: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(&target.group);
            pass.draw(3, 0..1);
        }
        gpu.submit(commands);
        Ok(())
    }
}
