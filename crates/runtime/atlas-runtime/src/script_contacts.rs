//! The contacts of a run by entity (feature `physics`): the pairs of body entities that began or
//! stopped touching in the last step ([`EntityContact`], PH-4), and the index the scripts read
//! (GS-3b, [game script calls](../../../../docs/design/foundations/game-script-calls.md) section
//! 4.2): per entity, every contact of the last step from that entity's side
//! ([`ScriptContact`]), built right after each step from the backend's contact events and
//! samples, emptied by a restore and never saved.
//!
//! With the scripts (features `scripts` or `lua`) [`RunContacts`] answers the `contact_*` calls
//! of both languages from the index.

use std::collections::{BTreeMap, BTreeSet};

use atlas_ecs::Entity;
use atlas_math::{Real, Vec3};
use atlas_physics::{BodyId, ContactEvent, ContactPhase, ContactSample};

/// Two body entities that began or stopped touching or overlapping in the last step (the
/// backend's [`ContactEvent`] with entities for bodies).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityContact {
    /// The lower entity of the pair.
    pub a: Entity,
    /// The higher entity of the pair.
    pub b: Entity,
    /// Began or ended, solid or sensed.
    pub phase: ContactPhase,
}

/// Where a contact of the last step stands, from its entity's side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScriptPhase {
    /// The pair began touching or overlapping in the step.
    Began,
    /// The pair touched before the step and still does.
    Stays,
    /// The pair stopped in the step (or one of its bodies left).
    Ended,
}

/// One contact of an entity after the last step, as its scripts read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScriptContact {
    /// The other entity of the pair.
    pub other: Entity,
    /// Began, stays or ended.
    pub phase: ScriptPhase,
    /// The pair only senses (a sensor overlap: zero point, normal and impulse).
    pub sensor: bool,
    /// The world point of the contact with the largest impulse (zero when it ended).
    pub point: Vec3,
    /// The unit normal from the other entity towards this one (zero when it ended).
    pub normal: Vec3,
    /// The sum of the normal impulses of the pair in the step, N s (zero when it ended).
    pub impulse: Real,
}

/// The contacts of the last step, by entity.
pub(crate) type ByEntity = BTreeMap<Entity, Vec<ScriptContact>>;

/// The contact events by entity: the pairs of `events` whose bodies both have an entity in
/// `owners`, lower entity first, sorted.
pub(crate) fn entity_events(
    events: &[ContactEvent],
    owners: &BTreeMap<BodyId, Entity>,
) -> Vec<EntityContact> {
    let mut out: Vec<EntityContact> = events
        .iter()
        .filter_map(|event| {
            let (a, b) = (owners.get(&event.body_a)?, owners.get(&event.body_b)?);
            Some(EntityContact {
                a: *a.min(b),
                b: *a.max(b),
                phase: event.phase,
            })
        })
        .collect();
    out.sort_unstable();
    out
}

/// A pair of bodies, lower first, and whether it only senses.
type Pair = (BodyId, BodyId, bool);

/// The index of the last step: every pair of `samples` (began when `events` started it, else
/// stays), every pair `events` started without a sample (began, with zeros) and every pair
/// `events` stopped (ended, with zeros), listed for both of its entities from that entity's
/// side, each list sorted by the other entity, then began, stays, ended, then solid before
/// sensed. A pair whose body has no entity in `owners` is left out.
pub(crate) fn index(
    events: &[ContactEvent],
    samples: &[ContactSample],
    owners: &BTreeMap<BodyId, Entity>,
) -> ByEntity {
    let key = |a: BodyId, b: BodyId, sensor: bool| (a.min(b), a.max(b), sensor);
    let (mut began, mut ended) = (BTreeSet::<Pair>::new(), BTreeSet::<Pair>::new());
    for event in events {
        let (a, b) = (event.body_a, event.body_b);
        match event.phase {
            ContactPhase::Started => began.insert(key(a, b, false)),
            ContactPhase::Entered => began.insert(key(a, b, true)),
            ContactPhase::Stopped => ended.insert(key(a, b, false)),
            ContactPhase::Left => ended.insert(key(a, b, true)),
        };
    }
    let mut out = ByEntity::new();
    let mut push = |(a, b, sensor): Pair, phase, sample: Option<&ContactSample>| {
        let (Some(&ea), Some(&eb)) = (owners.get(&a), owners.get(&b)) else {
            return;
        };
        let (point, normal, impulse) = sample.map_or((Vec3::ZERO, Vec3::ZERO, 0.0), |s| {
            (s.point, s.normal, s.impulse)
        });
        // The normal runs from `a` to `b`: towards `b`'s entity, away from `a`'s.
        for (entity, other, normal) in [(ea, eb, -normal), (eb, ea, normal)] {
            out.entry(entity).or_default().push(ScriptContact {
                other,
                phase,
                sensor,
                point,
                normal,
                impulse,
            });
        }
    };
    for sample in samples {
        let phase = if began.remove(&key(sample.body_a, sample.body_b, sample.sensor)) {
            ScriptPhase::Began
        } else {
            ScriptPhase::Stays
        };
        push(
            (sample.body_a, sample.body_b, sample.sensor),
            phase,
            Some(sample),
        );
    }
    for pair in began {
        push(pair, ScriptPhase::Began, None);
    }
    for pair in ended {
        push(pair, ScriptPhase::Ended, None);
    }
    for contacts in out.values_mut() {
        contacts.sort_by_key(|c| (c.other, c.phase, c.sensor));
    }
    out
}

/// A `Real` as an `f64`: the value itself in an f64 build, widened (exactly) in an f32 one.
#[cfg(any(feature = "scripts", feature = "lua"))]
pub(crate) fn widen<T: Into<f64>>(value: T) -> f64 {
    value.into()
}

/// The contacts of a run as its `.as` and Lua scripts read them: the index of its physics world
/// (none without one), and the other entity's layers as its body was made from its components.
#[cfg(any(feature = "scripts", feature = "lua"))]
pub(crate) struct RunContacts<'a>(pub(crate) Option<&'a crate::physics::Physics>);

#[cfg(any(feature = "scripts", feature = "lua"))]
impl atlas_script_as::Contacts for RunContacts<'_> {
    fn count(&self, entity: Entity) -> usize {
        self.0.map_or(0, |p| p.script_contacts(entity).len())
    }

    fn contact(&self, entity: Entity, index: usize) -> Option<atlas_script_as::Contact> {
        let c = self.0?.script_contacts(entity).get(index)?;
        Some(atlas_script_as::Contact {
            other: c.other,
            began: c.phase == ScriptPhase::Began,
            ended: c.phase == ScriptPhase::Ended,
            sensor: c.sensor,
            point: c.point.to_array().map(widen),
            normal: c.normal.to_array().map(widen),
            impulse: widen(c.impulse),
        })
    }

    fn on_layer(&self, other: Entity, layer: &str) -> bool {
        let Some(physics) = self.0 else {
            return false;
        };
        let Ok(bits) = crate::physics::layer_mask(layer, physics.layer_names(), 0) else {
            return false;
        };
        physics
            .made(other)
            .is_some_and(|desc| desc.colliders.iter().any(|c| c.layers & bits != 0))
    }
}
