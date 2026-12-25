//! The parts of a frame that do not need a graphics device: what a draw list must satisfy, what
//! a texture upload must satisfy, and the graph of passes. The GPU renderer and the null renderer
//! both use them, so they cannot disagree about what is valid or what a frame consists of.

use atlas_core::{err, Result};
use atlas_rhi::{DepthMode, Gpu, PipelineDesc, PipelineState, RenderPipeline, TextureFormat};

use crate::aa::{ResolvedAa, SCENE_FORMAT};
use crate::errors::{INVALID_TEXTURE, UNKNOWN_MATERIAL, UNKNOWN_MESH, UNKNOWN_TEXTURE};
use crate::graph::{
    Capabilities, Compiled, DeviceCaps, FrameGraph, PassBuilder, PassId, ResourceId, Size, TexDesc,
    Tier,
};
use crate::instances::Run;
use crate::outline::MASK_FORMAT;
use crate::post::Stage;
use crate::{DrawItem, Slots};

/// The depth buffer format of every frame: float depth, reversed (LG-0).
pub(crate) const DEPTH_FORMAT: TextureFormat = TextureFormat::Depth32Float;

/// The depth every frame is cleared to: the far end (infinity) under reverse-Z.
pub(crate) const DEPTH_CLEAR: f32 = 0.0; // fixed: reverse-Z, ADR 0038 D3

/// A pipeline of the renderer: every depth test of a frame is reversed (`GreaterEqual`), so one
/// compare function and one clear value hold everywhere (shadows-and-global-lighting section 5).
pub(crate) fn reversed(
    gpu: &Gpu,
    desc: &PipelineDesc<'_>,
    depth: DepthMode,
) -> Result<RenderPipeline> {
    reversed_with(gpu, desc, depth, &[])
}

/// [`reversed`] with these constants of the shader.
pub(crate) fn reversed_with(
    gpu: &Gpu,
    desc: &PipelineDesc<'_>,
    depth: DepthMode,
    constants: &[(&str, f64)],
) -> Result<RenderPipeline> {
    let state = PipelineState {
        depth: depth.reversed(),
        targets: None,
    };
    gpu.create_pipeline_with_constants(desc, &state, constants)
}

/// What one frame drew: the same numbers on every backend for the same input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// Instanced draw calls: one per mesh, texture and material that appears in the draw list
    /// (and one per blended item).
    pub draw_calls: usize,
    /// Mesh instances drawn.
    pub instances: usize,
    /// Vertices of the debug lines drawn (two per line).
    pub line_vertices: u32,
    /// Triangles of the meshes drawn: the index count over three of each drawn run, times its
    /// instances (the debug lines, the grid and the overlays are not counted).
    pub triangles: u64,
}

impl FrameStats {
    /// What the camera draws of `runs` (shadow-only runs are not counted), in one pass over the
    /// runs: `indices` gives the index count of a mesh.
    pub(crate) fn of_runs(
        runs: &[Run],
        line_vertices: u32,
        indices: impl Fn(usize) -> u32,
    ) -> Self {
        let mut stats = Self {
            line_vertices,
            ..Self::default()
        };
        for run in runs.iter().filter(|run| !run.shadow_only) {
            stats.draw_calls += 1;
            stats.instances += run.count as usize;
            stats.triangles += u64::from(indices(run.mesh) / 3) * u64::from(run.count);
        }
        stats
    }

    /// Counts what `other` drew too.
    pub(crate) fn add(&mut self, other: Self) {
        self.draw_calls += other.draw_calls;
        self.instances += other.instances;
        self.line_vertices += other.line_vertices;
        self.triangles += other.triangles;
    }
}

/// Checks that every item names a mesh, a texture and a material that exist.
///
/// # Errors
/// `ATL-RENDER-0003` for an unknown mesh, `ATL-RENDER-0011` for an unknown texture,
/// `ATL-RENDER-0015` for an unknown material.
pub(crate) fn check_items(
    items: &[DrawItem],
    meshes: &Slots<impl Sized>,
    textures: &Slots<impl Sized>,
    materials: &Slots<impl Sized>,
) -> Result<()> {
    for item in items {
        if !meshes.contains(item.mesh) {
            return Err(err!(UNKNOWN_MESH, mesh = item.mesh, count = meshes.len()));
        }
        if let Some(texture) = item.texture.filter(|&t| !textures.contains(t)) {
            let count = textures.len();
            return Err(err!(UNKNOWN_TEXTURE, texture = texture, count = count));
        }
        if let Some(material) = item.material.filter(|&m| !materials.contains(m)) {
            return Err(err!(
                UNKNOWN_MATERIAL,
                material = material,
                count = materials.len()
            ));
        }
    }
    Ok(())
}

/// Checks the size and data length of an RGBA8 texture.
///
/// # Errors
/// `ATL-RENDER-0012` for a size of zero or data of the wrong length.
pub(crate) fn check_texture(width: u32, height: u32, data_len: usize) -> Result<()> {
    let invalid = |reason: String| err!(INVALID_TEXTURE, reason = reason);
    if width == 0 || height == 0 {
        return Err(invalid(format!("a size of {width}x{height} pixels")));
    }
    let expected = u64::from(width) * u64::from(height) * 4;
    if data_len as u64 != expected {
        return Err(invalid(format!(
            "{data_len} bytes for {width}x{height} pixels (expected {expected})"
        )));
    }
    Ok(())
}

/// The texture each full-screen pass of the post chain reads, by pass name.
type Sources = Vec<(&'static str, ResourceId)>;

/// The compiled graph of one frame and the resources it names.
pub(crate) struct FramePlan {
    pub(crate) compiled: Compiled,
    pub(crate) out: ResourceId,
    /// Every transient texture with its description, for the pool.
    pub(crate) transients: Vec<(ResourceId, TexDesc)>,
    /// The texture each full-screen pass of the post chain reads, by pass name.
    pub(crate) sources: Sources,
    /// The mask of the outline pass (cleared to nothing, not to the frame's colour).
    pub(crate) mask: Option<ResourceId>,
    /// The sun's shadow atlas the `shadow` pass draws, imported (the renderer owns it).
    pub(crate) shadow: Option<ResourceId>,
    /// The depth the `depth-prepass` pass draws for the contact shadows and the ambient
    /// occlusion, imported (the renderer owns it).
    pub(crate) prepass: Option<ResourceId>,
    /// The texture the `ambient-occlusion` pass draws, imported (the renderer owns it).
    pub(crate) occlusion: Option<ResourceId>,
    /// The pass of each camera of the stack, in draw order.
    pub(crate) stack: Vec<PassId>,
}

/// Which passes a frame has after the scene.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one independent yes or no per optional pass of the frame"
)]
pub(crate) struct Layers {
    /// The ground grid, blended over the scene and tested against its depth.
    pub(crate) grid: bool,
    /// The blended meshes, farthest first, tested against the depth and not writing it.
    pub(crate) transparent: bool,
    /// The debug lines.
    pub(crate) lines: bool,
    /// The overlay triangles: a faint pass without depth test, then a tested one.
    pub(crate) overlay: bool,
    /// The outlines: a mask of the outlined meshes, then the pass around it (before the
    /// overlay, so a gizmo stays on top).
    pub(crate) outline: bool,
    /// The sun's shadow: a depth-only pass into the atlas of this side, before every pass that
    /// draws lit meshes.
    pub(crate) shadow: Option<u32>,
    /// The contact shadows and the ambient occlusion: a depth-only prepass of the opaque scene
    /// at this size (width, height), before every pass that draws lit meshes.
    pub(crate) prepass: Option<(u32, u32)>,
    /// The ambient occlusion: a full-screen pass over the prepass, which the frame then has.
    pub(crate) occlusion: bool,
    /// The cameras of the stack, and how many of them come first and share the main depth.
    pub(crate) stack: (usize, usize),
}

/// The post chain of a frame (see [`ResolvedAa::post_chain`]): off, or on with the passes it
/// runs after the tone map.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one independent yes or no per optional pass of the chain"
)]
pub(crate) struct PostKey {
    /// The scene is drawn in linear light and tone-mapped in its own pass.
    pub(crate) on: bool,
    /// The FXAA pass runs.
    pub(crate) fxaa: bool,
    /// The sharpener runs.
    pub(crate) sharpen: bool,
    /// The render size is below the display size.
    pub(crate) scaled: bool,
}

impl PostKey {
    /// The chain `aa` asks for.
    pub(crate) fn of(aa: &ResolvedAa) -> Self {
        Self {
            on: aa.post_chain(),
            fxaa: aa.fxaa,
            sharpen: aa.sharpen > 0.0,
            scaled: aa.scale < 1.0,
        }
    }
}

/// A transient texture of the frame, kept in `list` for the pool.
fn transient(
    graph: &mut FrameGraph,
    list: &mut Vec<(ResourceId, TexDesc)>,
    name: &str,
    desc: TexDesc,
) -> ResourceId {
    let id = graph.transient(name, desc);
    list.push((id, desc));
    id
}

/// Declares the frame as a graph of passes and compiles it. Without the post chain: the scene,
/// then the grid, the blended meshes, the lines and the overlay over it when there are any, into
/// the same attachments (the frame of before anti-aliasing, bit for bit). With it: see
/// [`plan_post`].
pub(crate) fn plan_frame(
    target_format: TextureFormat,
    samples: u32,
    layers: Layers,
    post: PostKey,
) -> Result<FramePlan> {
    let mut graph = FrameGraph::new();
    let out = graph.import("target", TexDesc::new(target_format, Size::Target, 1));
    let mut transients = Vec::new();
    let mut sources = Vec::new();
    let stack;
    // The sun's shadow atlas comes first: the lit passes sample it.
    let shadow = layers.shadow.map(|side| {
        graph.import(
            "shadow-atlas",
            TexDesc::new(DEPTH_FORMAT, Size::Fixed(side.max(1), side.max(1)), 1),
        )
    });
    if let Some(atlas) = shadow {
        graph.pass("shadow").depth(atlas).add()?;
    }
    // The depth prepass of the opaque scene, single-sample at the scene's size.
    let prepass_size = layers.prepass.map(|(w, h)| Size::Fixed(w.max(1), h.max(1)));
    let prepass =
        prepass_size.map(|size| graph.import("contact-depth", TexDesc::new(DEPTH_FORMAT, size, 1)));
    if let Some(depth) = prepass {
        graph.pass("depth-prepass").depth(depth).add()?;
    }
    let occlusion = prepass_size.filter(|_| layers.occlusion).map(|size| {
        graph.import(
            "ambient-occlusion",
            TexDesc::new(crate::ao::FORMAT, size, 1),
        )
    });
    if let (Some(depth), Some(term)) = (prepass, occlusion) {
        let pass = graph.pass("ambient-occlusion").sample(depth);
        pass.color(term).add()?;
    }
    let reads = [shadow, prepass, occlusion];
    // The mask is drawn first, at the size of the attachments the outline pass draws into.
    let size = if post.on { Size::Scaled } else { Size::Target };
    let mask = layers.outline.then(|| {
        transient(
            &mut graph,
            &mut transients,
            "outline-mask",
            TexDesc::new(MASK_FORMAT, size, 1),
        )
    });
    if let Some(mask) = mask {
        graph.pass("outline-mask").color(mask).add()?;
    }
    if post.on {
        (sources, stack) = plan_post(
            &mut graph,
            (out, target_format),
            (samples, layers, post, (mask, reads)),
            &mut transients,
        )?;
    } else {
        let depth = transient(
            &mut graph,
            &mut transients,
            "depth",
            TexDesc::new(DEPTH_FORMAT, Size::Target, samples),
        );
        let colour = if samples > 1 {
            transient(
                &mut graph,
                &mut transients,
                "msaa",
                TexDesc::new(target_format, Size::Target, samples),
            )
        } else {
            out
        };
        let resolve = (samples > 1).then_some(out);
        attach_to(lit(graph.pass("scene"), reads), colour, depth, resolve).add()?;
        let into = (colour, depth, resolve);
        let scene = [(layers.grid, "grid"), (layers.transparent, "transparent")];
        add_named(&mut graph, &scene, into, reads)?;
        let own = TexDesc::new(DEPTH_FORMAT, Size::Target, samples);
        stack = add_cameras(&mut graph, &mut transients, layers.stack, into, own)?;
        add_layers(
            &mut graph,
            &[(layers.lines, "debug-lines")],
            into,
            (layers, mask, reads),
        )?;
    }
    graph.mark_output(out);
    let compiled = graph.compile(DeviceCaps::new(Capabilities::ALL, Tier::T4))?;
    Ok(FramePlan {
        compiled,
        out,
        transients,
        sources,
        mask,
        shadow,
        prepass,
        occlusion,
        stack,
    })
}

/// `pass`, sampling the sun's shadow atlas, the depth prepass and the ambient occlusion when the
/// frame has them (a pass that draws lit meshes).
fn lit(pass: PassBuilder<'_>, reads: Reads) -> PassBuilder<'_> {
    reads.into_iter().flatten().fold(pass, PassBuilder::sample)
}

/// What a pass that draws lit meshes samples when the frame has it: the sun's shadow atlas,
/// the depth prepass and the ambient occlusion.
type Reads = [Option<ResourceId>; 3];

/// One pass per camera of the stack over the scene, into the same colour. The first
/// `sharing` cameras test against the main depth; the others use one of their own (`own`), so
/// the lines and overlays after them still meet the depth of the world.
fn add_cameras(
    graph: &mut FrameGraph,
    list: &mut Vec<(ResourceId, TexDesc)>,
    (cameras, sharing): (usize, usize),
    (colour, depth, resolve): (ResourceId, ResourceId, Option<ResourceId>),
    own: TexDesc,
) -> Result<Vec<PassId>> {
    let layer_depth = (cameras > sharing).then(|| transient(graph, list, "layer-depth", own));
    (0..cameras)
        .map(|n| {
            let depth = layer_depth.filter(|_| n >= sharing).unwrap_or(depth);
            let pass = graph.pass(&format!("camera-{}", n + 1));
            attach_to(pass, colour, depth, resolve).add()
        })
        .collect()
}

/// The passes of `named` that are wanted, into the same attachments (the blended meshes sample
/// the shadow atlas).
fn add_named(
    graph: &mut FrameGraph,
    named: &[(bool, &str)],
    (colour, depth, resolve): (ResourceId, ResourceId, Option<ResourceId>),
    reads: Reads,
) -> Result<()> {
    for (_, name) in named.iter().filter(|(wanted, _)| *wanted) {
        let pass = graph.pass(name);
        let pass = if *name == "transparent" {
            lit(pass, reads)
        } else {
            pass
        };
        attach_to(pass, colour, depth, resolve).add()?;
    }
    Ok(())
}

/// The passes over the scene into the same attachments: `named` ([`add_named`]), then the
/// outline reading `mask`, then the overlay.
fn add_layers(
    graph: &mut FrameGraph,
    named: &[(bool, &str)],
    (colour, depth, resolve): (ResourceId, ResourceId, Option<ResourceId>),
    (layers, mask, reads): (Layers, Option<ResourceId>, Reads),
) -> Result<()> {
    add_named(graph, named, (colour, depth, resolve), reads)?;
    if let Some(mask) = mask {
        attach_to(graph.pass("outline").sample(mask), colour, depth, resolve).add()?;
    }
    if layers.overlay {
        for name in ["overlay-hidden", "overlay"] {
            attach_to(graph.pass(name), colour, depth, resolve).add()?;
        }
    }
    Ok(())
}

/// The frame with the post chain: the scene and the blended meshes in linear light into a float
/// target at the render size (multisampled and resolved when `samples` is above 1); `tonemap`
/// reads the resolved scene into the output format beside the scene's depth, and the grid, the
/// lines and the overlay are drawn over it there (so they are neither graded nor filtered
/// twice); then FXAA and the sharpener, or a bilinear scale alone, bring it to the output. A
/// frame with nothing after the tone map at full size tone-maps straight into the output.
/// The cameras of the stack draw into the linear scene, after the blended meshes. Returns the
/// texture each full-screen pass reads, and the passes of the cameras.
fn plan_post(
    graph: &mut FrameGraph,
    (out, target_format): (ResourceId, TextureFormat),
    (samples, layers, post, (mask, reads)): (u32, Layers, PostKey, (Option<ResourceId>, Reads)),
    list: &mut Vec<(ResourceId, TexDesc)>,
) -> Result<(Sources, Vec<PassId>)> {
    let scaled = |format: TextureFormat, n: u32| TexDesc::new(format, Size::Scaled, n);
    let depth = transient(graph, list, "depth", scaled(DEPTH_FORMAT, samples));
    let hdr = transient(graph, list, "scene-hdr", scaled(SCENE_FORMAT, 1));
    let multisampled = samples > 1;
    let scene = if multisampled {
        transient(graph, list, "scene-msaa", scaled(SCENE_FORMAT, samples))
    } else {
        hdr
    };
    let follows = post.fxaa || post.sharpen || post.scaled;
    let ldr = if follows {
        transient(graph, list, "ldr", scaled(target_format, 1))
    } else {
        out
    };
    let ldr_colour = if multisampled {
        transient(graph, list, "ldr-msaa", scaled(target_format, samples))
    } else {
        ldr
    };
    let (scene_resolve, ldr_resolve) = if multisampled {
        (Some(hdr), Some(ldr))
    } else {
        (None, None)
    };
    attach_to(lit(graph.pass("scene"), reads), scene, depth, scene_resolve).add()?;
    if layers.transparent {
        attach_to(
            lit(graph.pass("transparent"), reads),
            scene,
            depth,
            scene_resolve,
        )
        .add()?;
    }
    let stack = add_cameras(
        graph,
        list,
        layers.stack,
        (scene, depth, scene_resolve),
        scaled(DEPTH_FORMAT, samples),
    )?;
    let tonemap = Stage::Tonemap.pass_name();
    attach_to(
        graph.pass(tonemap).sample(hdr),
        ldr_colour,
        depth,
        ldr_resolve,
    )
    .add()?;
    let named = [(layers.grid, "grid"), (layers.lines, "debug-lines")];
    add_layers(
        graph,
        &named,
        (ldr_colour, depth, ldr_resolve),
        (layers, mask, reads),
    )?;
    let mut stages: Vec<Stage> = [(post.fxaa, Stage::Fxaa), (post.sharpen, Stage::Sharpen)]
        .into_iter()
        .filter_map(|(on, stage)| on.then_some(stage))
        .collect();
    if stages.is_empty() && post.scaled {
        stages.push(Stage::Scale);
    }
    let mut sources = vec![(tonemap, hdr)];
    let mut source = ldr;
    for (i, stage) in stages.iter().enumerate() {
        let into = if i + 1 == stages.len() {
            out
        } else {
            transient(graph, list, "aa", scaled(target_format, 1))
        };
        graph
            .pass(stage.pass_name())
            .sample(source)
            .color(into)
            .add()?;
        sources.push((stage.pass_name(), source));
        source = into;
    }
    Ok((sources, stack))
}

/// The compiled frame plan of the last frame, kept until the target format, the samples or the
/// layers change (audit 2026-11-28, O12): a frame like the last one plans, compiles and
/// serialises nothing.
#[derive(Default)]
pub(crate) struct PlanCache {
    key: Option<(TextureFormat, u32, Layers, PostKey)>,
    plan: Option<FramePlan>,
    json: String,
    #[cfg(test)]
    builds: usize,
}

impl PlanCache {
    /// Makes the plan of a frame into `format` with `samples`, `layers` and `post` the current
    /// one, planning it only when one of them changed since the last frame.
    ///
    /// # Errors
    /// The errors of [`plan_frame`]; the last plan is kept then.
    pub(crate) fn prepare(
        &mut self,
        format: TextureFormat,
        samples: u32,
        layers: Layers,
        post: PostKey,
    ) -> Result<()> {
        let key = (format, samples, layers, post);
        if self.key != Some(key) || self.plan.is_none() {
            let plan = plan_frame(format, samples, layers, post)?;
            self.json = plan.compiled.to_json();
            self.plan = Some(plan);
            self.key = Some(key);
            #[cfg(test)]
            {
                self.builds += 1;
            }
        }
        Ok(())
    }

    /// The current plan.
    ///
    /// # Errors
    /// An internal error before the first [`PlanCache::prepare`] that succeeded.
    pub(crate) fn current(&self) -> Result<&FramePlan> {
        self.plan
            .as_ref()
            .ok_or_else(|| atlas_core::AtlasError::Internal("the frame plan was not made".into()))
    }

    /// The compiled graph of the current plan as JSON; empty before the first frame.
    pub(crate) fn json(&self) -> &str {
        &self.json
    }

    /// How many plans were made in all.
    #[cfg(test)]
    pub(crate) fn builds(&self) -> usize {
        self.builds
    }
}

/// The attachments every pass of the frame draws into.
fn attach_to(
    pass: PassBuilder<'_>,
    colour: ResourceId,
    depth: ResourceId,
    resolve: Option<ResourceId>,
) -> PassBuilder<'_> {
    let pass = pass.color(colour).depth(depth);
    match resolve {
        Some(target) => pass.resolve(target),
        None => pass,
    }
}
