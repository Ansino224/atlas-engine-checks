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

use std::collections::BTreeSet;

use atlas_assets::{material_of, material_type_of};
use atlas_shader::{
    reflect, validate_wgsl, Binding, Budget, Features, Library, MaterialType, Options, ParamKind,
    ParamLayout, PassContract, Reflection, Stage, VariantList, VARIANTS_FILE,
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

/// A type whose surface has moss or not; `more` are the other keys of the option.
fn mossy(more: &str) -> Result<MaterialType> {
    let text = format!("//! atlas material_type 1\n{{ template: \"project::rock\", options: [ {{ id: \"o_moss\", name: \"moss\", kind: \"bool\", {more} }} ] }}\n");
    material_type_of("materials/rock.material-type.atl", &text)
}

/// The error of planning two variants of six pipelines each inside `pipelines`.
fn over_budget(more: &str, pipelines: u32) -> AtlasError {
    let budget = Budget {
        pipelines,
        ..Budget::default()
    };
    mossy(more)
        .and_then(|ty| ty.plan_variants(&BTreeSet::from([0, 1]), 6, budget))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn shader_0005() -> AtlasError {
    over_budget("rank: 1", 5)
}

pub(super) fn shader_0006() -> AtlasError {
    over_budget("pinned: true", 6)
}

pub(super) fn shader_0007() -> AtlasError {
    // What `Renderer::take_warnings` holds after a driver refused a pipeline, which no program
    // can make a driver do.
    let reason = atlas_core::err!(
        atlas_rhi::errors::PIPELINE_FAILED,
        label = "atlas-render pbr",
        reason = "the driver ran out of memory"
    );
    atlas_core::err!(
        atlas_shader::errors::PIPELINES_FAILED,
        path = "materials/rock.material-type.atl",
        reason = reason
    )
}

pub(super) fn shader_0012() -> AtlasError {
    let text = "//! atlas material 1\n{ type: \"materials/rock.material-type.atl\", options: { o_moss: true } }\n";
    let resolved = mossy("feature: \"moss\"").and_then(|ty| {
        let ty = ty.stripped(&Features::only([]));
        material_of("materials/wall.material.atl", text)?.resolve(&ty)
    });
    resolved.err().unwrap_or_else(unexpected)
}

pub(super) fn shader_0017() -> AtlasError {
    let list = |hash| {
        let mut list = VariantList::default();
        list.add("materials/rock.material-type.atl", "o_moss=true", hash);
        list
    };
    let (accepted, now) = (list(1), list(2));
    now.changes(&accepted)
        .error(VARIANTS_FILE)
        .unwrap_or_else(unexpected)
}

/// The error of a material of the engine's own type with the parameters `params`.
fn standard_material(params: &str) -> AtlasError {
    let text = format!("//! atlas material 1\n{{ type: \"standard\", params: {{ {params} }} }}\n");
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
