//! Atlas physics: the `PhysicsBackend` interface (trait v0), the fixed-step driver, the
//! character controller on the trait's casts and, behind the `rapier` feature, the Rapier
//! backend (ADR 0043).
//!
//! While the Rapier backend runs, its queries are the one source of truth for rigid-body
//! entities: nothing else answers "what does this ray hit" for them.

mod backend;
mod breaking;
mod controller;
pub mod errors;
mod fixed_step;
#[cfg(test)]
mod fixed_step_tests;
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
    Axes, BodyDesc, BodyId, BodyKind, BodyState, BoxPart, BrokenJoint, Capabilities, ColliderDesc,
    CombineRule, ContactEvent, ContactImpulse, ContactPhase, ContactSample, JointDesc, JointId,
    JointImpulse, JointKind, Limits, Mass, MassProperties, Material, Motor, OneWay, OneWayQuery,
    PhysicsSettings, PhysicsState, QueryFilter, RayHit, Shape, ShapeHit, SolverSettings,
    StepReport, TeleportVelocity,
};
