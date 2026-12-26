//! The engine's shader modules and the programs composed from them (`atlas-shader`).
//!
//! The lit common module (`shader.wgsl`, `atlas::lit_common`) is also the plain lit program; the
//! casters, post, sky and occlusion programs start with `import atlas::lit_common;` instead of being appended
//! to it by hand. The lit template of the material types (`atlas::pbr`) calls a function it does
//! not have, the type's `surface`, so it is composed by [`crate::Surface`] only. Every program here is validated offline by `every_engine_shader_validates_without_a_gpu`.

use std::borrow::Cow;

use atlas_core::Result;
use atlas_rhi::Gpu;
use atlas_shader::{Library, Options};

/// One engine module: its import name, the file it lives in, its text.
type Module = (&'static str, &'static str, &'static str);

/// Every engine module, in no particular order (the composer orders them by import).
const MODULES: [Module; 13] = [
    (
        "atlas::lit_common",
        "atlas-render/src/shader.wgsl",
        include_str!("shader.wgsl"),
    ),
    (
        "atlas::pbr",
        "atlas-render/src/pbr.wgsl",
        include_str!("pbr.wgsl"),
    ),
    (
        "atlas::surface",
        "atlas-render/src/surface.wgsl",
        include_str!("surface.wgsl"),
    ),
    (
        "atlas::standard",
        "atlas-render/src/standard.wgsl",
        include_str!("standard.wgsl"),
    ),
    (
        "atlas::casters",
        "atlas-render/src/casters.wgsl",
        include_str!("casters.wgsl"),
    ),
    (
        "atlas::post",
        "atlas-render/src/post.wgsl",
        include_str!("post.wgsl"),
    ),
    (
        "atlas::sky",
        "atlas-render/src/sky.wgsl",
        include_str!("sky.wgsl"),
    ),
    (
        "atlas::occlusion",
        "atlas-render/src/ao.wgsl",
        include_str!("ao.wgsl"),
    ),
    (
        "atlas::grid",
        "atlas-render/src/grid.wgsl",
        include_str!("grid.wgsl"),
    ),
    (
        "atlas::debug",
        "atlas-render/src/debug.wgsl",
        include_str!("debug.wgsl"),
    ),
    (
        "atlas::outline",
        "atlas-render/src/outline.wgsl",
        include_str!("outline.wgsl"),
    ),
    (
        "atlas::skin",
        "atlas-render/src/skin.wgsl",
        include_str!("skin.wgsl"),
    ),
    (
        "atlas::view_lay",
        "atlas-render/src/views.rs",
        crate::views::LAY_SHADER,
    ),
];

/// What reads the offsets of the blocks in `shader.wgsl`, and what stands there on a device whose
/// vertex stage reads no storage buffer: no instance of a block is drawn on one.
const BLOCK_OFFSETS: [(&str, &str); 2] = [
    (
        "@group(0) @binding(31) var<storage, read> block_offsets: array<vec4<f32>>;",
        "",
    ),
    ("block_offsets[u32(block)].xyz", "vec3<f32>(0.0)"),
]; // fixed: the text of `placed`

/// The lit shader `source` as the device of `gpu` takes it.
pub(crate) fn for_device<'s>(gpu: &Gpu, source: &'s str) -> Cow<'s, str> {
    if gpu.capabilities().features.vertex_storage {
        return Cow::Borrowed(source);
    }
    let mut text = source.to_owned();
    for (reads, instead) in BLOCK_OFFSETS {
        text = text.replace(reads, instead);
    }
    Cow::Owned(text)
}

/// Whether the lit shader `source` adds the offset of an instance's block.
pub(crate) fn draws_blocks(source: &str) -> bool {
    BLOCK_OFFSETS
        .iter()
        .all(|(reads, _)| source.contains(reads))
}

/// Every engine shader module: its import name, its file and its text. The check of the engine's
/// shaders reads this table, so a module added to it is checked.
#[must_use]
pub fn shader_modules() -> &'static [(&'static str, &'static str, &'static str)] {
    &MODULES
}

/// Whether the engine module `name` is a part of a material type: it is whole only in the
/// shader of one, as [`crate::Surface::standard`] composes it.
#[must_use]
pub fn is_material_part(name: &str) -> bool {
    matches!(name, "atlas::pbr" | "atlas::standard")
}

/// A shader program the renderer builds pipelines from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Program {
    /// The passes that only write depth: the sun's shadow and the contact prepass.
    Casters,
    /// The post chain.
    Post,
    /// The gradient sky.
    Sky,
    /// The ambient occlusion over the depth prepass.
    Occlusion,
}

impl Program {
    /// The root module of the program.
    pub(crate) const fn module(self) -> &'static str {
        match self {
            Self::Casters => "atlas::casters",
            Self::Post => "atlas::post",
            Self::Sky => "atlas::sky",
            Self::Occlusion => "atlas::occlusion",
        }
    }
}

/// The library of every engine module.
pub(crate) fn library() -> Library {
    let mut library = Library::new();
    for (name, file, text) in shader_modules() {
        library.add(name, file, text);
    }
    library
}

/// The composed WGSL of `program`.
///
/// # Errors
/// `ATL-SHADER-0001` if the engine's modules do not compose (a test keeps them composing).
pub(crate) fn source(program: Program) -> Result<String> {
    Ok(library()
        .compose(program.module(), &Options::new())?
        .text()
        .to_owned())
}
