//! The `Light` component: a point or spot light placed by its entity (slice LG-1 of
//! shadows-and-global-lighting). The light sits at the entity's world position; a spot points
//! along the entity's `-Z` axis (where a camera looks). The scene's `Environment` keeps the sun,
//! the directional light; this component is for local lights.
//!
//! In a scene document it is a struct, for example
//! `Light: { kind: "spot", color: [1, 0.9, 0.8], intensity: 1000, range: 10, inner_angle: 20,
//! outer_angle: 30 }`.

/// A point or spot light. Colours are linear `r g b`.
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    /// `point` (every direction) or `spot` (a cone along the entity's `-Z`).
    pub kind: String,
    /// The colour of the light.
    pub color: Vec<f32>,
    /// Luminous intensity, candela (a 100 W bulb is about 135).
    pub intensity: f32,
    /// The distance, metres, where the light ends.
    pub range: f32,
    /// Half angle, degrees, of a spot's full-strength cone.
    pub inner_angle: f32,
    /// Half angle, degrees, where a spot's light ends (at least `inner_angle`, below 90).
    pub outer_angle: f32,
}
atlas_reflect::reflect!(Light: Persisted {
    kind: String [default("point".to_owned())],
    color: Vec<f32> [default(vec![1.0, 1.0, 1.0])],
    intensity: f32 [range(0.0, 1.0e6), step(1.0), unit("cd"), default(1000.0)],
    range: f32 [range(0.0, 1.0e4), step(0.1), unit("m"), default(10.0)],
    inner_angle: f32 [range(0.0, 89.9), step(0.5), unit("deg"), default(30.0)],
    outer_angle: f32 [range(0.0, 89.9), step(0.5), unit("deg"), default(45.0)]
});

impl Default for Light {
    /// A white point light of 1000 candela reaching 10 metres; as a spot, a 30 degree cone that
    /// fades out to 45 degrees.
    fn default() -> Self {
        Self {
            kind: "point".to_owned(),
            color: vec![1.0, 1.0, 1.0],
            intensity: 1000.0,
            range: 10.0,
            inner_angle: 30.0,
            outer_angle: 45.0,
        }
    }
}
