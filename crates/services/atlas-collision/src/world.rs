//! Collision world: colliders, simulation step, contacts, sensors and queries.

use std::collections::{HashMap, VecDeque}; // api-style: allow(hash) key lookups only, never iterated

use atlas_core::{err, Result};
use atlas_jobs::JobSystem;
use atlas_math::Real;
use atlas_spatial::{BoxN, Bvh};

use crate::broadphase::{BroadphaseScratch, PairCache};
use crate::errors::{DUPLICATE_ID, INVALID_COLLIDER, INVALID_ROTATION};
use crate::settings::CollisionSettings;
use rays::RayList;

use crate::{contact_posed, Broadphase, Collider, Contact, Response, ResponseMatrix, Rotation};

/// Solid contact between two colliders, with `a` lower than `b` by identifier.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactPair<const D: usize> {
    /// Identifier of the first collider (the lower one).
    pub a: u32,
    /// Identifier of the second collider.
    pub b: u32,
    /// Contact: the normal points from `a` towards `b`.
    pub contact: Contact<D>,
}

/// Kind of sensor event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensorEventKind {
    /// Something started overlapping the sensor.
    Enter,
    /// Something stopped overlapping the sensor (or disappeared).
    Exit,
}

/// Event of a sensor with respect to another collider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SensorEvent {
    /// Enter or exit.
    pub kind: SensorEventKind,
    /// Identifier of the sensor.
    pub sensor: u32,
    /// Identifier of the other collider.
    pub other: u32,
}

/// Which colliders queries see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryFilter {
    /// Only colliders on at least one of these layers are considered.
    pub mask: u32,
    /// If `false` (the default), sensors do not count.
    pub sensors: bool,
}

impl Default for QueryFilter {
    fn default() -> Self {
        Self {
            mask: u32::MAX,
            sensors: false,
        }
    }
}

impl QueryFilter {
    pub(crate) fn allows<const D: usize>(self, c: &Collider<D>) -> bool {
        self.sees(c.layers, c.sensor)
    }

    /// Whether it lets a collider of these layers through.
    pub(crate) fn sees(self, layers: u32, sensor: bool) -> bool {
        layers & self.mask != 0 && (self.sensors || !sensor)
    }
}

/// Colliders per work chunk in batched queries.
// tunable: collision.grain.query (planned)
pub(crate) const QUERY_GRAIN: usize = 1024;
/// Pairs per work chunk in the narrowphase.
// tunable: collision.grain.pairs (planned)
const PAIR_GRAIN: usize = 512;
/// Consecutive refits of the structure before rebuilding it (a refit degrades its quality if
/// colliders move a lot).
// tunable: collision.max_refits
pub(crate) const MAX_REFITS: u32 = 64;

/// Collision world in `D` dimensions.
///
/// Each [`CollisionWorld::step`] recomputes the candidate pairs (broadphase), the contacts and
/// the sensor events (narrowphase) and rebuilds the structure used by queries. The whole result
/// is sorted by identifiers and is the same with any number of threads. Between steps, changes
/// (add, remove, move) mark the structure as stale: queries remain correct (they walk all
/// colliders) until the next `step` or `refresh`.
pub struct CollisionWorld<const D: usize> {
    broadphase: Broadphase,
    colliders: Vec<Collider<D>>,
    slot_of: HashMap<u32, usize>,
    contacts: Vec<ContactPair<D>>,
    sensor_overlaps: Vec<(u32, u32)>,
    events: Vec<SensorEvent>,
    accel: Option<Bvh<D>>,
    /// What rays read of the colliders, in the order of `accel`.
    ray_list: RayList<D>,
    stale: bool,
    /// `colliders` is sorted by identifier (the position in the list is the id's rank).
    sorted: bool,
    /// Something was added or removed since the last structure: it must be rebuilt, not refit.
    topology_changed: bool,
    refits: u32,
    /// Refits allowed in a row before the structure is rebuilt.
    max_refits: u32,
    /// Per-tick snapshots of the world, from oldest to newest.
    history: VecDeque<(u64, Vec<Collider<D>>)>,
    history_capacity: usize,
    /// Buffers of the broadphase, reused from one step to the next.
    scratch: BroadphaseScratch<D>,
    /// Candidate pairs reused from step to step while colliders stay near where they were.
    pair_cache: PairCache<D>,
    /// What each pair of layers does (pairs that ignore each other never reach the narrowphase).
    response: ResponseMatrix,
}

impl<const D: usize> CollisionWorld<D> {
    /// Creates an empty world with the chosen broadphase.
    #[must_use]
    pub fn new(broadphase: Broadphase) -> Self {
        Self {
            broadphase,
            colliders: Vec::new(),
            slot_of: HashMap::new(),
            contacts: Vec::new(),
            sensor_overlaps: Vec::new(),
            events: Vec::new(),
            accel: None,
            ray_list: RayList::default(),
            stale: false,
            sorted: true,
            topology_changed: true,
            refits: 0,
            max_refits: MAX_REFITS,
            history: VecDeque::new(),
            history_capacity: 0,
            scratch: BroadphaseScratch::new(),
            pair_cache: PairCache::new(),
            response: ResponseMatrix::new(),
        }
    }

    /// Creates an empty world configured by `settings`.
    #[must_use]
    pub fn with_settings(settings: &CollisionSettings) -> Self {
        let mut world = Self::new(settings.broadphase);
        world.configure(settings);
        world
    }

    /// Applies `settings` to the world (everything but colliders is replaced). Changing the
    /// broadphase or the margin tuning makes the next step recompute its candidate pairs; the
    /// contacts and the query results are the same under any settings that only tune cost.
    pub fn configure(&mut self, settings: &CollisionSettings) {
        if self.broadphase != settings.broadphase {
            self.broadphase = settings.broadphase;
            self.pair_cache.invalidate();
        }
        self.pair_cache
            .set_margin_tuning(settings.margin_steps, settings.max_margin);
        self.pair_cache.set_enabled(settings.pair_reuse);
        self.max_refits = settings.max_refits;
        self.set_history_capacity(settings.history_capacity);
        if self.response != settings.response {
            // The cached pairs were filtered by the old table.
            self.response = settings.response;
            self.pair_cache.invalidate();
        }
    }

    /// Refits done since the structure was last rebuilt (tests of the refit limit).
    #[cfg(test)]
    pub(crate) fn refit_count(&self) -> u32 {
        self.refits
    }

    /// Turns the reuse of candidate pairs between steps on or off (on by default). With it on,
    /// the broadphase is rebuilt only when some collider has moved farther than a margin from
    /// where the last rebuild saw it, which makes steps of slowly moving worlds much cheaper;
    /// the results are the same either way (tests compare both). Turn it off to measure the
    /// full broadphase or to rule the cache out when debugging.
    pub fn set_pair_reuse(&mut self, enabled: bool) {
        self.pair_cache.set_enabled(enabled);
    }

    /// How many times the broadphase has been computed from scratch (a step that reused the
    /// pairs of an earlier one does not count).
    #[must_use]
    pub fn broadphase_rebuilds(&self) -> u64 {
        self.pair_cache.rebuilds()
    }

    /// Enables history for rewinding: keeps the last `capacity` snapshots requested through
    /// [`CollisionWorld::record_history`]. With 0 it is turned off and what was stored is cleared.
    pub fn set_history_capacity(&mut self, capacity: usize) {
        self.history_capacity = capacity;
        while self.history.len() > capacity {
            self.history.pop_front();
        }
    }

    /// Stores a snapshot of the world (shapes, positions and layers) at the given tick; recording
    /// the same tick again replaces it. Does nothing if history is off. Each snapshot costs a
    /// copy of the colliders: use it in a world of colliders that will be rewound (for example,
    /// hitboxes of moving agents), not in a world with millions.
    pub fn record_history(&mut self, tick: u64) {
        if self.history_capacity == 0 {
            return;
        }
        if let Some(entry) = self.history.iter_mut().find(|(t, _)| *t == tick) {
            entry.1.clone_from(&self.colliders);
            return;
        }
        if self.history.len() == self.history_capacity {
            self.history.pop_front();
        }
        self.history.push_back((tick, self.colliders.clone()));
    }

    /// Ticks with a snapshot, from oldest to newest.
    #[must_use]
    pub fn history_ticks(&self) -> Vec<u64> {
        self.history.iter().map(|(tick, _)| *tick).collect()
    }

    /// Returns the world as it was at that tick (including colliders removed later and without
    /// those added afterwards), or `None` if there is no snapshot for that tick. The original
    /// does not change. Queries on the returned world are exact; call `refresh` on it if you
    /// will run many.
    #[must_use]
    pub fn rewound(&self, tick: u64) -> Option<Self> {
        let (_, colliders) = self.history.iter().find(|(t, _)| *t == tick)?;
        let mut world = Self::new(self.broadphase);
        world.response = self.response;
        world.colliders.clone_from(colliders);
        for (slot, c) in world.colliders.iter().enumerate() {
            world.slot_of.insert(c.id, slot);
        }
        world.sorted = world.colliders.windows(2).all(|w| w[0].id < w[1].id);
        world.stale = true;
        world.topology_changed = true;
        Some(world)
    }

    /// Adds a collider.
    ///
    /// # Errors
    /// `ATL-COLL-0002` if the position or size is not finite, `ATL-COLL-0005` if the rotation is
    /// not orthonormal and `ATL-COLL-0001` if one with that identifier already exists.
    pub fn add(&mut self, collider: Collider<D>) -> Result<()> {
        if !collider.is_valid() {
            return Err(err!(INVALID_COLLIDER, id = collider.id));
        }
        if !collider.rotation.is_orthonormal() {
            return Err(err!(INVALID_ROTATION, id = collider.id));
        }
        if self.slot_of.contains_key(&collider.id) {
            return Err(err!(DUPLICATE_ID, id = collider.id));
        }
        if self
            .colliders
            .last()
            .is_some_and(|last| collider.id < last.id)
        {
            self.sorted = false;
        }
        self.slot_of.insert(collider.id, self.colliders.len());
        self.colliders.push(collider);
        self.stale = true;
        self.topology_changed = true;
        self.pair_cache.invalidate();
        Ok(())
    }

    /// Removes a collider; returns `false` if it did not exist.
    pub fn remove(&mut self, id: u32) -> bool {
        let Some(slot) = self.slot_of.remove(&id) else {
            return false;
        };
        self.colliders.swap_remove(slot);
        if let Some(moved) = self.colliders.get(slot) {
            self.slot_of.insert(moved.id, slot);
        }
        self.sorted = false;
        self.stale = true;
        self.topology_changed = true;
        self.pair_cache.invalidate();
        true
    }

    /// Moves a collider; returns `false` if it does not exist or if the position is not finite
    /// (it is not moved).
    pub fn set_position(&mut self, id: u32, position: [Real; D]) -> bool {
        if !position.iter().all(|p| p.is_finite()) {
            return false;
        }
        let Some(&slot) = self.slot_of.get(&id) else {
            return false;
        };
        self.colliders[slot].position = position;
        self.stale = true;
        true
    }

    /// Turns a collider; returns `false` if it does not exist or the rotation is not orthonormal
    /// (it is not turned). Its bounds change without its centre moving, so the candidate pairs
    /// of the next step are computed afresh.
    pub fn set_rotation(&mut self, id: u32, rotation: Rotation<D>) -> bool {
        if !rotation.is_orthonormal() {
            return false;
        }
        let Some(&slot) = self.slot_of.get(&id) else {
            return false;
        };
        if self.colliders[slot].rotation != rotation {
            self.colliders[slot].rotation = rotation;
            self.stale = true;
            self.pair_cache.invalidate();
        }
        true
    }

    /// Returns the collider with that identifier.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&Collider<D>> {
        self.slot_of.get(&id).map(|&slot| &self.colliders[slot])
    }

    /// Returns the number of colliders.
    #[must_use]
    pub fn len(&self) -> usize {
        self.colliders.len()
    }

    /// Returns whether there are no colliders.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.colliders.is_empty()
    }

    /// Returns whether there were changes since the last `step` or `refresh`.
    #[must_use]
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    /// Returns the solid contacts of the last `step`, sorted by `(a, b)`.
    #[must_use]
    pub fn contacts(&self) -> &[ContactPair<D>] {
        &self.contacts
    }

    /// Takes the sensor events accumulated since the last call, sorted by `(sensor, other)`
    /// within each step.
    pub fn take_events(&mut self) -> Vec<SensorEvent> {
        std::mem::take(&mut self.events)
    }

    /// Leaves the colliders sorted by identifier (so ties and pairs always come out in the same
    /// order and each one's position is its rank).
    fn ensure_sorted(&mut self) {
        if self.sorted {
            return;
        }
        self.colliders.sort_unstable_by_key(|c| c.id);
        for (slot, c) in self.colliders.iter().enumerate() {
            self.slot_of.insert(c.id, slot);
        }
        self.sorted = true;
        self.topology_changed = true;
        self.pair_cache.invalidate();
    }

    /// Rebuilds (or refits, if they only moved) the query structure without computing
    /// contacts.
    pub fn refresh(&mut self, jobs: &JobSystem) {
        atlas_profile::zone!("collision.refresh");
        self.ensure_sorted();
        self.ray_list.clear();
        if self.colliders.is_empty() {
            self.accel = None;
        } else if let (Some(bvh), false, true) = (
            self.accel.as_mut(),
            self.topology_changed,
            self.refits < self.max_refits,
        ) {
            let colliders = &self.colliders;
            bvh.refit_parallel(jobs, |slot| colliders[slot as usize].aabb());
            self.refits += 1;
        } else {
            let items: Vec<(BoxN<D>, u32)> = self
                .colliders
                .iter()
                .enumerate()
                .map(|(slot, c)| (c.aabb(), u32::try_from(slot).unwrap_or(u32::MAX)))
                .collect();
            self.accel = Some(Bvh::build_parallel(jobs, &items));
            self.refits = 0;
        }
        self.topology_changed = false;
        self.stale = false;
    }

    /// Advances one step: broadphase, narrowphase, sensor events and query structure.
    ///
    /// # Errors
    /// Reserved for future errors; it does not fail today.
    pub fn step(&mut self, jobs: &JobSystem) -> Result<()> {
        atlas_profile::zone!("collision.step");
        {
            atlas_profile::zone!("collision.sort");
            self.ensure_sorted();
        }
        let pairs = self.pair_cache.pairs_for_step(
            jobs,
            &self.colliders,
            self.broadphase,
            &self.response,
            &mut self.scratch,
        );
        let colliders = &self.colliders;
        let response = &self.response;
        let custom = !response.is_default();
        let (contacts, mut overlaps) = {
            atlas_profile::zone!("collision.narrowphase");
            jobs.parallel_reduce(
                pairs.len(),
                PAIR_GRAIN,
                (Vec::new(), Vec::new()),
                |range| {
                    let mut contacts = Vec::new();
                    let mut overlaps = Vec::new();
                    for &(sa, sb) in &pairs[range] {
                        let (a, b) = (&colliders[sa as usize], &colliders[sb as usize]);
                        let Some(found) = contact_posed(
                            &a.shape,
                            a.position,
                            &a.rotation,
                            &b.shape,
                            b.position,
                            &b.rotation,
                        ) else {
                            continue;
                        };
                        let senses =
                            custom && response.response(a.layers, b.layers) == Response::Sense;
                        if senses {
                            // A pair whose layers only sense each other: events both ways.
                            overlaps.push((a.id, b.id));
                            overlaps.push((b.id, a.id));
                        } else if a.sensor || b.sensor {
                            if a.sensor {
                                overlaps.push((a.id, b.id));
                            }
                            if b.sensor {
                                overlaps.push((b.id, a.id));
                            }
                        } else {
                            contacts.push(ContactPair {
                                a: a.id,
                                b: b.id,
                                contact: found,
                            });
                        }
                    }
                    (contacts, overlaps)
                },
                |mut x: (Vec<ContactPair<D>>, Vec<(u32, u32)>), y| {
                    x.0.extend(y.0);
                    x.1.extend(y.1);
                    x
                },
            )
        };
        {
            atlas_profile::zone!("collision.events");
            overlaps.sort_unstable();
            self.diff_sensor_events(&overlaps);
        }
        self.contacts = contacts;
        self.sensor_overlaps = overlaps;
        self.refresh(jobs);
        Ok(())
    }

    /// Compares sensor overlaps with those of the previous step and records enters and exits.
    fn diff_sensor_events(&mut self, current: &[(u32, u32)]) {
        let previous = &self.sensor_overlaps;
        let (mut i, mut j) = (0, 0);
        while i < previous.len() || j < current.len() {
            let take_previous = match (previous.get(i), current.get(j)) {
                (Some(p), Some(c)) if p == c => {
                    i += 1;
                    j += 1;
                    continue;
                }
                (Some(p), Some(c)) => p < c,
                (Some(_), None) => true,
                (None, _) => false,
            };
            if take_previous {
                let (sensor, other) = previous[i];
                self.events.push(SensorEvent {
                    kind: SensorEventKind::Exit,
                    sensor,
                    other,
                });
                i += 1;
            } else {
                let (sensor, other) = current[j];
                self.events.push(SensorEvent {
                    kind: SensorEventKind::Enter,
                    sensor,
                    other,
                });
                j += 1;
            }
        }
    }

    /// Returns the query structure if it is up to date.
    fn fresh_accel(&self) -> Option<&Bvh<D>> {
        if self.stale {
            None
        } else {
            self.accel.as_ref()
        }
    }
}

#[path = "world_query.rs"]
mod query;
#[path = "world_rays.rs"]
mod rays;

#[cfg(test)]
#[path = "world_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "world_query_tests.rs"]
mod query_tests;
