//! The motion of the bodies within a step: the state the solver works on, velocities from
//! forces, positions from velocities.

use std::ops::Range;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::bodies::{Bodies, Drive, Dynamic};
use super::grid;
use super::inner::{Mat3, Quat, Real, Vec3};
use crate::types::{turning_left, LoadSum};
use crate::BodyKind;

/// How fast a body is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Velocity {
    pub(super) linear: Vec3,
    pub(super) angular: Vec3,
}

/// How far a body has gone in this step. Far from the origin this keeps the digits a position
/// would lose.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shift {
    pub(super) moved: Vec3,
    pub(super) turned: Quat,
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

/// Numbers of a body, which the threads that solve a colour read and write in place. The colours
/// see to it that no thread writes one another uses; the end of a colour orders the writes before
/// the reads of the next. A relaxed load or store costs what a plain one does.
pub(super) struct Shared<const N: usize>([<Real as Word>::Cell; N]);

impl<const N: usize> Shared<N> {
    fn new(numbers: [Real; N]) -> Self {
        Self(numbers.map(Word::cell))
    }

    #[inline]
    fn read(&self) -> [Real; N] {
        std::array::from_fn(|i| Real::read(&self.0[i]))
    }

    #[inline]
    fn write(&self, numbers: [Real; N]) {
        for (number, cell) in numbers.into_iter().zip(&self.0) {
            number.write(cell);
        }
    }
}

impl Shared<6> {
    #[inline]
    pub(super) fn get(&self) -> Velocity {
        let [x, y, z, turn @ ..] = self.read();
        Velocity {
            linear: Vec3::new(x, y, z),
            angular: Vec3::from_array(turn),
        }
    }

    #[inline]
    pub(super) fn set(&self, Velocity { linear, angular }: Velocity) {
        self.write([
            linear.x, linear.y, linear.z, angular.x, angular.y, angular.z,
        ]);
    }
}

impl Shared<7> {
    #[inline]
    pub(super) fn get(&self) -> Shift {
        let [x, y, z, turned @ ..] = self.read();
        Shift {
            moved: Vec3::new(x, y, z),
            turned: Quat::from_array(turned),
        }
    }

    fn set(&self, Shift { moved, turned }: Shift) {
        self.write([
            moved.x, moved.y, moved.z, turned.x, turned.y, turned.z, turned.w,
        ]);
    }
}

/// How a body answers an impulse: not at all when it is not dynamic. The inverse inertia is in
/// world axes, as the body is turned when the step starts.
#[derive(Clone, Copy, Debug)]
pub(super) struct Weight {
    pub(super) inverse_mass: Real,
    pub(super) inverse_inertia: Mat3,
}

const HELD: Weight = Weight {
    inverse_mass: 0.0,
    inverse_inertia: Mat3::ZERO,
}; // fixed: a body no impulse moves

/// What a substep makes of the velocities of a body: `(linear + gain) / slow`, and
/// `hold * ((angular + spin) / slow_spin)`. The drags are in the divisors, by the speed the body
/// ends with, so a great one stops at the speed of the medium.
#[derive(Clone, Copy, Debug)]
struct Drift {
    gain: Vec3,
    slow: Real,
    spin: Vec3,
    slow_spin: Real,
    hold: Mat3,
}

impl Drift {
    fn new(load: &LoadSum, weight: &Weight, drive: &Drive, gravity: Vec3, h: Real) -> Self {
        let (light, turns) = (weight.inverse_mass, weight.inverse_inertia);
        let force = load.force + load.drag_push;
        let pull = drive.gravity_scale * gravity + light * force + load.acceleration;
        let slow_spin = 1.0 + h * drive.angular_damping;
        Self {
            gain: h * pull,
            slow: 1.0 + h * (drive.linear_damping + light * load.drag),
            spin: h * (turns * (load.torque + load.angular_push)),
            slow_spin,
            hold: turning_left(h * load.angular_drag / slow_spin, turns),
        }
    }
}

/// The bodies of a step: the dynamic ones, the kinematic ones, and one that stands for every
/// static body.
#[derive(Default)]
pub(super) struct Movers {
    pub(super) velocity: Vec<Shared<6>>,
    pub(super) shift: Vec<Shared<7>>,
    pub(super) weight: Vec<Weight>,
    dynamic: usize,
    /// For each dynamic body; empty while no body has a load.
    drift: Vec<Drift>,
    /// How much faster gravity and the loads make each dynamic body in a substep.
    fall: Vec<Real>,
}

/// The rotation `turn` followed by `angular` for `h` seconds.
fn turn(turn: Quat, angular: Vec3, h: Real) -> Quat {
    let half = 0.5 * h * angular;
    let change = Quat::from_xyzw(half.x, half.y, half.z, 0.0) * turn;
    (turn + change).normalize()
}

/// The inverse inertia of a body in world axes.
pub(super) fn world_inertia(rotation: Quat, inverse: Mat3) -> Mat3 {
    let axes = Mat3::from_quat(rotation);
    axes * inverse * axes.transpose()
}

impl Movers {
    /// Takes the bodies as they are at the start of a step.
    pub(super) fn load(&mut self, bodies: &Bodies) {
        self.velocity.clear();
        self.weight.clear();
        let shared = |(v, w): (&Vec3, &Vec3)| Shared::new([v.x, v.y, v.z, w.x, w.y, w.z]);
        let dynamic = &bodies.dynamic;
        self.dynamic = dynamic.linear.len();
        let common = &dynamic.common;
        let speeds = dynamic.linear.iter().zip(&dynamic.angular);
        self.velocity.extend(speeds.map(shared));
        for (index, inverse) in dynamic.inverse_inertia.iter().enumerate() {
            self.weight.push(Weight {
                inverse_mass: common.mass[index].recip(),
                inverse_inertia: world_inertia(common.rotation[index], *inverse),
            });
        }
        let kinematic = &bodies.kinematic;
        let speeds = kinematic.linear.iter().zip(&kinematic.angular);
        self.velocity.extend(speeds.map(shared));
        self.velocity.push(shared((&Vec3::ZERO, &Vec3::ZERO)));
        self.weight.resize(self.velocity.len(), HELD);
        let still = || Shared::new([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        self.shift.clear();
        self.shift.resize_with(self.velocity.len(), still);
    }

    /// Where the body of a slot in use is among the movers.
    pub(super) fn index(&self, bodies: &Bodies, slot: u32) -> usize {
        match bodies.at(slot) {
            Some(place) if place.kind == BodyKind::Dynamic => place.index,
            Some(place) if place.kind == BodyKind::Kinematic => self.dynamic + place.index,
            _ => self.velocity.len() - 1,
        }
    }

    /// Works out what the loads do in each substep of `h` seconds. A step holds its loads.
    pub(super) fn bear(&mut self, dynamic: &Dynamic, gravity: Vec3, h: Real) {
        let bodies = dynamic.loads.iter().zip(&self.weight).zip(&dynamic.drive);
        let drift =
            bodies.map(|((load, weight), drive)| Drift::new(load, weight, drive, gravity, h));
        self.drift.clear();
        self.drift.extend(drift);
        let own = |drive: &Drive| (h * (drive.gravity_scale * gravity)).length();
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
    pub(super) fn push(&self, bodies: Range<usize>, gravity: Vec3, drive: &[Drive], h: Real) {
        for index in bodies.start..bodies.end.min(self.dynamic) {
            let Velocity { linear, angular } = self.velocity[index].get();
            let after = if let Some(drift) = self.drift.get(index) {
                Velocity {
                    linear: (linear + drift.gain) / drift.slow,
                    angular: drift.hold * ((angular + drift.spin) / drift.slow_spin),
                }
            } else {
                let drive = &drive[index];
                let pull = drive.gravity_scale * gravity;
                Velocity {
                    linear: (linear + h * pull) / (1.0 + h * drive.linear_damping),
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
                moved: moved + h * linear,
                turned: turn(turned, angular, h),
            });
        }
    }

    /// Gives the dynamic bodies back as the step leaves them.
    pub(super) fn store(&self, bodies: &mut Bodies) {
        let dynamic = &mut bodies.dynamic;
        let all = self.velocity.iter().zip(&self.shift).take(self.dynamic);
        for (index, (velocity, shift)) in all.enumerate() {
            let (Velocity { linear, angular }, shift) = (velocity.get(), shift.get());
            dynamic.linear[index] = linear;
            dynamic.angular[index] = angular;
            let (position, rest) = (&mut dynamic.common.position, &mut dynamic.rest);
            grid::advance(&mut position[index], &mut rest[index], shift.moved);
            let rotation = &mut dynamic.common.rotation[index];
            *rotation = (shift.turned * *rotation).normalize();
        }
    }
}
