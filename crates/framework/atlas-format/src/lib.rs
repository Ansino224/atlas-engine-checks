//! The `.atl` document format, first stage (F1): header, schema hash from reflection, and a
//! canonical, strict, limited text codec ([ADR 0017](../../../../docs/adr/0017-atl-document-format.md)).
//!
//! ```text
//! //! atlas config 1 schema=0f2e9c4a1d7b3e68
//! {
//!   gravity: 9.8,
//!   name: "arena",
//!   tags: ["a", "b"],
//!   limits: { min: -1, max: 100 },
//! }
//! ```
//!
//! - **Strict and total**: no code runs, depth, size, number of values and lengths are limited,
//!   and every problem is a coded diagnostic with a byte span.
//! - **Canonical**: one value has one text; `to_text(parse(to_text(d))) == to_text(d)`.
//! - **Schema**: [`schema_hash`] hashes a reflected type (name, field names and types in order);
//!   a document that carries a hash is refused by a build that expects another.
//! - Non-negative integers read as `UInt`, negative ones as `Int`, as in `atlas-reflect`.
//!
//! Layers address list elements by identifier (`props[rock1].hp: 5`, `unset props[rock2]`), and
//! [`Migrations`] carries a document from the version it was written in to the current one.
//!
//! `name: use "fragment.atl" { argument: value }` pastes another document with arguments
//! ([`Use`], expanded by [`resolve`]).
//!
//! Elements of a type nobody knows are kept as they are and reported by [`find_placeholders`].
//!
//! Stable identifiers (`ent_9q2x8`) and `{ ref: ".." }` references are in [`StableId`], [`index_ids`]
//! and [`check_references`].
//!
//! [`Editor`] changes the text of a document without writing it again, so comments and layout
//! stay.
//!
//! Not yet (later stages): units, expressions, composition extras (`locked`
//! overrides), the binary `.atlb` form.

mod compose;
mod config;
mod edit;
#[cfg(test)]
mod edit_batch_tests;
#[cfg(test)]
mod edit_props_tests;
#[cfg(test)]
mod edit_tests;
pub mod errors;
mod ids;
#[cfg(test)]
mod ids_tests;
#[cfg(test)]
mod insert_position_tests;
#[cfg(test)]
mod keyed_tests;
mod layer;
#[cfg(test)]
mod layer_tests;
#[cfg(test)]
mod limits_tests;
mod migrate;
#[cfg(test)]
mod migrate_tests;
mod parse;
mod placeholder;
#[cfg(test)]
mod placeholder_tests;
#[cfg(test)]
mod save_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod update_tests;
#[cfg(test)]
mod use_tests;
mod write;

use atlas_core::{AtlasError, Diagnostic, Result, Span};
use atlas_math::fnv1a64;
use atlas_reflect::{Describe, TypeInfo, Value};

use crate::errors::{NEWER_VERSION, SCHEMA_MISMATCH};

pub use compose::{
    apply_edit, join_path, resolve, ComposeLimits, DirectorySource, MemorySource, Source,
};
pub use config::{config_document, config_entries, config_text, load_config, save_config};
pub use edit::{update_text, Editor, ElementEdit, Step};
pub use ids::{
    check_references, index_ids, references, rename_file_refs, IdIndex, Reference, StableId, Target,
};
pub use layer::{layer_to_text, Edit, Extends, Layer, Op, Position, Use};
pub use migrate::Migrations;
pub use parse::{parse, parse_layer};
pub use placeholder::{find_placeholders, placeholder_diagnostics, Placeholder};
pub use write::to_text;

/// Limits applied when reading text, passed by the caller on every read.
///
/// [`Limits::default`] is the strict bound for untrusted text (a tool's input, a file from
/// elsewhere): about a million values and 16 MB. A project scene is read with
/// [`Limits::project`], or [`Limits::for_entities`] when the project sets its own entity budget;
/// both grow the whole-document bounds with the number of entities and keep the bounds of one
/// value (depth, string, number, name) of the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Bytes of text.
    pub max_bytes: usize,
    /// Nesting of lists and structs.
    pub max_depth: usize,
    /// Values in the whole document.
    pub max_items: usize,
    /// Bytes of one string.
    pub max_string: usize,
    /// Characters of one number.
    pub max_number: usize,
    /// Characters of one name.
    pub max_name: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bytes: 16 << 20,
            max_depth: 64,
            max_items: 1 << 20,
            max_string: 1 << 20,
            max_number: 64,
            max_name: 128,
        }
    }
}

impl Limits {
    /// Format values one entity may use in [`Limits::for_entities`]: about twice the 15 of the
    /// flat measurement scene (an identifier, a name and a transform).
    pub const VALUES_PER_ENTITY: usize = 32; // fixed: twice the measured flat-scene entity (AP-22)
    /// Bytes of text one entity may use in [`Limits::for_entities`]: about three times the 170
    /// of the flat measurement scene.
    pub const BYTES_PER_ENTITY: usize = 512; // fixed: three times the measured flat-scene entity (AP-22)
    /// The entities a project scene may hold unless the project says otherwise (T-60).
    pub const PROJECT_ENTITIES: usize = 1_000_000; // fixed: the scale target T-60 (AP-22)

    /// Limits sized for a scene of `entities` entities: [`Limits::VALUES_PER_ENTITY`] values
    /// and [`Limits::BYTES_PER_ENTITY`] bytes per entity, never under the default, saturating
    /// instead of wrapping. The bounds of one value are those of the default.
    #[must_use]
    pub fn for_entities(entities: usize) -> Self {
        let strict = Self::default();
        Self {
            max_items: entities
                .saturating_mul(Self::VALUES_PER_ENTITY)
                .max(strict.max_items),
            max_bytes: entities
                .saturating_mul(Self::BYTES_PER_ENTITY)
                .max(strict.max_bytes),
            ..strict
        }
    }

    /// The limits of a project scene: [`Limits::for_entities`] of
    /// [`Limits::PROJECT_ENTITIES`] (a million entities, 32 million values, 512 MB).
    #[must_use]
    pub fn project() -> Self {
        Self::for_entities(Self::PROJECT_ENTITIES)
    }
}

/// The first line of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    /// The type of the document (`scene`, `config`, ...).
    pub doc_type: String,
    /// The version of that type's schema, from 1.
    pub version: u32,
    /// Hash of the schema the document was written for, if it says.
    pub schema: Option<u64>,
}

/// A header and one value.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    /// The header.
    pub header: Header,
    /// The content.
    pub value: Value,
}

/// Hash of a reflected type: its name and its fields' names and types in order and, for an
/// enum, each variant's name, kind and fields in order. Changing anything that matters to the
/// file changes the hash; a struct hashes as it did before variants were added (L-reflect-05).
#[must_use]
pub fn schema_hash(info: &TypeInfo) -> u64 {
    fn push_fields(text: &mut String, fields: &[atlas_reflect::FieldInfo]) {
        for field in fields {
            text.push('\u{1f}');
            text.push_str(field.name);
            text.push(':');
            text.push_str(field.type_name);
        }
    }
    let mut text = String::from(info.name);
    push_fields(&mut text, &info.fields);
    for variant in &info.variants {
        text.push('\u{1e}');
        text.push_str(variant.name);
        text.push(match variant.kind {
            atlas_reflect::VariantKind::Unit => '/',
            atlas_reflect::VariantKind::Tuple => '(',
            atlas_reflect::VariantKind::Struct => '{',
        });
        push_fields(&mut text, &variant.fields);
    }
    fnv1a64(text.as_bytes())
}

impl Document {
    /// A document without a schema hash.
    #[must_use]
    pub fn new(doc_type: &str, version: u32, value: Value) -> Self {
        Self {
            header: Header {
                doc_type: doc_type.to_owned(),
                version,
                schema: None,
            },
            value,
        }
    }

    /// A document of a reflected value, carrying the schema hash of its type.
    #[must_use]
    pub fn of<T: Describe>(doc_type: &str, version: u32, object: &T) -> Self {
        let mut document = Self::new(doc_type, version, object.to_value());
        document.header.schema = Some(schema_hash(&T::type_info()));
        document
    }

    /// Checks that the document was written for the schema of `T` (a document without a hash
    /// is accepted: it makes no claim).
    ///
    /// # Errors
    /// `ATL-FORMAT-0005` naming both hashes.
    pub fn expect_schema<T: Describe>(&self, file: &str) -> Result<()> {
        let info = T::type_info();
        let expected = schema_hash(&info);
        match self.header.schema {
            Some(found) if found != expected => Err(AtlasError::coded(
                Diagnostic::new(
                    &SCHEMA_MISMATCH,
                    &[
                        ("file", file.to_owned()),
                        ("found", format!("{found:016x}")),
                        ("expected", format!("{expected:016x}")),
                        ("type_name", info.name.to_owned()),
                    ],
                )
                .with_span(Span::new(file, 0, 0)),
            )),
            _ => Ok(()),
        }
    }

    /// Checks that the version is not newer than `supported`.
    ///
    /// # Errors
    /// `ATL-FORMAT-0007`.
    pub fn expect_version(&self, file: &str, supported: u32) -> Result<()> {
        if self.header.version > supported {
            return Err(AtlasError::coded(
                Diagnostic::new(
                    &NEWER_VERSION,
                    &[
                        ("file", file.to_owned()),
                        ("found", self.header.version.to_string()),
                        ("supported", supported.to_string()),
                    ],
                )
                .with_span(Span::new(file, 0, 0)),
            ));
        }
        Ok(())
    }

    /// Applies the content to `object` after checking the schema.
    ///
    /// # Errors
    /// The schema error, or the error of `apply` (unknown field, value that does not fit).
    pub fn read_into<T: Describe>(&self, file: &str, object: &mut T) -> Result<()> {
        self.expect_schema::<T>(file)?;
        object.apply(&self.value)
    }
}
#[cfg(test)]
mod fuzz_readers_tests;
#[cfg(test)]
mod fuzz_tests;
