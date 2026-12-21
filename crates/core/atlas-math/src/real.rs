//! Scalar and type aliases for the selected precision.

#[cfg(not(feature = "precision-f32"))]
mod imp {
    /// Engine scalar (`f64` by default).
    pub type Real = f64;
    /// 2-component vector.
    pub type Vec2 = glam::DVec2;
    /// 3-component vector.
    pub type Vec3 = glam::DVec3;
    /// 4-component vector.
    pub type Vec4 = glam::DVec4;
    /// Rotation quaternion.
    pub type Quat = glam::DQuat;
    /// 3x3 matrix.
    pub type Mat3 = glam::DMat3;
    /// 4x4 matrix.
    pub type Mat4 = glam::DMat4;
}

#[cfg(feature = "precision-f32")]
mod imp {
    /// Engine scalar (`f32` with the `precision-f32` feature).
    pub type Real = f32;
    /// 2-component vector.
    pub type Vec2 = glam::Vec2;
    /// 3-component vector.
    pub type Vec3 = glam::Vec3;
    /// 4-component vector.
    pub type Vec4 = glam::Vec4;
    /// Rotation quaternion.
    pub type Quat = glam::Quat;
    /// 3x3 matrix.
    pub type Mat3 = glam::Mat3;
    /// 4x4 matrix.
    pub type Mat4 = glam::Mat4;
}

pub use imp::{Mat3, Mat4, Quat, Real, Vec2, Vec3, Vec4};
