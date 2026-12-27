//! The GPU side of the precision rule: the GPU is always `f32`, whatever `Real` is. [`ToGpu`]
//! turns a [`crate::Vec3`] or [`crate::Mat4`] into its `f32` form with the same code in an f64
//! and an f32 build, so a renderer never calls a conversion that exists in one precision only
//! (`as_vec3` is a method of the f64 types alone: L-runtime-53).

/// A value of the engine's precision as the GPU's `f32` value. Pass camera-relative values: the
/// conversion rounds each component to the nearest `f32`.
pub trait ToGpu {
    /// The `f32` type the GPU takes.
    type Gpu;
    /// The value rounded to `f32` (the value itself when it is `f32` already).
    #[must_use]
    fn to_gpu(self) -> Self::Gpu;
}

impl ToGpu for glam::DVec3 {
    type Gpu = glam::Vec3;
    fn to_gpu(self) -> glam::Vec3 {
        self.as_vec3()
    }
}

impl ToGpu for glam::Vec3 {
    type Gpu = glam::Vec3;
    fn to_gpu(self) -> glam::Vec3 {
        self
    }
}

impl ToGpu for glam::DMat4 {
    type Gpu = glam::Mat4;
    fn to_gpu(self) -> glam::Mat4 {
        self.as_mat4()
    }
}

impl ToGpu for glam::Mat4 {
    type Gpu = glam::Mat4;
    fn to_gpu(self) -> glam::Mat4 {
        self
    }
}
