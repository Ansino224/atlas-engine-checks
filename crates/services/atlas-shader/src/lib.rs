//! Atlas shader system, first slice (SH-1): a composer of WGSL modules with `import` and `@if`
//! (a subset of WESL syntax), a source map from the composed text back to each module's file and
//! line, and offline validation with `naga`, so a broken shader fails a test without a GPU.
//!
//! No other crate names a `naga` type: errors come back as coded Atlas errors
//! (`ATL-SHADER-0001` for composing, `ATL-SHADER-0002` for validation) whose location is the
//! original file and line.

mod compose;
pub mod errors;
mod source_map;
mod validate;

pub use compose::{Composed, Library, Options};
pub use source_map::{Origin, SourceMap};
pub use validate::{validate, validate_wgsl};

#[cfg(test)]
mod compose_tests;
#[cfg(test)]
mod validate_tests;
