//! Importers: source files in, typed assets out. First slice: the [`Importer`] contract, the PNG
//! [`TextureImporter`] built on `atlas-image`, per-asset settings kept in a small `.atl` document
//! next to the source, and the registration of the result in the project asset index of
//! `atlas-assets`. Design: [importers and processors](../../../../docs/design/studio/importers-and-processors.md),
//! [loading and import](../../../../docs/design/studio/asset-loading-and-import.md).
//!
//! ```text
//! tex/rock.png          the source, never modified
//! tex/rock.png.atl      { id: "tex_k3m4n5p6q7r8", colour_space: "srgb", max_side: 8192 }
//!                       the settings; the id makes `atlas-assets` list the texture
//! ```
//!
//! - [`Importer`], [`ImporterSet`], [`Imported`]: bytes and settings in, a typed asset or a coded
//!   `ATL-IMPORT-*` error out. Importing is a pure function of both.
//! - [`TextureImporter`] (PNG), [`JpegImporter`], [`TextureAsset`]: 8-bit RGBA with a colour
//!   space flag and a content hash that depends only on the pixels and the flags.
//! - [`ImportSettings`]: canonical `.atl` text, read and written without loss.
//! - [`import_file`], [`register`], [`check_project`]: the same over a project folder.
//! - [`ImportRules`]: what an imported source needs in an export (its settings document and the
//!   files its import reads), for the cook step of `atlas-assets`.
//! - [`cooked_product`] over a [`SoundCache`]: the cooked sound a folder run and an export share.
//! - [`anim_graph_of`]: the `anim_graph` document, an animation graph of `atlas-anim` (AN-6).
//!
//! Not yet: see the module document (glTF, audio, compressed PNG input, processors, caching).

mod anim_graph;
#[cfg(test)]
mod anim_graph_tests;
mod context;
mod cook;
#[cfg(test)]
mod cook_tests;
pub mod errors;
#[cfg(test)]
mod fuzz_tests;
mod gltf;
mod importer;
mod project;
#[cfg(test)]
mod project_tests;
#[cfg(test)]
mod sample_sounds_tests;
mod sampler;
mod settings;
#[cfg(test)]
mod settings_tests;
#[cfg(feature = "audio")]
mod sound;
#[cfg(feature = "audio")]
mod sound_cache;
#[cfg(all(test, feature = "audio"))]
mod sound_cache_tests;
#[cfg(all(test, feature = "audio"))]
mod sound_settings_tests;
#[cfg(all(test, feature = "audio"))]
mod sound_tests;
#[cfg(feature = "audio")]
mod sound_text;
#[cfg(test)]
mod testutil;
mod texture;
#[cfg(test)]
mod texture_tests;

pub use anim_graph::{anim_graph_of, compiled_graph};
pub use context::{ImportContext, NoFiles, ProjectContext};
#[cfg(feature = "audio")]
pub use cook::cooked_sound;
pub use cook::ImportRules;
pub use gltf::{
    anim_clip, anim_skeleton, generate_tangents, model_animation, model_bones, model_tracks,
    AlphaMode, Cause, ClipProduct, ClipTrack, ElementKind, GltfImporter, GltfLimits, ImportReport,
    Interpolation, Joint, JointFrame, MaterialProduct, MeshProduct, ModelAsset, Outcome,
    ReportEntry, SkeletonProduct, TextureProduct, TextureRef, TextureSource, TextureTransform,
    TrackPath,
};
pub use importer::{Imported, Importer, ImporterSet};
pub use project::{
    check_project, import_file, import_file_noting, register, sidecar_path, Reads, Registered,
};
pub use sampler::{TextureFilter, TextureSampler, TextureWrap};
pub use settings::{ColourSpace, ImportSettings};
#[cfg(feature = "audio")]
pub use sound::{
    is_sound, sound_of, sound_settings_of, SoundAsset, SoundCook, SoundEncoding, SoundImporter,
};
#[cfg(feature = "audio")]
pub use sound_cache::{cooked_product, SoundCache};
pub use texture::{ChannelLayout, JpegImporter, TextureAsset, TextureImporter};
