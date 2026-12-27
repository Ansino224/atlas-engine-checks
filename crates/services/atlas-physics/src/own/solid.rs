//! Three dimensions: the turns, the inertia and the shapes of [`Solid`], and the rows of its
//! contacts. The skeleton that runs them is in the other files, over [`Space`].

use atlas_collision::{manifold, CollisionWorld, Manifold, Rotation};
use atlas_math::det;

use super::contacts::{Contact, Point};
use super::inner::{Mat3, Quat, Real, Vec3};
use super::integrate::{Cell, Movers, Shared, Shift, Velocity, Weight};
use super::queries::Queries;
use super::solve::{Law, Row, Soft, BOUNCE_SPEED};
use super::space::{Acting, Form, Load, Numbers, Space, Turned, Vector};
use crate::types::{turning_left, LoadSum};
use crate::PhysicsSettings;

/// The space of three dimensions.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Solid;

impl Numbers for Vec3 {
    #[inline]
    fn each(self, see: impl FnMut(Real)) {
        self.to_array().into_iter().for_each(see);
    }
}

impl Numbers for Quat {
    #[inline]
    fn each(self, see: impl FnMut(Real)) {
        self.to_array().into_iter().for_each(see);
    }
}

impl Vector for Vec3 {
    const ZERO: Self = Self::ZERO; // fixed: no way at all

    #[inline]
    fn dot(self, other: Self) -> Real {
        self.dot(other)
    }

    #[inline]
    fn map(self, change: impl Fn(Real) -> Real) -> Self {
        Self::from_array(self.to_array().map(change))
    }
}

impl Form for atlas_collision::Shape<3> {
    fn reach(&self) -> Real {
        match *self {
            Self::Box { half } => Vec3::from_array(half).length(),
            Self::Ball { radius } => radius,
            Self::Capsule {
                half_height,
                radius,
            } => half_height + radius,
        }
    }

    fn round(&self) -> Real {
        match *self {
            Self::Box { .. } => 0.0,
            Self::Ball { radius } | Self::Capsule { radius, .. } => radius,
        }
    }
}

impl Load for LoadSum {
    type Place = Vec3;
    type Spin = Vec3;

    #[inline]
    fn acting(&self) -> Acting<Vec3, Vec3> {
        Acting {
            acceleration: self.acceleration,
            force: self.force,
            drag: self.drag,
            drag_push: self.drag_push,
            torque: self.torque,
            angular_drag: self.angular_drag,
            angular_push: self.angular_push,
        }
    }
}

impl Cell<Velocity<Solid>> for Shared<6> {
    fn new(velocity: Velocity<Solid>) -> Self {
        let cell = Self::of([0.0; 6]);
        cell.set(velocity);
        cell
    }

    #[inline]
    fn get(&self) -> Velocity<Solid> {
        let [x, y, z, turn @ ..] = self.read();
        Velocity {
            linear: Vec3::new(x, y, z),
            angular: Vec3::from_array(turn),
        }
    }

    #[inline]
    fn set(&self, Velocity { linear, angular }: Velocity<Solid>) {
        self.write([
            linear.x, linear.y, linear.z, angular.x, angular.y, angular.z,
        ]);
    }
}

impl Cell<Shift<Solid>> for Shared<7> {
    fn new(shift: Shift<Solid>) -> Self {
        let cell = Self::of([0.0; 7]);
        cell.set(shift);
        cell
    }

    #[inline]
    fn get(&self) -> Shift<Solid> {
        let [x, y, z, turned @ ..] = self.read();
        Shift {
            moved: Vec3::new(x, y, z),
            turned: Quat::from_array(turned),
        }
    }

    #[inline]
    fn set(&self, Shift { moved, turned }: Shift<Solid>) {
        self.write([
            moved.x, moved.y, moved.z, turned.x, turned.y, turned.z, turned.w,
        ]);
    }
}

impl Space for Solid {
    type Place = Vec3;
    type Turn = Quat;
    type Spin = Vec3;
    type Inertia = Mat3;
    type Grip = Vec3;
    type Twist = Real;
    type Points = [Point<Self>; Manifold::POINTS];
    type Shape = atlas_collision::Shape<3>;
    type World = CollisionWorld<3>;
    type Queries = Queries;
    type Load = LoadSum;
    type Row = SolidRow;
    type Speed = Shared<6>;
    type Gone = Shared<7>;

    const HELD: Mat3 = Mat3::ZERO; // fixed: no push gives a spin

    fn gravity(settings: &PhysicsSettings) -> Vec3 {
        settings.gravity
    }

    #[inline]
    fn turned(turn: Quat, way: Vec3) -> Vec3 {
        turn * way
    }

    #[inline]
    fn then(first: Quat, second: Quat) -> Quat {
        second * first
    }

    #[inline]
    fn tidy(turn: Quat) -> Quat {
        turn.normalize()
    }

    /// Its axis times its angle.
    fn way(from: Quat, to: Quat) -> Vec3 {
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

    /// Twice the sine of half the angle: the angle, for the small ones that matter.
    #[inline]
    fn angle(from: Quat, to: Quat) -> Real {
        2.0 * (to * from.conjugate()).xyz().length()
    }

    #[inline]
    fn spun(turn: Quat, spin: Vec3, h: Real) -> Quat {
        let half = 0.5 * h * spin;
        let change = Quat::from_xyzw(half.x, half.y, half.z, 0.0) * turn;
        (turn + change).normalize()
    }

    fn inertia(turn: Quat, inverse: Mat3) -> Mat3 {
        let axes = Mat3::from_quat(turn);
        axes * inverse * axes.transpose()
    }

    fn left(rate: Real, inverse: Mat3) -> Mat3 {
        turning_left(rate, inverse)
    }

    /// The turn of the body changes no length, so the body frame will do for the world.
    fn most(inverse: Mat3) -> Real {
        let most = inverse.x_axis.abs() + inverse.y_axis.abs() + inverse.z_axis.abs();
        most.max_element()
    }

    fn point(place: Vec3) -> [Real; 3] {
        place.to_array()
    }

    fn place(point: [Real; 3]) -> Vec3 {
        Vec3::from_array(point)
    }

    fn facing(turn: Quat) -> Rotation<3> {
        super::turned(turn)
    }

    fn grown(shape: &Self::Shape, by: Real) -> Self::Shape {
        shape.grown(by)
    }

    fn touch(
        [a, b]: [Turned<'_, Self>; 2],
        offset: Vec3,
        margin: Real,
        known: Option<Vec3>,
        mut meet: impl FnMut(Vec3, Real),
    ) -> Option<Vec3> {
        let manifold = manifold(a, b, offset, margin, known)?;
        for spot in manifold.spots() {
            meet(spot.offset, spot.separation);
        }
        Some(manifold.normal)
    }
}

/// A `Real` of either precision as an `f64` (widening `f32` is exact).
fn wide(x: impl Into<f64>) -> f64 {
    x.into()
}

/// A point of a [`SolidRow`]. Every impulse is per substep.
#[derive(Clone, Copy, Debug, Default)]
struct Spot {
    /// From the centre of each body.
    arm_a: Vec3,
    arm_b: Vec3,
    /// The gap at the start of the step.
    separation: Real,
    /// The inverse of the mass the normal feels.
    mass: Real,
    /// The push along the normal in the last substep, and the largest of the step.
    push: Real,
    most: Real,
    /// How fast the bodies part along the normal when the step starts.
    parting: Real,
    /// From the point to the middle of the contact.
    lever: Real,
}

/// What the solver needs of a contact.
#[derive(Clone, Copy, Debug)]
pub(super) struct SolidRow {
    /// Its bodies among the movers.
    bodies: [u32; 2],
    /// Unit, from the first body to the second.
    normal: Vec3,
    spots: [Spot; Manifold::POINTS],
    len: usize,
    soft: Soft,
    round: [Real; 2],
    friction: Real,
    restitution: Real,
    surface: Vec3,
    /// The friction of the last substep, on the second body, and that against turning.
    grip: Vec3,
    twist: Real,
    /// From the centre of each body to where friction holds.
    middle: [Vec3; 2],
    /// How much a push against turning turns.
    turning: Real,
    /// How much of the velocity along each of the two ways across the normal a push along them
    /// gives, and the inverse of the determinant of that.
    sliding: [Real; 4],
}

impl SolidRow {
    fn spots(&self) -> &[Spot] {
        &self.spots[..self.len]
    }

    fn spots_mut(&mut self) -> &mut [Spot] {
        &mut self.spots[..self.len]
    }
}

/// How fast the second body leaves the first at a point.
fn parting([a, b]: [&Velocity<Solid>; 2], arm_a: Vec3, arm_b: Vec3) -> Vec3 {
    b.linear + b.angular.cross(arm_b) - a.linear - a.angular.cross(arm_a)
}

fn push(motion: &mut Velocity<Solid>, weight: &Weight<Solid>, arm: Vec3, impulse: Vec3) {
    if weight.inverse_mass > 0.0 {
        motion.linear += weight.inverse_mass * impulse;
        motion.angular += weight.inverse_inertia * arm.cross(impulse);
    }
}

fn spin(motion: &mut Velocity<Solid>, weight: &Weight<Solid>, impulse: Vec3) {
    if weight.inverse_mass > 0.0 {
        motion.angular += weight.inverse_inertia * impulse;
    }
}

/// How much of the velocity along `to` an impulse along `along` gives at the arms.
fn answer([a, b]: [&Weight<Solid>; 2], arms: (Vec3, Vec3), along: Vec3, to: Vec3) -> Real {
    let turned = |weight: &Weight<Solid>, arm: Vec3| {
        let spin = weight.inverse_inertia * arm.cross(along);
        spin.dot(arm.cross(to))
    };
    (a.inverse_mass + b.inverse_mass) * along.dot(to) + turned(a, arms.0) + turned(b, arms.1)
}

/// Friction at the middle of a contact, against turning and then against sliding, both at most
/// the friction coefficient times the push.
fn friction(
    contact: &mut SolidRow,
    [a, b]: [&mut Velocity<Solid>; 2],
    [wa, wb]: [&Weight<Solid>; 2],
) {
    let normal = contact.normal;
    let arms = contact.middle;
    let (mut press, mut lever) = (0.0, 0.0);
    for point in contact.spots() {
        press += point.push;
        lever += point.push * point.lever;
    }
    let turning = (b.angular - a.angular).dot(normal);
    let most = contact.friction * lever;
    let wanted = contact.twist - turning / contact.turning;
    let twist = wanted.clamp(-most, most);
    let change = (twist - contact.twist) * normal;
    contact.twist = twist;
    spin(a, wa, -change);
    spin(b, wb, change);

    let (u, v) = normal.any_orthonormal_pair();
    let sliding = parting([a, b], arms[0], arms[1]) + contact.surface;
    let slip = [sliding.dot(u), sliding.dot(v)];
    let [uu, uv, vv, share] = contact.sliding;
    let stop =
        u * (share * (uv * slip[1] - vv * slip[0])) + v * (share * (uv * slip[0] - uu * slip[1]));
    let grip = (contact.grip + stop).clamp_length_max(contact.friction * press);
    let change = grip - contact.grip;
    contact.grip = grip;
    push(a, wa, arms[0], -change);
    push(b, wb, arms[1], change);
}

impl Row<Solid> for SolidRow {
    const EMPTY: Self = Self {
        bodies: [0; 2],
        normal: Vec3::ZERO,
        spots: [Spot {
            arm_a: Vec3::ZERO,
            arm_b: Vec3::ZERO,
            separation: 0.0,
            mass: 0.0,
            push: 0.0,
            most: 0.0,
            parting: 0.0,
            lever: 0.0,
        }; Manifold::POINTS],
        len: 0,
        soft: Soft::RIGID,
        round: [0.0; 2],
        friction: 0.0,
        restitution: 0.0,
        surface: Vec3::ZERO,
        grip: Vec3::ZERO,
        twist: 0.0,
        middle: [Vec3::ZERO; 2],
        turning: 0.0,
        sliding: [0.0; 4],
    }; // fixed: a row without a point

    fn new(contact: &Contact, bodies: [usize; 2], movers: &Movers<Solid>, soft: Soft) -> Self {
        let weights = bodies.map(|i| &movers.weight[i]);
        let velocities = bodies.map(|i| movers.velocity[i].get());
        let normal = contact.normal;
        let arms = contact.middle();
        let mut spots = Self::EMPTY.spots;
        for (spot, point) in spots.iter_mut().zip(contact.points()) {
            let own = (point.arm_a, point.arm_b);
            *spot = Spot {
                arm_a: point.arm_a,
                arm_b: point.arm_b,
                separation: point.separation,
                mass: answer(weights, own, normal, normal).recip(),
                push: point.push,
                most: 0.0,
                parting: parting(velocities.each_ref(), own.0, own.1).dot(normal),
                lever: point.arm_a.distance(arms.0),
            };
        }
        let inertia = weights[0].inverse_inertia + weights[1].inverse_inertia;
        let (u, v) = normal.any_orthonormal_pair();
        let mass = |along, to| answer(weights, arms, along, to);
        let (uu, uv, vv) = (mass(u, u), mass(u, v), mass(v, v));
        Self {
            bodies: bodies.map(|i| i as u32),
            normal,
            spots,
            len: contact.points().len(),
            soft,
            round: contact.round,
            friction: contact.friction,
            restitution: contact.restitution,
            surface: contact.surface,
            grip: contact.grip - contact.grip.dot(normal) * normal,
            twist: contact.twist,
            middle: [arms.0, arms.1],
            turning: (inertia * normal).dot(normal),
            sliding: [uu, uv, vv, 1.0 / (uu * vv - uv * uv)],
        }
    }

    #[inline]
    fn bodies(&self) -> [u32; 2] {
        self.bodies
    }

    #[inline]
    fn warm_start(&self, [a, b]: &mut [Velocity<Solid>; 2], [wa, wb]: [&Weight<Solid>; 2]) {
        for point in self.spots() {
            let impulse = point.push * self.normal;
            push(a, wa, point.arm_a, -impulse);
            push(b, wb, point.arm_b, impulse);
        }
        let [arm_a, arm_b] = self.middle;
        push(a, wa, arm_a, -self.grip);
        push(b, wb, arm_b, self.grip);
        let twist = self.twist * self.normal;
        spin(a, wa, -twist);
        spin(b, wb, twist);
    }

    #[inline]
    fn hold(
        &mut self,
        [a, b]: &mut [Velocity<Solid>; 2],
        [wa, wb]: [&Weight<Solid>; 2],
        [sa, sb]: [Shift<Solid>; 2],
        law: Law,
    ) {
        let (normal, soft) = (self.normal, self.soft);
        let round = self.round.map(|radius| radius * normal);
        let mut one = |point: &mut Spot| {
            let gone = |shift: &Shift<Solid>, arm| shift.moved + shift.turned * arm - arm;
            let gone_a = gone(&sa, point.arm_a - round[0]);
            let gone_b = gone(&sb, point.arm_b + round[1]);
            let gap = point.separation + (gone_b - gone_a).dot(normal);
            let speed = parting([a, b], point.arm_a, point.arm_b).dot(normal);
            let pushed = law.push(&soft, point.push, point.mass, gap, speed);
            let impulse = (pushed - point.push) * normal;
            point.push = pushed;
            point.most = point.most.max(pushed);
            push(a, wa, point.arm_a, -impulse);
            push(b, wb, point.arm_b, impulse);
        };
        // Back in the relax pass, so no corner always comes first.
        if law.springs {
            self.spots_mut().iter_mut().for_each(&mut one);
        } else {
            self.spots_mut().iter_mut().rev().for_each(&mut one);
            friction(self, [a, b], [wa, wb]);
        }
    }

    #[inline]
    fn bounce(&mut self, [a, b]: &mut [Velocity<Solid>; 2], [wa, wb]: [&Weight<Solid>; 2]) {
        let (normal, restitution) = (self.normal, self.restitution);
        if restitution == 0.0 {
            return;
        }
        for point in self.spots_mut() {
            if point.parting > -BOUNCE_SPEED || point.most == 0.0 {
                continue;
            }
            let speed = parting([a, b], point.arm_a, point.arm_b).dot(normal);
            let change = -point.mass * (speed + restitution * point.parting);
            let pushed = (point.push + change).max(0.0);
            let impulse = (pushed - point.push) * normal;
            point.push = pushed;
            push(a, wa, point.arm_a, -impulse);
            push(b, wb, point.arm_b, impulse);
        }
    }

    fn store(&self, contact: &mut Contact) {
        for (point, spot) in contact.points_mut().iter_mut().zip(self.spots()) {
            point.push = spot.push;
            point.most = spot.most;
        }
        contact.grip = self.grip;
        contact.twist = self.twist;
    }
}
