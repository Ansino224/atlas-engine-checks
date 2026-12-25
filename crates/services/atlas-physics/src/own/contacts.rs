//! The contacts of the world: made from the pairs `atlas-collision` finds, kept while the pair
//! lasts, with the impulses of the last substep to start the next step from.
//!
//! A contact is one area, of up to four points, between a part of a collider and a part of
//! another, and has their names. A pair of bodies has as many contacts as parts that meet.

use atlas_collision::{manifold, CollisionWorld, ContactPair, Manifold, Shape};

use super::bodies::{Bodies, Place};
use super::colours::Link;
use super::inner::{Quat, Real, Vec3};
use super::solve::{Soft, RIGID};
use super::MARGIN;
use crate::{BodyKind, SolverSettings};

/// How far a point may have moved on both of its bodies and still be the point it was.
const SAME: Real = MARGIN; // fixed: the scale at which a contact is told from no contact

/// The name of one side of a contact. It stays the same while the collider lasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Name {
    /// The number of the first part of the collider.
    pub(super) collider: u32,
    /// The place of the part among those of the collider.
    pub(super) part: u32,
}

/// Where a part is in the frame of its body.
pub(super) type Pose = (Vec3, Quat);

/// A part of a collider: what the collision world knows by one number. The parts of a body all
/// have its shape and its surface until OWN-8.
#[derive(Clone, Copy, Debug)]
pub(super) struct Part {
    /// The slot of its body.
    pub(super) body: u32,
    pub(super) name: Name,
    pose: Pose,
    /// The part of the same body that was added before it.
    next: Option<u32>,
}

impl Part {
    /// From the centre of the body to the part, and the turn of the part, in world axes.
    pub(super) fn pose(&self, body: Quat) -> Pose {
        (body * self.pose.0, body * self.pose.1)
    }
}

/// The parts of every body, by the number the collision world knows them by.
#[derive(Default)]
pub(super) struct Parts {
    list: Vec<Option<Part>>,
    free: Vec<u32>,
    /// For each slot of a body, its last part.
    last: Vec<Option<u32>>,
}

impl Parts {
    /// Gives a body a collider with a part at each of these places.
    pub(super) fn add(&mut self, body: u32, poses: &[Pose]) {
        let slots = self.last.len().max(body as usize + 1);
        self.last.resize(slots, None);
        let mut first = None;
        for (part, pose) in (0..).zip(poses) {
            let id = self.free.pop().unwrap_or(self.list.len() as u32);
            let collider = *first.get_or_insert(id);
            let new = Some(Part {
                body,
                name: Name { collider, part },
                pose: *pose,
                next: self.last[body as usize].replace(id),
            });
            if let Some(free) = self.list.get_mut(id as usize) {
                *free = new;
            } else {
                self.list.push(new);
            }
        }
    }

    pub(super) fn get(&self, id: u32) -> Option<&Part> {
        self.list.get(id as usize)?.as_ref()
    }

    /// The parts of a body with their numbers, the last one first.
    pub(super) fn of(&self, body: u32) -> impl Iterator<Item = (u32, &Part)> {
        let at = |id: u32| Some((id, self.get(id)?));
        let last = self.last.get(body as usize).copied().flatten();
        std::iter::successors(last.and_then(at), move |(_, part)| at(part.next?))
    }

    /// Takes the last part of a body away.
    pub(super) fn pop(&mut self, body: u32) -> Option<u32> {
        let last = self.last.get_mut(body as usize)?;
        let id = last.take()?;
        *last = self.list[id as usize].take()?.next;
        self.free.push(id);
        Some(id)
    }

    #[cfg(test)]
    pub(super) fn move_to(&mut self, id: u32, pose: Pose) {
        if let Some(part) = &mut self.list[id as usize] {
            part.pose = pose;
        }
    }
}

/// One point of a contact. Every impulse is per substep.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Point {
    /// From the centre of each body.
    pub(super) arm_a: Vec3,
    pub(super) arm_b: Vec3,
    /// The gap at the start of the step.
    pub(super) separation: Real,
    /// The push along the normal in the last substep.
    pub(super) push: Real,
    /// The largest push of the step.
    pub(super) most: Real,
    /// How fast the bodies part along the normal when the step starts.
    pub(super) parting: Real,
    /// The inverse of the mass the normal feels.
    pub(super) mass: Real,
}

/// Two parts that touch or nearly do.
#[derive(Clone, Copy, Debug)]
pub(super) struct Contact {
    /// The names of its two sides, the lower first.
    pub(super) names: [Name; 2],
    /// The slots of the bodies of the two sides.
    pub(super) pair: (u32, u32),
    pub(super) link: Link,
    /// Unit, from the first body to the second.
    pub(super) normal: Vec3,
    points: [Point; Manifold::POINTS],
    len: usize,
    /// Began deep and has been since, so it holds at one point ([`Self::gather`]).
    gathered: bool,
    /// The radius of each body when it is a ball or a capsule. What touches is then the lowest
    /// point of a round side, which stays the lowest as the body rolls: only the arm to the
    /// centre of the round turns with the body.
    pub(super) round: [Real; 2],
    pub(super) friction: Real,
    pub(super) restitution: Real,
    /// How fast the surface of the second body runs along it, less that of the first (m/s).
    pub(super) surface: Vec3,
    /// How stiff it is, before the limits of the solver ([`super::solve`]).
    pub(super) hertz: Real,
    /// The spring this makes in a substep.
    pub(super) soft: Soft,
    /// The friction of the last substep, on the second body.
    pub(super) grip: Vec3,
    /// The friction against turning about the normal, on the second body.
    pub(super) twist: Real,
}

impl Contact {
    /// A contact without points between two bodies, each of which moves or not, that is the
    /// one part of its body.
    pub(super) fn new(pair: (u32, u32), moves: (bool, bool), normal: Vec3) -> Self {
        let name = |collider| Name { collider, part: 0 };
        Self {
            names: [name(pair.0), name(pair.1)],
            pair,
            link: Link {
                a: moves.0.then_some(pair.0),
                b: moves.1.then_some(pair.1),
                colour: None,
            },
            normal,
            points: [Point::default(); Manifold::POINTS],
            len: 0,
            gathered: false,
            round: [0.0; 2],
            friction: 0.0,
            restitution: 0.0,
            surface: Vec3::ZERO,
            hertz: 0.0,
            soft: RIGID,
            grip: Vec3::ZERO,
            twist: 0.0,
        }
    }

    /// The order of the contacts: the areas of a pair of colliders follow each other.
    fn key(&self) -> [u32; 4] {
        let [a, b] = self.names;
        [a.collider, b.collider, a.part, b.part]
    }

    pub(super) fn points(&self) -> &[Point] {
        &self.points[..self.len]
    }

    pub(super) fn points_mut(&mut self) -> &mut [Point] {
        &mut self.points[..self.len]
    }

    #[cfg(test)]
    pub(super) fn set(&mut self, points: impl Iterator<Item = Point>) {
        self.len = 0;
        for (place, point) in self.points.iter_mut().zip(points) {
            *place = point;
            self.len += 1;
        }
    }

    /// The middle of the points, from the centre of each body: where friction holds.
    pub(super) fn middle(&self) -> (Vec3, Vec3) {
        let share = 1.0 / self.len as Real;
        let sum = |arm: fn(&Point) -> Vec3| self.points().iter().map(arm).sum::<Vec3>();
        (sum(|p| p.arm_a) * share, sum(|p| p.arm_b) * share)
    }

    /// Whether the bodies overlap or pushed each other in the last step.
    pub(super) fn touches(&self) -> bool {
        let touching = |p: &Point| p.separation <= 0.0 || p.most > 0.0;
        self.points().iter().any(touching)
    }

    /// Takes the points of a deep contact together in one, so a body spawned inside another
    /// rises straight instead of tipping ([`crate::SolverSettings::deep_contact`]).
    pub(super) fn gather(&mut self, deep: Option<Real>) {
        let deepest = self.points().iter().map(|p| p.separation);
        let separation = deepest.fold(Real::INFINITY, Real::min);
        if deep.is_some_and(|deep| separation < -deep) {
            let (arm_a, arm_b) = self.middle();
            self.points[0] = Point {
                arm_a,
                arm_b,
                separation,
                ..Point::default()
            };
            self.len = 1;
            self.gathered = true;
        }
    }

    /// Starts from what the same two parts carried in the step before.
    pub(super) fn inherit(&mut self, old: &Self) {
        self.link.colour = old.link.colour;
        self.grip = old.grip;
        self.twist = old.twist;
        let mut left = *old;
        for point in self.points_mut() {
            // A corner that slides keeps its place on one of the two bodies.
            let moved = |was: &Point| {
                let a = was.arm_a.distance_squared(point.arm_a);
                a.min(was.arm_b.distance_squared(point.arm_b))
            };
            let mut same = None;
            for (index, was) in left.points().iter().enumerate() {
                let far = moved(was);
                if far < same.map_or(SAME * SAME, |(_, least)| far.min(least)) {
                    same = Some((index, far));
                }
            }
            if let Some((index, _)) = same {
                point.push = left.points[index].push;
                left.len -= 1;
                left.points[index] = left.points[left.len];
            }
        }
    }
}

/// The contacts of a world, in the order of [`Contact::key`].
#[derive(Default)]
pub(super) struct Contacts {
    pub(super) list: Vec<Contact>,
    /// The memory of the list of the step before.
    old: Vec<Contact>,
}

impl Contacts {
    /// Forgets the contacts of a body that left or was moved by hand.
    pub(super) fn forget(&mut self, slot: u32) {
        self.list
            .retain(|contact| contact.pair.0 != slot && contact.pair.1 != slot);
    }

    /// How many pairs of colliders touch, whatever the areas they touch with.
    pub(super) fn touching(&self) -> usize {
        let colliders = |contact: &Contact| contact.names.map(|name| name.collider);
        let pairs = self.list.chunk_by(|a, b| colliders(a) == colliders(b));
        pairs
            .filter(|areas| areas.iter().any(Contact::touches))
            .count()
    }

    /// Reads the pairs the collision world found in this step.
    pub(super) fn update(
        &mut self,
        world: &CollisionWorld<3>,
        bodies: &Bodies,
        parts: &Parts,
        settings: &SolverSettings,
    ) {
        std::mem::swap(&mut self.list, &mut self.old);
        self.list.clear();
        for pair in world.contacts() {
            self.list
                .extend(area(world, bodies, parts, pair, settings.contact_hertz));
        }
        // In order already, but for bodies of several parts.
        self.list.sort_unstable_by_key(Contact::key);
        let mut old = self.old.iter().peekable();
        for contact in &mut self.list {
            let key = contact.key();
            while old.next_if(|was| was.key() < key).is_some() {}
            let was = old.next_if(|was| was.key() == key);
            // What a load presses deep keeps its corners.
            if was.is_none_or(|was| was.gathered) {
                contact.gather(settings.deep_contact);
            }
            if let Some(was) = was {
                contact.inherit(was);
            }
        }
    }
}

/// The radius of the round side of a shape; a box has none.
fn radius(shape: &Shape<3>) -> Real {
    match *shape {
        Shape::Box { .. } => 0.0,
        Shape::Ball { radius } | Shape::Capsule { radius, .. } => radius,
    }
}

/// The contact of a pair of parts, with nothing from the step before; `None` when the two are
/// of one body, do not move, cannot be calculated with or are too far apart.
fn area(
    world: &CollisionWorld<3>,
    bodies: &Bodies,
    parts: &Parts,
    pair: &ContactPair<3>,
    hertz: Real,
) -> Option<Contact> {
    let mut towards = Vec3::from_array(pair.contact.normal);
    let mut sides = [(pair.a, parts.get(pair.a)?), (pair.b, parts.get(pair.b)?)];
    if sides[1].1.name < sides[0].1.name {
        sides.swap(0, 1);
        towards = -towards;
    }
    let [(id_a, part_a), (id_b, part_b)] = sides;
    if part_a.body == part_b.body {
        return None;
    }
    let (a, b) = bodies.at(part_a.body).zip(bodies.at(part_b.body))?;
    let moves = |place: Place| place.kind == BodyKind::Dynamic;
    if !(moves(a) || moves(b)) || !(bodies.finite(a) && bodies.finite(b)) {
        return None;
    }
    let lever = |part: &Part, place: Place| {
        let rotation = bodies.common(place.kind).rotation[place.index];
        part.pose(rotation).0
    };
    let (lever_a, lever_b) = (lever(part_a, a), lever(part_b, b));
    // Places are exact on the grid, so this difference is exact at any distance; only now may
    // the numbers become those of the solver.
    let offset = bodies.between(a, b) + (lever_b - lever_a);
    let shapes = [a, b].map(|place| &bodies.common(place.kind).shape[place.index]);
    let turned = (&world.get(id_a)?.rotation, &world.get(id_b)?.rotation);
    // The collision world saw a part that is not at the origin of its body at a rounded place.
    let exact = lever_a == Vec3::ZERO && lever_b == Vec3::ZERO;
    let manifold = manifold(
        (shapes[0], turned.0),
        (shapes[1], turned.1),
        offset,
        MARGIN,
        exact.then_some(towards),
    )?;
    let surface = |place: Place| &bodies.common(place.kind).surface[place.index];
    let (friction, restitution) = surface(a).combine(surface(b));
    let bodies = (part_a.body, part_b.body);
    let mut contact = Contact::new(bodies, (moves(a), moves(b)), manifold.normal);
    contact.names = [part_a.name, part_b.name];
    contact.hertz = hertz;
    contact.round = shapes.map(radius);
    contact.friction = friction;
    contact.restitution = restitution;
    for (point, spot) in contact.points.iter_mut().zip(manifold.spots()) {
        point.arm_a = lever_a + spot.offset;
        point.arm_b = lever_b + (spot.offset - offset);
        point.separation = spot.separation;
        contact.len += 1;
    }
    Some(contact)
}
