//! The motion of the bodies within a step: the state the solver works on, velocities from
//! forces, positions from velocities.

use std::ops::Range;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::bodies::{Bodies, Drive, Dynamic};
use super::grid;
use super::inner::Real;
use super::space::{Load, Space, Vector};
use crate::BodyKind;

/// How fast a body is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Velocity<S: Space> {
    pub(super) linear: S::Place,
    pub(super) angular: S::Spin,
}

/// How far a body has gone in this step. Far from the origin this keeps the digits a position
/// would lose.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shift<S: Space> {
    pub(super) moved: S::Place,
    pub(super) turned: S::Turn,
}

/// A number that threads share by its bits.
trait Word: Copy {
    type Cell;
    fn cell(self) -> Self::Cell;
    fn read(cell: &Self::Cell) -> Self;
    fn write(self, cell: &Self::Cell);
}

macro_rules! word {
    ($real:ty, $cell:ty) => {
        impl Word for $real {
            type Cell = $cell;
            fn cell(self) -> $cell {
                <$cell>::new(self.to_bits())
            }
            #[inline]
            fn read(cell: &$cell) -> Self {
                Self::from_bits(cell.load(Ordering::Relaxed))
            }
            #[inline]
            fn write(self, cell: &$cell) {
                cell.store(self.to_bits(), Ordering::Relaxed);
            }
        }
    };
}
word!(f32, AtomicU32);
word!(f64, AtomicU64);

/// Something of a body that threads share by its numbers ([`Shared`]).
pub(super) trait Cell<T>: Send + Sync {
    fn new(value: T) -> Self;
    fn get(&self) -> T;
    fn set(&self, value: T);
}

/// Numbers of a body, which the threads that solve a colour read and write in place. The colours
/// see to it that no thread writes one another uses; the end of a colour orders the writes before
/// the reads of the next. A relaxed load or store costs what a plain one does.
pub(super) struct Shared<const N: usize>([<Real as Word>::Cell; N]);

impl<const N: usize> Shared<N> {
    pub(super) fn of(numbers: [Real; N]) -> Self {
        Self(numbers.map(Word::cell))
    }

    #[inline]
    pub(super) fn read(&self) -> [Real; N] {
        std::array::from_fn(|i| Real::read(&self.0[i]))
    }

    #[inline]
    pub(super) fn write(&self, numbers: [Real; N]) {
        for (number, cell) in numbers.into_iter().zip(&self.0) {
            number.write(cell);
        }
    }
}

/// How a body answers an impulse: not at all when it is not dynamic. The inverse inertia is in
/// world axes, as the body is turned when the step starts.
#[derive(Clone, Copy, Debug)]
pub(super) struct Weight<S: Space> {
    pub(super) inverse_mass: Real,
    pub(super) inverse_inertia: S::Inertia,
}

/// What a substep makes of the velocities of a body: `(linear + gain) / slow`, and
/// `hold * ((angular + spin) / slow_spin)`. The drags are in the divisors, by the speed the body
/// ends with, so a great one stops at the speed of the medium.
#[derive(Clone, Copy, Debug)]
struct Drift<S: Space> {
    gain: S::Place,
    slow: Real,
    spin: S::Spin,
    slow_spin: Real,
    hold: S::Inertia,
}

impl<S: Space> Drift<S> {
    fn new(load: &S::Load, weight: &Weight<S>, drive: &Drive, gravity: S::Place, h: Real) -> Self {
        let load = load.acting();
        let (light, turns) = (weight.inverse_mass, weight.inverse_inertia);
        let force = load.force + load.drag_push;
        let pull = gravity * drive.gravity_scale + force * light + load.acceleration;
        let slow_spin = 1.0 + h * drive.angular_damping;
        Self {
            gain: pull * h,
            slow: 1.0 + h * (drive.linear_damping + light * load.drag),
            spin: turns * (load.torque + load.angular_push) * h,
            slow_spin,
            hold: S::left(h * load.angular_drag / slow_spin, turns),
        }
    }
}

/// The bodies of a step: the dynamic ones, the kinematic ones, and one that stands for every
/// static body.
#[derive(Default)]
pub(super) struct Movers<S: Space> {
    pub(super) velocity: Vec<<S as Space>::Speed>,
    pub(super) shift: Vec<<S as Space>::Gone>,
    pub(super) weight: Vec<Weight<S>>,
    dynamic: usize,
    /// For each dynamic body; empty while no body has a load.
    drift: Vec<Drift<S>>,
    /// How much faster gravity and the loads make each dynamic body in a substep.
    fall: Vec<Real>,
}

impl<S: Space> Movers<S> {
    /// Takes the bodies as they are at the start of a step.
    pub(super) fn load(&mut self, bodies: &Bodies<S>) {
        self.velocity.clear();
        self.weight.clear();
        let shared = |(linear, angular): (&S::Place, &S::Spin)| {
            let (linear, angular) = (*linear, *angular);
            S::Speed::new(Velocity { linear, angular })
        };
        let dynamic = &bodies.dynamic;
        self.dynamic = dynamic.linear.len();
        let common = &dynamic.common;
        let speeds = dynamic.linear.iter().zip(&dynamic.angular);
        self.velocity.extend(speeds.map(shared));
        for (index, inverse) in dynamic.inverse_inertia.iter().enumerate() {
            self.weight.push(Weight {
                inverse_mass: common.mass[index].recip(),
                inverse_inertia: S::inertia(common.rotation[index], *inverse),
            });
        }
        let kinematic = &bodies.kinematic;
        let speeds = kinematic.linear.iter().zip(&kinematic.angular);
        self.velocity.extend(speeds.map(shared));
        self.velocity
            .push(shared((&S::Place::ZERO, &S::Spin::ZERO)));
        // No impulse moves the others.
        let held = Weight {
            inverse_mass: 0.0,
            inverse_inertia: S::HELD,
        };
        self.weight.resize(self.velocity.len(), held);
        let still = || {
            S::Gone::new(Shift {
                moved: S::Place::ZERO,
                turned: S::Turn::default(),
            })
        };
        self.shift.clear();
        self.shift.resize_with(self.velocity.len(), still);
    }

    /// Where the body of a slot in use is among the movers.
    pub(super) fn index(&self, bodies: &Bodies<S>, slot: u32) -> usize {
        match bodies.at(slot) {
            Some(place) if place.kind == BodyKind::Dynamic => place.index,
            Some(place) if place.kind == BodyKind::Kinematic => self.dynamic + place.index,
            _ => self.velocity.len() - 1,
        }
    }

    /// Works out what the loads do in each substep of `h` seconds. A step holds its loads.
    pub(super) fn bear(&mut self, dynamic: &Dynamic<S>, gravity: S::Place, h: Real) {
        let bodies = dynamic.loads.iter().zip(&self.weight).zip(&dynamic.drive);
        let drift =
            bodies.map(|((load, weight), drive)| Drift::new(load, weight, drive, gravity, h));
        self.drift.clear();
        self.drift.extend(drift);
        let own = |drive: &Drive| (gravity * drive.gravity_scale * h).length();
        self.fall.clear();
        if self.drift.is_empty() {
            self.fall.extend(dynamic.drive.iter().map(own));
        }
        self.fall.extend(self.drift.iter().map(|d| d.gain.length()));
    }

    /// How much faster a body gets in a substep by gravity and its loads.
    pub(super) fn fall(&self, body: usize) -> Real {
        self.fall.get(body).copied().unwrap_or(0.0)
    }

    /// Velocities of these bodies after `h` seconds of gravity, loads and damping. Only the
    /// dynamic ones change.
    pub(super) fn push(&self, bodies: Range<usize>, gravity: S::Place, drive: &[Drive], h: Real) {
        for index in bodies.start..bodies.end.min(self.dynamic) {
            let Velocity { linear, angular } = self.velocity[index].get();
            let after = if let Some(drift) = self.drift.get(index) {
                Velocity {
                    linear: (linear + drift.gain) / drift.slow,
                    angular: drift.hold * ((angular + drift.spin) / drift.slow_spin),
                }
            } else {
                let drive = &drive[index];
                let pull = gravity * drive.gravity_scale;
                Velocity {
                    linear: (linear + pull * h) / (1.0 + h * drive.linear_damping),
                    angular: angular / (1.0 + h * drive.angular_damping),
                }
            };
            self.velocity[index].set(after);
        }
    }

    /// Positions of these bodies after `h` seconds at the velocities of now.
    pub(super) fn advance(&self, bodies: Range<usize>, h: Real) {
        for (velocity, shift) in self.velocity[bodies.clone()]
            .iter()
            .zip(&self.shift[bodies])
        {
            let Velocity { linear, angular } = velocity.get();
            let Shift { moved, turned } = shift.get();
            shift.set(Shift {
                moved: moved + linear * h,
                turned: S::spun(turned, angular, h),
            });
        }
    }

    /// Gives the dynamic bodies back as the step leaves them.
    pub(super) fn store(&self, bodies: &mut Bodies<S>) {
        let dynamic = &mut bodies.dynamic;
        let all = self.velocity.iter().zip(&self.shift).take(self.dynamic);
        for (index, (velocity, shift)) in all.enumerate() {
            let (Velocity { linear, angular }, shift) = (velocity.get(), shift.get());
            dynamic.linear[index] = linear;
            dynamic.angular[index] = angular;
            let (position, rest) = (&mut dynamic.common.position, &mut dynamic.rest);
            grid::advance(&mut position[index], &mut rest[index], shift.moved);
            let rotation = &mut dynamic.common.rotation[index];
            *rotation = S::tidy(S::then(*rotation, shift.turned));
        }
    }
}
