//! Atlas properties and reflection: dynamic values, paths and type registry.

mod columns;
mod digest;
mod ecs;
mod info;
mod math;
mod path;
mod reflect;
mod registry;
mod sink;
mod value;
mod watch;

pub use columns::{ColumnMut, ColumnRef, Leaf, LeafError, LeafKind, RowSet};
pub use digest::WordDigest;
pub use ecs::ChunkColumn;
pub use info::{
    FieldInfo, FieldRange, FieldSchema, Persistence, TypeInfo, VariantInfo, VariantKind,
};
pub use path::{get_path, set_path, Path, Segment};
pub use reflect::{private, Describe, Reflect};
pub use registry::{ComponentRows, TypeRegistration, TypeRegistry};
pub use sink::ValueSink;
pub use value::Value;
pub use watch::{PropertyChanged, PropertyWatch, WatchPoll};

/// `#[derive(Reflect)]`: implements [`Reflect`] and [`Describe`] for a struct with named
/// fields or an enum, with the registration `reflect!` gives plus the metadata of
/// `#[reflect(..)]` attributes and doc comments (feature `derive`).
#[cfg(feature = "derive")]
pub use atlas_reflect_derive::Reflect;
