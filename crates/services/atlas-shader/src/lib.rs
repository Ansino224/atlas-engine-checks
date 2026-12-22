//! Atlas shader system: a composer of WGSL modules with `import` and `@if` (a subset of WESL
//! syntax), a source map from the composed text back to each module's file and line, offline
//! validation with `naga`, so a broken shader fails a test without a GPU (SH-1), and the
//! reflection of a shader, checked against the pass it draws in and against the layout of its
//! parameters (SH-2), and the declarations of a material type, generated from its parameters and
//! texture slots and joined with its `surface` function (SH-4), and the options of a type, the
//! variants a project needs of it and the key of a pipeline (SH-5), the composed shaders kept
//! between runs and the list of the variants to make ahead (SH-6).
//!
//! No other crate names a `naga` type: errors come back as coded Atlas errors (`ATL-SHADER-0001`
//! for composing, `ATL-SHADER-0002` for validation, `ATL-SHADER-0003` for the pass,
//! `ATL-SHADER-0004` for the layout) whose location is the original file and line.

mod cache;
mod compose;
pub mod errors;
mod generate;
mod key;
mod layout;
mod material;
mod options;
mod reflect;
mod report;
mod source_map;
mod validate;
mod variants;
mod warm_up;

pub use cache::{compile_kept, Compiled, ShaderCache};
pub use compose::{imports_of, project_module_file, Composed, Library, Options};
pub use generate::{
    compile_material, compile_variant, compose_material, compose_variant, has_surface,
};
pub use key::{PipelineKey, COMPILER};
pub use layout::{ParamField, ParamKind, ParamLayout};
pub use material::{
    bad_material_reference, bad_material_value, invalid_material, stripped_option, MaterialType,
    Param, TextureRole, TextureSlot, MATERIAL_BLOCK, MAX_PARAMS, MAX_TEXTURES,
};
pub use options::{
    Features, OptionKind, OptionMode, ShaderOption, ShaderRules, DEFAULT_MODE, MAX_CHOICES,
    MAX_OPTION_BITS,
};
pub use reflect::{
    reflect, Binding, BindingKind, Block, BoundResource, EntryPoint, Member, Override,
    PassContract, Reflection, Stage, ValueKind,
};
pub use report::{VariantList, VariantsChanged, VARIANTS_FILE, VARIANTS_VERSION};
pub use source_map::{Origin, SourceMap};
pub use validate::{validate, validate_wgsl};
pub use variants::{Baked, Budget, Demotion, Plan};
pub use warm_up::{WarmUp, WARM_UP_FILE, WARM_UP_VERSION};

#[cfg(test)]
mod compose_tests;
#[cfg(test)]
mod generate_tests;
#[cfg(test)]
mod key_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod options_tests;
#[cfg(test)]
mod reflect_tests;
#[cfg(test)]
mod report_tests;
#[cfg(test)]
mod validate_tests;
#[cfg(test)]
mod variants_tests;
#[cfg(test)]
mod warm_up_tests;
