//! The Soft Step solver: a step is `n` substeps, and each one solves the contacts once as soft
//! springs, moves the bodies, and solves them again rigid so the push that parted them leaves
//! no speed behind (the relax pass).
//!
//! The method and its formulas are from Erin Catto's article `Solver2D`
//! (<https://box2d.org/posts/2024/02/solver2d/>, read online 2026-12-25), written here for three
//! dimensions. The order is our decision (`docs/design/space-physics/physics-engine.md` section
//! 8): the soft pass solves only the push along the normal; friction belongs to the relax pass,
//! last, at one point in the middle of the contact.
//!
//! The contacts are solved colour after colour on one thread. No two contacts of a colour touch
//! the same moving body, so a colour may later run on many threads with the same result.

use super::bodies::Bodies;
use super::colours::Colours;
use super::contacts::{Contact, Contacts, Point};
use super::inner::{Real, Vec3};
use super::integrate::{Motion, Movers, Weight};
use crate::PhysicsSettings;

/// Contacts are strongly overdamped springs: they push out without a bounce.
const DAMPING_RATIO: Real = 10.0; // fixed: the overdamped value the method was proven with
/// The stiffest a contact between two moving bodies gets, as a part of the substep rate. At a
/// quarter (the limit of [`PhysicsSettings::contact_hertz`]) a stack of five boxes a little off
/// centre shook for ever; at a fifth it goes quiet in seconds, at an eighth in one (measured
/// 2026-12-25). `Box3D` stops at an eighth too (read online, PH-22).
const STIFFEST: Real = 0.125; // fixed: the largest measured to be quiet, with room to spare
/// A contact that closes slower than this (m/s) does not bounce, so a body comes to rest.
const BOUNCE_SPEED: Real = 1.0; // fixed: held by a test; a setting with OWN-46

/// A soft constraint, by the three numbers of the article.
#[derive(Clone, Copy, Debug)]
pub(super) struct Soft {
    bias_rate: Real,
    mass: Real,
    impulse: Real,
}

/// No spring: the contact as it is.
pub(super) const RIGID: Soft = Soft {
    bias_rate: 0.0,
    mass: 1.0,
    impulse: 0.0,
}; // fixed: the neutral values of the three

impl Soft {
    fn new(hertz: Real, h: Real) -> Self {
        let omega = 2.0 * std::f64::consts::PI as Real * hertz;
        let a1 = 2.0 * DAMPING_RATIO + h * omega;
        let a2 = h * omega * a1;
        let a3 = 1.0 / (1.0 + a2);
        Self {
            bias_rate: omega / a1,
            mass: a2 * a3,
            impulse: a3,
        }
    }
}

/// The contacts and their bodies while a step is solved.
struct Solve<'a> {
    contacts: &'a mut [Contact],
    /// For each contact, its bodies among the movers.
    bodies: Vec<[usize; 2]>,
    order: &'a [u32],
    movers: &'a mut Movers,
    h: Real,
    /// The fastest an overlap is pushed apart.
    fastest: Real,
}

/// How fast the second body leaves the first at a point.
fn parting([a, b]: [&Motion; 2], arm_a: Vec3, arm_b: Vec3) -> Vec3 {
    b.linear + b.angular.cross(arm_b) - a.linear - a.angular.cross(arm_a)
}

fn push(motion: &mut Motion, weight: &Weight, arm: Vec3, impulse: Vec3) {
    if weight.inverse_mass > 0.0 {
        motion.linear += weight.inverse_mass * impulse;
        motion.angular += weight.inverse_inertia * arm.cross(impulse);
    }
}

fn spin(motion: &mut Motion, weight: &Weight, impulse: Vec3) {
    if weight.inverse_mass > 0.0 {
        motion.angular += weight.inverse_inertia * impulse;
    }
}

/// How much of the velocity along `to` an impulse along `along` gives at the arms.
fn answer([a, b]: [&Weight; 2], arms: (Vec3, Vec3), along: Vec3, to: Vec3) -> Real {
    let turned = |weight: &Weight, arm: Vec3| {
        let spin = weight.inverse_inertia * arm.cross(along);
        spin.dot(arm.cross(to))
    };
    (a.inverse_mass + b.inverse_mass) * along.dot(to) + turned(a, arms.0) + turned(b, arms.1)
}

impl Solve<'_> {
    /// The spring of each contact, the masses its points feel, and how fast each closes before
    /// the step.
    fn prepare(&mut self) {
        let h = self.h;
        for (contact, bodies) in self.contacts.iter_mut().zip(&self.bodies) {
            let weights = bodies.map(|i| &self.movers.weight[i]);
            let motions = bodies.map(|i| &self.movers.motion[i]);
            let normal = contact.normal;
            let hertz = contact.hertz.min(STIFFEST / h);
            // A body that does not move holds twice as firmly, as in the Rapier backend.
            let held = contact.link.a.is_none() || contact.link.b.is_none();
            contact.soft = Soft::new(if held { 2.0 * hertz } else { hertz }, h);
            contact.grip -= contact.grip.dot(normal) * normal;
            for point in contact.points_mut() {
                let arms = (point.arm_a, point.arm_b);
                point.mass = answer(weights, arms, normal, normal).recip();
                point.parting = parting(motions, arms.0, arms.1).dot(normal);
                point.most = 0.0;
            }
        }
    }

    /// Runs `work` on every contact, colour after colour, with its bodies.
    fn each(&mut self, mut work: impl FnMut(&mut Contact, &mut [Motion; 2], [&Weight; 2])) {
        for &index in self.order {
            let bodies = self.bodies[index as usize];
            let mut motions = bodies.map(|i| self.movers.motion[i]);
            let weights = bodies.map(|i| &self.movers.weight[i]);
            work(&mut self.contacts[index as usize], &mut motions, weights);
            // A held body is written too: no impulse changes it (`push`, `spin`).
            for (i, motion) in bodies.into_iter().zip(motions) {
                self.movers.motion[i] = motion;
            }
        }
    }

    /// Pushes with what each contact carried in the substep before.
    fn warm_start(&mut self) {
        self.each(|contact, [a, b], [wa, wb]| {
            for point in contact.points() {
                let impulse = point.push * contact.normal;
                push(a, wa, point.arm_a, -impulse);
                push(b, wb, point.arm_b, impulse);
            }
            let (arm_a, arm_b) = contact.middle();
            push(a, wa, arm_a, -contact.grip);
            push(b, wb, arm_b, contact.grip);
            let twist = contact.twist * contact.normal;
            spin(a, wa, -twist);
            spin(b, wb, twist);
        });
    }

    /// The push along the normals, as the spring of each contact or rigid.
    fn normals(&mut self, springs: bool) {
        let (h, fastest) = (self.h, self.fastest);
        self.each(|contact, [a, b], [wa, wb]| {
            let soft = springs.then_some(contact.soft);
            let normal = contact.normal;
            let round = contact.round.map(|radius| radius * normal);
            let mut one = |point: &mut Point| {
                let gone = |motion: &Motion, arm| motion.moved + motion.turned * arm - arm;
                let gone_a = gone(a, point.arm_a - round[0]);
                let gone_b = gone(b, point.arm_b + round[1]);
                let gap = point.separation + (gone_b - gone_a).dot(normal);
                let (bias, spring) = match soft {
                    // Apart: only as much as would close the gap in this substep.
                    _ if gap > 0.0 => (gap / h, RIGID),
                    // The spring lets go of a part of what the contact carries in each substep.
                    // Only what is left over that part moves the bodies apart, so the limit is
                    // on that: a limit on the whole would also limit the weight carried.
                    Some(soft) => {
                        let kept = soft.impulse * point.push / (soft.mass * point.mass);
                        ((soft.bias_rate * gap).max(-fastest - kept), soft)
                    }
                    None => (0.0, RIGID),
                };
                let speed = parting([a, b], point.arm_a, point.arm_b).dot(normal);
                let change =
                    -point.mass * spring.mass * (speed + bias) - spring.impulse * point.push;
                let pushed = (point.push + change).max(0.0);
                let impulse = (pushed - point.push) * normal;
                point.push = pushed;
                point.most = point.most.max(pushed);
                push(a, wa, point.arm_a, -impulse);
                push(b, wb, point.arm_b, impulse);
            };
            // Back in the relax pass, so no corner always comes first.
            if soft.is_some() {
                contact.points_mut().iter_mut().for_each(&mut one);
            } else {
                contact.points_mut().iter_mut().rev().for_each(&mut one);
            }
        });
    }

    /// Friction at the middle of each contact, against turning and then against sliding, both
    /// at most the friction coefficient times the push.
    fn frictions(&mut self) {
        self.each(|contact, [a, b], [wa, wb]| {
            let normal = contact.normal;
            let arms = contact.middle();
            let (mut press, mut lever) = (0.0, 0.0);
            for point in contact.points() {
                press += point.push;
                lever += point.push * point.arm_a.distance(arms.0);
            }
            let inertia = wa.inverse_inertia + wb.inverse_inertia;
            let turning = (b.angular - a.angular).dot(normal);
            let most = contact.friction * lever;
            let wanted = contact.twist - turning / (inertia * normal).dot(normal);
            let twist = wanted.clamp(-most, most);
            let change = (twist - contact.twist) * normal;
            contact.twist = twist;
            spin(a, wa, -change);
            spin(b, wb, change);

            let (u, v) = normal.any_orthonormal_pair();
            let sliding = parting([a, b], arms.0, arms.1) + contact.surface;
            let slip = [sliding.dot(u), sliding.dot(v)];
            let mass = |along, to| answer([wa, wb], arms, along, to);
            let (uu, uv, vv) = (mass(u, u), mass(u, v), mass(v, v));
            let share = 1.0 / (uu * vv - uv * uv);
            let stop = u * (share * (uv * slip[1] - vv * slip[0]))
                + v * (share * (uv * slip[0] - uu * slip[1]));
            let grip = (contact.grip + stop).clamp_length_max(contact.friction * press);
            let change = grip - contact.grip;
            contact.grip = grip;
            push(a, wa, arms.0, -change);
            push(b, wb, arms.1, change);
        });
    }

    /// Gives back the part of the closing speed that the restitution keeps.
    fn bounce(&mut self) {
        self.each(|contact, [a, b], [wa, wb]| {
            let (normal, restitution) = (contact.normal, contact.restitution);
            if restitution == 0.0 {
                return;
            }
            for point in contact.points_mut() {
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
        });
    }
}

/// Advances the dynamic bodies by one step.
pub(super) fn step(
    settings: &PhysicsSettings,
    bodies: &mut Bodies,
    contacts: &mut Contacts,
    colours: &Colours,
    movers: &mut Movers,
) {
    let substeps = settings.solver.substeps;
    let h = settings.dt / f64::from(substeps) as Real;
    movers.load(bodies);
    movers.bear(&bodies.dynamic, settings.gravity, h);
    let index = |slot| movers.index(bodies, slot);
    let pairs = contacts.list.iter();
    let mut solve = Solve {
        bodies: pairs.map(|c| [index(c.pair.0), index(c.pair.1)]).collect(),
        contacts: &mut contacts.list,
        order: colours.order(),
        movers,
        h,
        fastest: settings.solver.depenetration_speed,
    };
    solve.prepare();
    for _ in 0..substeps {
        let drive = &bodies.dynamic.drive;
        solve.movers.push(settings.gravity, drive, h);
        solve.warm_start();
        solve.normals(true);
        solve.movers.advance(h);
        solve.normals(false);
        solve.frictions();
    }
    solve.bounce();
    movers.store(bodies);
}
