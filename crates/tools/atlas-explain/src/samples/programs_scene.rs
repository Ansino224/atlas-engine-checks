//! Sample programs, group scene: domain SCENE, the folders and groups of GR-1, the view textures
//! and the spawns of a run. The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_ecs::World;
use atlas_math::{Transform, Vec3};
use atlas_scene::{
    cook_scene, set_group_pivot, set_local_transform, CameraLayer, CookedScene, Flat, Folder,
    LocalTransform, RenderLayers,
};

/// A tool moves a Folder: a folder only organises, so its transform stays the identity.
pub(super) fn scene_0019() -> AtlasError {
    let mut world = World::new();
    let Ok(spawns) = world.spawn((LocalTransform::default(), Folder::default())) else {
        return unexpected();
    };
    let moved = Transform {
        translation: Vec3::new(2.0, 0.0, 0.0),
        ..Transform::default()
    };
    set_local_transform(&mut world, spawns, moved)
        .err()
        .unwrap_or_else(unexpected)
}

/// A pivot set on an entity that is not a Group.
pub(super) fn scene_0020() -> AtlasError {
    let mut world = World::new();
    let Ok(lamp) = world.spawn((LocalTransform::default(),)) else {
        return unexpected();
    };
    set_group_pivot(&mut world, lamp, Transform::default())
        .err()
        .unwrap_or_else(unexpected)
}

/// An entity on the layer `hud` of a project that names only `map`.
pub(super) fn scene_0021() -> AtlasError {
    let layers = RenderLayers {
        layers: "hud".to_owned(),
    };
    let names = ["default".to_owned(), "map".to_owned()];
    layers
        .mask("ent_gauge1", &names)
        .err()
        .unwrap_or_else(unexpected)
}

/// A camera layer whose `clear` is not one of its words.
pub(super) fn scene_0022() -> AtlasError {
    let layer = CameraLayer {
        clear: "stencil".to_owned(),
        ..CameraLayer::default()
    };
    layer
        .validate("ent_hudcamera")
        .err()
        .unwrap_or_else(unexpected)
}

/// The camera of the view texture `map` draws the screen that shows it: what a project run says
/// at load (`atlas_runtime`, the module `view_textures`).
pub(super) fn scene_0023() -> AtlasError {
    atlas_core::err!(
        atlas_scene::errors::VIEW_TEXTURE_LOOP,
        view = "map",
        path = "the camera of `map` draws `ent_screen1`, which shows `map`"
    )
}

/// A mesh names the view texture `mao` in a scene whose only one is `map`, as a project run
/// reads it at load.
pub(super) fn scene_0024() -> AtlasError {
    atlas_core::err!(
        atlas_scene::errors::UNKNOWN_VIEW_TEXTURE,
        owner = "Entity `ent_screen1`",
        name = "mao",
        known = "map"
    )
}

/// A view texture wider than the largest one.
pub(super) fn scene_0025() -> AtlasError {
    let layer = CameraLayer {
        target: "map".to_owned(),
        view_width: 5000,
        ..CameraLayer::default()
    };
    layer
        .validate("ent_mapcamera")
        .err()
        .unwrap_or_else(unexpected)
}

/// A system asks for the prefab `crates`, and the project's prefab is `crate`: what a project
/// run answers (`atlas_runtime`, `Spawns::spawn`).
pub(super) fn scene_0026() -> AtlasError {
    atlas_core::err!(
        atlas_scene::errors::UNKNOWN_SPAWN,
        caller = "A system",
        prefab = "crates",
        known = "crate, lamp"
    )
}

/// A loop asks for one spawn more than a tick carries out (`atlas_runtime`, `Spawns::spawn`).
pub(super) fn scene_0027() -> AtlasError {
    atlas_core::err!(
        atlas_scene::errors::SPAWN_LIMIT,
        caller = "A system",
        limit = 4096,
        prefab = "crate"
    )
}

/// A cooked scene without its last bytes.
pub(super) fn scene_0028() -> AtlasError {
    let key = [1; 32];
    let Ok(bytes) = cook_scene(&Flat::default(), &[], &key) else {
        return unexpected();
    };
    let half = &bytes[..bytes.len() / 2];
    CookedScene::open("scenes/main.atl.cooked", half, &key)
        .err()
        .unwrap_or_else(unexpected)
}

/// A cooked scene made from another text than the one beside it.
pub(super) fn scene_0029() -> AtlasError {
    let (old_text, new_text) = ([1; 32], [2; 32]);
    let Ok(bytes) = cook_scene(&Flat::default(), &[], &old_text) else {
        return unexpected();
    };
    CookedScene::open("scenes/main.atl.cooked", &bytes, &new_text)
        .err()
        .unwrap_or_else(unexpected)
}
