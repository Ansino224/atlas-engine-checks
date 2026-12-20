//! Atlas shader system: a composer of WGSL modules with `import` and `@if` (a subset of WESL
//! syntax), a source map from the composed text back to each module's file and line, offline
//! validation with `naga`, so a broken shader fails a test without a GPU (SH-1), and the
//! reflection of a shader, checked against the pass it draws in and against the layout of its
//! parameters (SH-2), and the declarations of a material type, generated from its parameters and
//! texture slots and joined with its `surface` function (SH-4).
//!
//! No other crate names a `naga` type: errors come back as coded Atlas errors (`ATL-SHADER-0001`
//! for composing, `ATL-SHADER-0002` for validation, `ATL-SHADER-0003` for the pass,
//! `ATL-SHADER-0004` for the layout) whose location is the original file and line.

mod compose;
pub mod errors;
mod generate;
mod layout;
mod material;
mod reflect;
mod source_map;
mod validate;

pub use compose::{imports_of, project_module_file, Composed, Library, Options};
pub use generate::{compile_material, compose_material, has_surface};
pub use layout::{ParamField, ParamKind, ParamLayout};
pub use material::{
    bad_material_reference, bad_material_value, invalid_material, MaterialType, Param, TextureRole,
    TextureSlot, MATERIAL_BLOCK, MAX_PARAMS, MAX_TEXTURES,
};
pub use reflect::{
    reflect, Binding, BindingKind, Block, BoundResource, EntryPoint, Member, Override,
    PassContract, Reflection, Stage, ValueKind,
};
pub use source_map::{Origin, SourceMap};
pub use validate::{validate, validate_wgsl};

#[cfg(test)]
mod compose_tests;
#[cfg(test)]
mod generate_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod reflect_tests;
#[cfg(test)]
mod validate_tests;
