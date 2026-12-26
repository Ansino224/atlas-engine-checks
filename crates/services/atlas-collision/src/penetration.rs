//! What a hit means: surfaces, and a ray that carries power through them.
//!
//! The collision world answers "does the ray touch this collider?" ([`crate::CollisionWorld::raycast_all`]).
//! This module answers the next question, "what does the ray do about it?", with data instead of
//! code: every collider names a material, a [`SurfaceTable`] says what each material does to a
//! ray, and a ray starts with some **power**. Crossing a surface costs power in proportion to the
//! thickness crossed (plus an optional fixed cost for entering); a ray that cannot pay stops
//! inside the surface, at the depth its remaining power reaches. A projectile that goes through
//! glass, is slowed by wood and is stopped by concrete, a laser that ignores curtains, a probe
//! that measures how much cover a point has: the same query with different tables.
//!
//! The model follows the smallest mechanism found in the engines studied (an integer on the ray,
//! one on the surface and one rule, in Lumberyard's `physinterface.h`) but keeps power as a real
//! number so thickness counts, which is what gameplay usually wants ([study](../../../docs/design/strategy/studies/configurable-systems-lessons.md)).

use std::collections::BTreeMap;

use atlas_math::Real;

/// What a material does to a ray that crosses it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    /// Power lost on entering, whatever the thickness.
    pub entry_loss: Real,
    /// Power lost per unit of distance travelled inside.
    pub loss_per_unit: Real,
    /// Nothing gets through, whatever its power.
    pub impenetrable: bool,
}

impl Surface {
    /// Costs nothing to cross (glass for a laser, a curtain, a trigger volume that still wants
    /// to be reported).
    pub const TRANSPARENT: Self = Self {
        entry_loss: 0.0,
        loss_per_unit: 0.0,
        impenetrable: false,
    };

    /// Stops every ray at its surface.
    pub const IMPENETRABLE: Self = Self {
        entry_loss: 0.0,
        loss_per_unit: 0.0,
        impenetrable: true,
    };

    /// A surface that costs `loss_per_unit` power for each unit of distance inside it.
    #[must_use]
    pub const fn resisting(loss_per_unit: Real) -> Self {
        Self {
            entry_loss: 0.0,
            loss_per_unit,
            impenetrable: false,
        }
    }

    /// The same surface with a fixed cost for entering.
    #[must_use]
    pub const fn with_entry_loss(mut self, entry_loss: Real) -> Self {
        self.entry_loss = entry_loss;
        self
    }

    /// The power it takes to cross `thickness` of this surface (negative or NaN thickness counts
    /// as zero). Infinite for an impenetrable surface.
    #[must_use]
    pub fn cost(&self, thickness: Real) -> Real {
        if self.impenetrable {
            return Real::INFINITY;
        }
        self.entry_loss.max(0.0) + self.loss_per_unit.max(0.0) * thickness.max(0.0)
    }
}

/// The surface of each material. A collider with a material that is not in the table gets the
/// table's **default**, which starts as impenetrable: an unknown thing stops rays rather than
/// letting them through.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceTable {
    surfaces: BTreeMap<u32, Surface>,
    default: Surface,
}

impl Default for SurfaceTable {
    fn default() -> Self {
        Self {
            surfaces: BTreeMap::new(),
            default: Surface::IMPENETRABLE,
        }
    }
}

impl SurfaceTable {
    /// An empty table whose default surface is impenetrable.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the surface of a material (a second call for the same material replaces it).
    #[must_use]
    pub fn with(mut self, material: u32, surface: Surface) -> Self {
        self.surfaces.insert(material, surface);
        self
    }

    /// Sets the surface of materials the table does not list.
    #[must_use]
    pub fn with_default(mut self, surface: Surface) -> Self {
        self.default = surface;
        self
    }

    /// The surface of a material.
    #[must_use]
    pub fn surface(&self, material: u32) -> Surface {
        self.surfaces
            .get(&material)
            .copied()
            .unwrap_or(self.default)
    }
}

/// What happened to the ray at one collider.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    /// The ray went through and kept going.
    Passed,
    /// The ray ended inside the collider after `depth` units of distance (0 when it ended at the
    /// surface).
    Stopped {
        /// Distance travelled inside before the power ran out.
        depth: Real,
    },
}

/// One collider the ray crossed or ended in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PenetrationHit {
    /// Identifier of the collider.
    pub id: u32,
    /// Distance along the ray (in units of the direction) where it entered.
    pub t_enter: Real,
    /// Distance where it left; for a ray that stopped inside, where it would have left, limited
    /// to the length of the ray.
    pub t_exit: Real,
    /// Power on arrival.
    pub power_in: Real,
    /// Power on leaving (the same as `power_in` minus the cost; for a stopped ray, what was
    /// left).
    pub power_out: Real,
    /// What the ray did.
    pub outcome: Outcome,
}

/// The path of a ray through the world.
#[derive(Clone, Debug, PartialEq)]
pub struct Penetration {
    /// Every collider reached, in order along the ray (ties by identifier), ending with the one
    /// that stopped it if any.
    pub hits: Vec<PenetrationHit>,
    /// The power the ray still has at the end of the path.
    pub power_left: Real,
}

impl Penetration {
    /// The collider that stopped the ray, if one did.
    #[must_use]
    pub fn stopped_by(&self) -> Option<u32> {
        self.hits
            .last()
            .filter(|h| matches!(h.outcome, Outcome::Stopped { .. }))
            .map(|h| h.id)
    }

    /// Whether the ray went all the way (nothing stopped it).
    #[must_use]
    pub fn went_through(&self) -> bool {
        self.stopped_by().is_none()
    }
}
