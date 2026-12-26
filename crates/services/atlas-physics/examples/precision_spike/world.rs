//! The world around the solver: places, contacts and colours, as the backend has them.

use atlas_collision::{manifold, Broadphase, Collider, CollisionWorld, Rotation};
use atlas_core::Result;
use atlas_jobs::JobSystem;
use atlas_math::{Mat3, Quat, Real, Vec3};
use atlas_physics::{BodyDesc, BodyKind, PhysicsSettings, Shape};

use super::lanes::Num;
use super::movers::{Movers, Record};
use super::rows::{Solve, Times};

// The values of the backend, whose homes say why.
pub const MARGIN: Real = 0.02; // fixed: `own/mod.rs`
pub const SPARE: Real = 1.0 / 1_048_576.0; // fixed: `own/mod.rs`
pub const PER_METRE: Real = 4_194_304.0; // fixed: `own/grid.rs`
pub const DAMPING_RATIO: Real = 10.0; // fixed: `own/solve.rs`
pub const STIFFEST: Real = 0.18; // fixed: `own/solve.rs`
pub const FREE: Real = 3.0; // fixed: `own/solve.rs`
pub const COLOURS: u32 = u32::BITS; // fixed: `own/colours.rs`
const GROUND: usize = COLOURS as usize + 1; // fixed: the group after the colours

#[derive(Clone, Copy, Default)]
pub struct Point {
    /// From the centre of the first body.
    pub arm: Vec3,
    pub separation: Real,
    pub push: Real,
    pub most: Real,
}

#[derive(Clone, Copy)]
pub struct Contact {
    /// The lower number first.
    pub bodies: [u32; 2],
    pub colour: Option<u8>,
    pub gathered: bool,
    pub normal: Vec3,
    /// From the first centre to the second.
    pub apart: Vec3,
    pub points: [Point; 4],
    pub len: usize,
    pub friction: Real,
    pub grip: Vec3,
    pub twist: Real,
}

impl Contact {
    pub fn middle(&self) -> Vec3 {
        let arms = self.points[..self.len].iter().map(|point| point.arm);
        arms.sum::<Vec3>() * (1.0 / self.len as Real)
    }

    /// Takes the points of a deep contact together in one.
    pub fn gather(&mut self, deep: Option<Real>) {
        let separations = self.points[..self.len].iter().map(|p| p.separation);
        let separation = separations.fold(Real::INFINITY, Real::min);
        if deep.is_some_and(|deep| separation < -deep) {
            self.points[0] = Point {
                arm: self.middle(),
                separation,
                ..Point::default()
            };
            self.len = 1;
            self.gathered = true;
        }
    }

    /// Starts from what the pair carried in the step before.
    pub fn inherit(&mut self, old: &Self) {
        (self.colour, self.grip, self.twist) = (old.colour, old.grip, old.twist);
        let mut left = old.points[..old.len].to_vec();
        for point in &mut self.points[..self.len] {
            let mut same = None;
            for (index, was) in left.iter().enumerate() {
                let moved = was.arm - point.arm;
                let on_b = moved - (old.apart - self.apart);
                let far = moved.length_squared().min(on_b.length_squared());
                if far < same.map_or(MARGIN * MARGIN, |(_, least)| far.min(least)) {
                    same = Some((index, far));
                }
            }
            if let Some((index, _)) = same {
                point.push = left.swap_remove(index).push;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub position: Vec3,
    /// What the grid of places holds back.
    pub rest: Vec3,
    pub rotation: Quat,
    pub linear: Vec3,
    pub angular: Vec3,
}

pub struct World {
    pub settings: PhysicsSettings,
    pub places: Vec<Place>,
    pub shapes: Vec<atlas_collision::Shape<3>>,
    /// The inverse of the mass and of the moments; zero for the ground.
    pub weights: Vec<(Real, Vec3)>,
    pub friction: Vec<Real>,
    /// By the pair of bodies.
    pub contacts: Vec<Contact>,
    pub collision: CollisionWorld<3>,
    pub jobs: JobSystem,
    /// By what part of itself a gap is closed too far.
    pub noise: Real,
    /// Whether the springs have no jump at a gap of zero, as those of the backend.
    pub smooth: bool,
}

pub fn nearest(place: Vec3) -> Vec3 {
    Vec3::from_array(place.to_array().map(|x| {
        // From here on every number is on the grid already.
        if x.abs() < 1.0 / (PER_METRE * Real::EPSILON) {
            (x * PER_METRE).round() / PER_METRE
        } else {
            x
        }
    }))
}

impl World {
    /// Boxes, of which only the first is static, with everything moved by `origin`.
    pub fn new(descs: &[BodyDesc], origin: Vec3) -> Result<Self> {
        let mut world = Self {
            settings: PhysicsSettings::default(),
            places: Vec::new(),
            shapes: Vec::new(),
            weights: Vec::new(),
            friction: Vec::new(),
            contacts: Vec::new(),
            collision: CollisionWorld::new(Broadphase::Bvh),
            jobs: JobSystem::new(1)?,
            noise: 0.0,
            smooth: true,
        };
        for (id, desc) in (0..).zip(descs) {
            let position = nearest(desc.position) + origin;
            let half = match desc.colliders[0].shape {
                Shape::Box { half_extents } => half_extents,
                _ => Vec3::ZERO,
            };
            let shape = atlas_collision::Shape::cuboid(half.to_array());
            let larger = shape.grown(0.5 * MARGIN + SPARE);
            let mut seen = Collider::new(id, larger, position.to_array());
            let mass = desc.colliders[0].material.density * 8.0 * half.x * half.y * half.z;
            let square = half * half;
            let sums = Vec3::new(
                square.y + square.z,
                square.x + square.z,
                square.x + square.y,
            );
            let mut weight = (mass.recip(), (sums * (mass / 3.0)).recip());
            if desc.kind == BodyKind::Static {
                seen = seen.fixed();
                weight = (0.0, Vec3::ZERO);
            }
            world.collision.add(seen)?;
            world.places.push(Place {
                position,
                rest: Vec3::ZERO,
                rotation: desc.rotation,
                linear: Vec3::ZERO,
                angular: Vec3::ZERO,
            });
            world.shapes.push(shape);
            world.weights.push(weight);
            world.friction.push(desc.colliders[0].material.friction);
        }
        Ok(world)
    }

    pub fn step(&mut self, solve: Solve) -> Result<Times> {
        self.find_contacts()?;
        Ok(solve(self))
    }

    pub fn find_contacts(&mut self) -> Result<()> {
        for (id, place) in (0..).zip(&self.places) {
            self.collision.set_position(id, place.position.to_array());
            let turned = Rotation::from_quaternion(place.rotation.to_array());
            self.collision.set_rotation(id, turned);
        }
        self.collision.step(&self.jobs)?;
        let old = std::mem::take(&mut self.contacts);
        let pairs = self.collision.contacts();
        let mut contacts: Vec<_> = pairs
            .iter()
            .filter_map(|pair| {
                let normal = Vec3::from_array(pair.contact.normal);
                self.contact(pair.a, pair.b, normal)
            })
            .collect();
        contacts.sort_unstable_by_key(|contact| contact.bodies);
        let mut before = old.iter().peekable();
        for contact in &mut contacts {
            while before.next_if(|was| was.bodies < contact.bodies).is_some() {}
            let was = before.next_if(|was| was.bodies == contact.bodies);
            if was.is_none_or(|was| was.gathered) {
                contact.gather(self.settings.solver.deep_contact);
            }
            if let Some(was) = was {
                contact.inherit(was);
            }
        }
        self.contacts = contacts;
        Ok(())
    }

    pub fn contact(&self, a: u32, b: u32, towards: Vec3) -> Option<Contact> {
        let ([a, b], towards) = if a < b {
            ([a, b], towards)
        } else {
            ([b, a], -towards)
        };
        let [i, j] = [a as usize, b as usize];
        let [from, to] = [&self.places[i], &self.places[j]];
        // Exact at any distance, since places are on the grid.
        let apart = (to.position - from.position) + (to.rest - from.rest);
        let turned = [a, b].map(|id| self.collision.get(id).map(|seen| &seen.rotation));
        let found = manifold(
            (&self.shapes[i], turned[0]?),
            (&self.shapes[j], turned[1]?),
            apart,
            MARGIN,
            Some(towards),
        )?;
        let mut points = [Point::default(); 4];
        let mut len = 0;
        for (point, spot) in points.iter_mut().zip(found.spots()) {
            point.arm = spot.offset;
            point.separation = spot.separation;
            len += 1;
        }
        Some(Contact {
            bodies: [a, b],
            colour: None,
            gathered: false,
            normal: found.normal,
            apart,
            points,
            len,
            friction: 0.5 * (self.friction[i] + self.friction[j]),
            grip: Vec3::ZERO,
            twist: 0.0,
        })
    }

    /// The spring of a contact, as `Soft::new` of the backend. Every body here falls alike.
    pub fn spring(&self, h: Real) -> [Real; 4] {
        let turn = 2.0 * std::f64::consts::PI as Real;
        let (stiffest, fall) = (turn * STIFFEST, (h * self.settings.gravity).length());
        let omega = turn * self.settings.solver.contact_hertz.min(STIFFEST / h);
        let a1 = 2.0 * DAMPING_RATIO + h * omega;
        let a2 = h * omega * a1;
        let a3 = 1.0 / (1.0 + a2);
        let rate = omega / a1;
        let free = rate * FREE * fall * h / (stiffest * stiffest);
        [rate, a2 * a3, a3, free]
    }

    /// The contacts in the order to solve them, and the sizes of the groups: those without a
    /// colour, each colour, those on the ground. A body has one contact with the one ground, so
    /// those share no body either.
    pub fn colour(&mut self) -> (Vec<u32>, Vec<usize>) {
        let mut used = vec![0_u32; self.places.len()];
        let mut mark = |bodies: [u32; 2], colour: u8| {
            for body in bodies {
                used[body as usize] |= 1 << colour;
            }
        };
        for contact in &self.contacts {
            if let Some(colour) = contact.colour {
                mark(contact.bodies, colour);
            }
        }
        let mut groups = vec![Vec::new(); GROUND + 1];
        for (index, contact) in (0..).zip(&mut self.contacts) {
            let [a, b] = contact.bodies.map(|body| body as usize);
            if a > 0 && contact.colour.is_none() {
                let lowest = (used[a] | used[b]).trailing_ones();
                if lowest < COLOURS {
                    contact.colour = Some(lowest as u8);
                    used[a] |= 1 << lowest;
                    used[b] |= 1 << lowest;
                }
            }
            let group = match contact.colour {
                _ if a == 0 => GROUND,
                Some(colour) => 1 + usize::from(colour),
                None => 0,
            };
            groups[group].push(index);
        }
        let sizes = groups.iter().map(Vec::len).collect();
        (groups.concat(), sizes)
    }

    pub fn movers<S: Num, R: Record<S>>(&self) -> Movers<R> {
        let record = |x: [Real; 8]| R::new(x.map(S::of));
        let velocity = |place: &Place| {
            let (v, w) = (place.linear, place.angular);
            record([v.x, v.y, v.z, w.x, w.y, w.z, 0.0, 0.0])
        };
        let weight = |(place, (light, turns)): (&Place, &(Real, Vec3))| {
            let axes = Mat3::from_quat(place.rotation);
            let m = axes * Mat3::from_diagonal(*turns) * axes.transpose();
            let (x, y, z) = (m.x_axis, m.y_axis, m.z_axis);
            record([*light, x.x, x.y, x.z, y.y, y.z, z.z, 0.0])
        };
        let still = || record([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        Movers {
            velocity: self.places.iter().map(velocity).collect(),
            weight: self.places.iter().zip(&self.weights).map(weight).collect(),
            shift: self.places.iter().map(|_| still()).collect(),
        }
    }

    pub fn store<S: Num, R: Record<S>>(&mut self, movers: &Movers<R>) {
        let moved = movers.velocity.iter().zip(&movers.shift);
        for (place, (velocity, shift)) in self.places.iter_mut().zip(moved).skip(1) {
            let [x, y, z, u, v, w, ..] = velocity.get().map(S::real);
            place.linear = Vec3::new(x, y, z);
            place.angular = Vec3::new(u, v, w);
            let [x, y, z, i, j, k, r, _] = shift.get().map(S::real);
            let whole = Vec3::new(x, y, z) + place.rest;
            let step = nearest(whole);
            let before = place.position;
            place.position += step;
            place.rest = (whole - step) + (step - (place.position - before));
            place.rotation = (Quat::from_xyzw(i, j, k, r) * place.rotation).normalize();
        }
    }
}
