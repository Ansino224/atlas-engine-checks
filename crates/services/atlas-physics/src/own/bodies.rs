//! The bodies, in arrays by kind: no heap object for a body, and the arrays of a kind hold only
//! what that kind needs. A body is named by a slot that says where it is now.

use atlas_collision::Shape as Round;
use atlas_core::{err, Result};
use atlas_math::{det, Mat3, Quat, Real, Vec3};

use super::grid;
use crate::errors::UNKNOWN_BODY;
use crate::types::LoadSum;
use crate::{BodyId, BodyKind, BodyState, CombineRule, Material};

/// Friction and restitution of a body, with their combine rules.
#[derive(Clone, Copy, Debug)]
pub(super) struct Surface {
    friction: (Real, CombineRule),
    restitution: (Real, CombineRule),
}

impl Surface {
    pub(super) fn of(material: &Material) -> Self {
        Self {
            friction: (material.friction, material.friction_combine),
            restitution: (material.restitution, material.restitution_combine),
        }
    }

    /// The friction and the restitution of a contact between two surfaces.
    pub(super) fn combine(&self, other: &Self) -> (Real, Real) {
        let of = |a: (Real, CombineRule), b: (Real, CombineRule)| {
            CombineRule::combine(a.0, a.1, b.0, b.1)
        };
        (
            of(self.friction, other.friction),
            of(self.restitution, other.restitution),
        )
    }
}

/// What a body of any kind has: one array for each part.
#[derive(Default)]
pub(super) struct Common {
    pub(super) slot: Vec<u32>,
    pub(super) position: Vec<Vec3>,
    pub(super) rotation: Vec<Quat>,
    pub(super) shape: Vec<Round<3>>,
    pub(super) surface: Vec<Surface>,
    pub(super) mass: Vec<Real>,
}

impl Common {
    fn push(&mut self, slot: u32, new: &New) {
        self.slot.push(slot);
        self.position.push(new.position);
        self.rotation.push(new.rotation);
        self.shape.push(new.shape);
        self.surface.push(new.surface);
        self.mass.push(new.mass);
    }

    fn take(&mut self, index: usize) -> New {
        self.slot.swap_remove(index);
        New {
            position: self.position.swap_remove(index),
            rotation: self.rotation.swap_remove(index),
            shape: self.shape.swap_remove(index),
            surface: self.surface.swap_remove(index),
            mass: self.mass.swap_remove(index),
        }
    }
}

/// How a dynamic body answers gravity and slows down by itself.
#[derive(Clone, Copy, Debug)]
pub(super) struct Drive {
    pub(super) gravity_scale: Real,
    pub(super) linear_damping: Real,
    pub(super) angular_damping: Real,
}

/// What a dynamic body has besides what every body has.
pub(super) struct Motion {
    pub(super) linear: Vec3,
    pub(super) angular: Vec3,
    pub(super) inverse_inertia: Mat3,
    pub(super) drive: Drive,
    pub(super) load: LoadSum,
    pub(super) held: LoadSum,
    pub(super) rest: Vec3,
    pub(super) reach: Real,
    pub(super) still: Option<u32>,
}

/// The dynamic bodies that are awake, or those that sleep.
#[derive(Default)]
pub(super) struct Dynamic {
    pub(super) common: Common,
    pub(super) linear: Vec<Vec3>,
    pub(super) angular: Vec<Vec3>,
    /// The inverse inertia in the body frame.
    pub(super) inverse_inertia: Vec<Mat3>,
    pub(super) drive: Vec<Drive>,
    /// What acts on each body in the next step: empty while no body has a load.
    pub(super) loads: Vec<LoadSum>,
    /// What each body has moved and the grid of places has not shown yet ([`grid`]).
    pub(super) rest: Vec<Vec3>,
    /// What acted on each body in the last step; empty while that was nothing.
    pub(super) held: Vec<LoadSum>,
    /// How far from its centre a body reaches (m).
    pub(super) reach: Vec<Real>,
    /// For how many steps each body has been still; `None` when it may not sleep.
    pub(super) still: Vec<Option<u32>>,
}

/// How much of a load may change before it is another one. A field asked at the place of a body
/// changes in its last digits when the body stops for good.
const STEADY: Real = 1.0 / 1_024.0; // fixed: far under what friction or a scale would show

/// Whether a load is the one it was.
pub(super) fn steady(was: &LoadSum, now: &LoadSum) -> bool {
    let near = |was: Vec3, now: Vec3| {
        let change = was.distance_squared(now);
        change <= STEADY * STEADY * was.length_squared()
    };
    let drags = |load: &LoadSum| (load.drag * Vec3::X, load.angular_drag * Vec3::X);
    near(was.acceleration, now.acceleration)
        && near(was.force, now.force)
        && near(was.torque, now.torque)
        && near(was.drag_push, now.drag_push)
        && near(was.angular_push, now.angular_push)
        && near(drags(was).0, drags(now).0)
        && near(drags(was).1, drags(now).1)
}

/// Adds the load of the body after `count` others to a list that is empty while all are nothing.
fn push_load(loads: &mut Vec<LoadSum>, count: usize, load: LoadSum) {
    if !(loads.is_empty() && steady(&LoadSum::default(), &load)) {
        loads.resize(count, LoadSum::default());
        loads.push(load);
    }
}

/// Takes the load of a body out of such a list.
fn take_load(loads: &mut Vec<LoadSum>, index: usize) -> LoadSum {
    if loads.is_empty() {
        LoadSum::default()
    } else {
        loads.swap_remove(index)
    }
}

impl Dynamic {
    pub(super) fn len(&self) -> usize {
        self.linear.len()
    }

    fn push(&mut self, slot: u32, new: &New, motion: &Motion) {
        let count = self.len();
        self.common.push(slot, new);
        self.linear.push(motion.linear);
        self.angular.push(motion.angular);
        self.inverse_inertia.push(motion.inverse_inertia);
        self.drive.push(motion.drive);
        push_load(&mut self.loads, count, motion.load);
        push_load(&mut self.held, count, motion.held);
        self.rest.push(motion.rest);
        self.reach.push(motion.reach);
        self.still.push(motion.still);
    }

    /// Takes a body out: the last one takes its place.
    fn take(&mut self, index: usize) -> (New, Motion) {
        let motion = Motion {
            linear: self.linear.swap_remove(index),
            angular: self.angular.swap_remove(index),
            inverse_inertia: self.inverse_inertia.swap_remove(index),
            drive: self.drive.swap_remove(index),
            load: take_load(&mut self.loads, index),
            held: take_load(&mut self.held, index),
            rest: self.rest.swap_remove(index),
            reach: self.reach.swap_remove(index),
            still: self.still.swap_remove(index),
        };
        (self.common.take(index), motion)
    }

    /// Ends the loads of a step, and keeps them as those of the last one.
    pub(super) fn spend_loads(&mut self) {
        std::mem::swap(&mut self.loads, &mut self.held);
        self.loads.clear();
    }

    /// What acts on a body in the next step, to add to.
    pub(super) fn load(&mut self, index: usize) -> &mut LoadSum {
        if self.loads.is_empty() {
            self.loads.resize(self.linear.len(), LoadSum::default());
        }
        &mut self.loads[index]
    }

    /// Whether the load of a body gives it speeds that are finite when squared.
    fn bearable(&self, index: usize) -> bool {
        let Some(load) = self.loads.get(index) else {
            return true;
        };
        let (light, turns) = (self.common.mass[index].recip(), self.inverse_inertia[index]);
        // The turn of the body changes no length, so the body frame will do for the world.
        let most = turns.x_axis.abs() + turns.y_axis.abs() + turns.z_axis.abs();
        let most = most.max_element();
        let pull = load.acceleration + light * load.force + light * load.drag_push;
        let twist = most * load.torque + most * load.angular_push;
        let rates = Vec3::new(light * load.drag, most * load.angular_drag, 0.0);
        [pull, twist, rates]
            .iter()
            .all(|x| x.length_squared().is_finite())
    }
}

/// The bodies the caller moves.
#[derive(Default)]
pub(super) struct Kinematic {
    pub(super) common: Common,
    /// The velocities of the last step, from the pose it started at and its target.
    pub(super) linear: Vec<Vec3>,
    pub(super) angular: Vec<Vec3>,
    /// The pose of the end of the next step.
    pub(super) target: Vec<Option<(Vec3, Quat)>>,
}

/// A body to add: what every kind has.
pub(super) struct New {
    /// On the grid of places.
    pub(super) position: Vec3,
    pub(super) rotation: Quat,
    pub(super) shape: Round<3>,
    pub(super) surface: Surface,
    pub(super) mass: Real,
}

/// Where a body is: its kind, whether it sleeps, and its place in the arrays of those.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) kind: BodyKind,
    pub(super) index: usize,
    /// Only a dynamic body sleeps.
    pub(super) asleep: bool,
}

struct Slot {
    /// Counts the bodies that had this slot, so the id of a removed one names nothing.
    generation: u32,
    place: Option<Place>,
    /// Already in `moved`.
    told: bool,
}

/// Every body of a world.
#[derive(Default)]
pub(super) struct Bodies {
    slots: Vec<Slot>,
    free: Vec<u32>,
    pub(super) fixed: Common,
    pub(super) kinematic: Kinematic,
    /// The dynamic bodies that are awake: all that a step moves.
    pub(super) dynamic: Dynamic,
    /// Those that sleep, out of the way of a step.
    pub(super) asleep: Dynamic,
    /// The bodies to tell, in the order they were touched ([`crate::PhysicsBackend::take_moved`]).
    moved: Vec<BodyId>,
}

/// A `Real` of either precision as an `f64` (widening `f32` is exact).
fn wide(x: impl Into<f64>) -> f64 {
    x.into()
}

/// The shortest turn from one rotation to another: its axis times its angle.
fn turn(from: Quat, to: Quat) -> Vec3 {
    let change = to * from.conjugate();
    let (axis, w) = if change.w < 0.0 {
        (-change.xyz(), -change.w)
    } else {
        (change.xyz(), change.w)
    };
    let sine = axis.length();
    if sine == 0.0 {
        return Vec3::ZERO;
    }
    let angle = 2.0 * det::atan2(wide(sine), wide(w));
    axis * (angle as Real / sine)
}

fn id(slot: u32, generation: u32) -> BodyId {
    BodyId::from_raw(u64::from(generation) << 32 | u64::from(slot))
}

impl Bodies {
    pub(super) fn len(&self) -> usize {
        self.slots.len() - self.free.len()
    }

    /// One more than the highest slot in use.
    pub(super) fn slots(&self) -> usize {
        self.slots.len()
    }

    /// The slot of a body: its identifier among the colliders and the contacts.
    pub(super) fn slot(body: BodyId) -> u32 {
        (body.raw() & u64::from(u32::MAX)) as u32
    }

    /// The body that has a slot now.
    pub(super) fn id(&self, slot: u32) -> BodyId {
        id(slot, self.slots[slot as usize].generation)
    }

    /// Where a body is.
    ///
    /// # Errors
    /// `ATL-PHYS-0001` for an unknown body.
    pub(super) fn place(&self, body: BodyId) -> Result<Place> {
        self.slots
            .get(Self::slot(body) as usize)
            .filter(|slot| u64::from(slot.generation) == body.raw() >> 32)
            .and_then(|slot| slot.place)
            .ok_or_else(|| err!(UNKNOWN_BODY, id = body.raw()))
    }

    /// Where the body of a slot in use is.
    pub(super) fn at(&self, slot: u32) -> Option<Place> {
        self.slots.get(slot as usize)?.place
    }

    /// The arrays of the bodies of a kind; of the dynamic ones, those that are awake.
    pub(super) fn common(&self, kind: BodyKind) -> &Common {
        match kind {
            BodyKind::Static => &self.fixed,
            BodyKind::Kinematic => &self.kinematic.common,
            BodyKind::Dynamic => &self.dynamic.common,
        }
    }

    /// The arrays a body is in.
    pub(super) fn around(&self, place: Place) -> &Common {
        if place.asleep {
            &self.asleep.common
        } else {
            self.common(place.kind)
        }
    }

    fn around_mut(&mut self, place: Place) -> &mut Common {
        match place.kind {
            BodyKind::Static => &mut self.fixed,
            BodyKind::Kinematic => &mut self.kinematic.common,
            BodyKind::Dynamic => &mut self.moving_mut(place).common,
        }
    }

    /// The arrays a dynamic body is in.
    fn moving(&self, place: Place) -> &Dynamic {
        if place.asleep {
            &self.asleep
        } else {
            &self.dynamic
        }
    }

    /// The arrays a dynamic body is in.
    pub(super) fn moving_mut(&mut self, place: Place) -> &mut Dynamic {
        if place.asleep {
            &mut self.asleep
        } else {
            &mut self.dynamic
        }
    }

    /// Takes a slot for a body that goes to the end of the arrays of its kind.
    fn take_slot(&mut self, kind: BodyKind) -> u32 {
        let place = Some(Place {
            kind,
            index: self.common(kind).slot.len(),
            asleep: false,
        });
        let slot = self.free.pop().unwrap_or(self.slots.len() as u32);
        if let Some(free) = self.slots.get_mut(slot as usize) {
            free.place = place;
        } else {
            self.slots.push(Slot {
                generation: 0,
                place,
                told: false,
            });
        }
        slot
    }

    pub(super) fn add_static(&mut self, new: &New) -> BodyId {
        let slot = self.take_slot(BodyKind::Static);
        self.fixed.push(slot, new);
        self.added(slot)
    }

    pub(super) fn add_kinematic(&mut self, new: &New) -> BodyId {
        let slot = self.take_slot(BodyKind::Kinematic);
        self.kinematic.common.push(slot, new);
        self.kinematic.linear.push(Vec3::ZERO);
        self.kinematic.angular.push(Vec3::ZERO);
        self.kinematic.target.push(None);
        self.added(slot)
    }

    /// Adds a dynamic body, awake.
    pub(super) fn add_dynamic(&mut self, new: &New, motion: &Motion) -> BodyId {
        let slot = self.take_slot(BodyKind::Dynamic);
        self.dynamic.push(slot, new, motion);
        self.added(slot)
    }

    /// Moves a dynamic body to the arrays of those that sleep, without its speed, or back.
    pub(super) fn lay(&mut self, slot: u32, asleep: bool) {
        let Some(place) = self.at(slot).filter(|place| place.asleep != asleep) else {
            return;
        };
        let (new, mut motion) = self.moving_mut(place).take(place.index);
        self.moved_to(place);
        motion.still = motion.still.map(|_| 0);
        (motion.linear, motion.angular) = (Vec3::ZERO, Vec3::ZERO);
        let place = Place { asleep, ..place };
        let index = self.moving(place).len();
        self.moving_mut(place).push(slot, &new, &motion);
        self.slots[slot as usize].place = Some(Place { index, ..place });
    }

    /// Notes that the body at a place, if there is one, has come there from the end.
    fn moved_to(&mut self, place: Place) {
        if let Some(&last) = self.around(place).slot.get(place.index) {
            self.slots[last as usize].place = Some(place);
        }
    }

    fn added(&mut self, slot: u32) -> BodyId {
        self.tell(slot);
        self.id(slot)
    }

    /// Removes a body: the last of its kind takes its place in the arrays.
    ///
    /// # Errors
    /// `ATL-PHYS-0001` for an unknown body.
    pub(super) fn remove(&mut self, body: BodyId) -> Result<()> {
        let place = self.place(body)?;
        let index = place.index;
        match place.kind {
            BodyKind::Static => {
                self.fixed.take(index);
            }
            BodyKind::Kinematic => {
                self.kinematic.common.take(index);
                self.kinematic.linear.swap_remove(index);
                self.kinematic.angular.swap_remove(index);
                self.kinematic.target.swap_remove(index);
            }
            BodyKind::Dynamic => {
                self.moving_mut(place).take(index);
            }
        }
        self.moved_to(place);
        let slot = Self::slot(body);
        let left = &mut self.slots[slot as usize];
        left.place = None;
        left.told = false;
        left.generation = left.generation.wrapping_add(1);
        self.free.push(slot);
        Ok(())
    }

    /// The state of a body.
    ///
    /// # Errors
    /// `ATL-PHYS-0001` for an unknown body.
    pub(super) fn state(&self, body: BodyId) -> Result<BodyState> {
        Ok(self.state_at(self.place(body)?))
    }

    fn state_at(&self, place: Place) -> BodyState {
        let (kind, index) = (place.kind, place.index);
        let common = self.around(place);
        let (linear_velocity, angular_velocity) = match kind {
            BodyKind::Static => (Vec3::ZERO, Vec3::ZERO),
            BodyKind::Kinematic => (self.kinematic.linear[index], self.kinematic.angular[index]),
            BodyKind::Dynamic => {
                let moving = self.moving(place);
                (moving.linear[index], moving.angular[index])
            }
        };
        BodyState {
            position: common.position[index],
            rotation: common.rotation[index],
            linear_velocity,
            angular_velocity,
            sleeping: place.asleep,
            kind,
            mass: common.mass[index],
        }
    }

    /// What a body has moved and its place does not show yet.
    pub(super) fn rest(&self, place: Place) -> Vec3 {
        match place.kind {
            BodyKind::Dynamic => self.moving(place).rest[place.index],
            BodyKind::Static | BodyKind::Kinematic => Vec3::ZERO,
        }
    }

    /// From the centre of one body to that of another, with what the grid holds back.
    pub(super) fn between(&self, a: Place, b: Place) -> Vec3 {
        let at = |place: Place| self.around(place).position[place.index];
        (at(b) - at(a)) + (self.rest(b) - self.rest(a))
    }

    /// Puts a body at the point of the grid nearest to `position`.
    pub(super) fn put(&mut self, place: Place, position: Vec3, rotation: Quat) {
        let index = place.index;
        let common = self.around_mut(place);
        common.position[index] = grid::nearest(position);
        common.rotation[index] = rotation;
        match place.kind {
            BodyKind::Static => {}
            BodyKind::Kinematic => self.kinematic.target[index] = None,
            BodyKind::Dynamic => self.moving_mut(place).rest[index] = Vec3::ZERO,
        }
    }

    /// Whether a body can be calculated with: finite, and its speeds and its load too when squared. One that
    /// cannot touches nothing, or a contact would hand its overflow to the other body.
    pub(super) fn finite(&self, place: Place) -> bool {
        let state = self.state_at(place);
        state.position.is_finite()
            && state.rotation.is_finite()
            && state.linear_velocity.length_squared().is_finite()
            && state.angular_velocity.length_squared().is_finite()
            && (place.kind != BodyKind::Dynamic || self.moving(place).bearable(place.index))
    }

    /// Whether the last call of [`Self::aim`] set a kinematic body in motion.
    pub(super) fn drives(&self, place: Place) -> bool {
        let (kinematic, index) = (&self.kinematic, place.index);
        place.kind == BodyKind::Kinematic
            && (kinematic.linear[index] != Vec3::ZERO || kinematic.angular[index] != Vec3::ZERO)
    }

    /// The kinematic bodies in motion, by slot.
    pub(super) fn driven(&self) -> impl Iterator<Item = u32> + '_ {
        let slots = self.kinematic.common.slot.iter().copied();
        slots.filter(|slot| self.at(*slot).is_some_and(|place| self.drives(place)))
    }

    /// Gives the kinematic bodies the velocities that take them to their targets in `dt`, and
    /// tells the bodies the step may move.
    pub(super) fn aim(&mut self, dt: Real) {
        let kinematic = &mut self.kinematic;
        let mut moving = self.dynamic.common.slot.clone();
        for (index, target) in kinematic.target.iter().enumerate() {
            let here = &kinematic.common;
            let (position, rotation) =
                target.unwrap_or((here.position[index], here.rotation[index]));
            kinematic.linear[index] = (position - here.position[index]) / dt;
            kinematic.angular[index] = turn(here.rotation[index], rotation) / dt;
            if target.is_some() {
                moving.push(here.slot[index]);
            }
        }
        for slot in moving {
            self.tell(slot);
        }
    }

    /// Ends a step: the kinematic bodies are at their targets.
    pub(super) fn arrive(&mut self) {
        let here = &mut self.kinematic.common;
        for (index, target) in self.kinematic.target.iter_mut().enumerate() {
            if let Some((position, rotation)) = target.take() {
                here.position[index] = position;
                here.rotation[index] = rotation;
            }
        }
    }

    /// The id and the state of every body, in the order of their slots.
    pub(super) fn states(&self) -> impl Iterator<Item = (BodyId, BodyState)> + '_ {
        (0..).zip(&self.slots).filter_map(|(number, slot)| {
            Some((id(number, slot.generation), self.state_at(slot.place?)))
        })
    }

    /// What the grid holds back of every dynamic body, in the order of their slots.
    pub(super) fn rests(&self) -> impl Iterator<Item = Vec3> + '_ {
        let places = self.slots.iter().filter_map(|slot| slot.place);
        let dynamic = places.filter(|place| place.kind == BodyKind::Dynamic);
        dynamic.map(|place| self.rest(place))
    }

    /// The slots of the bodies that sleep, in order.
    pub(super) fn sleepers(&self) -> impl Iterator<Item = u32> + '_ {
        let sleeps = |slot: &Slot| slot.place.is_some_and(|place| place.asleep);
        let slots = (0..).zip(&self.slots);
        slots.filter_map(move |(number, slot)| sleeps(slot).then_some(number))
    }

    /// Puts the body of a slot in use on the list of those that moved.
    pub(super) fn tell(&mut self, slot: u32) {
        let entry = &mut self.slots[slot as usize];
        if !entry.told {
            entry.told = true;
            self.moved.push(id(slot, entry.generation));
        }
    }

    /// Gives the bodies told since the last call that are still here.
    pub(super) fn take_moved(&mut self, out: &mut Vec<BodyId>) {
        for body in std::mem::take(&mut self.moved) {
            if self.place(body).is_ok() {
                self.slots[Self::slot(body) as usize].told = false;
                out.push(body);
            }
        }
    }
}
