//! Reflection of the `atlas-math` types: `Color` (its parts are `f32`) and those in `Real`: vectors and quaternions as structs of their
//! components (`x`, `y`, `z`, `w`), matrices as structs of their columns (`x_axis`, ..).
//!
//! The components are `Real` (`f64` by default), so a value goes through [`crate::Value::Float`]
//! without loss; with `precision-f32` it widens exactly and narrows on `apply`.

use atlas_math::{Color, Mat3, Mat4, Quat, Vec2, Vec3, Vec4};

use crate::reflect;

reflect!(Color {
    r: f32,
    g: f32,
    b: f32,
    a: f32
});
reflect!(Vec2 { x: Real, y: Real });
reflect!(Vec3 {
    x: Real,
    y: Real,
    z: Real
});
reflect!(Vec4 {
    x: Real,
    y: Real,
    z: Real,
    w: Real
});
reflect!(Quat {
    x: Real,
    y: Real,
    z: Real,
    w: Real
});
reflect!(Mat3 {
    x_axis: Vec3,
    y_axis: Vec3,
    z_axis: Vec3
});
reflect!(Mat4 {
    x_axis: Vec4,
    y_axis: Vec4,
    z_axis: Vec4,
    w_axis: Vec4
});
