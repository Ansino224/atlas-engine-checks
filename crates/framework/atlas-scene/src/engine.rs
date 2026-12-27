//! The one list of the engine's own scene components (audit AC-13): a project run registers
//! them (`atlas-runtime`, one group per feature) and the Studio's inspector knows them, so every
//! component a run understands can be added and edited in the Studio. A component goes into a
//! group here, never into one of the two users alone; a test of the Studio compares the two.
//!
//! The groups take a [`ComponentSink`]: the scene registry of a run, the reflected types of the
//! Studio, a list of names or of default values.

use atlas_reflect::{Describe, Reflect};

use crate::look::LOOK_SHAPES;
use crate::physics::{BODY_KINDS, COLLIDER_SHAPES, JOINT_KINDS, JOINT_MOTORS};
use crate::{
    Animator, AudioListener, AudioSource, Camera, CameraFollow, CameraLayer, CameraShake,
    CharacterController, Collider, Colliders, CollisionLayers, Environment, Folder, Group, Joint,
    Light, Look, Mesh, NavArea, PathFollower, RenderLayers, RigidBody, RootMotion, UiScreen,
};

/// Something that takes component types: a registry, a list of names, a list of defaults.
pub trait ComponentSink {
    /// Takes the component type `T`.
    fn component<T: Describe + Default + Reflect>(&mut self);
}

/// What the value of a field means beyond its type, for an editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldMeaning {
    /// A text that is one of these names.
    OneOf(&'static [&'static str]),
    /// A text that is the id of an entity of the scene (empty: none).
    Entity,
    /// A linear colour: a list of `r g b` or `r g b a` from 0 to 1 (empty keeps a model's own).
    Color,
}

const LIGHT_KINDS: &[&str] = &["point", "spot"]; // fixed: the kinds atlas-scene-render reads
const EXPOSURES: &[&str] = &["sunlight", "overcast", "blender", "indoor"]; // fixed: the exposure presets of atlas-scene-render
const TONE_CURVES: &[&str] = &["none", "reinhard", "aces", "neutral", "agx"]; // fixed: the tone curves of atlas-scene-render
const BUSES: &[&str] = &["effects", "music", "master"]; // fixed: the buses of atlas-audio

/// The components the renderer reads from the scene document of every run: `Look`, `Mesh`,
/// `Light` and `Environment`.
pub fn drawn_components(sink: &mut impl ComponentSink) {
    sink.component::<Look>();
    sink.component::<Mesh>();
    sink.component::<Light>();
    sink.component::<Environment>();
}

/// The camera components: `Camera`, `CameraFollow`, `CameraShake`, `CameraLayer`,
/// `RenderLayers`.
pub fn camera_components(sink: &mut impl ComponentSink) {
    sink.component::<Camera>();
    sink.component::<CameraFollow>();
    sink.component::<CameraShake>();
    sink.component::<CameraLayer>();
    sink.component::<RenderLayers>();
}

/// The physics components: `RigidBody`, `Collider`, `Colliders`, `CollisionLayers`,
/// `Joint`, `CharacterController`.
pub fn physics_components(sink: &mut impl ComponentSink) {
    sink.component::<RigidBody>();
    sink.component::<Collider>();
    sink.component::<Colliders>();
    sink.component::<CollisionLayers>();
    sink.component::<Joint>();
    sink.component::<CharacterController>();
}

/// The sound components: `AudioSource`, `AudioListener`.
pub fn audio_components(sink: &mut impl ComponentSink) {
    sink.component::<AudioSource>();
    sink.component::<AudioListener>();
}

/// The game interface component: `UiScreen`.
pub fn ui_components(sink: &mut impl ComponentSink) {
    sink.component::<UiScreen>();
}

/// The animation components: `Animator`, `RootMotion`.
pub fn anim_components(sink: &mut impl ComponentSink) {
    sink.component::<Animator>();
    sink.component::<RootMotion>();
}

/// The navigation components: `NavArea`, `PathFollower`.
pub fn nav_components(sink: &mut impl ComponentSink) {
    sink.component::<NavArea>();
    sink.component::<PathFollower>();
}

/// The organising components: `Folder`, `Group`.
pub fn grouping_components(sink: &mut impl ComponentSink) {
    sink.component::<Folder>();
    sink.component::<Group>();
}

/// Every engine scene component, every group.
pub fn engine_components(sink: &mut impl ComponentSink) {
    drawn_components(sink);
    camera_components(sink);
    physics_components(sink);
    audio_components(sink);
    ui_components(sink);
    anim_components(sink);
    nav_components(sink);
    grouping_components(sink);
}

/// The names a sink was given, in the order given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComponentNames(pub Vec<&'static str>);

impl ComponentSink for ComponentNames {
    fn component<T: Describe + Default + Reflect>(&mut self) {
        self.0.push(T::type_info().name);
    }
}

/// The default value of every component a sink was given, by name: what "add component"
/// writes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComponentDefaults(pub Vec<(&'static str, atlas_reflect::Value)>);

impl ComponentSink for ComponentDefaults {
    fn component<T: Describe + Default + Reflect>(&mut self) {
        self.0.push((T::type_info().name, T::default().to_value()));
    }
}

/// What the field `field` of the engine component `component` means, when more than its type.
#[must_use]
pub fn field_meaning(component: &str, field: &str) -> Option<FieldMeaning> {
    Some(match (component, field) {
        ("Look", "shape") => FieldMeaning::OneOf(LOOK_SHAPES),
        ("Light", "kind") => FieldMeaning::OneOf(LIGHT_KINDS),
        ("RigidBody", "kind") => FieldMeaning::OneOf(BODY_KINDS),
        ("Joint", "kind") => FieldMeaning::OneOf(JOINT_KINDS),
        ("Joint", "motor") => FieldMeaning::OneOf(JOINT_MOTORS),
        ("Collider", "shape") => FieldMeaning::OneOf(COLLIDER_SHAPES),
        ("Environment", "exposure") => FieldMeaning::OneOf(EXPOSURES),
        ("Environment", "tone_curve") => FieldMeaning::OneOf(TONE_CURVES),
        ("AudioSource", "bus") => FieldMeaning::OneOf(BUSES),
        ("CameraLayer", "clear") => FieldMeaning::OneOf(CameraLayer::CLEARS),
        ("CameraLayer", "sort") => FieldMeaning::OneOf(CameraLayer::SORTS),
        ("CameraFollow", "target") | ("Group", "primary") | ("Joint", "other") => {
            FieldMeaning::Entity
        }
        ("Mesh" | "Light", "color")
        | (
            "Environment",
            "sky_zenith" | "sky_horizon" | "sky_ground" | "sun_color" | "ground_color",
        ) => FieldMeaning::Color,
        _ => return None,
    })
}

/// The fields that are one colour together: the component, the name of the colour and its linear
/// channels.
pub const COLOR_FIELDS: [(&str, &str, [&str; 3]); 1] = [("Look", "color", ["r", "g", "b"])]; // fixed: the look keeps a field per channel

/// The everyday span of a number of an engine component, for a slider: the declared range of the
/// field only keeps a value sane (a capsule of a kilometre), and a value outside the span stays.
#[must_use]
pub fn field_span(component: &str, field: &str) -> Option<[f64; 2]> {
    Some(match (component, field) {
        ("CharacterController", "radius" | "half_height")
        | ("Collider", "friction")
        | ("CameraFollow", "half_life")
        | ("AudioSource" | "AudioListener", "volume")
        | ("Environment", "ambient") => [0.0, 2.0],
        ("CharacterController", "max_step" | "snap") | ("CameraShake", "amplitude") => [0.0, 1.0],
        ("CharacterController", "skin") => [0.0, 0.1],
        ("Camera", "fov_y") => [10.0, 120.0],
        ("Animator", "speed") => [-2.0, 4.0],
        ("Environment", "sun_azimuth") => [-180.0, 180.0],
        ("Environment", "sun_intensity") => [0.0, 10.0],
        ("Environment", "exposure_offset") => [-5.0, 5.0],
        _ => return None,
    })
}

/// Whether an editor shows the field `field` of the engine component `component` only among all
/// of them: what a run writes or draws from chance, and what keeps its default in most scenes.
#[must_use]
pub fn is_advanced(component: &str, field: &str) -> bool {
    matches!(
        (component, field),
        ("Animator", "pose_hash" | "time")
            | ("PathFollower", "arrived" | "blocked" | "repath_ticks")
            | ("Camera", "near" | "far" | "ortho_height")
            | ("CameraShake", "seed" | "start_tick")
            | (
                "CameraLayer",
                "view_width" | "view_height" | "view_fraction"
            )
            | (
                "RigidBody",
                "ccd"
                    | "linear_damping"
                    | "angular_damping"
                    | "can_sleep"
                    | "lock_position"
                    | "lock_rotation"
            )
            | (
                "Collider",
                "density" | "one_way_direction" | "one_way_angle"
            )
            | (
                "Joint",
                "rest_rotation" | "collide" | "motor_force" | "broken"
            )
            | (
                "CharacterController",
                "skin" | "snap" | "gravity" | "up" | "mass" | "depenetration_speed"
            )
            | ("Environment", "exposure_offset" | "tone_curve")
    )
}
