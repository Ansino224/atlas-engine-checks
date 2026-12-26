//! The glTF 2.0 importer: `.gltf` (JSON with external or `data:` buffers) and `.glb` (binary
//! container) in; mesh, material and texture products and a scene document out.
//!
//! The stages, one file each: [`json`] (an own reader with limits), [`doc`] (the typed document
//! with every index checked), [`buffers`] (container, `data:` URIs, external files through the
//! importer context), [`accessors`] (bounds-checked reads), [`meshes`], [`materials`], [`nodes`]
//! (hierarchy and transforms, the scene document), [`skins`] (skeletons and vertex influences),
//! [`animations`] (clips), [`import`] (the importer and the model), [`report`] (every element
//! of the file and what happened to it, MC-1) and [`bind`] (the skeleton and clip products as
//! `atlas-anim` types, AN-4).
//! Design: [importers and processors](../../../../../docs/design/studio/importers-and-processors.md)
//! sections 3 to 5, 8 and 13; [animation system](../../../../../docs/design/rendering/animation-system.md)
//! sections 2 and 11 (AN-1).

mod accessors;
mod animations;
mod bind;
#[cfg(test)]
mod bind_tests;
mod buffers;
mod doc;
#[cfg(test)]
mod fuzz_tests;
#[cfg(test)]
mod image_tests;
mod import;
mod json;
#[cfg(test)]
mod json_tests;
#[cfg(test)]
mod limit_tests;
#[cfg(test)]
pub(crate) mod mannequin_tests;
mod materials;
mod meshes;
mod nodes;
mod report;
#[cfg(test)]
mod report_tests;
mod samplers;
#[cfg(test)]
mod skin_tests;
mod skins;
#[cfg(test)]
mod tangent_tests;
mod tangents;
#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod tests;

use std::fmt::Display;

use atlas_core::{err, AtlasError};

use crate::errors::{DAMAGED_MODEL, MODEL_BOUNDS, MODEL_LIMIT};

pub use animations::{ClipProduct, ClipTrack, Interpolation, TrackPath};
pub use bind::{anim_clip, anim_skeleton, model_animation, model_bones, model_tracks};
pub use import::{GltfImporter, ModelAsset};
pub use materials::{
    AlphaMode, MaterialProduct, TextureProduct, TextureRef, TextureSource, TextureTransform,
};
pub use meshes::MeshProduct;
pub use report::{Cause, ElementKind, ImportReport, Outcome, ReportEntry};
pub use skins::{Joint, JointFrame, SkeletonProduct};
pub use tangents::generate_tangents;

/// What an import refuses to grow past. Every number of a model file is untrusted: a limit is
/// checked before the memory it protects is allocated, and each has its own coded error
/// (`ATL-IMPORT-0008` naming the limit by the field name below). A project may only lower them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GltfLimits {
    /// Bytes of the whole file.
    pub file_bytes: usize,
    /// Deepest nesting of the JSON.
    pub json_depth: usize,
    /// Values in the JSON.
    pub json_values: usize,
    /// Buffers.
    pub buffer_count: usize,
    /// Bytes of one buffer.
    pub buffer_bytes: usize,
    /// Accessors.
    pub accessor_count: usize,
    /// Vertices of one primitive.
    pub vertex_count: usize,
    /// Indices of one primitive.
    pub index_count: usize,
    /// Vertices of the whole model.
    pub total_vertices: usize,
    /// Nodes.
    pub node_count: usize,
    /// Depth of the node tree (a root is depth 1).
    pub node_depth: usize,
    /// Textures (images).
    pub texture_count: usize,
    /// Primitives.
    pub primitive_count: usize,
    /// Materials.
    pub material_count: usize,
    /// Joints of one skin.
    pub joint_count: usize,
    /// Keys of one animation channel.
    pub key_count: usize,
    /// `JOINTS_n` sets of one primitive.
    pub joint_sets: usize,
    /// Bytes a model may read out of its accessors over 64 times what its buffers hold. An
    /// accessor may have no data (it is zeros) and many primitives may read the same one, so
    /// the bytes that come out are counted, not the bytes of the file.
    pub output_bytes: usize,
}

impl Default for GltfLimits {
    fn default() -> Self {
        Self {
            file_bytes: 512 << 20, // fixed: the model source size of the design, section 13
            json_depth: 32,        // fixed: glTF nests about ten deep; extras may go further
            json_values: 4 << 20,  // fixed: bounds the JSON tree to a few hundred MiB
            buffer_count: 256,     // fixed: exporters write a handful
            buffer_bytes: 512 << 20, // fixed: the file size limit
            accessor_count: 1 << 20, // fixed: the design's 1 000 000 entities
            vertex_count: 1 << 24, // fixed: 16 M vertices in one primitive
            index_count: 3 << 24,  // fixed: three indices per vertex at most
            total_vertices: 1 << 26, // fixed: 64 M vertices, about 800 MB of positions
            node_count: 1_000_000, // fixed: the design's 1 000 000 entities
            node_depth: 64,        // fixed: the design's tree depth
            texture_count: 4096,   // fixed: far above a real model
            primitive_count: 1 << 18, // fixed: 262 144 primitives
            material_count: 1 << 16, // fixed: 65 536 materials
            joint_count: 1 << 16,  // fixed: a joint index is 16 bits in the product
            key_count: 1 << 22,    // fixed: 4 Mi keys, over an hour at 1000 keys a second
            joint_sets: 8,         // fixed: 32 influences a vertex; the product keeps four
            output_bytes: 64 << 20, // fixed: what a file with almost no data may still ask for
        }
    }
}

/// A file that is not a valid glTF.
fn damaged(reason: impl Display) -> AtlasError {
    err!(DAMAGED_MODEL, reason = reason)
}

/// A read that would leave its buffer, view or accessor.
fn bounds(reason: impl Display) -> AtlasError {
    err!(MODEL_BOUNDS, reason = reason)
}

/// A limit that is exceeded.
fn limit(what: &str, value: impl Display, limit: impl Display) -> AtlasError {
    err!(MODEL_LIMIT, what = what, value = value, limit = limit)
}

/// A length scaled by the unit factor, back to the precision of the product (callers check
/// the result is finite).
#[expect(
    clippy::cast_possible_truncation,
    reason = "the product holds f32; the scaled value is checked to be finite"
)]
fn scaled(value: f32, unit: f64) -> f32 {
    (f64::from(value) * unit) as f32
}

/// Checks a count against its limit.
fn within(what: &str, value: usize, max: usize) -> atlas_core::Result<()> {
    if value > max {
        Err(limit(what, value, max))
    } else {
        Ok(())
    }
}

/// A streaming content hash: every field is length-prefixed or fixed-width, so two different
/// products never feed the same bytes.
struct Digest(atlas_history::Sha256);

impl Digest {
    /// Starts a hash with a versioned tag.
    fn new(tag: &str) -> Self {
        let mut digest = Self(atlas_history::Sha256::new());
        digest.text(tag);
        digest
    }

    fn u64(&mut self, value: u64) -> &mut Self {
        self.0.update(&value.to_le_bytes());
        self
    }

    fn text(&mut self, text: &str) -> &mut Self {
        self.u64(text.len() as u64);
        self.0.update(text.as_bytes());
        self
    }

    fn optional(&mut self, text: Option<&str>) -> &mut Self {
        self.u64(u64::from(text.is_some()));
        self.text(text.unwrap_or(""))
    }

    fn floats<'a>(&mut self, values: impl IntoIterator<Item = &'a f32>) -> &mut Self {
        let mut count = 0_u64;
        let mut bytes = Vec::new();
        for value in values {
            bytes.extend_from_slice(&value.to_le_bytes());
            count += 1;
            if bytes.len() >= 1 << 16 {
                self.0.update(&bytes);
                bytes.clear();
            }
        }
        self.0.update(&bytes);
        self.u64(count)
    }

    fn hash(&mut self, hash: &atlas_history::Hash) -> &mut Self {
        self.0.update(hash.as_bytes());
        self
    }

    fn finish(self) -> atlas_history::Hash {
        atlas_history::Hash::from_bytes(self.0.finish())
    }
}
