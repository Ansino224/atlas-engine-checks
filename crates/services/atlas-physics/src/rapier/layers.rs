//! Collision layers and sensors on Rapier (tier 1, no fork).
//!
//! A collider's layers and mask become Rapier's collision groups (the same test as
//! `atlas-collision`: each belongs to a layer of the other's mask). The world's response matrix
//! takes two routes. Its solid part becomes the solver groups: a collider's filter is every
//! layer one of its own layers collides with, so the solver groups pass exactly when the matrix
//! says collide; a pair that only senses keeps its contacts (they start and stop) but the solver
//! never pushes with them, and continuous collision detection treats them as it treats sensors.
//! Its ignoring part runs in Rapier's pair filters, set on every collider only when the matrix
//! ignores some pair. The filters only read the colliders they are given: Rapier may call them
//! from worker threads, so they keep no state.
//!
//! What the backend needs to know about a collider after it is gone (a removed body still
//! reports its stopped contacts) lives in the collider's user data as a [`Tag`].

use atlas_collision::{Response, ResponseMatrix};

use super::rp;
use rp::geometry::{Collider, SolverFlags};
use rp::pipeline::{PairFilterContext, PhysicsHooks};

/// The sensor flag in a collider's user data (bits 0 to 31 are the layers).
const SENSOR_BIT: u128 = 1 << 32; // fixed: the user data layout of this backend
/// The flag of a collider whose body asked for contact events.
const ASKS_BIT: u128 = 1 << 33; // fixed: the user data layout of this backend

/// The flag of a collider whose surface is one-way or moves (`surfaces`).
const SURFACE_BIT: u128 = 1 << 34; // fixed: the user data layout of this backend

/// What the backend keeps in a collider's user data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Tag {
    /// The layers the collider belongs to.
    pub(super) layers: u32,
    /// A sensor.
    pub(super) sensor: bool,
    /// Its body asked for contact events.
    pub(super) asks: bool,
    /// Its surface is one-way or moves: `surfaces` has it.
    pub(super) surface: bool,
}

impl Tag {
    /// The user data that holds this tag.
    pub(super) fn data(self) -> u128 {
        let mut data = u128::from(self.layers);
        if self.sensor {
            data |= SENSOR_BIT;
        }
        if self.asks {
            data |= ASKS_BIT;
        }
        if self.surface {
            data |= SURFACE_BIT;
        }
        data
    }

    /// The tag of a collider this backend made.
    pub(super) fn of(collider: &Collider) -> Self {
        let data = collider.user_data;
        Self {
            layers: u32::try_from(data & u128::from(u32::MAX)).unwrap_or(0),
            sensor: data & SENSOR_BIT != 0,
            asks: data & ASKS_BIT != 0,
            surface: data & SURFACE_BIT != 0,
        }
    }
}

/// Whether a pair of colliders only senses each other: one is a sensor, or the matrix says
/// their layers sense.
pub(super) fn sensed(matrix: &ResponseMatrix, a: Tag, b: Tag) -> bool {
    a.sensor || b.sensor || matrix.response(a.layers, b.layers) == Response::Sense
}

/// Whether any pair of layers of the matrix answers `response`.
pub(super) fn any(matrix: &ResponseMatrix, response: Response) -> bool {
    (0..32).any(|a| (0..32).any(|b| matrix.get(a, b) == response))
}

/// For each layer, the layers it collides with (bit `j` of entry `i`).
pub(super) fn collide_rows(matrix: &ResponseMatrix) -> [u32; 32] {
    let mut rows = [0_u32; 32];
    for (a, row) in (0_u32..).zip(rows.iter_mut()) {
        for b in 0..32 {
            if matrix.get(a, b) == Response::Collide {
                *row |= 1 << b;
            }
        }
    }
    rows
}

/// The layers that one of `layers` collides with: a collider's solver-group filter.
pub(super) fn collides_with(rows: &[u32; 32], layers: u32) -> u32 {
    (0_u32..)
        .zip(rows)
        .filter(|(layer, _)| layers & (1 << layer) != 0)
        .fold(0, |set, (_, row)| set | row)
}

/// Rapier's pair filters for the ignoring part of the response matrix.
pub(super) struct LayerHooks<'a>(pub(super) &'a ResponseMatrix);

impl LayerHooks<'_> {
    fn response(&self, context: &PairFilterContext<'_>) -> Response {
        let tag = |handle| context.colliders.get(handle).map(Tag::of);
        match (tag(context.collider1), tag(context.collider2)) {
            (Some(a), Some(b)) => self.0.response(a.layers, b.layers),
            _ => Response::Collide,
        }
    }
}

impl PhysicsHooks for LayerHooks<'_> {
    fn filter_contact_pair(&self, context: &PairFilterContext<'_>) -> Option<SolverFlags> {
        match self.response(context) {
            Response::Ignore => None,
            // The solver groups take the push away from a pair that only senses.
            Response::Sense | Response::Collide => Some(SolverFlags::default()),
        }
    }

    fn filter_intersection_pair(&self, context: &PairFilterContext<'_>) -> bool {
        self.response(context) != Response::Ignore
    }
}
