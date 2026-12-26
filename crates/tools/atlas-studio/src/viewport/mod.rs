//! The viewport: the open scene in 3D inside a panel.
//!
//! - [`bridge`]: the scene document as draw items (no GPU), synced by the change stream; the
//!   items of each entity come from `atlas-scene-render`, the path the runtime draws with.
//! - [`environment`]: the scene's look (its `Environment`, or the default look as a preview)
//!   and the command that writes the preview into the scene.
//! - [`camera`]: the orbit camera as pure data.
//! - [`meshes`]: the CPU meshes and textures drawn and picked against (`atlas-scene-render`).
//! - [`loader`]: the model and texture files a `Mesh` component names, read by the loader of
//!   `atlas-scene-render` with the Studio's codes.
//! - [`model`]: imported glTF models as mesh parts (`atlas-scene-render`).
//! - [`gizmo`]: the transform gizmo as pure data (handles, picking, drag maths).
//! - [`gizmo_solid`]: the solid triangles the gizmo is drawn with.
//! - [`gizmo_drag`]: one gizmo drag of the panel, on one entity or a group: preview while
//!   dragging, one command on release; `gizmo_typed` holds the value typed during it.
//! - [`grouping`]: the folders and groups of the scene as a pick sees them; [`pivot`]: the
//!   commands that edit the pivot of a group.
//! - [`surface`]: surface snap, vertex snap and drop to floor (placing the selection on what is
//!   around it).
//! - [`navigate`]: how the camera moves over time (the fly, framing), as pure data.
//! - [`overlay`]: the ground grid, the horizon and the drop line, and the marks of the outline
//!   pass (primary, secondary and hovered entities).
//! - [`icons`]: the icons of the entities with nothing to draw, and the shapes of the selected ones.
//! - [`pick`]: rays against items, and the click rules of the selection.
//! - [`snap`]: the snap state and steps of a drag, saved as a person setting.
//! - [`state`]: the viewport's part of the document model and its dirty flag.
//! - [`axes`]: the axis gizmo of the picture, which turns with the camera.
//! - [`panel`]: the `atlas.viewport` panel (camera and selection input).
//! - [`render`]: the 3D pass into a texture (`atlas-render`).
//! - [`composite`]: the picture copied into the software surface (no window).

pub mod axes;
pub mod bridge;
pub mod camera;
pub mod composite;
pub mod environment;
pub mod gizmo;
pub mod gizmo_drag;
pub mod gizmo_solid;
pub(crate) mod gizmo_typed;
pub mod grouping;
pub mod icons;
mod labels;
pub mod loader;
pub mod navigate;
pub mod overlay;
pub mod panel;
pub mod pick;
pub mod pivot;
pub mod place;
pub mod render;
pub mod snap;
mod specs;
pub mod state;
mod strip;
pub mod surface;
pub mod warm;

pub use atlas_scene_render::{meshes, model};
pub use environment::ENVIRONMENT_ADD;

#[cfg(test)]
mod axis_tests;
#[cfg(test)]
pub(crate) mod bridge_tests;
#[cfg(test)]
mod camera_tests;
#[cfg(test)]
mod correlation_tests;
#[cfg(test)]
mod environment_tests;
#[cfg(test)]
mod gizmo_entry_tests;
#[cfg(test)]
pub(crate) mod gizmo_panel_tests;
#[cfg(test)]
mod gizmo_tests;
#[cfg(test)]
mod grouping_edit_tests;
#[cfg(test)]
mod grouping_look_tests;
#[cfg(test)]
mod grouping_tests;
#[cfg(test)]
mod icon_tests;
#[cfg(test)]
pub(crate) mod layer_tests;
#[cfg(test)]
mod lights_tests;
#[cfg(test)]
mod loader_tests;
#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod overlay_tests;
#[cfg(test)]
mod panel_tests;
#[cfg(test)]
mod parity_tests;
#[cfg(test)]
mod pick_tests;
#[cfg(test)]
mod release_tests;
#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod resize_tests;
#[cfg(test)]
mod scale_report_tests;
#[cfg(test)]
mod scheme_tests;
#[cfg(test)]
mod select_tool_tests;
#[cfg(test)]
mod snap_tests;
#[cfg(test)]
mod surface_tests;
#[cfg(test)]
mod upload_tests;
#[cfg(test)]
mod warm_tests;
