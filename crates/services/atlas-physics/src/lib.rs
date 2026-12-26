//! Atlas physics: the `PhysicsBackend` interface (trait v0), the fixed-step driver, the
//! character controller on the trait's casts and, behind the `rapier` feature, the Rapier
//! backend (ADR 0043) and, behind the `own` feature, the first slice of our own (ADR 0015).
//!
//! While the Rapier backend runs, its queries are the one source of truth for rigid-body
//! entities: nothing else answers "what does this ray hit" for them.

use atlas_core::{err, Result};

mod backend;
mod breaking;
mod controller;
pub mod errors;
mod fixed_step;
#[cfg(test)]
mod fixed_step_tests;
#[cfg(feature = "own")]
pub mod own;
#[cfg(any(feature = "rapier", feature = "rapier-f32"))]
pub mod rapier;
mod types;

/// The layer response of `atlas-collision`: physics layers use the same model.
pub use atlas_collision::{Response, ResponseMatrix};
pub use backend::PhysicsBackend;
pub use breaking::broken_joints;
pub use controller::{
    CharacterController, CharacterMove, CharacterPush, CharacterSettings, CharacterState, Ground,
};
pub use fixed_step::{Advance, FixedStep, FrameReport};
pub use types::{
    Axes, BodyDesc, BodyId, BodyKind, BodyLoad, BodyState, BoxPart, BrokenJoint, Capabilities,
    ColliderDesc, CombineRule, ContactEvent, ContactImpulse, ContactPhase, ContactSample,
    JointDesc, JointId, JointImpulse, JointKind, Limits, Mass, MassProperties, Material, Motor,
    OneWay, OneWayQuery, PhysicsSettings, PhysicsState, QueryFilter, RayHit, Shape, ShapeHit,
    SolverSettings, StepReport, TeleportVelocity,
};

/// The names `physics.backend` may take in this build, the default one first: a project chooses
/// among the backends its engine was built with.
#[must_use]
pub fn backends() -> Vec<&'static str> {
    vec![
        #[cfg(any(feature = "rapier", feature = "rapier-f32"))]
        "rapier",
        #[cfg(feature = "own")]
        own::NAME,
    ]
}

/// A new, empty world of the backend called `name`, stepped on one thread.
///
/// # Errors
/// `ATL-PHYS-0006` for a name that is not a backend of this build, naming those that are;
/// `ATL-PHYS-0002` for bad settings.
pub fn new_backend(name: &str, settings: PhysicsSettings) -> Result<Box<dyn PhysicsBackend>> {
    match name {
        #[cfg(any(feature = "rapier", feature = "rapier-f32"))]
        "rapier" => Ok(Box::new(rapier::RapierBackend::new(settings)?)),
        #[cfg(feature = "own")]
        own::NAME => Ok(Box::new(own::OwnBackend::new(settings)?)),
        _ => {
            settings.validate()?;
            Err(err!(
                errors::UNKNOWN_NAME,
                name = name,
                what = "physics backend of this build",
                known = backends().join(", ")
            ))
        }
    }
}
