//! Atlas math types: the `Real` scalar (`f64` by default), vectors, matrices and basic
//! geometry.

mod aabb;
pub mod batch;
mod color;
mod counter;
pub mod curve;
pub mod det;
pub mod fast;
#[cfg(test)]
mod fast_tests;
mod gpu;
#[cfg(test)]
mod gpu_tests;
mod hash;
#[cfg(test)]
mod oracle;
pub mod precise;
mod ray;
mod real;
mod rng;
pub mod robust;
mod rotation;
mod tolerance;
mod transform;

pub use aabb::Aabb;
pub use color::Color;
pub use counter::CounterRng;
pub use gpu::ToGpu;
pub use hash::{hash_bytes, one_nan_bits, one_nan_bits_f32, StateHasher};
pub use ray::Ray;
pub use real::{Mat3, Mat4, Quat, Real, Vec2, Vec3, Vec4};
pub use rng::{fnv1a64, Fnv1a64, Pcg32, Seed};
pub use rotation::{view_turn, Mat3Repair, QuatRepair};
pub use tolerance::{approx_eq, ulps_between, Tol};
pub use transform::Transform;

#[cfg(test)]
mod tests {
    use crate::{Real, Vec3};

    #[test]
    fn real_matches_selected_precision() {
        let size = std::mem::size_of::<Real>();
        if cfg!(feature = "precision-f32") {
            assert_eq!(size, 4);
        } else {
            assert_eq!(size, 8);
        }
        assert_eq!(std::mem::size_of::<Vec3>(), 3 * size);
    }
}
