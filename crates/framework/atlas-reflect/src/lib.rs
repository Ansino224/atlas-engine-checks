//! Atlas properties and reflection: dynamic values, paths and type registry.

mod ecs;
mod info;
mod math;
mod path;
mod reflect;
mod registry;
mod sink;
mod value;

pub use ecs::ChunkColumn;
pub use info::{FieldInfo, FieldRange, Persistence, TypeInfo, VariantInfo, VariantKind};
pub use path::{get_path, set_path, Path, Segment};
pub use reflect::{private, Describe, Reflect};
pub use registry::{TypeRegistration, TypeRegistry};
pub use sink::ValueSink;
pub use value::Value;

/// `#[derive(Reflect)]`: implements [`Reflect`] and [`Describe`] for a struct with named
/// fields or an enum, with the registration `reflect!` gives plus the metadata of
/// `#[reflect(..)]` attributes and doc comments (feature `derive`).
#[cfg(feature = "derive")]
pub use atlas_reflect_derive::Reflect;
