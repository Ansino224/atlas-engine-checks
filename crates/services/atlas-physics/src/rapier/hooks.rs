//! The hooks of one step: the layer filters, the surfaces that are one-way or move, and the
//! push of a deep contact at one point.

use atlas_math::Real;

use super::layers::LayerHooks;
use super::rp;
use super::surfaces::{self, Surfaces};
use rp::geometry::{SolverContact, SolverFlags};
use rp::pipeline::{ContactModificationContext, PairFilterContext, PhysicsHooks};

/// What a step asks of every pair of colliders.
pub(super) struct StepHooks<'a> {
    pub(super) layers: LayerHooks<'a>,
    /// `SolverSettings::deep_contact`.
    pub(super) deep: Option<Real>,
    pub(super) surfaces: &'a Surfaces,
    /// The step (s).
    pub(super) dt: Real,
}

impl PhysicsHooks for StepHooks<'_> {
    fn filter_contact_pair(&self, context: &PairFilterContext<'_>) -> Option<SolverFlags> {
        self.layers.filter_contact_pair(context)
    }

    fn filter_intersection_pair(&self, context: &PairFilterContext<'_>) -> bool {
        self.layers.filter_intersection_pair(context)
    }

    /// The surfaces first ([`surfaces::apply`]): a one-way collider may let the contact through.
    ///
    /// A manifold deeper than `deep` becomes one contact at the middle of its points, as deep
    /// as its deepest. Rapier solves the points of a manifold one after the other; when every
    /// point is deeper than its push can correct in a step, each asks for the same capped
    /// speed, the first one solved turns the body, and nothing turns it back until it is out:
    /// a cube spawned half inside the floor tipped 9 degrees while it rose and slid 15 cm.
    /// One point under the middle pushes straight; the whole manifold returns once it is
    /// shallower than `deep`.
    fn modify_solver_contacts(&self, context: &mut ContactModificationContext<'_>) {
        surfaces::apply(self.surfaces, self.dt, context);
        let (Some(deep), Some(manifold)) = (self.deep, context.rigid_mut()) else {
            return;
        };
        let contacts = &mut *manifold.solver_contacts;
        let deepest = contacts.iter().map(|c| c.dist).fold(0.0, Real::min);
        if contacts.len() < 2 || deepest >= -deep {
            return;
        }
        let count = contacts.len() as Real;
        let middle = |anchor: fn(&SolverContact) -> rp::math::Vector| {
            contacts
                .iter()
                .map(anchor)
                .fold(rp::math::Vector::ZERO, |sum, a| sum + a)
                / count
        };
        let (anchor1, anchor2) = (middle(|c| c.anchor1), middle(|c| c.anchor2));
        contacts.truncate(1);
        if let Some(one) = contacts.first_mut() {
            one.anchor1 = anchor1;
            one.anchor2 = anchor2;
            one.dist = deepest;
        }
    }
}
