//! Atlas shader system: a composer of WGSL modules with `import` and `@if` (a subset of WESL
//! syntax), a source map from the composed text back to each module's file and line, offline
//! validation with `naga`, so a broken shader fails a test without a GPU (SH-1), and the
//! reflection of a shader, checked against the pass it draws in and against the layout of its
//! parameters (SH-2).
//!
//! No other crate names a `naga` type: errors come back as coded Atlas errors (`ATL-SHADER-0001`
//! for composing, `ATL-SHADER-0002` for validation, `ATL-SHADER-0003` for the pass,
//! `ATL-SHADER-0004` for the layout) whose location is the original file and line.

mod compose;
pub mod errors;
mod layout;
mod reflect;
mod source_map;
mod validate;

pub use compose::{Composed, Library, Options};
pub use layout::{ParamField, ParamKind, ParamLayout};
pub use reflect::{
    reflect, Binding, BindingKind, Block, BoundResource, EntryPoint, Member, Override,
    PassContract, Reflection, Stage, ValueKind,
};
pub use source_map::{Origin, SourceMap};
pub use validate::{validate, validate_wgsl};

#[cfg(test)]
mod compose_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod reflect_tests;
#[cfg(test)]
mod validate_tests;
