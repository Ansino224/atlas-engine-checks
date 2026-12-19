//! Sample programs, group shader: the domains SHADER (the composer, the offline validation
//! and the reflection checks of `atlas-shader`) and MATERIAL (the material documents). The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_assets::{material_of, material_type_of};
use atlas_shader::{
    reflect, validate_wgsl, Binding, Library, MaterialType, Options, ParamKind, ParamLayout, PassContract,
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

/// The error of a material of the engine's own type with the parameters `params`.
fn standard_material(params: &str) -> AtlasError {
    let text =
        format!("//! atlas material 1\n{{ type: \"standard\", params: {{ {params} }} }}\n");
    material_of("materials/gold.material.atl", &text)
        .and_then(|material| material.resolve(&MaterialType::standard()))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn material_0001() -> AtlasError {
    standard_material("p_shine: 0.9")
}

pub(super) fn material_0002() -> AtlasError {
    let text = "//! atlas material_type 1\n{ template: \"shaders/rock.wgsl\" }\n";
    material_type_of("materials/rock.material-type.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn material_0003() -> AtlasError {
    standard_material("p_roughness: 1.5")
}
