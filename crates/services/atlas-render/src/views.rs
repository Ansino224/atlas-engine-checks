//! View textures (SCP-6): what a camera that draws into a named texture is given
//! ([`ViewTexture`]), how large its texture is ([`ViewSize`]), where the picture is laid into a
//! target ([`ViewRect`]), and the pass that lays it.

use std::collections::BTreeMap;

use atlas_core::Result;
use atlas_rhi::{
    AddressMode, BindLayout, Binding, BlendMode, Buffer, BufferUsage, ColorAttachment, CullMode,
    FilterMode, Gpu, LoadOp, PipelineDesc, PrimitiveTopology, RenderPassDesc, RenderPipeline,
    Resource, Sampler, SamplerDesc, Texture, TextureFormat,
};

use crate::lit::GpuTexture;
use crate::pass_off::PassesOff;
use crate::plan::{FrameStats, PlanCache};
use crate::pool::TexturePool;
use crate::renderer::bytes;
use crate::{Camera, CameraStack, Slots};

/// The largest side of a view texture, in pixels.
pub const MAX_VIEW_SIDE: u32 = 4096; // fixed: 64 MiB of colour at most, the limit of a captured picture

/// How a view texture is sampled: smoothly, its edge kept outside it.
pub(crate) const VIEW_SAMPLER: SamplerDesc =
    SamplerDesc::new(FilterMode::Linear, AddressMode::Clamp); // fixed: a camera's picture does not tile

/// The size of a view texture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ViewSize {
    /// Width and height in pixels.
    Fixed(u32, u32),
    /// A fraction of each side of the target the frame is drawn into.
    Window(f64),
}

impl ViewSize {
    /// The pixels of the texture for a target of `window` pixels: at least 1 a side, and both
    /// sides shrunk together when one is over `limit`.
    #[must_use]
    pub fn resolve(self, window: (u32, u32), limit: u32) -> (u32, u32) {
        let (w, h) = match self {
            Self::Fixed(w, h) => (f64::from(w), f64::from(h)),
            Self::Window(part) => (f64::from(window.0) * part, f64::from(window.1) * part),
        };
        let limit = f64::from(limit.max(1));
        let shrink = (limit / w.max(h).max(1.0)).min(1.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "between 1 and the limit, a u32"
        )]
        let side = |s: f64| (s * shrink).round().clamp(1.0, limit) as u32;
        (side(w), side(h))
    }
}

/// A camera, or a stack of them, drawn into a texture before the frame that shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewTexture<'a> {
    /// Its name: the texture is kept from frame to frame under it.
    pub name: &'a str,
    /// The texture id whose place it takes, for the items that show it (`None`: no item does).
    pub texture: Option<usize>,
    /// The size of the texture.
    pub size: ViewSize,
    /// The camera.
    pub camera: Camera,
    /// The layers the camera draws, whether the sky is behind it, and the cameras drawn over it
    /// into the same texture.
    pub stack: CameraStack<'a>,
}

/// Where the picture of a view is laid into a target (an image element of an interface).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewRect {
    /// The name of the view.
    pub name: String,
    /// The rectangle the whole picture fills, in pixels of the target: x, y, width, height.
    pub rect: [i32; 4],
    /// Nothing outside this rectangle is drawn.
    pub clip: [i32; 4],
}

/// The part of a [`ViewRect`] that is inside its clip and the target: its place in pixels and
/// the part of the picture it shows (`u0 v0 u1 v1`). `None` when nothing shows.
fn visible(r: &ViewRect, target: (u32, u32)) -> Option<([u32; 4], [f32; 4])> {
    let window = [0, 0, i64::from(target.0), i64::from(target.1)];
    let edges = |q: [i32; 4]| {
        let q = q.map(i64::from);
        [q[0], q[1], q[0] + q[2], q[1] + q[3]]
    };
    let (rect, clip) = (edges(r.rect), edges(r.clip));
    let x0 = rect[0].max(clip[0]).max(window[0]);
    let y0 = rect[1].max(clip[1]).max(window[1]);
    let x1 = rect[2].min(clip[2]).min(window[2]);
    let y1 = rect[3].min(clip[3]).min(window[3]);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "places on a screen, far below 2^24"
    )]
    let part = |at: i64, from: i64, to: i64| ((at - from) as f64 / (to - from) as f64) as f32;
    let pixels = [x0, y0, x1 - x0, y1 - y0].map(|v| u32::try_from(v).unwrap_or(0));
    Some((
        pixels,
        [
            part(x0, rect[0], rect[2]),
            part(y0, rect[1], rect[3]),
            part(x1, rect[0], rect[2]),
            part(y1, rect[1], rect[3]),
        ],
    ))
}

pub(crate) const LAY_SHADER: &str = "
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var pick: sampler;
@group(0) @binding(2) var<uniform> part: vec4<f32>;
struct Out { @builtin(position) at: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> Out {
    var corners = array<vec2<f32>, 3>(vec2(0.0, 0.0), vec2(2.0, 0.0), vec2(0.0, 2.0));
    let k = corners[i];
    var o: Out;
    o.at = vec4<f32>(2.0 * k.x - 1.0, 1.0 - 2.0 * k.y, 0.0, 1.0);
    o.uv = mix(part.xy, part.zw, k);
    return o;
}
@fragment fn fs(o: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSampleLevel(picture, pick, o.uv, 0.0).rgb, 1.0);
}
"; // fixed: one triangle over the viewport, its corner part of the picture opaque

/// The pass that lays view textures into a target of one format.
pub(crate) struct LayDrawer {
    format: TextureFormat,
    layout: BindLayout,
    pipeline: RenderPipeline,
    sampler: Sampler,
    /// The part each rectangle of a frame shows, one block each.
    parts: Vec<Buffer>,
}

impl LayDrawer {
    fn new(gpu: &Gpu, format: TextureFormat) -> Result<Self> {
        let layout = gpu.create_bind_layout(
            "view texture",
            &[
                Binding::texture(0),
                Binding::sampler(1),
                Binding::uniform(2),
            ],
        )?;
        let shader = gpu.create_shader("view texture", LAY_SHADER)?;
        let pipeline = gpu.create_pipeline(&PipelineDesc {
            label: "view texture",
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
            blend: BlendMode::Opaque,
            samples: 1,
        })?;
        Ok(Self {
            format,
            layout,
            pipeline,
            sampler: gpu.create_sampler(&VIEW_SAMPLER),
            parts: Vec::new(),
        })
    }

    /// Lays each rectangle's picture (from `picture`, by name) into `target` in order, over what
    /// `load` leaves there; one without a picture or with nothing to show is left out.
    fn draw<'t>(
        &mut self,
        gpu: &Gpu,
        (target, load): (&Texture, LoadOp),
        rects: &[ViewRect],
        picture: &dyn Fn(&str) -> Option<&'t Texture>,
    ) -> Result<()> {
        let size = (target.width(), target.height());
        let mut laid = Vec::new();
        for r in rects {
            let (Some(texture), Some((place, part))) = (picture(&r.name), visible(r, size)) else {
                continue;
            };
            if self.parts.len() <= laid.len() {
                let empty = [0; 16]; // the four floats of `part`
                self.parts
                    .push(gpu.create_buffer_with("view part", BufferUsage::UNIFORM, &empty));
            }
            let Some(block) = self.parts.get(laid.len()) else {
                continue;
            };
            gpu.write_buffer(block, 0, &bytes(&part));
            let resources = [
                Resource::Texture(texture),
                Resource::Sampler(&self.sampler),
                Resource::Buffer(block),
            ];
            laid.push((place, gpu.create_bind_group_for(&self.layout, &resources)?));
        }
        if laid.is_empty() {
            return Ok(());
        }
        let mut frame = gpu.begin_frame();
        {
            let colors = [ColorAttachment {
                texture: target,
                load,
                resolve: None,
            }];
            let desc = RenderPassDesc {
                colors: &colors,
                depth: None,
            };
            let mut pass = frame.begin_pass(gpu, &desc)?;
            pass.set_pipeline(&self.pipeline);
            for ([x, y, w, h], group) in &laid {
                pass.set_viewport(*x, *y, *w, *h);
                pass.set_bind_group(group);
                pass.draw(3, 0..1);
            }
        }
        gpu.submit(frame);
        Ok(())
    }
}

/// A view texture that is alive, and what its frames keep.
pub(crate) struct LiveView {
    /// The picture; while an item's texture id has its place (`slot`), what was there before.
    pub(crate) own: GpuTexture,
    /// The texture id whose place it has.
    pub(crate) slot: Option<usize>,
    pub(crate) size: (u32, u32),
    /// Its own compiled graph and transients, so the main picture's are never planned or made
    /// again because of it.
    pub(crate) plan: PlanCache,
    pub(crate) pool: TexturePool,
}

/// The view textures of a renderer.
#[derive(Default)]
pub(crate) struct Views {
    pub(crate) live: BTreeMap<String, LiveView>,
    /// What the views of the frame drew.
    pub(crate) stats: FrameStats,
    /// The pass times of the views of the frame, when the timing is on.
    pub(crate) timings: Vec<(String, f64)>,
    /// The view being drawn and its texture id, which none of its items may show.
    pub(crate) drawing: Option<(String, usize)>,
    lay: Option<LayDrawer>,
    /// The device refused the pass that lays them: the interface shows none.
    refused: bool,
}

impl Views {
    /// Lays the views named by `rects` into `target`; `textures` are the renderer's, where a
    /// view with a texture id is.
    ///
    /// # Errors
    /// An error of the graphics layer.
    pub(crate) fn lay(
        &mut self,
        gpu: &Gpu,
        target: &Texture,
        rects: &[ViewRect],
        textures: &Slots<GpuTexture>,
        off: &mut PassesOff,
    ) -> Result<()> {
        if rects.is_empty() || self.live.is_empty() || self.refused {
            return Ok(());
        }
        let format = target.format();
        let mut drawer = if let Some(kept) = self.lay.take().filter(|d| d.format == format) {
            kept
        } else {
            let made = LayDrawer::new(gpu, format);
            let Some(drawer) = off.optional("the view textures of the interface", made)? else {
                self.refused = true;
                return Ok(());
            };
            drawer
        };
        let live = &self.live;
        let done = drawer.draw(gpu, (target, LoadOp::Load), rects, &|name| {
            let view = live.get(name)?;
            let at = view.slot.map_or(Some(&view.own), |slot| textures.get(slot));
            at.map(|t| &t.texture)
        });
        self.lay = Some(drawer);
        done
    }

    /// Clears `target` to black and lays `picture` at its own size with its corner at `at`.
    ///
    /// # Errors
    /// An error of the graphics layer.
    pub(crate) fn lay_in_black(
        &mut self,
        gpu: &Gpu,
        target: &Texture,
        picture: &Texture,
        at: (u32, u32),
    ) -> Result<()> {
        let format = target.format();
        let mut drawer = match self.lay.take().filter(|d| d.format == format) {
            Some(drawer) => drawer,
            None => LayDrawer::new(gpu, format)?,
        };
        let rect = [at.0, at.1, picture.width(), picture.height()]
            .map(|v| i32::try_from(v).unwrap_or(i32::MAX));
        let whole = ViewRect {
            name: String::new(),
            rect,
            clip: rect,
        };
        let black = LoadOp::Clear([0.0, 0.0, 0.0, 1.0]);
        let done = drawer.draw(gpu, (target, black), &[whole], &|_| Some(picture));
        self.lay = Some(drawer);
        done
    }
}
