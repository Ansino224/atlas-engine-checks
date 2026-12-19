//! What a step reports about touching bodies: impulse events, start and stop events, and the
//! samples of the pairs in touch (split from `types.rs`, GS-3a).

use atlas_math::{Real, Vec3};

use super::BodyId;

/// A contact whose impulse reached a body's threshold during the last step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactImpulse {
    /// The lower body id of the pair.
    pub body_a: BodyId,
    /// The higher body id of the pair.
    pub body_b: BodyId,
    /// Sum of the impulse magnitudes of the contact points (N s).
    pub impulse: Real,
    /// Direction of the strongest contact point's impulse.
    pub direction: Vec3,
}

/// Whether a touching or overlapping pair of bodies began or ended during a step.
///
/// A pair counts as one however many of its colliders touch: it starts when the first pair
/// of colliders touches and stops when the last one lets go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContactPhase {
    /// The pair touches (solid contact) after the step and did not before it.
    Started,
    /// The pair touched before the step and does not after it (or one body was removed).
    Stopped,
    /// A sensor of one body (or a collider on a layer that only senses the other's) overlaps
    /// the other body after the step and did not before it.
    Entered,
    /// That overlap ended (or one body was removed).
    Left,
}

/// A pair of bodies that began or stopped touching or overlapping during the last step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContactEvent {
    /// The lower body id of the pair.
    pub body_a: BodyId,
    /// The higher body id of the pair.
    pub body_b: BodyId,
    /// Began or ended.
    pub phase: ContactPhase,
}

/// A pair of bodies that touches or overlaps after the last step, with where and how hard.
/// A sensor overlap has `sensor` true and a zero point, normal and impulse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactSample {
    /// The lower body id of the pair.
    pub body_a: BodyId,
    /// The higher body id of the pair.
    pub body_b: BodyId,
    /// The pair only senses (a sensor, or layers that only sense).
    pub sensor: bool,
    /// World point of the contact with the largest impulse (the deepest when none pushed).
    pub point: Vec3,
    /// Unit normal from `body_a` towards `body_b`.
    pub normal: Vec3,
    /// Sum of the normal impulses of every contact point of the pair in the step (N s).
    pub impulse: Real,
}
