//! Our own rigid-body backend (ADR 0015), the first slice of milestone 4c-1, behind the `own`
//! feature. Rapier stays the default backend and the oracle of its tests.
//!
//! What it has: static, kinematic and dynamic bodies with one ball, box or capsule each, in
//! arrays by kind; gravity, loads, impulses and damping; the contacts of `atlas-collision`;
//! contact colours in an order that comes from the scene; the Soft Step solver; the state hash.
//! What it lacks is refused with `ATL-PHYS-0003` (`docs/limitations/atlas-physics.md`), never
//! ignored. No body sleeps yet, so `BodyState::sleeping` is always false.
//!
//! A step is: the targets of the kinematic bodies become velocities, `atlas-collision` finds the
//! pairs (on the threads of the world), the pairs become contacts, the contacts get colours, and
//! the solver runs them on one thread. As in the Rapier backend, a velocity, a force or an
//! impulse given to a body that is not dynamic does nothing.

mod bodies;
mod colours;
mod contacts;
mod grid;
mod hash;
mod integrate;
mod mass;
mod solve;

#[cfg(test)]
mod colours_tests;
#[cfg(test)]
mod contacts_tests;
#[cfg(test)]
mod parts_tests;

use atlas_collision::{
    Broadphase, Collider, CollisionSettings, CollisionWorld, Response, Rotation,
};
use atlas_core::{err, Result};
use atlas_jobs::JobSystem;
use atlas_math::{Quat, Real, Vec3};

use crate::errors::{INVALID_VALUE, UNSUPPORTED};
use crate::{
    Axes, BodyDesc, BodyId, BodyKind, BodyLoad, BodyState, Capabilities, ColliderDesc,
    ContactEvent, ContactImpulse, JointDesc, JointId, Motor, PhysicsBackend, PhysicsSettings,
    PhysicsState, QueryFilter, RayHit, Shape, ShapeHit, StepReport, TeleportVelocity,
};
use bodies::{Bodies, Drive, New, Place, Surface};
use colours::Colours;
use contacts::{Contacts, Parts, Pose};
use integrate::Movers;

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

/// A part that is where its body is.
const ORIGIN: Pose = (Vec3::ZERO, Quat::IDENTITY); // fixed: the neutral pose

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
        (desc.sleeping, "a body that starts asleep"),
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
    /// The colours in use, the serial one included.
    pub colours: usize,
    /// The contacts that found no free colour and are solved one after the other.
    pub serial: usize,
}

/// A physics world run by our own solver.
pub struct OwnBackend {
    settings: PhysicsSettings,
    tick: u64,
    jobs: JobSystem,
    bodies: Bodies,
    /// Every part's shape, larger by half the margin, by the number of the part.
    collision: CollisionWorld<3>,
    parts: Parts,
    contacts: Contacts,
    colours: Colours,
    /// The state of the solver, kept to reuse its memory.
    movers: Movers,
}

impl OwnBackend {
    /// A new, empty world that steps on one thread ([`Self::with_threads`] with 1).
    ///
    /// # Errors
    /// As [`Self::with_threads`].
    pub fn new(settings: PhysicsSettings) -> Result<Self> {
        Self::with_threads(settings, 1)
    }

    /// A new, empty world that looks for its pairs on `threads` threads of its own; the solver
    /// runs on the calling thread. The state hash is the same at any count.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` for bad settings or no thread; `ATL-PHYS-0003` for collision layers that
    /// only sense each other; `Internal` when the system cannot start the threads.
    pub fn with_threads(settings: PhysicsSettings, threads: usize) -> Result<Self> {
        settings.validate()?;
        if threads == 0 {
            return invalid("step threads");
        }
        let layers = || 0..u32::BITS;
        let senses = |a| layers().any(|b| settings.response.get(a, b) == Response::Sense);
        if layers().any(senses) {
            return unsupported("collision layers that only sense");
        }
        let mut collision = CollisionWorld::new(Broadphase::Bvh);
        collision.configure(&CollisionSettings {
            response: settings.response,
            ..CollisionSettings::default()
        });
        Ok(Self {
            settings,
            tick: 0,
            jobs: JobSystem::new(threads)?,
            bodies: Bodies::default(),
            collision,
            parts: Parts::default(),
            contacts: Contacts::default(),
            colours: Colours::default(),
            movers: Movers::default(),
        })
    }

    /// The colours of the last step.
    #[must_use]
    pub fn colours(&self) -> ColourReport {
        ColourReport {
            colours: self.colours.count(),
            serial: self.colours.serial(),
        }
    }

    /// Puts every part of a body where it goes with the body. The collision world refuses a pose
    /// that is not finite; the contacts leave such a body out.
    fn place_body(&mut self, slot: u32, position: Vec3, rotation: Quat) {
        for (id, part) in self.parts.of(slot) {
            let (lever, turn) = part.pose(rotation);
            self.collision
                .set_position(id, (position + lever).to_array());
            self.collision.set_rotation(id, turned(turn));
        }
    }

    /// The first half of a step: the contacts of the bodies where they are now.
    fn find_contacts(&mut self) -> Result<()> {
        for kind in [BodyKind::Kinematic, BodyKind::Dynamic] {
            for index in 0..self.bodies.common(kind).slot.len() {
                let common = self.bodies.common(kind);
                let (position, rotation) = (common.position[index], common.rotation[index]);
                let slot = common.slot[index];
                self.place_body(slot, position, rotation);
            }
        }
        self.collision.step(&self.jobs)?;
        let solver = &self.settings.solver;
        self.contacts
            .update(&self.collision, &self.bodies, &self.parts, solver);
        Ok(())
    }

    /// The second half: the bodies move as the contacts let them.
    fn solve(&mut self) {
        self.colours
            .assign(&mut self.contacts.list, self.bodies.slots());
        solve::step(
            &self.settings,
            &mut self.bodies,
            &mut self.contacts,
            &self.colours,
            &mut self.movers,
        );
    }

    /// Adds a body whose collider has a part of the same shape at each of these places. The
    /// centre and the mass of the body are those of one part at its origin until OWN-8.
    fn add_placed(&mut self, desc: &BodyDesc, poses: &[Pose]) -> Result<BodyId> {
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
                let velocity = (desc.linear_velocity, desc.angular_velocity);
                self.bodies.add_dynamic(&new, velocity, &inertia, drive)
            }
        };
        let slot = Bodies::slot(body);
        self.parts.add(slot, poses);
        let larger = shape.grown(0.5 * MARGIN + SPARE);
        let added = self.parts.of(slot).try_for_each(|(id, part)| {
            let (lever, turn) = part.pose(desc.rotation);
            let mut seen = Collider::new(id, larger, (position + lever).to_array())
                .rotated(turned(turn))
                .layers(collider.layers)
                .mask(collider.mask);
            if desc.kind == BodyKind::Static {
                seen = seen.fixed();
            }
            self.collision.add(seen)
        });
        if let Err(error) = added {
            self.remove_body(body)?;
            return Err(error);
        }
        Ok(body)
    }

    /// Changes the velocities of a dynamic body.
    fn kick(&mut self, body: BodyId, kick: impl FnOnce(&mut Bodies, usize)) -> Result<()> {
        let place = self.bodies.place(body)?;
        if place.kind == BodyKind::Dynamic {
            kick(&mut self.bodies, place.index);
            self.bodies.tell(Bodies::slot(body));
        }
        Ok(())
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
        self.bodies.remove(body)?;
        let slot = Bodies::slot(body);
        while let Some(part) = self.parts.pop(slot) {
            self.collision.remove(part);
        }
        self.contacts.forget(slot);
        Ok(())
    }

    fn body(&self, body: BodyId) -> Result<BodyState> {
        self.bodies.state(body)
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
        let Place { kind, index } = self.bodies.place(body)?;
        if kind != BodyKind::Kinematic {
            return invalid("a kinematic target for a body that is not kinematic");
        }
        self.bodies.kinematic.target[index] = Some((grid::nearest(position), rotation));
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
        let place = self.bodies.place(body)?;
        self.bodies.put(place, position, rotation);
        let slot = Bodies::slot(body);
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
                self.bodies.dynamic.load(place.index).add(load);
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
            let inverse = integrate::world_inertia(rotation, dynamic.inverse_inertia[index]);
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
        self.bodies.aim(self.settings.dt);
        self.find_contacts()?;
        self.solve();
        self.bodies.arrive();
        self.tick += 1;
        let limits = self.settings.limits;
        let bodies = self.bodies.len();
        let contact_pairs = self.contacts.touching();
        Ok(StepReport {
            tick: self.tick,
            bodies,
            contact_pairs,
            overflow: bodies > limits.max_bodies || contact_pairs > limits.max_contact_pairs,
        })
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

    fn cast_ray(&self, _: Vec3, _: Vec3, _: Real, _: QueryFilter) -> Result<Option<RayHit>> {
        unsupported("queries")
    }

    fn cast_shape(
        &self,
        _: &Shape,
        _: Vec3,
        _: Quat,
        _: Vec3,
        _: Real,
        _: QueryFilter,
    ) -> Result<Option<ShapeHit>> {
        unsupported("queries")
    }

    fn overlap(&self, _: &Shape, _: Vec3, _: Quat, _: QueryFilter) -> Result<Vec<BodyId>> {
        unsupported("queries")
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
