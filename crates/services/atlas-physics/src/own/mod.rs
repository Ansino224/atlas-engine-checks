//! Our own rigid-body backend (ADR 0015), the first slice of milestone 4c-1, behind the `own`
//! feature. Rapier stays the default backend and the oracle of its tests.
//!
//! What it has: static, kinematic and dynamic bodies with one ball, box or capsule each, in
//! arrays by kind; gravity, loads, impulses and damping; the contacts of `atlas-collision`;
//! contact colours in an order that comes from the scene; the Soft Step solver; the state hash.
//! What it lacks is refused with `ATL-PHYS-0003` (`docs/limitations/atlas-physics.md`), never
//! ignored. What rests sleeps, group by group ([`islands`]).
//!
//! A step is, in the four stages of [`Stage`]: the targets of the kinematic bodies become velocities, `atlas-collision` finds the
//! pairs (on the threads of the pool it is lent, or on the calling thread when the world is
//! small), the pairs become contacts, the contacts get colours, and
//! the solver runs them colour after colour, each on those threads. As in the Rapier backend, a velocity, a force or an
//! impulse given to a body that is not dynamic does nothing.
//!
//! All of it but the rows of the contacts, the turns and the shapes is written over a [`Space`],
//! and compiled apart for each: [`Solid`] is the one of three dimensions.

#![expect(
    private_bounds,
    private_interfaces,
    reason = "a space is written in this module alone; its public side is PLN-3"
)]

mod bodies;
mod colours;
mod contacts;
mod grid;
mod hash;
mod integrate;
mod islands;
mod mass;
mod queries;
mod solid;
mod solve;
mod space;
mod stages;

#[cfg(test)]
mod colours_tests;
#[cfg(test)]
mod contacts_tests;
#[cfg(test)]
mod islands_tests;
#[cfg(test)]
mod parts_tests;
#[cfg(test)]
mod space_tests;

use std::time::Duration;

use atlas_collision::{Response, Rotation};
use atlas_core::{err, Result};
use atlas_jobs::JobSystem;
use atlas_math::{Quat, Real, Vec3};

use crate::errors::{INVALID_VALUE, UNSUPPORTED};
use crate::types::LoadSum;
use crate::{
    Axes, BodyDesc, BodyId, BodyKind, BodyLoad, BodyState, Capabilities, ColliderDesc,
    ContactEvent, ContactImpulse, JointDesc, JointId, Motor, PhysicsBackend, PhysicsSettings,
    PhysicsState, QueryFilter, RayHit, Shape, ShapeHit, StepReport, TeleportVelocity,
};
use bodies::{slot_of, Bodies, Drive, Motion, New, Surface};
use colours::Colours;
use contacts::{Contact, Contacts, Parts, Pose};
use islands::Islands;
use queries::Asked;
use solid::Solid;
use solve::Solver;
use space::{Space, World};

pub use contacts::{Area, AreaPoint};
pub use stages::{Stage, Stages};

/// The numbers inside the solver: contacts, impulses and the motion within a step. They are the
/// engine's `Real` (`f64` by default) until PH-23 has measured `f32` inside `f64` positions;
/// these names are the one place such a change starts from. The poses, the trait and the hash
/// are always `Real`.
mod inner {
    pub(super) use atlas_math::{Mat3, Quat, Real, Vec3};
}

/// The backend's name in project settings.
pub(crate) const NAME: &str = "own"; // fixed: the name `physics.backend` selects

/// Two shapes nearer than this (m) have a contact, which lets them close the gap and no more.
const MARGIN: Real = 0.02; // fixed: for bodies of about 0.1 m to 10 m, and `SAME` rests on it

/// How much more than half the margin (m) every shape is larger by in the collision world. That
/// world sees a body without what the grid holds back (up to 2^-23 m on an axis) and rounds the
/// place of a part away from the origin of its body (as much again); with this it finds every
/// pair, and the exact test in `contacts` decides.
const SPARE: Real = 1.0 / 1_048_576.0; // fixed: 2^-20, four steps of the grid

/// A world of at most this many parts looks for its pairs one by one on the calling thread:
/// to wake another one would take longer.
const SMALL: usize = 32; // fixed: changes the time of a step and never its result

/// A part that is where its body is.
const ORIGIN: Pose<Solid> = (Vec3::ZERO, Quat::IDENTITY); // fixed: the neutral pose

/// Does `work` on each part, on the threads of `jobs` or on the calling one. Parts share nothing
/// they write, so the result is one.
fn share<T: Send>(jobs: Option<&JobSystem>, parts: &mut [T], work: impl Fn(&mut T) + Sync) {
    match jobs {
        Some(jobs) if parts.len() > 1 => jobs.parallel_for_each_mut(parts, work),
        _ => parts.iter_mut().for_each(work),
    }
}

fn unsupported<T>(feature: &str) -> Result<T> {
    Err(err!(UNSUPPORTED, backend = NAME, feature = feature))
}

fn invalid<T>(what: &str) -> Result<T> {
    Err(err!(INVALID_VALUE, what = what))
}

fn finite(what: &str, value: Vec3) -> Result<()> {
    if value.is_finite() {
        Ok(())
    } else {
        invalid(what)
    }
}

fn pose(what: &str, position: Vec3, rotation: Quat) -> Result<()> {
    if position.is_finite() && rotation.is_finite() && rotation.is_normalized() {
        Ok(())
    } else {
        invalid(what)
    }
}

fn turned(rotation: Quat) -> Rotation<3> {
    Rotation::from_quaternion(rotation.to_array())
}

/// The one collider of a body this slice can simulate.
///
/// # Errors
/// `ATL-PHYS-0003` naming what the backend does not have yet.
fn collider(desc: &BodyDesc) -> Result<(&ColliderDesc, atlas_collision::Shape<3>)> {
    let [collider] = desc.colliders.as_slice() else {
        return unsupported("a body with several colliders");
    };
    let refusals = [
        (desc.ccd, "continuous collision"),
        (desc.impulse_events.is_some(), "impulse events"),
        (desc.contact_events, "contact events"),
        (desc.lock_position != Axes::default(), "locked axes"),
        (desc.lock_rotation != Axes::default(), "locked rotations"),
        (collider.sensor, "sensors"),
        (collider.one_way.is_some(), "one-way colliders"),
        (collider.surface_velocity != Vec3::ZERO, "moving surfaces"),
        (
            collider.position != Vec3::ZERO || collider.rotation != Quat::IDENTITY,
            "a collider away from the body's origin",
        ),
    ];
    if let Some((_, feature)) = refusals.into_iter().find(|(asked, _)| *asked) {
        return unsupported(feature);
    }
    let shape = match collider.shape {
        Shape::Box { half_extents } => atlas_collision::Shape::cuboid(half_extents.to_array()),
        Shape::Sphere { radius } => atlas_collision::Shape::ball(radius),
        Shape::Capsule {
            half_height,
            radius,
        } => atlas_collision::Shape::capsule(half_height, radius),
        Shape::Boxes(_) => return unsupported("compounds of boxes"),
    };
    Ok((collider, shape))
}

/// How the contacts of the last step were ordered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColourReport {
    /// The groups solved one after the other: the colours in use, the contacts that found none,
    /// and those of one moving body.
    pub colours: usize,
    /// The contacts that found no free colour and are solved one after the other.
    pub serial: usize,
    /// Into how many blocks the largest colour is cut. Each may run on a thread of its own.
    pub widest: usize,
}

/// Who sleeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SleepReport {
    /// The dynamic bodies a step moves.
    pub awake: usize,
    /// The dynamic bodies a step leaves alone.
    pub asleep: usize,
    /// The groups of bodies that sleep, each of which wakes as a whole.
    pub islands: usize,
}

/// A physics world run by our own solver: one of three dimensions, unless another space is named.
pub struct OwnBackend<S: Space = Solid> {
    settings: PhysicsSettings,
    tick: u64,
    /// The pool of a world that was made with one, or is large and was lent none.
    jobs: Option<JobSystem>,
    bodies: Bodies<S>,
    /// Every part's shape, larger by half the margin, by the number of the part.
    collision: S::World,
    /// The pairs of a small world, kept to reuse the memory.
    near: Vec<<S::World as World>::Pair>,
    parts: Parts<S>,
    contacts: Contacts<S>,
    colours: Colours,
    /// The bodies that sleep, group by group.
    islands: Islands<S>,
    /// What the queries read.
    queries: S::Queries,
    /// The state of the solver, kept to reuse its memory.
    solver: Solver<S>,
    /// How long each stage of the last step took.
    times: [Duration; Stage::ALL.len()],
}

impl OwnBackend {
    /// A new, empty world without a thread of its own: it steps on the pool that
    /// [`PhysicsBackend::step_on`] lends it. A large one that steps without a pool starts one
    /// thread for the search of its pairs and keeps it; the rest runs on the calling thread. The
    /// state hash is the same in every case.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` for bad settings; `ATL-PHYS-0003` for collision layers that only sense
    /// each other.
    pub fn new(settings: PhysicsSettings) -> Result<Self> {
        Self::empty(&settings)
    }

    /// [`Self::new`] with a pool of `threads` threads of its own, for the steps that are lent
    /// none: for a world that is alone, as in a tool or a measure.
    ///
    /// # Errors
    /// As [`Self::new`]; `ATL-PHYS-0002` for no thread; `Internal` when the system cannot start
    /// the threads.
    pub fn with_threads(settings: PhysicsSettings, threads: usize) -> Result<Self> {
        if threads == 0 {
            return invalid("step threads");
        }
        let mut world = Self::new(settings)?;
        world.jobs = Some(JobSystem::new(threads)?);
        Ok(world)
    }
}

impl<S: Space> OwnBackend<S> {
    /// [`OwnBackend::new`] in any space.
    fn empty(settings: &PhysicsSettings) -> Result<Self> {
        settings.validate()?;
        let layers = || 0..u32::BITS;
        let senses = |a| layers().any(|b| settings.response.get(a, b) == Response::Sense);
        if layers().any(senses) {
            return unsupported("collision layers that only sense");
        }
        Ok(Self {
            settings: *settings,
            tick: 0,
            jobs: None,
            bodies: Bodies::default(),
            collision: S::World::answering(&settings.response),
            near: Vec::new(),
            parts: Parts::default(),
            contacts: Contacts::default(),
            colours: Colours::default(),
            islands: Islands::default(),
            queries: S::Queries::default(),
            solver: Solver::default(),
            times: Default::default(),
        })
    }

    /// How many threads the world started for itself; those it is lent do not count.
    #[must_use]
    pub fn own_threads(&self) -> usize {
        self.jobs.as_ref().map_or(0, JobSystem::threads)
    }

    /// The colours of the last step.
    #[must_use]
    pub fn colours(&self) -> ColourReport {
        ColourReport {
            colours: self.colours.count(),
            serial: self.colours.serial(),
            widest: self.colours.widest(),
        }
    }

    /// How many dynamic bodies are awake and how many sleep.
    #[must_use]
    pub fn sleep(&self) -> SleepReport {
        SleepReport {
            awake: self.bodies.dynamic.len(),
            asleep: self.bodies.asleep.len(),
            islands: self.islands.count(),
        }
    }

    /// The contacts of the last step, one for each area of up to four points in which a part of
    /// a body touches or nearly touches a part of another, in an order that comes from the scene.
    /// Those of the bodies that sleep come last, as they were when the bodies fell asleep.
    pub fn contacts(&self) -> impl Iterator<Item = Area<'_, S>> {
        let substep = self.settings.dt / f64::from(self.settings.solver.substeps) as Real;
        let id = |slot| self.bodies.id(slot);
        self.every_contact()
            .map(move |contact| Area::new(contact, id, substep))
    }

    fn every_contact(&self) -> impl Iterator<Item = &Contact<S>> {
        self.contacts.list.iter().chain(self.islands.contacts())
    }

    /// Puts every part of a body where it goes with the body. The collision world refuses a pose
    /// that is not finite; the contacts leave such a body out.
    fn place_body(&mut self, slot: u32, position: S::Place, rotation: S::Turn) {
        for (id, part) in self.parts.of(slot) {
            let (lever, turn) = part.pose(rotation);
            let at = (S::point(position + lever), S::facing(turn));
            self.collision.put(id, at);
        }
    }

    /// The contacts of the bodies where they are now, on the pool lent for the step or that of
    /// the world.
    fn contacts_for(&mut self, jobs: Option<&JobSystem>) -> Result<()> {
        match jobs {
            Some(jobs) => self.find_contacts_on(Some(jobs)),
            None => self.find_contacts(),
        }
    }

    /// [`Self::find_contacts_on`] the pool of the world, made here if a large world has none.
    fn find_contacts(&mut self) -> Result<()> {
        let jobs = match self.jobs.take() {
            None if self.collision.len() + self.islands.parts() > SMALL => Some(JobSystem::new(1)?),
            own => own,
        };
        let found = self.find_contacts_on(jobs.as_ref());
        self.jobs = jobs;
        found
    }

    /// The contacts of the bodies where they are now, after what sleeps beside one that moves has
    /// woken. A small world uses no pool; one in which no body is awake has nothing to find.
    fn find_contacts_on(&mut self, jobs: Option<&JobSystem>) -> Result<()> {
        for kind in [BodyKind::Kinematic, BodyKind::Dynamic] {
            for index in 0..self.bodies.common(kind).slot.len() {
                let common = self.bodies.common(kind);
                let (position, rotation) = (common.position[index], common.rotation[index]);
                let slot = common.slot[index];
                self.place_body(slot, position, rotation);
            }
        }
        self.rouse(jobs)?;
        if self.bodies.dynamic.len() == 0 {
            return Ok(());
        }
        let world = &mut self.collision;
        let (contacts, solver) = (&mut self.contacts, &self.settings.solver);
        if let Some(jobs) = jobs.filter(|_| world.len() > SMALL) {
            // One way into the pool for the whole stage.
            jobs.run(|| {
                world.step(jobs)?;
                contacts.update(world, &self.bodies, &self.parts, solver, Some(jobs));
                Ok::<_, atlas_core::AtlasError>(())
            })?;
        } else {
            let response = &self.settings.response;
            world.search(self.parts.count(), response, &mut self.near);
            contacts.read(&self.near, world, &self.bodies, &self.parts, solver, None);
        }
        Ok(())
    }

    /// The bodies move as the loads push them and the contacts let them. The loads are spent.
    /// It runs on the threads of `jobs`, else on those of the world.
    fn solve(&mut self, jobs: Option<&JobSystem>) {
        if self.bodies.dynamic.len() == 0 {
            self.colours.assign(&mut [], 0);
        } else {
            self.move_awake(jobs);
        }
        self.bodies.dynamic.spend_loads();
        self.bodies.asleep.loads.clear();
        self.queries.stepped();
    }

    /// The solver moves the bodies that are awake, and how far they went says who is still.
    fn move_awake(&mut self, jobs: Option<&JobSystem>) {
        self.islands.watch(&self.bodies.dynamic);
        self.solver.step(
            &self.settings,
            &mut self.bodies,
            &mut self.contacts.list,
            &mut self.colours,
            jobs.or(self.jobs.as_ref()),
        );
        let dt = self.settings.dt;
        self.islands.time(&mut self.bodies.dynamic, dt);
    }

    /// Ends the tick.
    fn end(&mut self, lent: Option<&JobSystem>) -> Result<StepReport> {
        let own = self.jobs.take();
        let contact_pairs = self.survey(lent.or(own.as_ref()));
        self.jobs = own;
        self.settle()?;
        self.bodies.arrive();
        self.queries.stepped();
        self.tick += 1;
        let limits = self.settings.limits;
        let bodies = self.bodies.len();
        Ok(StepReport {
            tick: self.tick,
            bodies,
            contact_pairs,
            overflow: bodies > limits.max_bodies || contact_pairs > limits.max_contact_pairs,
        })
    }

    /// Gives a body that was just added a part at each of these places. `layers` are those of its
    /// collider and those it heeds.
    fn enter(
        &mut self,
        body: BodyId,
        poses: &[Pose<S>],
        layers: [u32; 2],
        sleeping: bool,
    ) -> Result<BodyId> {
        let place = self.bodies.place(body)?;
        let (slot, common) = (slot_of(body), self.bodies.around(place));
        let (position, rotation) = (common.position[place.index], common.rotation[place.index]);
        let shape = common.shape[place.index];
        self.parts.add(slot, poses);
        self.queries.changed(slot, place.kind);
        let fixed = place.kind == BodyKind::Static;
        let added = self.parts.of(slot).try_for_each(|(id, part)| {
            self.queries.on_layers(id, layers[0]);
            let (lever, turn) = part.pose(rotation);
            let at = (S::point(position + lever), S::facing(turn));
            let larger = S::grown(&shape, 0.5 * MARGIN + SPARE);
            self.collision.add_part(id, larger, at, layers, fixed)
        });
        if let Err(error) = added {
            self.take_out(body)?;
            return Err(error);
        }
        if place.kind != BodyKind::Dynamic {
            self.islands.came(slot);
        } else if sleeping {
            self.lay_down(vec![slot], Vec::new())?;
            self.islands.put(slot);
        }
        Ok(body)
    }

    /// [`PhysicsBackend::remove_body`] in any space.
    fn take_out(&mut self, body: BodyId) -> Result<()> {
        self.bodies.place(body)?;
        let slot = slot_of(body);
        self.disturb(slot)?;
        self.queries.changed(slot, self.bodies.place(body)?.kind);
        self.bodies.remove(body)?;
        while let Some(part) = self.parts.pop(slot) {
            self.collision.remove(part);
        }
        self.contacts.forget(slot);
        Ok(())
    }

    /// Changes the velocities of a dynamic body.
    fn kick(&mut self, body: BodyId, kick: impl FnOnce(&mut Bodies<S>, usize)) -> Result<()> {
        if self.bodies.place(body)?.kind == BodyKind::Dynamic {
            self.wake(slot_of(body))?;
            let index = self.bodies.place(body)?.index;
            kick(&mut self.bodies, index);
            self.bodies.tell(slot_of(body));
        }
        Ok(())
    }
}

/// What the trait describes in three dimensions, until it takes a space (PLN-3).
impl OwnBackend {
    /// Adds a body whose collider has a part of the same shape at each of these places. The
    /// centre and the mass of the body are those of one part at its origin until OWN-8.
    fn add_placed(&mut self, desc: &BodyDesc, poses: &[Pose<Solid>]) -> Result<BodyId> {
        desc.validate()?;
        let (collider, shape) = collider(desc)?;
        let density = collider.material.density;
        let position = grid::nearest(desc.position);
        let mut new = New {
            position,
            rotation: desc.rotation,
            shape,
            surface: Surface::of(&collider.material),
            mass: mass::told(&collider.shape, density, &desc.mass),
        };
        let body = match desc.kind {
            BodyKind::Static => self.bodies.add_static(&new),
            BodyKind::Kinematic => self.bodies.add_kinematic(&new),
            BodyKind::Dynamic => {
                let inertia = mass::of(&collider.shape, density, &desc.mass)?;
                new.mass = inertia.mass;
                let drive = Drive {
                    gravity_scale: desc.gravity_scale,
                    linear_damping: desc.linear_damping,
                    angular_damping: desc.angular_damping,
                };
                let load = LoadSum::default();
                let motion = Motion {
                    linear: desc.linear_velocity,
                    angular: desc.angular_velocity,
                    inverse_inertia: inertia.inverse,
                    drive,
                    load,
                    held: load,
                    rest: Vec3::ZERO,
                    reach: islands::reach(&shape, poses),
                    still: desc.can_sleep.then_some(0),
                };
                self.bodies.add_dynamic(&new, &motion)
            }
        };
        let layers = [collider.layers, collider.mask];
        self.enter(body, poses, layers, desc.sleeping && desc.can_sleep)
    }
}

impl PhysicsBackend for OwnBackend {
    fn name(&self) -> &'static str {
        NAME
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn settings(&self) -> PhysicsSettings {
        self.settings
    }

    fn tick(&self) -> u64 {
        self.tick
    }

    fn add_body(&mut self, desc: &BodyDesc) -> Result<BodyId> {
        self.add_placed(desc, &[ORIGIN])
    }

    fn remove_body(&mut self, body: BodyId) -> Result<()> {
        self.take_out(body)
    }

    fn body(&self, body: BodyId) -> Result<BodyState> {
        let state = self.bodies.state(body)?;
        Ok(BodyState {
            position: state.position,
            rotation: state.rotation,
            linear_velocity: state.linear_velocity,
            angular_velocity: state.angular_velocity,
            sleeping: state.sleeping,
            kind: state.kind,
            mass: state.mass,
        })
    }

    fn set_velocity(&mut self, body: BodyId, linear: Vec3, angular: Vec3) -> Result<()> {
        finite("linear velocity", linear)?;
        finite("angular velocity", angular)?;
        self.kick(body, |bodies, index| {
            bodies.dynamic.linear[index] = linear;
            bodies.dynamic.angular[index] = angular;
        })
    }

    fn set_kinematic_target(&mut self, body: BodyId, position: Vec3, rotation: Quat) -> Result<()> {
        pose("kinematic target", position, rotation)?;
        let place = self.bodies.place(body)?;
        if place.kind != BodyKind::Kinematic {
            return invalid("a kinematic target for a body that is not kinematic");
        }
        self.bodies.kinematic.target[place.index] = Some((grid::nearest(position), rotation));
        Ok(())
    }

    fn set_pose(
        &mut self,
        body: BodyId,
        position: Vec3,
        rotation: Quat,
        velocity: TeleportVelocity,
    ) -> Result<()> {
        pose("teleport pose", position, rotation)?;
        self.bodies.place(body)?;
        let slot = slot_of(body);
        self.disturb(slot)?;
        let place = self.bodies.place(body)?;
        self.bodies.put(place, position, rotation);
        self.queries.changed(slot, place.kind);
        if place.kind != BodyKind::Dynamic {
            self.islands.came(slot);
        }
        self.bodies.tell(slot);
        self.place_body(slot, grid::nearest(position), rotation);
        self.contacts.forget(slot);
        if velocity == TeleportVelocity::Clear {
            self.set_velocity(body, Vec3::ZERO, Vec3::ZERO)?;
        }
        Ok(())
    }

    fn apply_force(&mut self, body: BodyId, force: Vec3) -> Result<()> {
        finite("force", force)?;
        self.kick(body, |bodies, index| {
            bodies.dynamic.load(index).force += force;
        })
    }

    fn add_loads(&mut self, loads: &[(BodyId, BodyLoad)]) -> Result<()> {
        for (body, load) in loads {
            load.validate()?;
            self.bodies.place(*body)?;
        }
        for (body, load) in loads {
            let place = self.bodies.place(*body)?;
            if place.kind == BodyKind::Dynamic {
                self.bodies.moving_mut(place).load(place.index).add(load);
            }
        }
        Ok(())
    }

    fn apply_impulse(&mut self, body: BodyId, impulse: Vec3) -> Result<()> {
        finite("impulse", impulse)?;
        self.kick(body, |bodies, index| {
            let dynamic = &mut bodies.dynamic;
            dynamic.linear[index] += impulse / dynamic.common.mass[index];
        })
    }

    fn apply_impulse_at_point(&mut self, body: BodyId, impulse: Vec3, point: Vec3) -> Result<()> {
        finite("impulse point", point)?;
        self.apply_impulse(body, impulse)?;
        self.kick(body, |bodies, index| {
            let dynamic = &mut bodies.dynamic;
            let rotation = dynamic.common.rotation[index];
            let inverse = Solid::inertia(rotation, dynamic.inverse_inertia[index]);
            let arm = (point - dynamic.common.position[index]) - dynamic.rest[index];
            dynamic.angular[index] += inverse * arm.cross(impulse);
        })
    }

    fn add_joint(&mut self, _: &JointDesc) -> Result<JointId> {
        unsupported("joints")
    }

    fn remove_joint(&mut self, _: JointId) -> Result<()> {
        unsupported("joints")
    }

    fn joint_bodies(&self, _: JointId) -> Result<(BodyId, BodyId)> {
        unsupported("joints")
    }

    fn set_joint_motor(&mut self, _: JointId, _: Motor) -> Result<()> {
        unsupported("joints")
    }

    fn step(&mut self) -> Result<StepReport> {
        self.stages().finish()
    }

    fn step_on(&mut self, jobs: &JobSystem) -> Result<StepReport> {
        self.stages_on(jobs).finish()
    }

    fn take_moved(&mut self, out: &mut Vec<BodyId>) {
        self.bodies.take_moved(out);
    }

    /// Always empty: a body that asks for these events is refused.
    fn contact_impulses(&self) -> &[ContactImpulse] {
        &[]
    }

    /// Always empty: a body that asks for these events is refused.
    fn contact_events(&self) -> &[ContactEvent] {
        &[]
    }

    /// The normal of a ray that starts inside a body is zero: it met no surface.
    fn cast_ray(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: Real,
        filter: QueryFilter,
    ) -> Result<Option<RayHit>> {
        self.first_hit(origin, direction, max_distance, filter)
    }

    fn cast_shape(
        &self,
        shape: &Shape,
        position: Vec3,
        rotation: Quat,
        direction: Vec3,
        max_distance: Real,
        filter: QueryFilter,
    ) -> Result<Option<ShapeHit>> {
        let way = queries::way(position, direction, max_distance)?;
        self.first_met(shape, (position, rotation), way, max_distance, filter)
    }

    /// Bodies that only touch the shape are not among them.
    fn overlap(
        &self,
        shape: &Shape,
        position: Vec3,
        rotation: Quat,
        filter: QueryFilter,
    ) -> Result<Vec<BodyId>> {
        self.touched(shape, (position, rotation), filter)
    }

    fn save_state(&self) -> Result<PhysicsState> {
        unsupported("saved states")
    }

    fn restore_state(&mut self, _: &PhysicsState) -> Result<()> {
        unsupported("saved states")
    }

    fn encode_state(&self, _: &PhysicsState) -> Result<Vec<u8>> {
        unsupported("saved states")
    }

    fn decode_state(&self, _: &[u8]) -> Result<PhysicsState> {
        unsupported("saved states")
    }

    fn state_hash(&self) -> u64 {
        hash::of(&self.bodies, self.tick)
    }
}
