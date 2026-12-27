//! Scene runtime for Atlas: the transform hierarchy and prefabs with overrides, with relations
//! and lifecycle phases to follow
//! ([design](../../../docs/design/simulation-data/scene-prefabs-and-overrides.md)).

mod animator;
mod audio;
mod bulk;
#[cfg(test)]
mod bulk_tests;
mod cache;
#[cfg(test)]
mod cache_tests;
mod camera;
mod cooked;
mod cooked_value;
mod engine;
#[cfg(test)]
mod engine_tests;
#[cfg(test)]
mod entity_fields_tests;
mod environment;
#[cfg(test)]
mod environment_tests;
pub mod errors;
mod flatten;
#[cfg(test)]
mod flatten_scale_tests;
#[cfg(test)]
mod flatten_tests;
mod grouping;
#[cfg(test)]
mod grouping_tests;
mod hierarchy;
#[cfg(test)]
mod hierarchy_tests;
mod incremental;
#[cfg(test)]
mod incremental_tests;
mod kind;
#[cfg(test)]
mod kind_tests;
mod light;
#[cfg(test)]
mod light_tests;
mod links;
#[cfg(test)]
mod lock_tests;
mod look;
mod mesh;
#[cfg(test)]
mod mesh_tests;
mod navigation;
#[cfg(all(test, feature = "sim"))]
mod non_finite_tests;
mod physics;
mod prefab;
#[cfg(test)]
mod prefab_tests;
#[cfg(feature = "sim")]
mod propagation;
#[cfg(all(test, feature = "sim"))]
mod propagation_tests;
mod registry;
#[cfg(test)]
mod registry_tests;
#[cfg(test)]
mod relation_tests;
mod root_motion;
mod spawn;
#[cfg(test)]
mod spawn_tests;
mod transform_reflect;
mod ui_screen;

pub use animator::Animator;
pub use audio::{AudioListener, AudioSource};
pub use bulk::BulkLimits;
pub use cache::FlattenCache;
pub use camera::{
    view_name, Camera, CameraFollow, CameraLayer, CameraShake, RenderLayers, MAX_VIEWS,
    MAX_VIEW_SIDE, VIEW_PREFIX,
};
pub use cooked::{cook_scene, CookedScene, COOKED_SCENE_VERSION};
pub use engine::{
    anim_components, audio_components, camera_components, drawn_components, engine_components,
    field_meaning, field_span, grouping_components, is_advanced, nav_components,
    physics_components, ui_components, ComponentDefaults, ComponentNames, ComponentSink,
    FieldMeaning, COLOR_FIELDS,
};
pub use environment::Environment;
pub use flatten::{flatten, Flat, FlatEntity, FlatRelation, FlattenLimits, PrefabLibrary};
pub use grouping::{
    children, descendants, find_in, group_pivot, is_identity, set_group_pivot, set_local_transform,
    Folder, Group,
};
pub use hierarchy::{
    propagate, propagate_if_changed, propagate_if_changed_on, HierarchyCache, HierarchyReport,
    LocalTransform, Parent, WorldMatrix,
};
pub use kind::{entity_kind, kind_by_name, section_for, Kind, Kinds};
pub use light::Light;
pub use links::Links;
pub use look::{Look, LOOK_SHAPES};
pub use mesh::Mesh;
pub use navigation::{NavArea, PathFollower};
pub use physics::{
    CharacterController, Collider, ColliderBox, ColliderPart, Colliders, CollisionLayers, Joint,
    RigidBody, BODY_KINDS, COLLIDER_SHAPES, JOINT_KINDS, JOINT_MOTORS, PART_SHAPES,
};
pub use prefab::{
    Entity, Instance, MarkKind, Override, OverrideOp, PathMark, Prefab, Relation, PREFAB_VERSION,
};
#[cfg(feature = "sim")]
pub use propagation::{
    add_propagation, propagation_system, report_non_finite, PROPAGATE_SYSTEM, TRANSFORM_GROUP,
};
pub use registry::{build_flat_registered, spawn_flat_registered, Bare, Registry};
pub use root_motion::RootMotion;
pub use spawn::{spawn_copy, spawn_flat};
pub use ui_screen::UiScreen;
