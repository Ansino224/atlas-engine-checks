//! What a space is to the solver: how a place, a turn and a speed are written in it, the few
//! operations on them, and the world that finds what touches there.
//!
//! The skeleton of the solver (names, colours, islands, stages, threads, the grid of places, the
//! step) is written once over [`Space`]. What knows the axes is written for each space: its
//! shapes and what they touch with, and the rows of its contacts ([`super::solid`] for three
//! dimensions). Every use of a space is compiled apart, so no step calls through a table and no
//! body has a number that only another space needs.

use std::fmt::Debug;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub};

use atlas_collision::{
    contact_posed, Broadphase, Collider, CollisionSettings, CollisionWorld, ContactPair,
    QueryFilter, Response, ResponseMatrix, Rotation, Shape,
};
use atlas_core::Result;
use atlas_jobs::JobSystem;

use super::contacts::Point;
use super::inner::Real;
use super::integrate::{Cell, Shift, Velocity};
use super::queries::Asked;
use super::solve::Row;
use crate::PhysicsSettings;

/// Some numbers that belong together. The default of a turn is none.
pub(super) trait Numbers:
    Copy + Debug + Default + PartialEq + Send + Sync + 'static
{
    /// Shows each number, always in one order.
    fn each(self, see: impl FnMut(Real));

    fn all_finite(self) -> bool {
        let mut finite = true;
        self.each(|x| finite &= x.is_finite());
        finite
    }
}

impl Numbers for Real {
    fn each(self, mut see: impl FnMut(Real)) {
        see(self);
    }
}

/// A way in a space, or a spin.
pub(super) trait Vector:
    Numbers
    + Add<Output = Self>
    + Sub<Output = Self>
    + Neg<Output = Self>
    + Mul<Real, Output = Self>
    + Div<Real, Output = Self>
    + AddAssign
    + Sum
{
    const ZERO: Self;

    fn dot(self, other: Self) -> Real;

    fn map(self, change: impl Fn(Real) -> Real) -> Self;

    #[inline]
    fn length_squared(self) -> Real {
        self.dot(self)
    }

    #[inline]
    fn length(self) -> Real {
        self.length_squared().sqrt()
    }
}

/// The shape of a part of a body.
pub(super) trait Form: Copy + Send + Sync {
    /// How far it reaches from its centre.
    fn reach(&self) -> Real;

    /// The radius of its round side; zero for one with corners.
    fn round(&self) -> Real;
}

/// What acts on a body, by the way it goes and by the way it spins. Of each drag, `*_push` is
/// the drag times the speed of the medium.
pub(super) struct Acting<P, W> {
    pub(super) acceleration: P,
    pub(super) force: P,
    pub(super) drag: Real,
    pub(super) drag_push: P,
    pub(super) torque: W,
    pub(super) angular_drag: Real,
    pub(super) angular_push: W,
}

/// The loads of a body, added up.
pub(super) trait Load: Copy + Debug + Default + Send + Sync {
    type Place: Vector;
    type Spin: Vector;

    fn acting(&self) -> Acting<Self::Place, Self::Spin>;
}

/// The world that finds what touches in a space. It knows the parts of the bodies by a number.
pub(super) trait World: Send + Sync {
    type Point: Copy;
    type Turn: Copy;
    type Shape;
    type Collider: Copy;
    /// Two parts that overlap.
    type Pair: Sync;

    /// An empty one in which the layers do this to each other.
    fn answering(response: &ResponseMatrix) -> Self;

    fn len(&self) -> usize;

    fn get(&self, part: u32) -> Option<&Self::Collider>;

    /// The turn a collider has.
    fn turn(collider: &Self::Collider) -> &Self::Turn;

    /// # Errors
    /// Those of `CollisionWorld::add`.
    fn add(&mut self, collider: Self::Collider) -> Result<()>;

    /// Adds a part of a body: `layers` are its own and those it heeds, `fixed` says it never
    /// moves.
    ///
    /// # Errors
    /// Those of `CollisionWorld::add`.
    fn add_part(
        &mut self,
        part: u32,
        shape: Self::Shape,
        at: (Self::Point, Self::Turn),
        layers: [u32; 2],
        fixed: bool,
    ) -> Result<()>;

    fn remove(&mut self, part: u32);

    /// Puts a part at a place; one that is not finite is refused, and the part stays.
    fn put(&mut self, part: u32, at: (Self::Point, Self::Turn));

    fn is_stale(&self) -> bool;

    fn refresh(&mut self, jobs: &JobSystem);

    /// Finds the pairs on the threads of `jobs`.
    ///
    /// # Errors
    /// Those of `CollisionWorld::step`.
    fn step(&mut self, jobs: &JobSystem) -> Result<()>;

    /// The pairs of the last [`Self::step`].
    fn pairs(&self) -> &[Self::Pair];

    /// The pairs [`Self::step`] would find among the parts below `count`, each against each on
    /// the calling thread: for a world of few parts.
    fn search(&self, count: u32, response: &ResponseMatrix, pairs: &mut Vec<Self::Pair>);

    /// The pair of two colliders that overlap, unless their layers keep them apart.
    fn meet(
        a: &Self::Collider,
        b: &Self::Collider,
        response: &ResponseMatrix,
    ) -> Option<Self::Pair>;

    /// The two parts of a pair and the way from the first to the second.
    fn read(pair: &Self::Pair) -> ((u32, u32), Self::Point);

    /// Adds the parts of this world that the box of a collider touches to a list.
    fn beside(&self, collider: &Self::Collider, near: &mut Vec<u32>);
}

impl<const D: usize> World for CollisionWorld<D> {
    type Point = [Real; D];
    type Turn = Rotation<D>;
    type Shape = Shape<D>;
    type Collider = Collider<D>;
    type Pair = ContactPair<D>;

    fn answering(response: &ResponseMatrix) -> Self {
        let mut world = Self::new(Broadphase::Bvh);
        world.configure(&CollisionSettings {
            response: *response,
            ..CollisionSettings::default()
        });
        world
    }

    fn len(&self) -> usize {
        self.len()
    }

    fn get(&self, part: u32) -> Option<&Collider<D>> {
        self.get(part)
    }

    fn turn(collider: &Collider<D>) -> &Rotation<D> {
        &collider.rotation
    }

    fn add(&mut self, collider: Collider<D>) -> Result<()> {
        self.add(collider)
    }

    fn add_part(
        &mut self,
        part: u32,
        shape: Shape<D>,
        (place, turn): ([Real; D], Rotation<D>),
        [layers, mask]: [u32; 2],
        fixed: bool,
    ) -> Result<()> {
        let collider = Collider::new(part, shape, place).rotated(turn);
        let collider = collider.layers(layers).mask(mask);
        self.add(if fixed { collider.fixed() } else { collider })
    }

    fn remove(&mut self, part: u32) {
        self.remove(part);
    }

    fn put(&mut self, part: u32, (place, turn): ([Real; D], Rotation<D>)) {
        self.set_position(part, place);
        self.set_rotation(part, turn);
    }

    fn is_stale(&self) -> bool {
        self.is_stale()
    }

    fn refresh(&mut self, jobs: &JobSystem) {
        self.refresh(jobs);
    }

    fn step(&mut self, jobs: &JobSystem) -> Result<()> {
        self.step(jobs)
    }

    fn pairs(&self) -> &[ContactPair<D>] {
        self.contacts()
    }

    fn search(&self, count: u32, response: &ResponseMatrix, pairs: &mut Vec<ContactPair<D>>) {
        pairs.clear();
        let seen: Vec<_> = (0..count)
            .filter_map(|id| self.get(id))
            .map(|collider| (collider, collider.aabb()))
            .collect();
        for (index, (a, box_a)) in seen.iter().enumerate() {
            for (b, box_b) in &seen[index + 1..] {
                if box_a.intersects(box_b) {
                    pairs.extend(Self::meet(a, b, response));
                }
            }
        }
    }

    fn meet(a: &Collider<D>, b: &Collider<D>, response: &ResponseMatrix) -> Option<ContactPair<D>> {
        let heeds = !(a.fixed && b.fixed)
            && a.interacts_with(b)
            && response.response(a.layers, b.layers) != Response::Ignore;
        if !heeds {
            return None;
        }
        let (from, to) = (&a.rotation, &b.rotation);
        let contact = contact_posed(&a.shape, a.position, from, &b.shape, b.position, to)?;
        let (a, b) = (a.id, b.id);
        Some(ContactPair { a, b, contact })
    }

    fn read(pair: &ContactPair<D>) -> ((u32, u32), [Real; D]) {
        ((pair.a, pair.b), pair.contact.normal)
    }

    fn beside(&self, collider: &Collider<D>, near: &mut Vec<u32>) {
        self.overlap_box(&collider.aabb(), QueryFilter::default(), near);
    }
}

/// A shape with its turn, as the world that finds what touches knows it.
pub(super) type Turned<'a, S> = (
    &'a <S as Space>::Shape,
    &'a <<S as Space>::World as World>::Turn,
);

/// The space a solver works in.
pub(super) trait Space: Copy + Debug + Default + PartialEq + Send + Sync + 'static {
    /// A place, a way, a speed or a push.
    type Place: Vector;
    /// How a body is turned.
    type Turn: Numbers;
    /// How fast it turns, or a push that turns.
    type Spin: Vector;
    /// The inverse inertia of a body: a push that turns, times this, is a spin.
    type Inertia: Copy + Debug + Send + Sync + Mul<Self::Spin, Output = Self::Spin>;
    /// The friction of a contact, against sliding and against turning about its normal.
    type Grip: Numbers;
    type Twist: Numbers;
    /// The points of a contact, as many as it can have.
    type Points: Copy + Debug + Default + Send + Sync + AsRef<[Point<Self>]> + AsMut<[Point<Self>]>;
    type Shape: Form;
    type World: World;
    /// What the rays, sweeps and overlaps of the space read.
    type Queries: Asked;
    type Load: Load<Place = Self::Place, Spin = Self::Spin>;
    /// What the solver needs of a contact.
    type Row: Row<Self>;
    /// The speed of a body, and how far it has gone, as the threads share them.
    type Speed: Cell<Velocity<Self>>;
    type Gone: Cell<Shift<Self>>;

    /// The inverse inertia of a body that no push turns.
    const HELD: Self::Inertia;

    fn gravity(settings: &PhysicsSettings) -> Self::Place;

    /// A way in the frame of a body, in world axes.
    fn turned(turn: Self::Turn, way: Self::Place) -> Self::Place;

    /// One turn and then another.
    fn then(first: Self::Turn, second: Self::Turn) -> Self::Turn;

    /// A turn without the rounding it has gathered.
    fn tidy(turn: Self::Turn) -> Self::Turn;

    /// The shortest way from one turn to another, as the spin that goes it in a second.
    fn way(from: Self::Turn, to: Self::Turn) -> Self::Spin;

    /// The angle between two turns that are near each other.
    fn angle(from: Self::Turn, to: Self::Turn) -> Real;

    /// A turn after `h` seconds of a spin.
    fn spun(turn: Self::Turn, spin: Self::Spin, h: Real) -> Self::Turn;

    /// The inverse inertia of a body turned so, in world axes.
    fn inertia(turn: Self::Turn, inverse: Self::Inertia) -> Self::Inertia;

    /// What a drag on the turning leaves of a spin: the inverse of one plus `rate` times this.
    fn left(rate: Real, inverse: Self::Inertia) -> Self::Inertia;

    /// No push that turns, whatever its way, gives a spin of more than this times it.
    fn most(inverse: Self::Inertia) -> Real;

    /// A place, a turn and a shape as the world that finds what touches knows them; the shape
    /// larger by so much on every side.
    fn point(place: Self::Place) -> <Self::World as World>::Point;
    fn place(point: <Self::World as World>::Point) -> Self::Place;
    fn facing(turn: Self::Turn) -> <Self::World as World>::Turn;
    fn grown(shape: &Self::Shape, by: Real) -> <Self::World as World>::Shape;

    /// Where two shapes touch or are nearer than `margin`, the second at `offset` from the first.
    /// `known` is the way from one to the other where the world has told it exactly. Gives the
    /// way, and `meet` each point: from the centre of the first shape, and the gap there.
    fn touch(
        shapes: [Turned<'_, Self>; 2],
        offset: Self::Place,
        margin: Real,
        known: Option<Self::Place>,
        meet: impl FnMut(Self::Place, Real),
    ) -> Option<Self::Place>;
}
