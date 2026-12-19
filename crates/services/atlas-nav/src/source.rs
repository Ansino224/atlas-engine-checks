//! What the bake asks the world: a small own trait over the collision queries, so the physics
//! backend stays the one query source and the bake runs without one in a test.

use atlas_core::Result;
use atlas_math::{Aabb, Real, Vec3};

/// An upright capsule, placed by its centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavCapsule {
    /// Half the length of the straight part (m).
    pub half_height: Real,
    /// The radius (m).
    pub radius: Real,
}

/// What a ray or a capsule going down met first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavHit {
    /// How far down it went (m); 0 when it started inside something.
    pub distance: Real,
    /// The contact point.
    pub point: Vec3,
    /// The unit normal there, pointing out of what was met.
    pub normal: Vec3,
}

/// The colliders a grid is baked from. Every query sees only the colliders on at least one of
/// the `layers` (a bit mask), and the same query always gives the same answer, whatever thread
/// asks: the bake runs its rows in parallel.
pub trait NavSource: Sync {
    /// The first thing straight below `from`, at most `max_distance` away.
    ///
    /// # Errors
    /// What the world's query refuses; the bake ends with it.
    fn ray_down(&self, from: Vec3, max_distance: Real, layers: u32) -> Result<Option<NavHit>>;

    /// Whether the capsule centred at `at` overlaps anything.
    ///
    /// # Errors
    /// What the world's query refuses; the bake ends with it.
    fn capsule_overlaps(&self, capsule: NavCapsule, at: Vec3, layers: u32) -> Result<bool>;

    /// The first thing the capsule meets when it goes straight down from `from` (where it
    /// overlaps nothing) by at most `max_distance`.
    ///
    /// # Errors
    /// What the world's query refuses; the bake ends with it.
    fn capsule_down(
        &self,
        capsule: NavCapsule,
        from: Vec3,
        max_distance: Real,
        layers: u32,
    ) -> Result<Option<NavHit>>;

    /// The height of the ground when `capsule` stands on the same level ground wherever its
    /// centre is over `area`, seen from above; the height of `area` is where the ground is
    /// looked for (from its top down, as [`Self::ray_down`] does). `None` means "I do not
    /// know": the bake then tests the place point by point, so a source that cannot tell keeps
    /// this answer.
    ///
    /// A height is a promise: every ray down over the area meets one unturned level face at
    /// exactly that height (the bits the ray gives), and nothing else comes into the space of
    /// the capsule, or between the ground and the top of the area.
    ///
    /// # Errors
    /// What the world's query refuses; the bake ends with it.
    fn level_ground(
        &self,
        _area: Aabb,
        _capsule: NavCapsule,
        _layers: u32,
    ) -> Result<Option<Real>> {
        Ok(None)
    }
}
