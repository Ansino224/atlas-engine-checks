//! One scene-to-draw path for the editor and the game: the entities of a scene as draw items,
//! with no GPU. The Atlas Studio viewport and the runtime (`atlas-runtime`) both build their
//! pictures here, so a shipped game draws what the editor draws.
//!
//! - [`items`]: one entity's `Look` or `Mesh` as items (shape, `f64` matrix, colour, texture).
//! - [`loader`]: the model and picture files a `Mesh` names, read through the project and the
//!   importers, cached by content hash.
//! - [`model`]: imported glTF models as mesh parts, with the node hierarchy composed in `f64`.
//! - [`product`]: a model or a picture as the bytes of a pack's entry, read without an importer.
//! - [`background`]: the files of a run loaded on a worker, joined and staged within a budget a
//!   frame (BL-1).
//! - [`meshes`]: the CPU meshes, textures and PBR materials, by name.
//! - [`environment`]: the scene's `Environment` as the light, sky, fog and grade of a renderer.
//! - [`lights`]: the scene's `Light` components as the point and spot lights of a renderer.
//! - [`table`]: the ids of what the items draw, and the same objects on a renderer: uploaded
//!   once, then only what changed, and freed when nothing has them.
//!
//! `atlas-scene` does not depend on this crate: the scene stays free of any renderer.

pub mod animation;
pub mod background;
pub mod environment;
pub mod errors;
pub mod items;
pub mod lights;
pub mod loader;
mod material;
pub mod meshes;
pub mod model;
pub mod product;
pub mod table;

#[cfg(test)]
mod animation_tests;
#[cfg(test)]
mod background_tests;
#[cfg(test)]
mod environment_tests;
#[cfg(test)]
mod items_tests;
#[cfg(test)]
mod lights_tests;
#[cfg(test)]
mod loader_tests;
#[cfg(test)]
mod look_tests;
#[cfg(test)]
mod material_tests;
#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod pixels_tests;
#[cfg(test)]
mod product_tests;
#[cfg(test)]
mod sky_cost_tests;
#[cfg(test)]
mod sky_tests;
#[cfg(test)]
mod table_tests;

pub use background::{mesh_files, stage, Budget, Kind, Loads, ReadyModels, Status};
pub use environment::{
    apply, default_shading, scene_environment, scene_shading, shading, Shading, ENVIRONMENT,
};
pub use items::{
    entity_items, field, local_transform, look_items, marker, ModelSource, Shape, ViewItem, LOOK,
    MARKER_COLOR, MARKER_SIZE, MESH, TRANSFORM,
};
pub use lights::{apply_lights, entity_light, light, LIGHT};
pub use loader::{is_document, FolderImport, LoadCodes, ModelLoader, Models, ReadProduct};
pub use material::{MaterialJob, MaterialRead};
pub use meshes::{mesh_bounds, MaterialData, MeshLibrary, ModelPart, SurfaceData, TextureData};
pub use table::{DrawTable, GpuObjects, Ids, MaterialUpload, Part, Uploads};
