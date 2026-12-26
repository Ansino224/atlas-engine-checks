//! The Soft Step solver: a step is `n` substeps, and each one solves the contacts once as soft
//! springs, moves the bodies, and solves them again rigid so the push that parted them leaves
//! no speed behind (the relax pass).
//!
//! The method and its formulas are from Erin Catto's article `Solver2D`
//! (<https://box2d.org/posts/2024/02/solver2d/>, read online 2026-12-25), written here for three
//! dimensions and then over a [`Space`]. The order is our decision (`docs/design/space-physics/physics-engine.md` section
//! 8): the soft pass solves only the push along the normal; friction belongs to the relax pass,
//! after the push of its own contact, at one point in the middle of it.
//!
//! The contacts are solved colour after colour, each colour on the threads the step is lent. No
//! two contacts of a colour touch the same moving body, so the result is that of one thread. What
//! the solver needs of a contact is in a [`Row`], which each space writes for itself, and the rows
//! lie in the order they are solved in.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use atlas_jobs::JobSystem;

use super::bodies::{Bodies, Drive};
use super::colours::{Colours, Link, BLOCK};
use super::contacts::Contact;
use super::inner::Real;
use super::integrate::{Cell, Movers, Shift, Velocity, Weight};
use super::share;
use super::space::Space;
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
pub(super) const BOUNCE_SPEED: Real = 1.0; // fixed: held by a test; a setting with OWN-46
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
pub(super) struct Soft {
    bias_rate: Real,
    mass: Real,
    impulse: Real,
    /// The part of `impulse * push` it does not let go of, as the speed that part would give.
    free: Real,
}

impl Soft {
    /// No spring: the contact as it is.
    pub(super) const RIGID: Self = Self {
        bias_rate: 0.0,
        mass: 1.0,
        impulse: 0.0,
        free: 0.0,
    }; // fixed: the neutral values of the four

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

/// How a pass asks for the push of a point.
#[derive(Clone, Copy, Debug)]
pub(super) struct Law {
    /// By the spring of each contact, or as rigid as it is.
    pub(super) springs: bool,
    /// The inverse of the substep.
    per_step: Real,
    /// The fastest an overlap is pushed apart.
    fastest: Real,
}

impl Law {
    /// The push of a point that carries `push` and feels a mass of `mass`, after a pass that finds
    /// it with this gap, parting this fast.
    #[inline]
    pub(super) fn push(self, soft: &Soft, push: Real, mass: Real, gap: Real, speed: Real) -> Real {
        let (bias, spring) = if self.springs {
            // The spring lets go of a part of what the contact carries in each substep.
            // Only what is left over that part moves the bodies apart, so the limit is
            // on that: a limit on the whole would also limit the weight carried.
            let kept = soft.impulse * push / (soft.mass * mass);
            // Apart: only as much as would close the gap in this substep, by the same
            // spring. Every landing ends at a gap of zero, so with a formula of its
            // own there a rounding would choose between the two.
            let rate = if gap > 0.0 {
                self.per_step
            } else {
                soft.bias_rate
            };
            let bias = rate * gap - kept.min(soft.free);
            (bias.max(-self.fastest - kept), soft)
        } else {
            (gap.max(0.0) * self.per_step, &Soft::RIGID)
        };
        let change = -mass * spring.mass * (speed + bias) - spring.impulse * push;
        (push + change).max(0.0)
    }
}

/// What the solver needs of a contact in a space: its points with their pushes, and its friction.
/// Every impulse is per substep.
pub(super) trait Row<S: Space>: Copy + Send + Sync {
    /// One without a point: it fills the memory of the rows before they are made.
    const EMPTY: Self;

    /// The row of a contact between two of the movers: the masses its points feel, and how fast
    /// each closes before the step.
    fn new(contact: &Contact<S>, bodies: [usize; 2], movers: &Movers<S>, soft: Soft) -> Self;

    /// Its bodies among the movers.
    fn bodies(&self) -> [u32; 2];

    /// Pushes with what the contact carried in the substep before.
    fn warm_start(&self, velocities: &mut [Velocity<S>; 2], weights: [&Weight<S>; 2]);

    /// The push along the normal, and in the pass without springs then the friction. `shifts` is
    /// how far the bodies have gone in the step.
    fn hold(
        &mut self,
        velocities: &mut [Velocity<S>; 2],
        weights: [&Weight<S>; 2],
        shifts: [Shift<S>; 2],
        law: Law,
    );

    /// Gives back the part of the closing speed that the restitution keeps.
    fn bounce(&mut self, velocities: &mut [Velocity<S>; 2], weights: [&Weight<S>; 2]);

    /// Gives the contact what it carries to the next step.
    fn store(&self, contact: &mut Contact<S>);
}

/// What the solver keeps from step to step: memory only.
#[derive(Default)]
pub(super) struct Solver<S: Space> {
    movers: Movers<S>,
    links: Vec<Link>,
    /// In the order of the colours.
    rows: Vec<<S as Space>::Row>,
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
struct Solve<'a, S: Space> {
    movers: &'a Movers<S>,
    /// The rows, cut into blocks. Those of a group share no moving body.
    blocks: Vec<Mutex<&'a mut [S::Row]>>,
    drive: &'a [Drive],
    gravity: S::Place,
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

impl<S: Space> Solve<'_, S> {
    /// Runs one block of a pass.
    fn run(&self, pass: Pass, block: usize) {
        let bodies = || {
            let start = block * BODIES;
            start..(start + BODIES).min(self.movers.velocity.len())
        };
        match pass {
            Pass::Push => self.movers.push(bodies(), self.gravity, self.drive, self.h),
            Pass::Advance => self.movers.advance(bodies(), self.h),
            Pass::WarmStart => {
                self.each(block, |row, velocities, weights, _| {
                    row.warm_start(velocities, weights);
                });
            }
            Pass::Springs => self.hold(block, true),
            Pass::Relax => self.hold(block, false),
            Pass::Bounce => {
                self.each(block, |row, velocities, weights, _| {
                    row.bounce(velocities, weights);
                });
            }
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
        work: impl Fn(&mut S::Row, &mut [Velocity<S>; 2], [&Weight<S>; 2], [usize; 2]),
    ) {
        // Only one thread takes a block of a phase, so none waits here.
        let mut rows = self.blocks[block]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for row in rows.iter_mut() {
            let bodies = row.bodies().map(|i| i as usize);
            let shared = bodies.map(|i| &self.movers.velocity[i]);
            let weights = bodies.map(|i| &self.movers.weight[i]);
            let mut velocities = shared.map(Cell::get);
            work(row, &mut velocities, weights, bodies);
            for i in 0..2 {
                // Many threads read a body that does not move, so none writes it.
                if weights[i].inverse_mass > 0.0 {
                    shared[i].set(velocities[i]);
                }
            }
        }
    }

    /// The push along the normals, as the spring of each contact, or rigid and then its friction.
    fn hold(&self, block: usize, springs: bool) {
        let law = Law {
            springs,
            per_step: self.h.recip(),
            fastest: self.fastest,
        };
        self.each(block, |row, velocities, weights, bodies| {
            let shifts = bodies.map(|i| self.movers.shift[i].get());
            row.hold(velocities, weights, shifts, law);
        });
    }
}

impl<S: Space> Solver<S> {
    /// Advances the dynamic bodies by one step, on the threads of `jobs` when there is enough to
    /// share.
    pub(super) fn step(
        &mut self,
        settings: &PhysicsSettings,
        bodies: &mut Bodies<S>,
        contacts: &mut [Contact<S>],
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
        bodies: &mut Bodies<S>,
        contacts: &mut [Contact<S>],
        colours: &Colours,
        jobs: Option<&JobSystem>,
    ) {
        let substeps = settings.solver.substeps;
        let gravity = S::gravity(settings);
        let h = settings.dt / f64::from(substeps) as Real;
        self.movers.load(bodies);
        self.movers.bear(&bodies.dynamic, gravity, h);
        self.fill(bodies, contacts, colours, h, jobs);
        let (blocks, groups) = cut(&mut self.rows, colours);
        let solve = Solve {
            movers: &self.movers,
            blocks,
            drive: &bodies.dynamic.drive,
            gravity,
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
        bodies: &Bodies<S>,
        contacts: &[Contact<S>],
        colours: &Colours,
        h: Real,
        jobs: Option<&JobSystem>,
    ) {
        self.places.resize(contacts.len(), 0);
        for (row, &index) in (0..).zip(colours.order()) {
            self.places[index as usize] = row;
        }
        self.rows.resize(contacts.len(), S::Row::EMPTY);
        let movers = &self.movers;
        let rows = self.rows.chunks_mut(BLOCK);
        let mut blocks: Vec<_> = rows.zip(colours.order().chunks(BLOCK)).collect();
        share(jobs, &mut blocks, |(rows, order)| {
            for (row, &index) in rows.iter_mut().zip(*order) {
                let contact = &contacts[index as usize];
                let pair = [contact.pair.0, contact.pair.1];
                let among = pair.map(|slot| movers.index(bodies, slot));
                let [fall_a, fall_b] = among.map(|i| movers.fall(i));
                let hertz = contact.hertz.min(STIFFEST / h);
                let soft = Soft::new(hertz, h, fall_a.max(fall_b));
                *row = S::Row::new(contact, among, movers, soft);
            }
        });
    }

    /// Gives the contacts what they carry to the next step, and their colours.
    fn store(&self, contacts: &mut [Contact<S>], jobs: Option<&JobSystem>) {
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
fn cut<'a, R>(
    mut rows: &'a mut [R],
    colours: &Colours,
) -> (Vec<Mutex<&'a mut [R]>>, Vec<Range<usize>>) {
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
