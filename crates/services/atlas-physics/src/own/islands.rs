//! Islands and sleep: bodies that touch each other fall asleep together once all of them have been
//! still for a while, and wake together.
//!
//! What sleeps is out of the way of a step: its bodies are in arrays of their own, its colliders
//! in a collision world of their own, and its contacts, with what they carry, in its island. So a
//! step costs what is awake costs. A body that moves asks the world of the sleepers who is beside
//! it, and wakes the islands it finds before the contacts of the step are made.
//!
//! Who touches whom is worked out from the contacts at the end of a step, and only when some body
//! has been still for long enough: an island is always exactly what touches, and there is nothing
//! to keep from step to step but how long each body has been still.

use std::collections::{BTreeMap, BTreeSet};

use atlas_collision::{Broadphase, CollisionWorld, QueryFilter, Shape};
use atlas_core::Result;
use atlas_jobs::JobSystem;

use super::bodies::{steady, Dynamic, Place};
use super::contacts::{between, sort, touching, Contact, Pose};
use super::inner::{Quat, Real, Vec3};
use super::{share, OwnBackend, SMALL};
use crate::BodyKind;

/// A body all of which moves slower than this (m/s) is still.
const SLEEP_SPEED: Real = 0.05; // fixed: held by a test; a setting with PX-4

/// How long (s) every body of an island has been still when it falls asleep.
const SLEEP_TIME: Real = 0.5; // fixed: held by a test; a setting with PX-4

/// How many bodies a thread asks for the sleepers beside them at a time.
const BLOCK: usize = 128; // fixed: changes the time of a step and never its result

/// How many contacts a thread reads for the islands at a time.
const EDGES: usize = 1_024; // fixed: changes the time of a step and never its result

/// Bodies that sleep together, by slot, and the contacts between them and with what they rest on.
pub(super) struct Island {
    pub(super) bodies: Vec<u32>,
    /// In the order of [`sort`].
    pub(super) contacts: Vec<Contact>,
    /// How many pairs of colliders touch.
    pub(super) pairs: usize,
}

/// A body as it was before the solver moved it.
struct Before {
    position: Vec3,
    rest: Vec3,
    rotation: Quat,
    /// Its speed, squared.
    speed: Real,
}

/// The bodies that sleep.
pub(super) struct Islands {
    /// By a number no other island of this world has had.
    pub(super) list: BTreeMap<u64, Island>,
    next: u64,
    /// For each slot of a body that sleeps, its island.
    pub(super) of: Vec<u64>,
    /// The colliders of the sleepers.
    pub(super) collision: CollisionWorld<3>,
    /// Bodies put here by hand since the last step, whose neighbours nobody knows yet.
    put: Vec<u32>,
    /// Bodies that are not dynamic and came to a place since the last step.
    came: Vec<u32>,
    /// How many pairs of colliders touch among the sleepers and what they rest on.
    pub(super) pairs: usize,
    /// The bodies that are awake before the solver moves them, kept to reuse the memory.
    before: Vec<Before>,
    /// Of each contact of the step, kept to reuse the memory.
    edges: Vec<Edge>,
}

impl Default for Islands {
    fn default() -> Self {
        Self {
            list: BTreeMap::new(),
            next: 0,
            of: Vec::new(),
            collision: CollisionWorld::new(Broadphase::Bvh),
            put: Vec::new(),
            came: Vec::new(),
            pairs: 0,
            before: Vec::new(),
            edges: Vec::new(),
        }
    }
}

/// How far a body with a part of this shape at each of these places reaches from its centre.
pub(super) fn reach(shape: &Shape<3>, poses: &[Pose]) -> Real {
    let part = match *shape {
        Shape::Box { half } => Vec3::from_array(half).length(),
        Shape::Ball { radius } => radius,
        Shape::Capsule {
            half_height,
            radius,
        } => half_height + radius,
    };
    let levers = poses.iter().map(|(lever, _)| lever.length());
    part + levers.fold(0.0, Real::max)
}

impl Islands {
    pub(super) fn count(&self) -> usize {
        self.list.len()
    }

    /// How many parts of bodies sleep.
    pub(super) fn parts(&self) -> usize {
        self.collision.len()
    }

    /// The contacts of the sleepers, island after island.
    pub(super) fn contacts(&self) -> impl Iterator<Item = &Contact> {
        self.list.values().flat_map(|island| &island.contacts)
    }

    /// Notes that a body fell asleep by hand: the next step finds what it touches.
    pub(super) fn put(&mut self, slot: u32) {
        self.put.push(slot);
    }

    /// Notes that a body that is not dynamic is at a new place: the next step wakes what sleeps
    /// there.
    pub(super) fn came(&mut self, slot: u32) {
        self.came.push(slot);
    }

    /// Notes where the bodies are before the solver moves them.
    pub(super) fn watch(&mut self, awake: &Dynamic) {
        self.before.clear();
        let places = awake.common.position.iter().zip(&awake.common.rotation);
        let motions = awake.rest.iter().zip(&awake.linear);
        self.before.extend(
            places
                .zip(motions)
                .map(|((position, rotation), (rest, linear))| Before {
                    position: *position,
                    rest: *rest,
                    rotation: *rotation,
                    speed: linear.length_squared(),
                }),
        );
    }

    /// Counts for how long each body has been still. What it moved in the step counts beside its
    /// speed: the solver pushes an overlap apart and leaves no speed behind.
    pub(super) fn time(&self, awake: &mut Dynamic, dt: Real) {
        for (index, before) in self.before.iter().enumerate() {
            let reach = awake.reach[index];
            let place = awake.common.position[index] - before.position;
            let moved = (place + (awake.rest[index] - before.rest)).length();
            let turn = awake.common.rotation[index] * before.rotation.conjugate();
            // Twice the sine of half the angle: the angle, for the small ones that matter.
            let turned = 2.0 * turn.xyz().length();
            let linear = awake.linear[index].length();
            let speed = linear + reach * awake.angular[index].length();
            let went = (moved + reach * turned) / dt;
            if let Some(still) = &mut awake.still[index] {
                let slow = speed < SLEEP_SPEED && went < SLEEP_SPEED;
                *still = if slow { still.saturating_add(1) } else { 0 };
            }
        }
    }

    /// Makes one island of two, with this contact between them.
    fn join(&mut self, a: u32, b: u32) {
        let [mut kept, mut gone] = [a, b].map(|slot| self.of[slot as usize]);
        let size = |id| self.list.get(&id).map_or(0, |island| island.bodies.len());
        if size(kept) < size(gone) {
            std::mem::swap(&mut kept, &mut gone);
        }
        if kept == gone {
            return;
        }
        let Some(gone) = self.list.remove(&gone) else {
            return;
        };
        for slot in &gone.bodies {
            self.of[*slot as usize] = kept;
        }
        if let Some(island) = self.list.get_mut(&kept) {
            island.bodies.extend(gone.bodies);
            island.contacts.extend(gone.contacts);
            island.pairs += gone.pairs;
        }
    }
}

/// The groups of what is linked: for each place, the lowest one it is linked with.
pub(super) struct Groups(Vec<u32>);

impl Groups {
    pub(super) fn new(count: usize) -> Self {
        Self((0..count as u32).collect())
    }

    /// The lowest place of the group of one. It walks, so no chain is too long for it.
    pub(super) fn of(&mut self, mut place: usize) -> usize {
        while self.0[place] as usize != place {
            let above = self.0[place] as usize;
            self.0[place] = self.0[above];
            place = self.0[place] as usize;
        }
        place
    }

    pub(super) fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.of(a), self.of(b));
        self.0[a.max(b)] = a.min(b) as u32;
    }
}

/// What the islands need of a contact. The contacts are large and many, so each is read once.
#[derive(Clone, Copy, Default)]
pub(super) struct Edge {
    /// The places of its two bodies among the dynamic ones that are awake.
    ends: [Option<u32>; 2],
    touches: bool,
    /// One of the two is a body the caller moves, on its way.
    driven: bool,
    /// The contact before it is of the same two colliders.
    again: bool,
}

impl OwnBackend {
    /// Reads what the islands need of the contacts of the step, on the threads of `jobs`, and
    /// counts the pairs of colliders that touch, those of the sleepers too.
    pub(super) fn survey(&mut self, jobs: Option<&JobSystem>) -> usize {
        let (bodies, contacts) = (&self.bodies, &self.contacts.list);
        let edges = &mut self.islands.edges;
        edges.resize(contacts.len(), Edge::default());
        let mut blocks: Vec<_> = (0..).step_by(EDGES).zip(edges.chunks_mut(EDGES)).collect();
        share(jobs, &mut blocks, |(first, edges)| {
            for (index, edge) in (*first..).zip(edges.iter_mut()) {
                let contact: &Contact = &contacts[index];
                let (a, b) = contact.pair;
                let places = [a, b].map(|slot| bodies.at(slot));
                let moves = |place: Place| place.kind == BodyKind::Dynamic;
                let end = |place: Option<Place>| Some(place.filter(|p| moves(*p))?.index as u32);
                *edge = Edge {
                    ends: places.map(end),
                    touches: contact.touches(),
                    driven: places.iter().flatten().any(|place| bodies.drives(*place)),
                    again: index > 0 && contact.of_the_colliders_of(&contacts[index - 1]),
                };
            }
        });
        let pairs = edges.chunk_by(|_, next| next.again);
        let touching = pairs.filter(|edges| edges.iter().any(|edge| edge.touches));
        touching.count() + self.islands.pairs
    }

    /// Lays the islands down whose bodies have all been still for long enough. One that touches
    /// a body the caller moves stays awake, and so does a body that nothing holds and that gains
    /// speed: it falls, however slowly.
    pub(super) fn settle(&mut self) -> Result<()> {
        // A body that arrives somewhere is there for the first time in the next step.
        self.islands.came.extend(self.bodies.driven());
        let long = (SLEEP_TIME / self.settings.dt).ceil() as u32;
        let ready = |still: &Option<u32>| still.is_some_and(|steps| steps >= long);
        let awake = &self.bodies.dynamic;
        if !awake.still.iter().any(ready) {
            return Ok(());
        }
        let mut groups = Groups::new(awake.len());
        let mut restless: Vec<bool> = awake.still.iter().map(|still| !ready(still)).collect();
        let mut held = vec![false; awake.len()];
        for edge in &self.islands.edges {
            if let [Some(a), Some(b)] = edge.ends {
                groups.join(a as usize, b as usize);
            }
            for end in edge.ends.into_iter().flatten() {
                held[end as usize] |= edge.touches;
                restless[end as usize] |= edge.driven;
            }
        }
        for (index, before) in self.islands.before.iter().enumerate() {
            let falls = !held[index] && awake.linear[index].length_squared() > before.speed;
            let group = groups.of(index);
            restless[group] |= restless[index] || falls;
        }
        if !(0..awake.len()).any(|index| groups.of(index) == index && !restless[index]) {
            return Ok(());
        }
        // The bodies and the contacts of each group, those of one that stays awake left empty.
        // The contacts are large, so they are counted before they are moved, once.
        let mut sizes = vec![(0_usize, 0_usize); awake.len()];
        for index in 0..awake.len() {
            sizes[groups.of(index)].0 += 1;
        }
        let mut group = |edge: &Edge| {
            let [a, b] = edge.ends;
            Some(groups.of(a.or(b)? as usize)).filter(|group| !restless[*group])
        };
        let of: Vec<Option<usize>> = self.islands.edges.iter().map(&mut group).collect();
        for group in of.iter().flatten() {
            sizes[*group].1 += 1;
        }
        let mut tired: Vec<(Vec<u32>, Vec<Contact>)> = sizes
            .into_iter()
            .zip(&restless)
            .map(|((bodies, contacts), restless)| {
                let (bodies, contacts) = if *restless {
                    (0, 0)
                } else {
                    (bodies, contacts)
                };
                (Vec::with_capacity(bodies), Vec::with_capacity(contacts))
            })
            .collect();
        for (index, slot) in awake.common.slot.iter().enumerate() {
            let group = groups.of(index);
            if !restless[group] {
                tired[group].0.push(*slot);
            }
        }
        if of.iter().all(|group| group.is_some() && *group == of[0]) {
            // All that touches is one island, so nothing has to be copied.
            if let Some(group) = of.first().copied().flatten() {
                tired[group].1 = std::mem::take(&mut self.contacts.list);
            }
        } else {
            let mut of = of.into_iter();
            self.contacts.list.retain(|contact| {
                let group = of.next().flatten();
                if let Some(group) = group {
                    tired[group].1.push(*contact);
                }
                group.is_none()
            });
        }
        for (bodies, contacts) in tired {
            if !bodies.is_empty() {
                self.lay_down(bodies, contacts)?;
            }
        }
        Ok(())
    }

    /// Makes an island that sleeps of bodies that are awake and of their contacts, in order.
    pub(super) fn lay_down(&mut self, bodies: Vec<u32>, contacts: Vec<Contact>) -> Result<()> {
        let islands = &mut self.islands;
        islands.of.resize(self.bodies.slots(), 0);
        for slot in &bodies {
            self.bodies.lay(*slot, true);
            islands.of[*slot as usize] = islands.next;
            for (part, _) in self.parts.of(*slot) {
                if let Some(collider) = self.collision.get(part).copied() {
                    self.collision.remove(part);
                    islands.collision.add(collider)?;
                }
            }
        }
        let pairs = touching(&contacts);
        islands.pairs += pairs;
        let island = Island {
            bodies,
            contacts,
            pairs,
        };
        islands.list.insert(islands.next, island);
        islands.next += 1;
        Ok(())
    }

    /// Wakes the island of a dynamic body, with what its contacts carry. One that is awake starts again
    /// to be still.
    pub(super) fn wake(&mut self, slot: u32) -> Result<()> {
        let Some(place) = self.bodies.at(slot) else {
            return Ok(());
        };
        if !place.asleep {
            let still = &mut self.bodies.dynamic.still[place.index];
            *still = still.map(|_| 0);
            return Ok(());
        }
        let islands = &mut self.islands;
        let Some(island) = islands.list.remove(&islands.of[slot as usize]) else {
            return Ok(());
        };
        islands.pairs -= island.pairs;
        for slot in &island.bodies {
            self.bodies.lay(*slot, false);
            self.bodies.tell(*slot);
            for (part, _) in self.parts.of(*slot) {
                if let Some(collider) = islands.collision.get(part).copied() {
                    islands.collision.remove(part);
                    self.collision.add(collider)?;
                }
            }
        }
        self.contacts.take_back(island.contacts);
        Ok(())
    }

    /// Wakes what a body that is about to go would leave asleep in the air: its own island, or
    /// those that rest on it.
    pub(super) fn disturb(&mut self, slot: u32) -> Result<()> {
        // Nobody has looked yet for what the sleepers put since the last step touch.
        if !self.islands.put.is_empty() {
            for near in self.beside(&[slot], None) {
                self.wake(near)?;
            }
        }
        if self.bodies.at(slot).map(|place| place.kind) == Some(BodyKind::Dynamic) {
            return self.wake(slot);
        }
        let on_it = |contact: &Contact| contact.pair.0 == slot || contact.pair.1 == slot;
        let islands = self.islands.list.values();
        let resting = islands.filter(|island| island.contacts.iter().any(on_it));
        let resting: Vec<u32> = resting.filter_map(|i| i.bodies.first().copied()).collect();
        resting.into_iter().try_for_each(|body| self.wake(body))
    }

    /// Wakes the bodies whose load is another than the one they fell asleep under. True when one
    /// did.
    pub(super) fn wake_loaded(&mut self) -> Result<bool> {
        let asleep = &self.bodies.asleep;
        if asleep.held.is_empty() && asleep.loads.is_empty() {
            return Ok(false);
        }
        let changed = asleep.common.slot.iter().enumerate();
        let changed = changed.filter(|(index, _)| {
            let of = |loads: &[_]| loads.get(*index).copied().unwrap_or_default();
            !steady(&of(&asleep.held), &of(&asleep.loads))
        });
        let changed: Vec<u32> = changed.map(|(_, slot)| *slot).collect();
        for slot in &changed {
            self.wake(*slot)?;
        }
        Ok(!changed.is_empty())
    }

    /// Before the contacts of a step are made: finds what the sleepers put by hand touch, and
    /// wakes those that a body that moves, or one that came, is beside.
    pub(super) fn rouse(&mut self, jobs: Option<&JobSystem>) -> Result<()> {
        let came = std::mem::take(&mut self.islands.came);
        let put = std::mem::take(&mut self.islands.put);
        if self.islands.list.is_empty() {
            return Ok(());
        }
        let jobs = jobs.filter(|_| self.collision.len() + self.islands.parts() > SMALL);
        let driven: Vec<u32> = self.bodies.driven().collect();
        if let Some(jobs) = jobs {
            let sleepers = &mut self.islands.collision;
            let asked = [&came, &put, &driven, &self.bodies.dynamic.common.slot];
            if sleepers.is_stale() && asked.iter().any(|slots| !slots.is_empty()) {
                sleepers.refresh(jobs);
            }
            if !put.is_empty() {
                self.collision.refresh(jobs);
            }
        }
        let put: BTreeSet<u32> = put.into_iter().collect();
        self.link(&put);
        // What is put with its ground, as a load of a saved world does, sleeps on.
        for slot in self.beside(&came, jobs) {
            if !put.contains(&slot) {
                self.wake(slot)?;
            }
        }
        // Those that wake may have others beside them that slept by themselves.
        let mut movers = driven;
        movers.extend(&self.bodies.dynamic.common.slot);
        while !movers.is_empty() {
            let before = self.bodies.dynamic.len();
            for slot in self.beside(&movers, jobs) {
                self.wake(slot)?;
            }
            movers.clear();
            movers.extend(&self.bodies.dynamic.common.slot[before..]);
        }
        Ok(())
    }

    /// The contacts of one body with those of a collision world.
    fn near(&self, slot: u32, world: &CollisionWorld<3>) -> Vec<Contact> {
        let worlds = [&self.collision, &self.islands.collision];
        let (mut found, mut near) = (Vec::new(), Vec::new());
        for (part, _) in self.parts.of(slot) {
            let Some(collider) = worlds.iter().find_map(|world| world.get(part)) else {
                continue;
            };
            near.clear();
            world.overlap_box(&collider.aabb(), QueryFilter::default(), &mut near);
            found.extend(near.iter().filter_map(|&other| {
                let pair = (part, other);
                between(&worlds, &self.bodies, &self.parts, pair, &self.settings)
            }));
        }
        found
    }

    /// The bodies that sleep beside any of these, in order.
    fn beside(&self, slots: &[u32], jobs: Option<&JobSystem>) -> BTreeSet<u32> {
        let blocks = slots.chunks(BLOCK).map(|slots| (slots, Vec::new()));
        let mut blocks: Vec<(&[u32], Vec<u32>)> = blocks.collect();
        share(jobs, &mut blocks, |(slots, found)| {
            for slot in *slots {
                let near = self.near(*slot, &self.islands.collision);
                let others = near
                    .iter()
                    .flat_map(|contact| [contact.pair.0, contact.pair.1]);
                found.extend(others.filter(|other| other != slot));
            }
        });
        blocks.into_iter().flat_map(|(_, found)| found).collect()
    }

    /// Finds the contacts of the sleepers put by hand, with each other, with those that sleep
    /// already and with what holds them, and makes one island of those that touch.
    fn link(&mut self, put: &BTreeSet<u32>) {
        let mut changed = BTreeSet::new();
        for &slot in put {
            if !self.bodies.at(slot).is_some_and(|place| place.asleep) {
                continue;
            }
            let mut contacts = self.near(slot, &self.islands.collision);
            // Two that were both put find each other twice.
            contacts.retain(|contact| {
                let (a, b) = contact.pair;
                let other = if a == slot { b } else { a };
                !put.contains(&other) || slot < other
            });
            for contact in &contacts {
                self.islands.join(contact.pair.0, contact.pair.1);
            }
            contacts.extend(
                self.near(slot, &self.collision)
                    .into_iter()
                    .filter(|contact| {
                        // One that is awake wakes this one, and then they find their contact again.
                        let of = [contact.pair.0, contact.pair.1].map(|slot| self.bodies.at(slot));
                        of.into_iter()
                            .flatten()
                            .all(|place| place.asleep || place.kind != BodyKind::Dynamic)
                    }),
            );
            if let Some(island) = self.islands.list.get_mut(&self.islands.of[slot as usize]) {
                island.contacts.extend(contacts);
            }
            changed.insert(slot);
        }
        let changed: BTreeSet<u64> = changed
            .into_iter()
            .map(|slot| self.islands.of[slot as usize])
            .collect();
        for id in changed {
            if let Some(island) = self.islands.list.get_mut(&id) {
                sort(&mut island.contacts);
                let pairs = touching(&island.contacts);
                self.islands.pairs += pairs;
                self.islands.pairs -= std::mem::replace(&mut island.pairs, pairs);
            }
        }
    }
}
