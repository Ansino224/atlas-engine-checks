//! Minimal adaptive fidelity: level of detail (LOD) by distance to the focus points.

use atlas_core::{err, Result};
use atlas_ecs::{Entity, SimLod, World};
use atlas_math::{Real, Vec3};

use crate::errors::INVALID_FIDELITY_POLICY;

/// Position of an entity in the world: the standard component read by fidelity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position(pub Vec3);

/// Marker for an entity whose level of detail never changes (for example entities the observer cares about).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pinned;

/// Assignment of levels of detail by distance, with hysteresis.
#[derive(Clone, Debug)]
pub struct FidelityPolicy {
    bands: Vec<(Real, SimLod)>,
    beyond: SimLod,
    hysteresis: Real,
}

impl FidelityPolicy {
    /// Creates a policy. `bands` gives, from smallest to largest maximum distance (inclusive),
    /// the level of each band; beyond the last one `beyond` is used. `hysteresis` is the
    /// distance margin that keeps the current level near a limit to avoid oscillation.
    ///
    /// # Errors
    /// If the distances are not positive, finite and strictly increasing, or the margin is
    /// negative.
    pub fn new(bands: Vec<(Real, SimLod)>, beyond: SimLod, hysteresis: Real) -> Result<Self> {
        let mut previous = 0.0;
        for &(max, _) in &bands {
            if !max.is_finite() || max <= previous {
                return Err(err!(
                    INVALID_FIDELITY_POLICY,
                    reason = format!("band limit {max} must be finite and greater than {previous}")
                ));
            }
            previous = max;
        }
        if !hysteresis.is_finite() || hysteresis < 0.0 {
            return Err(err!(
                INVALID_FIDELITY_POLICY,
                reason = format!("hysteresis {hysteresis} must be finite and not negative")
            ));
        }
        Ok(Self {
            bands,
            beyond,
            hysteresis,
        })
    }

    /// Returns the distance range of the band that uses `level`.
    fn range_of(&self, level: SimLod) -> Option<(Real, Real)> {
        let mut lower = 0.0;
        for &(max, band_level) in &self.bands {
            if band_level == level {
                return Some((lower, max));
            }
            lower = max;
        }
        (self.beyond == level).then_some((lower, Real::INFINITY))
    }

    /// Returns the level for a distance, taking the current level into account (hysteresis).
    #[must_use]
    pub fn level_for(&self, distance: Real, current: Option<SimLod>) -> SimLod {
        let base = self
            .bands
            .iter()
            .find(|(max, _)| distance <= *max)
            .map_or(self.beyond, |(_, level)| *level);
        if let Some(current) = current {
            if let Some((lower, upper)) = self.range_of(current) {
                if distance >= lower - self.hysteresis && distance <= upper + self.hysteresis {
                    return current;
                }
            }
        }
        base
    }
}

/// Resultado de [`update_fidelity`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FidelityReport {
    /// Entities with a position that are not pinned.
    pub examined: usize,
    /// Entities whose level changed.
    pub changed: usize,
}

/// Applies the policy to entities with an already computed distance, in **any metric**:
/// meters, graph hops, ticks until an event, social rank, and so on. The policy only sees a
/// number. Entities with [`Pinned`] and those that no longer exist are ignored; changing level
/// moves the entity with `World::set_lod` only if the level differs. It is deterministic:
/// it depends only on its inputs.
pub fn apply_fidelity(
    world: &mut World,
    policy: &FidelityPolicy,
    distances: &[(Entity, Real)],
) -> FidelityReport {
    let mut report = FidelityReport::default();
    for &(entity, distance) in distances {
        if !world.is_alive(entity) || world.contains::<Pinned>(entity) {
            continue;
        }
        report.examined += 1;
        let current = world.lod_of(entity);
        let desired = policy.level_for(distance, current);
        if current != Some(desired) && world.set_lod(entity, desired) {
            report.changed += 1;
        }
    }
    report
}

/// Spatial case of [`apply_fidelity`]: the distance from each entity with [`Position`] to the
/// nearest focus. Without foci nothing is touched.
///
/// # Errors
/// If the position query fails.
pub fn update_fidelity(
    world: &mut World,
    policy: &FidelityPolicy,
    foci: &[Vec3],
) -> Result<FidelityReport> {
    if foci.is_empty() {
        return Ok(FidelityReport::default());
    }
    let mut distances = Vec::new();
    world.for_each::<(&Position,)>(|entity, (position,)| {
        let nearest = foci
            .iter()
            .map(|f| f.distance(position.0))
            .fold(Real::INFINITY, Real::min);
        distances.push((entity, nearest));
    })?;
    Ok(apply_fidelity(world, policy, &distances))
}

#[cfg(test)]
#[path = "fidelity_tests.rs"]
mod tests;
