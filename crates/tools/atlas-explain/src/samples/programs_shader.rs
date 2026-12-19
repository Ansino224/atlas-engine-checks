//! Sample programs, group shader: domain SHADER (the composer, the offline validation
//! and the reflection checks of `atlas-shader`). The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_shader::{
    reflect, validate_wgsl, Binding, Library, Options, ParamKind, ParamLayout, PassContract,
    Reflection, Stage,
};

pub(super) fn shader_0001() -> AtlasError {
    let mut library = Library::new();
    library.add("my::lit", "lit.wgsl", "import my::common;\n");
    library
        .compose("my::lit", &Options::new())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn shader_0002() -> AtlasError {
    let text = "@fragment\nfn fs() -> @location(0) vec4<f32> {\n    return tint();\n}\n";
    validate_wgsl("lit.wgsl", text)
        .err()
        .unwrap_or_else(unexpected)
}

/// The reflection of one shader file.
fn reflected(text: &str) -> Result<Reflection> {
    let mut library = Library::new();
    library.add("my::lit", "lit.wgsl", text);
    reflect(&library.compose("my::lit", &Options::new())?)
}

pub(super) fn shader_0003() -> AtlasError {
    let text = "@group(1) @binding(0) var picture: texture_2d<f32>;\n@fragment\nfn fs() -> @location(0) vec4<f32> {\n    return textureLoad(picture, vec2<i32>(0), 0);\n}\n";
    let contract = PassContract {
        name: "shadow".into(),
        entry_points: vec![(Stage::Fragment, "fs".into())],
        bindings: Vec::new(),
    };
    reflected(text)
        .and_then(|shader| shader.check_contract(&contract))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn shader_0004() -> AtlasError {
    let text = "struct Params {\n    tint: vec3<f32>,\n    pad: f32,\n    wetness: f32,\n}\n@group(1) @binding(0) var<uniform> params: Params;\n";
    let layout = ParamLayout::new(&[
        ("tint".into(), ParamKind::Vec3),
        ("wetness".into(), ParamKind::F32),
    ]);
    reflected(text)
        .and_then(|shader| layout.check(&shader, Binding::new(1, 0)))
        .err()
        .unwrap_or_else(unexpected)
}
