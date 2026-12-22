//! The scene's look in the viewport. The settings come from `atlas-scene-render` (the path the
//! runtime draws with): the scene's own `Environment` when an entity has one, otherwise the
//! default look as a **preview** (as Godot's preview sun and environment), which the game does
//! not draw. [`ENVIRONMENT_ADD`] writes the preview into the scene as an entity, so the game
//! draws it too and the picture does not change.

use atlas_core::{AtlasError, Result};
use atlas_project::SceneDoc;
use atlas_reflect::{Reflect, Value};
use atlas_scene::Environment;
use atlas_scene_render::{default_shading, scene_environment, shading, Shading, ENVIRONMENT};

use crate::project::{obj, text};
use crate::shared::Shared;

/// Writes the preview look into the scene as an entity named `Environment`.
pub const ENVIRONMENT_ADD: &str = "viewport.environment.add";

/// The entity name of the written look.
const NAME: &str = "Environment"; // fixed: the entity reads as what it holds

/// The preview: the default look.
#[must_use]
pub fn preview() -> Shading {
    default_shading()
}

/// What the viewport draws for `scene`: the entity with the scene's `Environment` and its
/// settings, or no entity and the preview.
///
/// # Errors
/// `ATL-DRAW-0003` for an `Environment` that does not fit; the caller reports it and draws the
/// preview.
pub fn view_shading(scene: &SceneDoc) -> Result<(Option<String>, Shading)> {
    let rows = scene
        .entities()
        .iter()
        .map(|e| (e.id.as_str(), e.fields.as_slice()));
    match scene_environment(rows)? {
        Some((id, environment)) => Ok((Some(id.clone()), shading(&id, &environment)?)),
        None => Ok((None, preview())),
    }
}

/// Adds an entity named `Environment` holding the default look to the open scene, as one
/// undoable `scene.entity.create`.
///
/// # Errors
/// The refusal of the project command (no scene open, the scene is read-only).
pub fn add_environment(shared: &mut Shared) -> std::result::Result<Value, AtlasError> {
    let fields = Value::Struct(vec![(
        ENVIRONMENT.to_owned(),
        Environment::default().to_value(),
    )]);
    let mut args = vec![("name", text(NAME)), ("fields", fields)];
    args.extend(crate::panels::add::placement(shared));
    shared.run("scene.entity.create", obj(&args))
}
