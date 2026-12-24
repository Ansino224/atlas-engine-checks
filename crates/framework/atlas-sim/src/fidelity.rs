//! Minimal adaptive fidelity: level of detail (LOD) by distance to the focus points.
//!
//! This module is the level arbiter, the one writer of the simulation level of an entity outside
//! a restore. Highest first: [`Pinned`] (no band moves the entity, only a request does), the bands
//! of the [`FidelityPolicy`], a request ([`request_level`]), and the level the entity has.

use std::any::{Any, TypeId};
use std::collections::BTreeMap;

use atlas_core::{err, AtlasError, Result};
use atlas_ecs::{Commands, Entity, LevelWriter, SimLod, World};
use atlas_math::{Real, Vec3};
use atlas_reflect::{Describe, Persistence, Reflect, TypeInfo, Value};

use crate::errors::INVALID_FIDELITY_POLICY;

/// Position of an entity in the world: the standard component read by fidelity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position(pub Vec3);

/// Marker for an entity whose level of detail no band changes (for example entities the observer
/// cares about); a request ([`request_level`]) still does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pinned;

/// The level a system asked for ([`request_level`]), until the next [`apply_fidelity`] takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelRequest(pub SimLod);

impl Default for LevelRequest {
    fn default() -> Self {
        Self(SimLod::Active)
    }
}

/// `reflect!` is for structs with named fields: a pin is an empty one, a request the place of its
/// level in [`SimLod::ALL`].
macro_rules! reflect_as {
    ($name:ident, |$this:ident| $to:expr, |$from:ident| $value:expr) => {
        impl Reflect for $name {
            fn to_value(&self) -> Value {
                let $this = self;
                $to
            }

            fn apply(&mut self, $from: &Value) -> Result<()> {
                let refused = || {
                    AtlasError::InvalidArgument(format!("{:?} is no {}", $from, stringify!($name)))
                };
                *self = $value.ok_or_else(refused)?;
                Ok(())
            }

            fn as_any(&self) -> &dyn Any {
                self
            }

            fn as_any_mut(&mut self) -> &mut dyn Any {
                self
            }
        }

        impl Describe for $name {
            const PERSISTENCE: Persistence = Persistence::Persisted;

            fn type_info() -> TypeInfo {
                TypeInfo::new(stringify!($name), Vec::new())
            }
        }
    };
}

reflect_as!(Pinned, |_this| Value::Struct(Vec::new()), |value| {
    matches!(value, Value::Struct(fields) if fields.is_empty()).then_some(Self)
});
reflect_as!(
    LevelRequest,
    |this| Value::UInt(this.0.index() as u64),
    |value| {
        let place = match value {
            Value::UInt(place) => usize::try_from(*place).ok(),
            _ => None,
        };
        place
            .and_then(|place| SimLod::ALL.get(place).copied())
            .map(Self)
    }
);

/// Asks the arbiter for a level: the next [`apply_fidelity`] takes the request, once. The last
/// request of an entity counts. It wins if the entity is [`Pinned`], if no distance is given for
/// it, or if the band of that level holds at its distance within the hysteresis margin; a request
/// that the bands contradict is dropped.
pub fn request_level(commands: &mut Commands, entity: Entity, level: SimLod) {
    commands.insert(entity, LevelRequest(level));
}

/// Takes the pending requests out of the world.
fn take_requests(world: &mut World) -> BTreeMap<Entity, SimLod> {
    let mut requests = BTreeMap::new();
    for chunk in world.chunk_views() {
        let column = chunk.column(TypeId::of::<LevelRequest>());
        if let Some(rows) = column.and_then(|c| c.downcast_ref::<Vec<LevelRequest>>()) {
            let levels = rows.iter().map(|request| request.0);
            requests.extend(chunk.entities().iter().copied().zip(levels));
        }
    }
    for &entity in requests.keys() {
        world.remove::<LevelRequest>(entity);
    }
    requests
}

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

/// Result of [`update_fidelity`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FidelityReport {
    /// Entities with a position that are not pinned.
    pub examined: usize,
    /// Entities whose level changed.
    pub changed: usize,
}

/// Applies the policy to entities with an already computed distance, in **any metric**:
/// meters, graph hops, ticks until an event, social rank, and so on. The policy only sees a
/// number. Entities with [`Pinned`] and those that no longer exist are ignored. The pending
/// requests ([`request_level`]) are taken here, under the policy. Changing level moves the entity
/// with `World::set_lod` only if the level differs. It is deterministic: it depends only on its
/// inputs. Run it once per tick, after the systems.
pub fn apply_fidelity(
    world: &mut World,
    policy: &FidelityPolicy,
    distances: &[(Entity, Real)],
) -> FidelityReport {
    let writer = LevelWriter::claim();
    let mut requests = take_requests(world);
    let mut report = FidelityReport::default();
    for &(entity, distance) in distances {
        if !world.is_alive(entity) || world.contains::<Pinned>(entity) {
            continue;
        }
        report.examined += 1;
        let current = world.lod_of(entity);
        let asked = requests.remove(&entity);
        let desired = asked
            .filter(|&level| policy.level_for(distance, asked) == level)
            .unwrap_or_else(|| policy.level_for(distance, current));
        if current != Some(desired) && world.set_lod(&writer, entity, desired) {
            report.changed += 1;
        }
    }
    // The rest: no band speaks of these entities, or they are pinned.
    for (entity, level) in requests {
        if world.lod_of(entity) != Some(level) && world.set_lod(&writer, entity, level) {
            report.changed += 1;
        }
    }
    report
}

/// Spatial case of [`apply_fidelity`]: the distance from each entity with [`Position`] to the
/// nearest focus. Without foci only the pending requests count.
///
/// # Errors
/// If the position query fails.
pub fn update_fidelity(
    world: &mut World,
    policy: &FidelityPolicy,
    foci: &[Vec3],
) -> Result<FidelityReport> {
    if foci.is_empty() {
        return Ok(apply_fidelity(world, policy, &[]));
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
