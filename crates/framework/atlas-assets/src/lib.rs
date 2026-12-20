//! Assets, first stage (`atlas-assets` v0): stable ids resolved to paths and a cache of resolved
//! layers. Design: [asset pipeline](../../../../docs/design/studio/asset-pipeline.md) and
//! [loading and import](../../../../docs/design/studio/asset-loading-and-import.md); roadmap
//! Phase 2 item 4, proposal 11.
//!
//! ```text
//! project folder                          what this crate keeps (all rebuildable)
//! ├─ tex/rock.atl   { id: "tex_9q2x8" }   AssetIndex: tex_9q2x8 -> tex/rock.atl
//! ├─ mat/rock.atl   { id: "mat_k3m4n", texture: { ref: "tex_9q2x8" } }
//! └─ scene.atl      extends "base.atl"    LayerCache: scene.atl -> resolved document,
//!                                         valid while the bytes of every file it read are the same
//! ```
//!
//! - [`ProjectPath`]: a checked name inside the project (relative, `/`, no `..`, no drive letters,
//!   no device names, not in `.atlas`).
//! - [`Project`]: a folder that never reads outside itself; links are not followed out of it and
//!   not listed.
//! - [`scan`], [`read_documents`], [`AssetIndex`], [`declared_id`]: the id-to-path index, built by reading every
//!   `.atl` document. Moving a file keeps its id; the index is derived data, never the source of
//!   truth, and does not depend on the order files are found in.
//! - [`LayerCache`], [`Resolved`]: the resolved-layer cache of proposal 11, keyed by content hash.
//!
//! - [`PollWatcher`] behind [`FileWatcher`]: which files of the project changed, for live reload;
//!   [`ReloadQueue`] runs reloads on a worker and [`kept_old`] is the keep-the-old-version error.
//! - [`PackWriter`], [`PackReader`], [`PackManifest`]: the `atlaspack` format of an export (the
//!   cooked content in one file, the same bytes for the same input, checked on read).
//! - [`reach`], [`cook`], [`CookRules`], [`BuildProducts`]: the cook step of an export: what the
//!   roots of a project reach, taken from the build cache and written into one pack.
//!
//! - `sound_asset_of` (feature `audio`): the `sound_asset` document, several clips and how a play
//!   chooses among them.
//! - `material_type_of` and `material_of` (feature `materials`): the documents of a material type
//!   with its own surface and of a material of it (SH-4); `MaterialRules` is what they need in an
//!   export.
//! - `physics_material_of` and `physics_material_text` (feature `physics`): the
//!   `physics_material` document, the surface a collider names (PX-2).
//!
//! Not yet: see the module document (sidecars, loading, handles, importers).

mod cache;
#[cfg(test)]
mod cache_tests;
pub mod codec;
#[cfg(test)]
mod codec_tests;
mod cook;
#[cfg(test)]
mod cook_tests;
pub mod errors;
#[cfg(test)]
mod fuzz_tests;
mod index;
#[cfg(test)]
mod index_tests;
#[cfg(feature = "materials")]
mod material;
#[cfg(feature = "materials")]
mod material_rules;
mod pack;
mod pack_manifest;
#[cfg(test)]
mod pack_tests;
mod path;
#[cfg(test)]
mod path_tests;
#[cfg(feature = "physics")]
mod physics_material;
mod project;
#[cfg(test)]
mod project_tests;
mod refs;
#[cfg(test)]
mod refs_tests;
mod reload;
#[cfg(feature = "audio")]
mod sound_asset;
#[cfg(feature = "audio")]
mod sound_product;
mod stat_table;
#[cfg(test)]
mod stat_table_tests;
#[cfg(test)]
mod testutil;
mod watch;

pub use cache::{CacheStats, LayerCache, Resolved};
pub use cook::{
    build_manifest_text, cook, cook_on, parse_build_manifest, reach, reach_products, BuildProducts,
    CookRules, Cooked, Named, Packed, Product, Products, Reached, BUILT_PREFIX,
};
pub use index::{
    declared_id, read_documents, read_documents_with, scan, AssetEntry, AssetIndex, Documents, Scan,
};
#[cfg(feature = "materials")]
pub use material::{
    material_of, material_type_of, MaterialDocument, MaterialValues, MATERIAL_TYPE,
    MATERIAL_TYPE_TYPE, MATERIAL_TYPE_VERSION, MATERIAL_VERSION, STANDARD,
};
#[cfg(feature = "materials")]
pub use material_rules::MaterialRules;
pub use pack::{
    clip_path, product_path, refusal_in, Codec, EntryKind, Pack, PackEntry, PackFile, PackReader,
    PackWriter, MANIFEST_PATH, PACK_VERSION,
};
pub use pack_manifest::PackManifest;
pub use path::ProjectPath;
#[cfg(feature = "physics")]
pub use physics_material::{
    bad_physics_material, physics_material_of, physics_material_text, PHYSICS_MATERIAL_TYPE,
    PHYSICS_MATERIAL_VERSION,
};
pub use project::{Listing, Project, ProjectLimits, Skipped};
pub use refs::{check_references, input_hash, RefCheck};
pub use reload::{kept_old, ReloadQueue};
#[cfg(feature = "audio")]
pub use sound_asset::{sound_asset_of, SOUND_ASSET_TYPE, SOUND_ASSET_VERSION};
#[cfg(feature = "audio")]
pub use sound_product::{
    decode_sound_product, encode_sound_product, SoundProduct, SOUND_PRODUCT_VERSION,
};
pub use stat_table::StatTable;
pub use watch::{FileStamp, FileWatcher, PollWatcher, WatchOptions, DEBOUNCE, POLL_INTERVAL};
