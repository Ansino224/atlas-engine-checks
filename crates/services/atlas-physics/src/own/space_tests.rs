//! The skeleton of the solver: that the solid space runs as it did before there was one, to the
//! last bit, and that nothing in it knows how many axes a space has.

use atlas_collision::{CollisionWorld, Response, Rotation};
use atlas_math::{Mat3, Quat, Real, StateHasher, Vec3};

use super::bodies::{steady, Drive, Motion, New, Surface};
use super::contacts::{Contact, Point};
use super::integrate::{Cell, Movers, Shared, Shift, Velocity, Weight};
use super::queries::Asked;
use super::solid::Solid;
use super::solve::{Law, Row, Soft};
use super::space::{Acting, Form, Load, Numbers, Space, Turned, Vector};
use super::OwnBackend;
use crate::types::LoadSum;
use crate::{
    BodyDesc, BodyId, BodyKind, BodyLoad, Material, PhysicsBackend, PhysicsSettings, Shape,
    TeleportVelocity,
};

/// A `Real` of either precision as an `f64`.
fn wide(x: impl Into<f64>) -> f64 {
    x.into()
}

/// A turn made without a sine, which is not the same on every system.
fn turn(x: Real, y: Real, z: Real) -> Quat {
    Quat::from_xyzw(x, y, z, 1.0).normalize()
}

/// Boxes, balls, capsules and dumb-bells that fall on a floor, with everything the backend has:
/// a plate that turns under them, loads and drags, blows, a body moved by hand, one taken out,
/// one put asleep, and time to fall asleep and to be woken. The hash of the state and of what the
/// next stage starts from after every stage, and of what the contacts tell.
fn everything(threads: usize) -> u64 {
    let settings = PhysicsSettings::default();
    let mut world = OwnBackend::with_threads(settings, threads).unwrap();
    let cube = |x, y, z| Shape::Box {
        half_extents: Vec3::new(x, y, z),
    };
    let floor = BodyDesc::new(BodyKind::Static, cube(30.0, 0.5, 30.0), -0.5 * Vec3::Y);
    world.add_body(&floor).unwrap();
    let plate = Vec3::new(-6.0, 0.25, 0.0);
    let plate_desc = BodyDesc::new(BodyKind::Kinematic, cube(2.0, 0.25, 2.0), plate);
    let plate_body = world.add_body(&plate_desc).unwrap();
    let mut bodies: Vec<BodyId> = Vec::new();
    for i in 0..60_u8 {
        let (layer, spot) = (i / 12, i % 12);
        let (x, z) = (Real::from(spot % 4), Real::from(spot / 4));
        let lean = 0.13 * Real::from(layer);
        let at = Vec3::new(
            1.3 * x - 7.0 + lean,
            1.1 + 1.2 * Real::from(layer),
            1.3 * z - 1.0,
        );
        let shape = match i % 4 {
            0 => Shape::Sphere { radius: 0.45 },
            1 => Shape::Capsule {
                half_height: 0.25,
                radius: 0.25,
            },
            _ => cube(0.45, 0.4, 0.35),
        };
        let mut desc = BodyDesc::new(BodyKind::Dynamic, shape, at);
        desc.rotation = turn(0.1 * x, 0.2 * lean, 0.1 * z);
        desc.linear_velocity = Vec3::new(0.0, -z, 0.3);
        desc.angular_damping = 0.1 * x;
        desc.colliders[0].material.restitution = 0.25 * x;
        desc.sleeping = i == 50;
        let parts = [
            (0.3 * Vec3::NEG_X, turn(0.0, 0.1, 0.0)),
            (0.3 * Vec3::X, Quat::IDENTITY),
        ];
        let count = 1 + usize::from(i % 4 == 3);
        let body = if count == 2 {
            world.add_placed(&desc, &parts)
        } else {
            world.add_body(&desc)
        };
        bodies.push(body.unwrap());
    }
    let mut hasher = StateHasher::new();
    let mut slept = 0;
    for tick in 0..480_u16 {
        if tick < 200 {
            let gone = Real::from(tick) / 200.0;
            let to = plate + Vec3::new(gone, 0.2 * gone, 0.0);
            let own = turn(0.0, 0.3 * gone, 0.0);
            world.set_kinematic_target(plate_body, to, own).unwrap();
        }
        let up = Vec3::new(1.0, 6.0, 1.0);
        match tick {
            60 => world.remove_body(bodies[4]).unwrap(),
            90 => world
                .set_pose(bodies[7], up, turn(0.2, 0.0, 0.1), TeleportVelocity::Keep)
                .unwrap(),
            120 => world
                .apply_impulse_at_point(bodies[9], 300.0 * Vec3::X, up)
                .unwrap(),
            450 => world.apply_impulse(bodies[20], 400.0 * Vec3::Y).unwrap(),
            _ => {}
        }
        let mut stages = world.stages();
        if (100..180).contains(&tick) {
            let load = BodyLoad::default()
                .with_acceleration(2.0 * Vec3::X)
                .with_force(50.0 * Vec3::Z)
                .with_torque(20.0 * Vec3::Y)
                .with_drag(30.0, Vec3::X)
                .with_angular_drag(4.0, Vec3::Z);
            stages
                .add_loads(&[(bodies[1], load), (bodies[2], load)])
                .unwrap();
        }
        while stages.run().unwrap().is_some() {
            hasher.write_u64(stages.hash());
        }
        drop(stages);
        for area in world.contacts() {
            hasher.write_u64(area.bodies[0].raw() ^ area.bodies[1].raw().rotate_left(32));
            for point in area.points() {
                hasher.write_f64(wide(point.force));
            }
        }
        hasher.write_u64(world.state_hash());
        slept = slept.max(world.sleep().asleep);
    }
    assert!(slept > 0, "none slept");
    hasher.finish()
}

/// What main gave before the solver was written over a space (833826cca), in `f64` and in `f32`.
const HAD: [u64; 2] = [0x1b73_77a2_2870_e1ac, 0xed40_db2d_e59b_4d96];

/// With those of `tests/own`, which stay as they are.
#[test]
fn solid_gives_every_hash_it_had() {
    let wide = Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS;
    let had = HAD[usize::from(!wide)];
    for threads in [1, 4] {
        let now = everything(threads);
        assert_eq!(now, had, "{now:#x} on {threads} threads");
    }
}

/// The sum of many drags may leave the numbers there are. It is then never the load it was, so a
/// body that sleeps under it wakes.
#[test]
fn a_drag_without_a_limit_is_never_steady() {
    let endless = LoadSum {
        drag: Real::INFINITY,
        ..LoadSum::default()
    };
    let spins = LoadSum {
        angular_drag: Real::INFINITY,
        ..LoadSum::default()
    };
    let none = LoadSum::default();
    for load in [endless, spins] {
        assert!(!steady(&load, &none) && !steady(&none, &load));
        assert!(!steady(&load, &load));
    }
}

/// The part of a drag that may change goes with its size.
#[test]
fn a_great_drag_is_steady_within_a_thousandth_too() {
    let drag = |drag| LoadSum {
        drag,
        ..LoadSum::default()
    };
    let was = drag(1_000.0);
    assert!(steady(&was, &drag(1_000.5)) && steady(&was, &drag(999.5)));
    assert!(!steady(&was, &drag(1_002.0)));
}

#[test]
fn one_number_that_is_none_is_seen_wherever_it_stands() {
    assert!(Vec3::ONE.all_finite() && Quat::IDENTITY.all_finite());
    for bad in [Real::NAN, Real::INFINITY] {
        for place in 0..3 {
            let mut way = [1.0; 3];
            way[place] = bad;
            assert!(!Vec3::from_array(way).all_finite(), "{way:?}");
        }
        for place in 0..4 {
            let mut turn = [0.5; 4];
            turn[place] = bad;
            assert!(!Quat::from_array(turn).all_finite(), "{turn:?}");
        }
    }
}

/// The largest sum of the sizes along a row: no push gets a faster spin out of the matrix.
#[test]
fn the_most_an_inertia_gives_is_that_of_its_largest_row() {
    let columns = [[1.0, -2.0, 0.5], [-4.0, 8.0, 0.25], [2.0, 16.0, -32.0]];
    let inverse = Mat3::from_cols_array_2d(&columns);
    assert!((Solid::most(inverse) - 32.75).abs() < 1e-6);
    let turned = Mat3::from_cols_array_2d(&[columns[2], columns[0], columns[1]]);
    assert!((Solid::most(turned) - 32.75).abs() < 1e-6);
}

/// The pairs of a large world come from the collision world on a pool, which has to be told what
/// the layers do to each other.
#[test]
fn layers_that_ignore_each_other_do_so_in_a_large_world() {
    let mut settings = PhysicsSettings::default();
    settings.response.set(1, 2, Response::Ignore);
    let mut world = OwnBackend::new(settings).unwrap();
    for i in 0..20_u8 {
        for (layers, height) in [(1 << 1, 0.0), (1 << 2, 0.5)] {
            let at = Vec3::new(3.0 * Real::from(i), height, 0.0);
            let ball = Shape::Sphere { radius: 0.5 };
            let mut desc = BodyDesc::new(BodyKind::Dynamic, ball, at);
            desc.colliders[0].layers = layers;
            world.add_body(&desc).unwrap();
        }
    }
    world.step().unwrap();
    assert_eq!(world.own_threads(), 1, "it took the way of a large world");
    assert_eq!(world.contacts().count(), 0);
}

/// The files that every space shares, as they are written.
const SKELETON: [(&str, &str); 10] = [
    ("bodies.rs", include_str!("bodies.rs")),
    ("colours.rs", include_str!("colours.rs")),
    ("contacts.rs", include_str!("contacts.rs")),
    ("grid.rs", include_str!("grid.rs")),
    ("hash.rs", include_str!("hash.rs")),
    ("integrate.rs", include_str!("integrate.rs")),
    ("islands.rs", include_str!("islands.rs")),
    ("solve.rs", include_str!("solve.rs")),
    ("space.rs", include_str!("space.rs")),
    ("stages.rs", include_str!("stages.rs")),
];

/// The words of the code in a text, without its comments, each with whether a point is before it.
fn words(text: &str) -> impl Iterator<Item = (&str, bool)> {
    let code = text.lines().map(|line| line.split("//").next().unwrap());
    let parts = code.flat_map(|line| line.split('.').zip(0..));
    parts.flat_map(|(part, place)| {
        let words = part.split(|c: char| !c.is_alphanumeric() && c != '_');
        words
            .zip(0..)
            .map(move |(word, first)| (word, place > 0 && first == 0))
    })
}

#[test]
fn the_skeleton_names_no_dimension() {
    let own = include_str!("mod.rs");
    let from = own.find("\nimpl<S: Space> OwnBackend<S> {").unwrap();
    let step = own[from..].split("\n}\n").next().unwrap();
    let texts = SKELETON.into_iter().chain([("mod.rs", step)]);
    let axes = ["x", "y", "z", "w", "x_axis", "y_axis", "z_axis", "cross"];
    let types = [
        "Vec2", "Vec3", "Quat", "Mat2", "Mat3", "Manifold", "LoadSum",
    ];
    // The number of axes, as a parameter or as the length of a list.
    let counts = ["<2>", "<3>", "; 3]", "; 6]", "; 7]"];
    for (name, text) in texts {
        assert!(words(text).count() > 100, "{name}");
        let word =
            words(text).find(|(word, of)| (*of && axes.contains(word)) || types.contains(word));
        assert_eq!(word, None, "{name}");
        let count = counts.iter().find(|count| text.contains(**count));
        assert_eq!(count, None, "{name}");
    }
}

/// A space of one axis: a place is one number, and nothing turns.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Line;

impl Numbers for () {
    fn each(self, _: impl FnMut(Real)) {}
}

impl Vector for Real {
    const ZERO: Self = 0.0;

    fn dot(self, other: Self) -> Real {
        self * other
    }

    fn map(self, change: impl Fn(Real) -> Real) -> Self {
        change(self)
    }
}

impl Form for atlas_collision::Shape<1> {
    fn reach(&self) -> Real {
        self.max_half_extent()
    }

    fn round(&self) -> Real {
        self.max_half_extent()
    }
}

/// Nobody asks the line anything.
impl Asked for () {
    fn on_layers(&mut self, _: u32, _: u32) {}
    fn changed(&mut self, _: u32, _: BodyKind) {}
    fn stepped(&mut self) {}
}

/// A force.
#[derive(Clone, Copy, Debug, Default)]
struct Pull(Real);

impl Load for Pull {
    type Place = Real;
    type Spin = Real;

    fn acting(&self) -> Acting<Real, Real> {
        Acting {
            acceleration: 0.0,
            force: self.0,
            drag: 0.0,
            drag_push: 0.0,
            torque: 0.0,
            angular_drag: 0.0,
            angular_push: 0.0,
        }
    }
}

impl Cell<Velocity<Line>> for Shared<1> {
    fn new(value: Velocity<Line>) -> Self {
        Self::of([value.linear])
    }

    fn get(&self) -> Velocity<Line> {
        let ([linear], angular) = (self.read(), 0.0);
        Velocity { linear, angular }
    }

    fn set(&self, value: Velocity<Line>) {
        self.write([value.linear]);
    }
}

impl Cell<Shift<Line>> for Shared<1> {
    fn new(value: Shift<Line>) -> Self {
        Self::of([value.moved])
    }

    fn get(&self) -> Shift<Line> {
        let ([moved], turned) = (self.read(), ());
        Shift { moved, turned }
    }

    fn set(&self, value: Shift<Line>) {
        self.write([value.moved]);
    }
}

/// The one point of a contact on a line. Nothing slides or turns there.
#[derive(Clone, Copy)]
struct LineRow {
    bodies: [u32; 2],
    normal: Real,
    point: Point<Line>,
    mass: Real,
    soft: Soft,
}

impl LineRow {
    fn push(&self, [a, b]: &mut [Velocity<Line>; 2], [wa, wb]: [&Weight<Line>; 2], impulse: Real) {
        a.linear -= wa.inverse_mass * impulse * self.normal;
        b.linear += wb.inverse_mass * impulse * self.normal;
    }
}

impl Row<Line> for LineRow {
    const EMPTY: Self = Self {
        bodies: [0; 2],
        normal: 0.0,
        point: Point {
            arm_a: 0.0,
            arm_b: 0.0,
            separation: 0.0,
            push: 0.0,
            most: 0.0,
        },
        mass: 0.0,
        soft: Soft::RIGID,
    };

    fn new(contact: &Contact<Line>, bodies: [usize; 2], movers: &Movers<Line>, soft: Soft) -> Self {
        let [a, b] = bodies.map(|i| movers.weight[i].inverse_mass);
        let point = Point {
            most: 0.0,
            ..contact.points()[0]
        };
        Self {
            bodies: bodies.map(|i| i as u32),
            normal: contact.normal,
            point,
            mass: (a + b).recip(),
            soft,
        }
    }

    fn bodies(&self) -> [u32; 2] {
        self.bodies
    }

    fn warm_start(&self, velocities: &mut [Velocity<Line>; 2], weights: [&Weight<Line>; 2]) {
        self.push(velocities, weights, self.point.push);
    }

    fn hold(
        &mut self,
        velocities: &mut [Velocity<Line>; 2],
        weights: [&Weight<Line>; 2],
        [sa, sb]: [Shift<Line>; 2],
        law: Law,
    ) {
        let gap = self.point.separation + (sb.moved - sa.moved) * self.normal;
        let speed = (velocities[1].linear - velocities[0].linear) * self.normal;
        let pushed = law.push(&self.soft, self.point.push, self.mass, gap, speed);
        self.push(velocities, weights, pushed - self.point.push);
        self.point.push = pushed;
        self.point.most = self.point.most.max(pushed);
    }

    fn bounce(&mut self, _: &mut [Velocity<Line>; 2], _: [&Weight<Line>; 2]) {}

    fn store(&self, contact: &mut Contact<Line>) {
        contact.points_mut()[0] = self.point;
    }
}

impl Space for Line {
    type Place = Real;
    type Turn = ();
    type Spin = Real;
    type Inertia = Real;
    type Grip = ();
    type Twist = ();
    type Points = [Point<Self>; 1];
    type Shape = atlas_collision::Shape<1>;
    type World = CollisionWorld<1>;
    type Queries = ();
    type Load = Pull;
    type Row = LineRow;
    type Speed = Shared<1>;
    type Gone = Shared<1>;

    const HELD: Real = 0.0;

    fn gravity(settings: &PhysicsSettings) -> Real {
        settings.gravity.y
    }

    fn turned((): (), way: Real) -> Real {
        way
    }

    fn then((): (), (): ()) {}

    fn tidy((): ()) {}

    fn way((): (), (): ()) -> Real {
        0.0
    }

    fn angle((): (), (): ()) -> Real {
        0.0
    }

    fn spun((): (), _: Real, _: Real) {}

    fn inertia((): (), inverse: Real) -> Real {
        inverse
    }

    fn left(rate: Real, inverse: Real) -> Real {
        (1.0 + rate * inverse).recip()
    }

    fn most(inverse: Real) -> Real {
        inverse
    }

    fn point(place: Real) -> [Real; 1] {
        [place]
    }

    fn place([x]: [Real; 1]) -> Real {
        x
    }

    fn facing((): ()) -> Rotation<1> {
        Rotation::identity()
    }

    fn grown(shape: &Self::Shape, by: Real) -> Self::Shape {
        atlas_collision::Shape::ball(shape.reach() + by)
    }

    fn touch(
        [(a, _), (b, _)]: [Turned<'_, Self>; 2],
        offset: Real,
        margin: Real,
        _: Option<Real>,
        mut meet: impl FnMut(Real, Real),
    ) -> Option<Real> {
        let normal = offset.signum();
        let gap = offset.abs() - a.reach() - b.reach();
        (gap < margin).then(|| meet(normal * (a.reach() + 0.5 * gap), gap))?;
        Some(normal)
    }
}

/// A ball of two kilograms and a metre across on the line, that falls if it is dynamic.
fn on_the_line(world: &mut OwnBackend<Line>, kind: BodyKind, position: Real) -> BodyId {
    let new = New {
        position,
        rotation: (),
        shape: atlas_collision::Shape::ball(0.5),
        surface: Surface::of(&Material::default()),
        mass: 2.0,
    };
    let body = match kind {
        BodyKind::Static => world.bodies.add_static(&new),
        BodyKind::Kinematic => world.bodies.add_kinematic(&new),
        BodyKind::Dynamic => {
            let motion = Motion {
                linear: 0.0,
                angular: 0.0,
                inverse_inertia: 1.0,
                drive: Drive {
                    gravity_scale: 1.0,
                    linear_damping: 0.0,
                    angular_damping: 0.0,
                },
                load: Pull::default(),
                held: Pull::default(),
                rest: 0.0,
                reach: 0.5,
                still: Some(0),
            };
            world.bodies.add_dynamic(&new, &motion)
        }
    };
    world
        .enter(body, &[(0.0, ())], [u32::MAX; 2], false)
        .unwrap()
}

#[test]
fn a_space_of_one_axis_steps_a_ball() {
    let mut world = OwnBackend::<Line>::empty(&PhysicsSettings::default()).unwrap();
    on_the_line(&mut world, BodyKind::Static, 0.0);
    let low = on_the_line(&mut world, BodyKind::Dynamic, 1.0);
    let high = on_the_line(&mut world, BodyKind::Dynamic, 7.0);
    for _ in 0..30 {
        world.stages().finish().unwrap();
    }
    let place = |world: &OwnBackend<Line>, body| world.bodies.state(body).unwrap().position;
    // Half a second in 300 substeps, each of which first gains speed and then moves.
    let fallen = 0.5 * 9.81 * 0.25 * (1.0 + 1.0 / 300.0);
    assert!((7.0 - place(&world, high) - fallen).abs() < 1e-4);
    for _ in 0..90 {
        world.stages().finish().unwrap();
    }
    for (body, rests) in [(low, 1.0), (high, 2.0)] {
        assert!((place(&world, body) - rests).abs() < 1e-3);
    }
    let forces: Vec<Real> = world
        .contacts()
        .flat_map(|area| area.points().map(|point| point.force).collect::<Vec<_>>())
        .collect();
    let weight = 2.0 * 9.81;
    assert_eq!(forces.len(), 2);
    assert!(
        (forces[0] / (2.0 * weight) - 1.0).abs() < 1e-2,
        "{forces:?}"
    );
    assert!((forces[1] / weight - 1.0).abs() < 1e-2, "{forces:?}");
    for _ in 0..120 {
        world.stages().finish().unwrap();
    }
    assert_eq!(world.sleep().asleep, 2);
    // A load wakes them, and lifts the upper one.
    let at = world.bodies.place(high).unwrap();
    *world.bodies.moving_mut(at).load(at.index) = Pull(100.0);
    world.stages().finish().unwrap();
    assert_eq!(world.sleep().awake, 2);
    assert!(world.bodies.state(high).unwrap().linear_velocity > 0.0);
}
