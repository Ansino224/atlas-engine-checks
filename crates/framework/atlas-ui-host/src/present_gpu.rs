//! Shows a software surface in a window through `atlas-rhi`: one texture of the surface size, the
//! damaged part uploaded, one full-screen draw per presented frame. The texture always holds the
//! whole image, so every swapchain image that is drawn is complete. Layers (a 3D view rendered
//! into its own texture) are drawn first, into their rectangles, and the image is blended over
//! them in the same pass ([`crate::present::draw_order`]): where the image is transparent the
//! layer shows, and whatever the image paints (a menu over the view) stays on top.

use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_rhi::{
    AddressMode, BindGroup, BindLayout, Binding, BlendMode, BufferUsage, CullMode, FilterMode, Gpu,
    PassDesc, PipelineDesc, PrimitiveTopology, RenderPipeline, Resource, Sampler, SamplerDesc,
    Stages, Surface as WindowSurface, Texture, TextureFormat, TextureUsage,
};
use atlas_ui::layout::PhysRect;
use atlas_ui::paint::Surface;

use crate::present::{draw_order, drawable, layer_clip, plan_upload, Draw, Upload};

const SHADER: &str = "
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var pick: sampler;
struct Out { @builtin(position) at: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> Out {
    var p = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    var o: Out;
    o.at = vec4<f32>(p[i], 0.0, 1.0);
    o.uv = vec2<f32>((p[i].x + 1.0) * 0.5, (1.0 - p[i].y) * 0.5);
    return o;
}
@fragment fn fs(o: Out) -> @location(0) vec4<f32> {
    return textureSample(image, pick, o.uv);
}
"; // fixed: the full-screen draw of the presenter, blended by the image's alpha

const LAYER_SHADER: &str = "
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
    texture: Texture,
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
        let layout = gpu.create_bind_layout(
            "ui image",
            &[
                Binding::texture(0).seen_by(Stages::FRAGMENT),
                Binding::sampler(1).seen_by(Stages::FRAGMENT),
            ],
        )?;
        let shader = gpu.create_shader("ui present", SHADER)?;
        let format = window.format();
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
            // The image is opaque but for a hole of alpha 0 (bytes 0) over a layer: either way
            // `alpha` blending gives exactly the image or exactly the layer.
            blend: BlendMode::Alpha,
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

    /// The texture holds sRGB values of the software painter: an sRGB window encodes what the
    /// texture decodes, so the bytes round-trip unchanged.
    fn texture_format(&self) -> TextureFormat {
        if self.format.is_srgb() {
            TextureFormat::Rgba8UnormSrgb
        } else {
            TextureFormat::Rgba8Unorm
        }
    }

    fn make_target(&self, gpu: &Gpu, width: u32, height: u32) -> Result<Target> {
        let texture = gpu.create_texture(
            "ui image",
            width,
            height,
            self.texture_format(),
            TextureUsage::SAMPLED,
        )?;
        let group = gpu.create_bind_group_for(
            &self.layout,
            &[
                Resource::Texture(&texture),
                Resource::Sampler(&self.sampler),
            ],
        )?;
        Ok(Target { texture, group })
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
            return Ok(stats);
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
        if plan == Upload::Nothing && !redraw {
            return Ok(stats);
        }
        let started = Instant::now();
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
        let Some(frame) = window.acquire(gpu)? else {
            stats.retry = true;
            return Ok(stats);
        };
        let mut commands = gpu.begin_frame();
        {
            let mut pass = commands.render_pass(&PassDesc {
                color: frame.texture(),
                clear: [0.0, 0.0, 0.0, 1.0],
                depth: None,
                resolve: None,
            });
            for draw in draw_order(groups.len()) {
                match draw {
                    Draw::Layer(i) => {
                        let Some(group) = groups.get(i) else { continue };
                        pass.set_pipeline(&self.layer_pipeline);
                        pass.set_bind_group(group);
                        pass.draw(6, 0..1);
                    }
                    Draw::Image => {
                        pass.set_pipeline(&self.pipeline);
                        pass.set_bind_group(&target.group);
                        pass.draw(3, 0..1);
                    }
                }
            }
        }
        gpu.submit(commands);
        gpu.present(frame);
        stats.presented = true;
        stats.present = started.elapsed();
        Ok(stats)
    }
}
