//! The Soft Step solver: a step is `n` substeps, and each one solves the contacts once as soft
//! springs, moves the bodies, and solves them again rigid so the push that parted them leaves
//! no speed behind (the relax pass).
//!
//! The method and its formulas are from Erin Catto's article `Solver2D`
//! (<https://box2d.org/posts/2024/02/solver2d/>, read online 2026-12-25), written here for three
//! dimensions. The order is our decision (`docs/design/space-physics/physics-engine.md` section
//! 8): the soft pass solves only the push along the normal; friction belongs to the relax pass,
//! after the push of its own contact, at one point in the middle of it.
//!
//! The contacts are solved colour after colour, each colour on the threads the step is lent. No
//! two contacts of a colour touch the same moving body, so the result is that of one thread. What
//! the solver needs of a contact is in a row, and the rows lie in the order they are solved in.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use atlas_jobs::JobSystem;

use super::bodies::{Bodies, Drive};
use super::colours::{Colours, Link, BLOCK};
use super::contacts::Contact;
use super::inner::{Real, Vec3};
use super::integrate::{Movers, Shared, Shift, Velocity, Weight};
use super::share;
use crate::PhysicsSettings;

/// Contacts are strongly overdamped springs: they push out without a bounce.
const DAMPING_RATIO: Real = 10.0; // fixed: the overdamped value the method was proven with
/// The stiffest a contact gets, as a part of the substep rate. Chosen inside a window that was
/// measured (2026-12-26): at an eighth a column of five falls under 300; at a fifth a cube of a
/// thousand that starts deep in one of 1 is thrown out too fast, and at a quarter it rocks for
/// ever, since one relax pass a substep does not solve the pair. The ground is as stiff as any
/// body: at twice that a light cube between it and a heavy one rocks too.
const STIFFEST: Real = 0.18; // fixed: inside the window; the tests of `precise.rs` hold both ends
/// What a point carries without giving way, in weights of the mass it feels. The spring lets go of
/// a part of what a contact carries, so a contact sinks until its push makes up for it; under
/// this load it lets go of nothing. A cube on a cube needs exactly 2: the lower one carries two
/// weights, and between two equal cubes a point feels half the mass of one. The upper end is
/// measured: at 5 every contact of a stack of three holds so, and it sways. It makes up for the
/// limit of [`STIFFEST`], so it is worth the depth such a spring gives under it (64 µm by
/// default): a contact that is asked to be softer keeps its softness but for that.
const FREE: Real = 3.0; // fixed: between the 2 that is needed and the 5 that sways
/// A contact that closes slower than this (m/s) does not bounce, so a body comes to rest.
const BOUNCE_SPEED: Real = 1.0; // fixed: held by a test; a setting with OWN-46
/// A step of fewer contacts stays on the calling thread: to share it would take longer.
const FEW: usize = 4 * BLOCK; // fixed: changes the time of a step and never its result
/// How many bodies a thread moves at a time.
const BODIES: usize = 512; // fixed: changes the time of a step and never its result
/// How often a thread that waits for others looks before it offers its place to other programs,
/// and how often it does that before it leaves the step to them.
const SPINS: u32 = 200; // fixed: about the time a block takes, a few times over
const YIELDS: u32 = 1_000; // fixed: so no thread spins without a limit

/// A soft constraint, by the three numbers of the article and one of ours.
#[derive(Clone, Copy, Debug)]
struct Soft {
    bias_rate: Real,
    mass: Real,
    impulse: Real,
    /// The part of `impulse * push` it does not let go of, as the speed that part would give.
    free: Real,
}

/// No spring: the contact as it is.
const RIGID: Soft = Soft {
    bias_rate: 0.0,
    mass: 1.0,
    impulse: 0.0,
    free: 0.0,
}; // fixed: the neutral values of the four

impl Soft {
    /// `fall` is how fast its bodies get in a substep under their own weight.
    fn new(hertz: Real, h: Real, fall: Real) -> Self {
        let turn = 2.0 * std::f64::consts::PI as Real;
        let stiffest = turn * STIFFEST;
        let omega = turn * hertz;
        let a1 = 2.0 * DAMPING_RATIO + h * omega;
        let a2 = h * omega * a1;
        let a3 = 1.0 / (1.0 + a2);
        Self {
            bias_rate: omega / a1,
            mass: a2 * a3,
            impulse: a3,
            free: omega / a1 * FREE * fall * h / (stiffest * stiffest),
        }
    }
}

/// A point of a [`Row`]. Every impulse is per substep.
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
struct Row {
    /// Its bodies among the movers.
    bodies: [u32; 2],
    /// Unit, from the first body to the second.
    normal: Vec3,
    spots: [Spot; 4],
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

/// Fills the memory of the rows before they are made.
const EMPTY: Row = Row {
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
    }; 4],
    len: 0,
    soft: RIGID,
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

impl Row {
    /// The row of a contact between two of the movers: its spring, the masses its points feel,
    /// and how fast each closes before the step.
    fn new(contact: &Contact, bodies: [usize; 2], movers: &Movers, h: Real) -> Self {
        let weights = bodies.map(|i| &movers.weight[i]);
        let velocities = bodies.map(|i| movers.velocity[i].get());
        let normal = contact.normal;
        let hertz = contact.hertz.min(STIFFEST / h);
        let [fall_a, fall_b] = bodies.map(|i| movers.fall(i));
        let arms = contact.middle();
        let mut spots = EMPTY.spots;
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
            soft: Soft::new(hertz, h, fall_a.max(fall_b)),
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

    fn spots(&self) -> &[Spot] {
        &self.spots[..self.len]
    }

    fn spots_mut(&mut self) -> &mut [Spot] {
        &mut self.spots[..self.len]
    }

    /// Gives the contact what it carries to the next step.
    fn store(&self, contact: &mut Contact) {
        for (point, spot) in contact.points_mut().iter_mut().zip(self.spots()) {
            point.push = spot.push;
            point.most = spot.most;
        }
        contact.grip = self.grip;
        contact.twist = self.twist;
    }
}

/// What the solver keeps from step to step: memory only.
#[derive(Default)]
pub(super) struct Solver {
    movers: Movers,
    links: Vec<Link>,
    /// In the order of the colours.
    rows: Vec<Row>,
    /// The row of each contact.
    places: Vec<u32>,
}

/// What is done to every body, or to every contact, before the next is.
#[derive(Clone, Copy, Debug)]
enum Pass {
    Push,
    WarmStart,
    Springs,
    Advance,
    Relax,
    Bounce,
}

/// A part of a pass whose blocks may run at the same time: rows of one colour, or bodies.
type Phase = (Pass, Range<usize>);

/// The rows and their bodies while a step is solved.
struct Solve<'a> {
    movers: &'a Movers,
    /// The rows, cut into blocks. Those of a group share no moving body.
    blocks: Vec<Mutex<&'a mut [Row]>>,
    drive: &'a [Drive],
    gravity: Vec3,
    h: Real,
    /// The fastest an overlap is pushed apart.
    fastest: Real,
}

/// The place of the threads in the phases of a step. Each thread takes the next block that is
/// left, whoever is there, so the step waits for no thread that comes late or not at all.
#[derive(Default)]
struct Crew {
    /// The phase in the upper half, the next block of it in the lower.
    next: AtomicU64,
    /// How many blocks of the phase are done.
    done: AtomicUsize,
}

impl Crew {
    /// Works until the phases are over. None is empty.
    fn work(&self, phases: &[Phase], run: impl Fn(Pass, usize)) {
        loop {
            let next = self.next.fetch_add(1, Ordering::AcqRel);
            let (phase, block) = ((next >> 32) as usize, next as u32 as usize);
            let Some((pass, blocks)) = phases.get(phase) else {
                return;
            };
            if block < blocks.len() {
                run(*pass, blocks.start + block);
                if self.done.fetch_add(1, Ordering::AcqRel) + 1 == blocks.len() {
                    self.done.store(0, Ordering::Relaxed);
                    let after = (phase as u64 + 1) << 32;
                    self.next.store(after, Ordering::Release);
                }
            } else if !self.wait(phase) {
                return;
            }
        }
    }

    /// Waits until a phase is over. After a long wait it gives up: the threads that work at the
    /// phase go on without this one.
    fn wait(&self, phase: usize) -> bool {
        (0..SPINS + YIELDS).any(|turn| {
            if turn < SPINS {
                std::hint::spin_loop();
            } else {
                std::thread::yield_now();
            }
            (self.next.load(Ordering::Acquire) >> 32) as usize != phase
        })
    }
}

/// How fast the second body leaves the first at a point.
fn parting([a, b]: [&Velocity; 2], arm_a: Vec3, arm_b: Vec3) -> Vec3 {
    b.linear + b.angular.cross(arm_b) - a.linear - a.angular.cross(arm_a)
}

fn push(motion: &mut Velocity, weight: &Weight, arm: Vec3, impulse: Vec3) {
    if weight.inverse_mass > 0.0 {
        motion.linear += weight.inverse_mass * impulse;
        motion.angular += weight.inverse_inertia * arm.cross(impulse);
    }
}

fn spin(motion: &mut Velocity, weight: &Weight, impulse: Vec3) {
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

/// Friction at the middle of a contact, against turning and then against sliding, both at most
/// the friction coefficient times the push.
fn friction(contact: &mut Row, [a, b]: [&mut Velocity; 2], [wa, wb]: [&Weight; 2]) {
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

impl Solve<'_> {
    /// Runs one block of a pass.
    fn run(&self, pass: Pass, block: usize) {
        let bodies = || {
            let start = block * BODIES;
            start..(start + BODIES).min(self.movers.velocity.len())
        };
        match pass {
            Pass::Push => self.movers.push(bodies(), self.gravity, self.drive, self.h),
            Pass::Advance => self.movers.advance(bodies(), self.h),
            Pass::WarmStart => self.warm_start(block),
            Pass::Springs => self.normals(block, true),
            Pass::Relax => self.normals(block, false),
            Pass::Bounce => self.bounce(block),
        }
    }

    /// The phases of a step, for the groups of blocks of rows.
    fn phases(&self, groups: &[Range<usize>], substeps: u32) -> Vec<Phase> {
        let bodies = 0..self.movers.velocity.len().div_ceil(BODIES);
        let mut phases = Vec::new();
        let rows = |phases: &mut Vec<Phase>, pass| {
            phases.extend(groups.iter().map(|group| (pass, group.clone())));
        };
        for _ in 0..substeps {
            phases.push((Pass::Push, bodies.clone()));
            rows(&mut phases, Pass::WarmStart);
            rows(&mut phases, Pass::Springs);
            phases.push((Pass::Advance, bodies.clone()));
            rows(&mut phases, Pass::Relax);
        }
        rows(&mut phases, Pass::Bounce);
        phases
    }

    /// Runs `work` on every row of a block, with its bodies: their velocities, their weights and
    /// their places among the movers.
    fn each(
        &self,
        block: usize,
        work: impl Fn(&mut Row, &mut [Velocity; 2], [&Weight; 2], [usize; 2]),
    ) {
        // Only one thread takes a block of a phase, so none waits here.
        let mut rows = self.blocks[block]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for row in rows.iter_mut() {
            let bodies = row.bodies.map(|i| i as usize);
            let shared = bodies.map(|i| &self.movers.velocity[i]);
            let weights = bodies.map(|i| &self.movers.weight[i]);
            let mut velocities = shared.map(Shared::<6>::get);
            work(row, &mut velocities, weights, bodies);
            for i in 0..2 {
                // Many threads read a body that does not move, so none writes it.
                if weights[i].inverse_mass > 0.0 {
                    shared[i].set(velocities[i]);
                }
            }
        }
    }

    /// Pushes with what each contact carried in the substep before.
    fn warm_start(&self, block: usize) {
        self.each(block, |contact, [a, b], [wa, wb], _| {
            for point in contact.spots() {
                let impulse = point.push * contact.normal;
                push(a, wa, point.arm_a, -impulse);
                push(b, wb, point.arm_b, impulse);
            }
            let [arm_a, arm_b] = contact.middle;
            push(a, wa, arm_a, -contact.grip);
            push(b, wb, arm_b, contact.grip);
            let twist = contact.twist * contact.normal;
            spin(a, wa, -twist);
            spin(b, wb, twist);
        });
    }

    /// The push along the normals, as the spring of each contact, or rigid and then its friction.
    fn normals(&self, block: usize, springs: bool) {
        let (per_step, fastest) = (self.h.recip(), self.fastest);
        self.each(block, |contact, [a, b], [wa, wb], bodies| {
            let [sa, sb] = bodies.map(|i| self.movers.shift[i].get());
            let soft = springs.then_some(contact.soft);
            let normal = contact.normal;
            let round = contact.round.map(|radius| radius * normal);
            let mut one = |point: &mut Spot| {
                let gone = |shift: &Shift, arm| shift.moved + shift.turned * arm - arm;
                let gone_a = gone(&sa, point.arm_a - round[0]);
                let gone_b = gone(&sb, point.arm_b + round[1]);
                let gap = point.separation + (gone_b - gone_a).dot(normal);
                let (bias, spring) = match soft {
                    // The spring lets go of a part of what the contact carries in each substep.
                    // Only what is left over that part moves the bodies apart, so the limit is
                    // on that: a limit on the whole would also limit the weight carried.
                    Some(soft) => {
                        let kept = soft.impulse * point.push / (soft.mass * point.mass);
                        // Apart: only as much as would close the gap in this substep, by the same
                        // spring. Every landing ends at a gap of zero, so with a formula of its
                        // own there a rounding would choose between the two.
                        let rate = if gap > 0.0 { per_step } else { soft.bias_rate };
                        let bias = rate * gap - kept.min(soft.free);
                        (bias.max(-fastest - kept), soft)
                    }
                    None => (gap.max(0.0) * per_step, RIGID),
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
                contact.spots_mut().iter_mut().for_each(&mut one);
            } else {
                contact.spots_mut().iter_mut().rev().for_each(&mut one);
                friction(contact, [a, b], [wa, wb]);
            }
        });
    }

    /// Gives back the part of the closing speed that the restitution keeps.
    fn bounce(&self, block: usize) {
        self.each(block, |contact, [a, b], [wa, wb], _| {
            let (normal, restitution) = (contact.normal, contact.restitution);
            if restitution == 0.0 {
                return;
            }
            for point in contact.spots_mut() {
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

impl Solver {
    /// Advances the dynamic bodies by one step, on the threads of `jobs` when there is enough to
    /// share.
    pub(super) fn step(
        &mut self,
        settings: &PhysicsSettings,
        bodies: &mut Bodies,
        contacts: &mut [Contact],
        colours: &mut Colours,
        jobs: Option<&JobSystem>,
    ) {
        self.links.clear();
        self.links
            .extend(contacts.iter().map(|contact| contact.link));
        colours.assign(&mut self.links, bodies.slots());
        let jobs = jobs.filter(|jobs| jobs.threads() > 1 && contacts.len() > FEW);
        // One way into the pool for the whole step.
        let mut work = || self.solve(settings, bodies, contacts, colours, jobs);
        match jobs {
            Some(jobs) => jobs.run(work),
            None => work(),
        }
    }

    fn solve(
        &mut self,
        settings: &PhysicsSettings,
        bodies: &mut Bodies,
        contacts: &mut [Contact],
        colours: &Colours,
        jobs: Option<&JobSystem>,
    ) {
        let substeps = settings.solver.substeps;
        let h = settings.dt / f64::from(substeps) as Real;
        self.movers.load(bodies);
        self.movers.bear(&bodies.dynamic, settings.gravity, h);
        self.fill(bodies, contacts, colours, h, jobs);
        let (blocks, groups) = cut(&mut self.rows, colours);
        let solve = Solve {
            movers: &self.movers,
            blocks,
            drive: &bodies.dynamic.drive,
            gravity: settings.gravity,
            h,
            fastest: settings.solver.depenetration_speed,
        };
        let phases = solve.phases(&groups, substeps);
        let crew = Crew::default();
        let work = || crew.work(&phases, |pass, block| solve.run(pass, block));
        match jobs {
            Some(jobs) => jobs.parallel_for(jobs.threads(), 1, |_| work()),
            None => work(),
        }
        self.movers.store(bodies);
        self.store(contacts, jobs);
    }

    /// Makes the rows of the contacts, in the order of the colours.
    fn fill(
        &mut self,
        bodies: &Bodies,
        contacts: &[Contact],
        colours: &Colours,
        h: Real,
        jobs: Option<&JobSystem>,
    ) {
        self.places.resize(contacts.len(), 0);
        for (row, &index) in (0..).zip(colours.order()) {
            self.places[index as usize] = row;
        }
        self.rows.resize(contacts.len(), EMPTY);
        let movers = &self.movers;
        let rows = self.rows.chunks_mut(BLOCK);
        let mut blocks: Vec<_> = rows.zip(colours.order().chunks(BLOCK)).collect();
        share(jobs, &mut blocks, |(rows, order)| {
            for (row, &index) in rows.iter_mut().zip(*order) {
                let contact = &contacts[index as usize];
                let pair = [contact.pair.0, contact.pair.1];
                let among = pair.map(|slot| movers.index(bodies, slot));
                *row = Row::new(contact, among, movers, h);
            }
        });
    }

    /// Gives the contacts what they carry to the next step, and their colours.
    fn store(&self, contacts: &mut [Contact], jobs: Option<&JobSystem>) {
        let known = self.places.chunks(BLOCK).zip(self.links.chunks(BLOCK));
        let mut blocks: Vec<_> = contacts.chunks_mut(BLOCK).zip(known).collect();
        share(jobs, &mut blocks, |(contacts, (places, links))| {
            let known = places.iter().zip(*links);
            for (contact, (&place, link)) in contacts.iter_mut().zip(known) {
                contact.link = *link;
                self.rows[place as usize].store(contact);
            }
        });
    }
}

/// The rows cut as the colours say, and the blocks of each group.
fn cut<'a>(
    mut rows: &'a mut [Row],
    colours: &Colours,
) -> (Vec<Mutex<&'a mut [Row]>>, Vec<Range<usize>>) {
    let (mut blocks, mut groups) = (Vec::new(), Vec::new());
    for sizes in colours.groups() {
        let first = blocks.len();
        for &size in sizes {
            let (block, rest) = rows.split_at_mut(size);
            blocks.push(Mutex::new(block));
            rows = rest;
        }
        groups.push(first..blocks.len());
    }
    (blocks, groups)
}
