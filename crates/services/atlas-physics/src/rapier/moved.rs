//! The bodies that may have moved since the caller last asked (MV-5): one bit for each place of
//! Rapier's body set, so a body is told once, in the order of the places, however many steps or
//! calls marked it and whatever order the islands hold it in.
//!
//! A step moves only the bodies of Rapier's active set (its solver and its last pass over the
//! poses walk nothing else) and the links of its multibodies, whose places it works out again
//! every step. It puts bodies to sleep before it solves, and with one CCD pass a step
//! (`max_ccd_substeps`, which this backend leaves at 1) none can wake, move and sleep in the same
//! one; the set is read before the step too, so a body that falls asleep in it is told once more.

use super::convert::body_id;
use super::rp;
use crate::BodyId;
use rp::dynamics::{RigidBodyHandle, RigidBodySet};
use rp::pipeline::PhysicsWorld;

/// The bodies to tell.
#[derive(Default)]
pub(super) struct Moved {
    /// One bit for each place of the body set.
    places: Vec<u64>,
    /// A body was marked since the last [`stirred`](Self::stirred).
    stirred: bool,
}

impl Moved {
    /// Marks one body.
    pub(super) fn mark(&mut self, body: RigidBodyHandle) {
        let (slot, _) = body.into_raw_parts();
        let (word, bit) = ((slot / u64::BITS) as usize, slot % u64::BITS);
        if word >= self.places.len() {
            self.places.resize(word + 1, 0);
        }
        if let Some(word) = self.places.get_mut(word) {
            *word |= 1 << bit;
        }
        self.stirred = true;
    }

    /// Whether a body was marked since the last call of this.
    pub(super) fn stirred(&mut self) -> bool {
        std::mem::take(&mut self.stirred)
    }

    /// Marks the bodies a step of `world` moves, or moved.
    pub(super) fn mark_awake(&mut self, world: &PhysicsWorld) {
        for body in world.islands.active_bodies() {
            self.mark(body);
        }
        for links in world.multibody_joints.multibodies() {
            for link in links.links() {
                self.mark(link.rigid_body_handle());
            }
        }
    }

    /// Marks every body (a restored world).
    pub(super) fn mark_all(&mut self, bodies: &RigidBodySet) {
        for (body, _) in bodies.iter() {
            self.mark(body);
        }
    }

    /// Adds the marked bodies to `out` and forgets them; one that left since is not told.
    pub(super) fn take(&mut self, bodies: &RigidBodySet, out: &mut Vec<BodyId>) {
        for (at, word) in (0_u32..).zip(&mut self.places) {
            let mut bits = std::mem::take(word);
            while bits != 0 {
                let slot = at * u64::BITS + bits.trailing_zeros();
                bits &= bits - 1;
                out.extend(bodies.get_unknown_gen(slot).map(|(_, body)| body_id(body)));
            }
        }
    }
}
