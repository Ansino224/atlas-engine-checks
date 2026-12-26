//! Gameplay cameras as data: a [`Lens`] (perspective or orthographic) and the [`CameraState`]
//! the renderer reads; a [`FollowRig`] that follows a target with damping; a [`CameraDirector`]
//! that makes the camera with the highest priority live and blends between cameras; and a
//! seeded [`Shake`]. [`ViewFit`] says how the view follows the shape of a window (the fit of the
//! field of view, the bars outside a range of aspects) and finds a world point on the picture and
//! the ray under a pixel of it.
//!
//! Everything here is a pure function of its inputs (positions, the tick step, seeds), with no
//! clock and no platform float function, so a camera evaluated in the simulation tick is the
//! same on every machine and in a replay. The display blends two ticks for smooth motion (the
//! snapshot interpolation of `atlas-runtime`); nothing here depends on the frame rate.
//!
//! ```
//! use atlas_camera::{CameraDirector, Candidate, Follow, FollowRig, Lens};
//! use atlas_math::Vec3;
//!
//! let mut rig = FollowRig::new(Follow { offset: Vec3::new(0.0, 3.0, 6.0), half_life: 0.2 });
//! let target = Vec3::new(2.0, 0.0, 0.0);
//! rig.step(target, 1.0 / 60.0).unwrap();
//! let mut director = CameraDirector::new(0.5);
//! let live = director
//!     .update(&[Candidate { key: 1, priority: 0, state: rig.state(target, Lens::default()) }], 1.0 / 60.0)
//!     .unwrap();
//! assert_eq!(live.position, Vec3::new(2.0, 3.0, 6.0));
//! ```

mod director;
pub mod errors;
mod lens;
mod rig;
mod shake;
mod view_fit;

pub use director::{CameraDirector, Candidate};
pub use lens::{CameraState, Lens};
pub use rig::{damp, Follow, FollowRig};
pub use shake::Shake;
pub use view_fit::{FovFit, Picture, ViewFit};

#[cfg(test)]
#[path = "camera_tests.rs"]
mod tests;
#[cfg(test)]
mod view_fit_tests;
