//! The `Look` component: the built-in appearance of an entity, a cuboid or a sphere of one
//! colour and size. A scene that gives only some fields keeps the defaults for the rest (the
//! renderer reads each field on its own, `atlas-scene-render`).
//!
//! In a scene document it is a struct, for example
//! `Look: { r: 0.9, g: 0.4, b: 0.2, sx: 1.0, sy: 2.0, sz: 1.0, shape: "sphere" }`.

/// The shapes of a [`Look`].
pub const LOOK_SHAPES: &[&str] = &["cuboid", "sphere"]; // fixed: the primitives the renderer draws

/// A coloured primitive. The colour channels are linear, 0 to 1; a size of 0 is drawn as 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// Red.
    pub r: f64,
    /// Green.
    pub g: f64,
    /// Blue.
    pub b: f64,
    /// Size along X, metres.
    pub sx: f64,
    /// Size along Y, metres.
    pub sy: f64,
    /// Size along Z, metres.
    pub sz: f64,
    /// `cuboid` or `sphere`.
    pub shape: String,
}
atlas_reflect::reflect!(Look: Persisted {
    r: f64 [range(0.0, 1.0), default(0.8)],
    g: f64 [range(0.0, 1.0), default(0.8)],
    b: f64 [range(0.0, 1.0), default(0.8)],
    sx: f64 [range(0.0, 1.0e6), unit("m"), default(1.0)],
    sy: f64 [range(0.0, 1.0e6), unit("m"), default(1.0)],
    sz: f64 [range(0.0, 1.0e6), unit("m"), default(1.0)],
    shape: String [default("cuboid".to_owned())]
});

impl Default for Look {
    /// A light grey unit cube (the colour the renderer gives a look with no colour fields).
    fn default() -> Self {
        Self {
            r: 0.8,
            g: 0.8,
            b: 0.8,
            sx: 1.0,
            sy: 1.0,
            sz: 1.0,
            shape: "cuboid".to_owned(),
        }
    }
}
