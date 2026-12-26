//! Atlas renderer v0: meshes, a camera-relative camera and a forward lit pipeline with
//! instancing. Positions are `f64` on the CPU; the camera position is subtracted before values
//! become `f32`, so precision does not degrade far from the origin.

pub mod aa;
#[cfg(test)]
mod aa_tests;
#[cfg(test)]
mod alpha_tests;
pub mod ao;
#[cfg(test)]
mod ao_tests;
mod backend;
#[cfg(test)]
mod backend_tests;
mod behind;
#[cfg(test)]
mod behind_tests;
#[cfg(test)]
mod cache_tests;
mod camera;
#[cfg(test)]
mod cascade_tests;
pub mod contact;
#[cfg(test)]
mod contact_tests;
mod cull;
#[cfg(test)]
mod cull_tests;
#[cfg(test)]
mod debug_line_tests;
mod debug_shapes;
pub mod errors;
#[cfg(test)]
mod facing_tests;
#[cfg(test)]
mod furnace_tests;
#[cfg(test)]
mod grade_tests;
mod graph;
#[cfg(test)]
mod graph_tests;
mod grid;
#[cfg(test)]
mod grid_look_tests;
#[cfg(test)]
mod grid_tests;
mod hot;
#[cfg(test)]
mod hot_tests;
mod instance_blocks;
#[cfg(test)]
mod instance_blocks_tests;
mod instances;
mod layers;
pub mod lighting;
#[cfg(test)]
mod lighting_tests;
pub mod lights;
#[cfg(test)]
mod lights_tests;
mod lit;
mod material;
#[cfg(test)]
mod material_tests;
mod mesh;
#[cfg(test)]
mod mips_tests;
#[cfg(test)]
mod msaa_tests;
mod null;
#[cfg(test)]
mod ortho_tests;
mod outline;
#[cfg(test)]
mod outline_tests;
mod pass_off;
#[cfg(test)]
mod pass_off_tests;
mod pbr;
mod plan;
mod pool;
mod post;
#[cfg(test)]
mod post_tests;
#[cfg(test)]
mod reference_tests;
#[cfg(test)]
mod remove_tests;
mod renderer;
#[cfg(test)]
mod renderer_graph_tests;
mod shaders;
#[cfg(test)]
mod shaders_tests;
pub mod shadow;
#[cfg(test)]
mod shadow_filter_tests;
mod shadow_map;
#[cfg(test)]
mod shadow_tests;
mod skin;
#[cfg(test)]
mod skin_tests;
mod sky;
mod slots;
mod stack;
#[cfg(test)]
mod stack_tests;
mod surface;
#[cfg(test)]
mod surface_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod texture_tests;
mod textures;
pub mod tonemap;
#[cfg(test)]
mod tonemap_tests;
#[cfg(test)]
mod variant_tests;
#[cfg(test)]
mod view_tests;
mod views;

pub use aa::{
    render_size, resolve_aa, sun_shadow_of, AaMode, RenderSettings, ResolvedAa, ShadowFilter,
};
pub use ao::AoMode;
pub use atlas_image::encode_png;
pub use atlas_rhi::{AddressMode, FilterMode, Gpu, SamplerDesc, MAX_ANISOTROPY};
pub use atlas_shader::{ShaderCache, ShaderRules, WarmUp, WARM_UP_FILE};
pub use backend::{GpuBackend, RenderBackend};
pub use behind::{Pending, PipelineMaker, PipelineStats};
pub use camera::{Camera, Light};
pub use contact::{contact_shadow_of, ContactShadow};
pub use cull::PictureCull;
pub use graph::{
    Capabilities, Compiled, DeviceCaps, FrameGraph, Group, PassBuilder, PassId, ResourceId, Size,
    TexDesc, Tier,
};
pub use grid::{grid_levels, Grid, GridLevels};
pub use hot::ShaderWatcher;
pub use instance_blocks::InstanceWrites;
pub use lighting::SceneLighting;
pub use lights::{select_lights, LightKind, LocalLight, MAX_LIGHTS};
pub use material::{specular_aa_roughness, Material, MIN_ROUGHNESS};
pub use mesh::{AlphaMode, MeshData, VertexSkin};
pub use null::NullRenderer;
pub use outline::{Outline, MAX_OUTLINE_WIDTH};
pub use plan::FrameStats;
pub use renderer::{DrawItem, Renderer};
pub use shaders::{is_material_part, shader_modules};
pub use shadow::{Cascades, ShadowView, SunShadow, MAX_CASCADES};
pub use skin::{SkinPath, SkinStats};
pub use slots::{slot_of, Slots};
pub use stack::{CameraClear, CameraStack, StackCamera};
pub use surface::{Surface, SurfaceMaterial};
pub use textures::Mips;
pub use tonemap::{Exposure, Grade, ToneMap};
pub use views::{ViewRect, ViewSize, ViewTexture, MAX_VIEW_SIDE};
