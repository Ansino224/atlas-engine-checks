//! Navigation over the scene of a run: the path followers ([`Navigation`], NAV-3) and, under
//! them (NAV-2), the static bodies as the [`NavSource`] the grid
//! bake of `atlas-nav` reads, and the settings that bake for a character.
//!
//! [`NavColliders`] holds the static bodies in a world of their own, so what moves (a crate, a
//! platform, the characters) is neither ground nor wall of a grid, whatever its layer, and the
//! bake does not depend on the tick it runs at. Make it again when a static body changed, then
//! [`rebake`](atlas_nav::rebake) the area.

use atlas_core::{err, Result};
use atlas_math::{Aabb, Quat, Real, Vec3};
use atlas_nav::{BakeSettings, NavCapsule, NavHit, NavSource};
use atlas_physics::errors::INVALID_VALUE;
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyKind, CharacterSettings, PhysicsBackend, PhysicsSettings, QueryFilter, Shape,
};

use crate::nav_grids::static_bodies;
use crate::physics::Physics;

pub use crate::nav_follow::{Navigation, NAV_SYSTEM};

/// The settings that bake `bounds` in cells of `cell_size` for the character `agent`, on every
/// layer: what the grid opens, the character controller walks.
///
/// # Errors
/// `ATL-PHYS-0002` for a setting the controller refuses, or an up that is not +Y (a grid lies
/// on the XZ plane).
pub fn agent_settings(
    bounds: Aabb,
    cell_size: Real,
    agent: &CharacterSettings,
) -> Result<BakeSettings> {
    agent.validate()?;
    if agent.up.normalize() != Vec3::Y {
        let what = "character up of a navigation grid (it must be +Y)";
        return Err(err!(INVALID_VALUE, what = what));
    }
    Ok(BakeSettings {
        agent_radius: agent.radius,
        agent_height: 2.0 * (agent.half_height + agent.radius),
        agent_skin: agent.skin,
        max_slope: agent.max_slope,
        step_height: agent.max_step,
        ..BakeSettings::new(bounds, cell_size)
    })
}

/// The static bodies of a scene, for the grid bake. Sensors do not count.
pub struct NavColliders {
    world: RapierBackend,
}

impl std::fmt::Debug for NavColliders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NavColliders").finish_non_exhaustive()
    }
}

impl NavColliders {
    /// The static bodies of `physics`, where they are now.
    ///
    /// # Errors
    /// The backend's, for a body it refuses.
    pub fn of(physics: &Physics) -> Result<Self> {
        Self::of_bodies(static_bodies(physics)?.values())
    }

    /// The static ones of `bodies`.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` for a bad description.
    pub fn new(bodies: &[BodyDesc]) -> Result<Self> {
        Self::of_bodies(bodies)
    }

    /// [`Self::new`] of any list of bodies.
    pub(crate) fn of_bodies<'a>(bodies: impl IntoIterator<Item = &'a BodyDesc>) -> Result<Self> {
        let mut world = RapierBackend::new(PhysicsSettings::default())?;
        for body in bodies.into_iter().filter(|b| b.kind == BodyKind::Static) {
            world.add_body(body)?;
        }
        // Queries see a body after the step that follows it.
        world.step()?;
        Ok(Self { world })
    }

    /// The world of the static bodies, for other queries.
    #[must_use]
    pub fn backend(&self) -> &dyn PhysicsBackend {
        &self.world
    }
}

fn on(layers: u32) -> QueryFilter {
    QueryFilter {
        mask: layers,
        ..QueryFilter::default()
    }
}

fn shape(capsule: NavCapsule) -> Shape {
    Shape::Capsule {
        half_height: capsule.half_height,
        radius: capsule.radius,
    }
}

impl NavSource for NavColliders {
    fn ray_down(&self, from: Vec3, max_distance: Real, layers: u32) -> Result<Option<NavHit>> {
        let hit = self
            .world
            .cast_ray(from, -Vec3::Y, max_distance, on(layers))?;
        Ok(hit.map(|h| NavHit {
            distance: h.distance,
            point: h.point,
            normal: h.normal,
        }))
    }

    fn capsule_overlaps(&self, capsule: NavCapsule, at: Vec3, layers: u32) -> Result<bool> {
        let found = self
            .world
            .overlap(&shape(capsule), at, Quat::IDENTITY, on(layers))?;
        Ok(!found.is_empty())
    }

    fn capsule_down(
        &self,
        capsule: NavCapsule,
        from: Vec3,
        max_distance: Real,
        layers: u32,
    ) -> Result<Option<NavHit>> {
        let hit = self.world.cast_shape(
            &shape(capsule),
            from,
            Quat::IDENTITY,
            -Vec3::Y,
            max_distance,
            on(layers),
        )?;
        Ok(hit.map(|h| NavHit {
            distance: h.distance,
            point: h.point,
            normal: h.normal,
        }))
    }
}
