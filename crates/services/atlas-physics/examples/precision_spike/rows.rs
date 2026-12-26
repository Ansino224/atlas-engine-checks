//! The rows and the passes of the solver, as `own/solve.rs` has them.

use std::time::{Duration, Instant};

use atlas_math::{Real, Vec3};

use super::lanes::{Num, Wide, V};
use super::movers::{gather, Body, Gone, Movers, Record};
use super::world::{Contact, Point, World};

#[derive(Clone, Copy)]
pub struct Spot<S, const L: usize> {
    /// From the centre of the first body. The arm of the second is that less `apart`.
    pub arm: V<S, L>,
    pub separation: Wide<S, L>,
    pub mass: Wide<S, L>,
    pub push: Wide<S, L>,
    pub most: Wide<S, L>,
    pub lever: Wide<S, L>,
}

/// What the passes need of `L` contacts that share no moving body.
#[derive(Clone, Copy)]
pub struct Row<S, const L: usize> {
    pub bodies: [[u32; L]; 2],
    /// The most points of any of them.
    pub len: u32,
    pub normal: V<S, L>,
    /// From the centre of the first body to that of the second.
    pub apart: V<S, L>,
    /// Where friction holds, from the first body.
    pub middle: V<S, L>,
    /// `bias_rate`, `mass`, `impulse` and `free` of the spring.
    pub soft: [Wide<S, L>; 4],
    pub friction: Wide<S, L>,
    pub grip: V<S, L>,
    pub twist: Wide<S, L>,
    pub turning: Wide<S, L>,
    pub sliding: [Wide<S, L>; 3],
    pub spots: [Spot<S, L>; 4],
}

/// The passes along the normals: rigid, as the springs the backend had before OWN-SMOOTH, and as
/// those of now, without a jump.
pub const RELAX: u8 = 0; // fixed: a name
pub const SPRINGS: u8 = 1; // fixed: a name
pub const SMOOTH: u8 = 2; // fixed: a name

/// The push of a point after a pass, as in `own/solve.rs`. `limits` are the substeps in a second
/// and the fastest an overlap is pushed apart.
///
/// With [`SPRINGS`] a point that is apart is rigid and one that overlaps is a spring, which stops
/// a few parts in a hundred less of the speed: at a gap of zero, where every landing ends, a
/// rounding chooses. [`SMOOTH`] closes a gap with the mass and the give of the spring, so both
/// sides meet.
#[inline(always)]
pub fn pushed<S: Num, const L: usize, const PASS: u8>(
    [mass, push, gap, speed]: [Wide<S, L>; 4],
    [rate, softer, given, free]: [Wide<S, L>; 4],
    [per_step, fastest]: [Wide<S, L>; 2],
) -> Wide<S, L> {
    let zero = Wide::of(0.0);
    // Apart: only as much as would close the gap in this substep.
    let closing = zero - mass * (speed + gap * per_step);
    let change = if PASS == RELAX {
        gap.above(zero, closing, zero - mass * speed)
    } else {
        // What the spring lets go of, here as an impulse.
        let kept = given * push;
        let mass = mass * softer;
        let rate = if PASS == SMOOTH {
            gap.above(zero, per_step, rate)
        } else {
            rate
        };
        let bias = (mass * rate * gap - kept.min(mass * free)).max(zero - mass * fastest - kept);
        let touching = zero - (mass * speed + bias) - kept;
        if PASS == SMOOTH {
            touching
        } else {
            gap.above(zero, closing, touching)
        }
    };
    (push + change).max(zero)
}

/// `L` contacts, whatever the row holds: `R` is the memory of the bodies.
pub trait Block<S: Num, R: Record<S>, const L: usize>: Sized {
    /// `order` names at most `L` contacts; a lane without one has the ground on both sides and
    /// no mass.
    fn new(scene: &World, movers: &Movers<R>, order: &[u32], h: Real) -> Self;

    /// Pushes with what each contact carried in the substep before.
    fn warm_start(&self, movers: &Movers<R>);

    /// The push along the normals, by [`pushed`]; the relax pass adds the friction.
    fn normals<const PASS: u8>(&mut self, movers: &Movers<R>, limits: [Wide<S, L>; 2]);

    /// Whether there is a contact in a lane.
    fn holds(&self, lane: usize) -> bool;

    /// Gives a contact what it carries to the next step.
    fn give(&self, lane: usize, contact: &mut Contact);
}

impl<S: Num, const L: usize> Row<S, L> {
    /// [`Block::new`] with the two bodies.
    pub fn with_bodies<R: Record<S>>(
        scene: &World,
        movers: &Movers<R>,
        order: &[u32],
        h: Real,
    ) -> (Self, [Body<S, L>; 2]) {
        let contacts: [Option<&Contact>; L] = std::array::from_fn(|lane| {
            let index = *order.get(lane)? as usize;
            scene.contacts.get(index)
        });
        let vector =
            |of: &dyn Fn(&Contact) -> Vec3| V::lanes(|lane| contacts[lane].map_or(Vec3::ZERO, of));
        let number =
            |of: &dyn Fn(&Contact) -> Real| Wide::lanes(|lane| contacts[lane].map_or(0.0, of));
        let bodies: [[u32; L]; 2] = std::array::from_fn(|side| {
            std::array::from_fn(|lane| contacts[lane].map_or(0, |c| c.bodies[side]))
        });
        let [a, b] = bodies.each_ref().map(|side| Body::read(movers, side));
        let len = contacts.iter().flatten().map(|c| c.len).max().unwrap_or(0);
        let (normal, apart) = (vector(&|c| c.normal), vector(&|c| c.apart));
        let middle: V<S, L> = vector(&|c| c.middle());
        let (zero, one) = (Wide::of(0.0), Wide::of(1.0));
        let inverse = |x: Wide<S, L>| x.above(zero, one / x, zero);
        let answer = |arm: V<S, L>, along: V<S, L>, to: V<S, L>| {
            let turned =
                |body: &Body<S, L>, arm: V<S, L>| body.turned(arm.cross(along)).dot(arm.cross(to));
            (a.light + b.light) * along.dot(to) + turned(&a, arm) + turned(&b, arm - apart)
        };
        let spots = std::array::from_fn(|i| {
            let point = |of: fn(&Point) -> Real| {
                number(&move |c: &Contact| if i < c.len { of(&c.points[i]) } else { 0.0 })
            };
            let arm: V<S, L> = vector(&|c| c.points[i].arm);
            let far = arm - middle;
            Spot {
                arm,
                separation: point(|p| p.separation),
                mass: inverse(answer(arm, normal, normal)) * point(|_| 1.0),
                push: point(|p| p.push),
                most: zero,
                lever: far.dot(far).root(),
            }
        });
        let (u, v) = normal.across();
        let (uu, uv, vv) = (
            answer(middle, u, u),
            answer(middle, u, v),
            answer(middle, v, v),
        );
        let share = inverse(uu * vv - uv * uv);
        let grip: V<S, L> = vector(&|c| c.grip);
        let row = Self {
            bodies,
            len: len as u32,
            normal,
            apart,
            middle,
            soft: scene.spring(h).map(Wide::of),
            friction: number(&|c| c.friction),
            grip: grip - normal.by(grip.dot(normal)),
            twist: number(&|c| c.twist),
            turning: inverse((a.turned(normal) + b.turned(normal)).dot(normal)),
            sliding: [uu * share, uv * share, vv * share],
            spots,
        };
        (row, [a, b])
    }

    #[inline(always)]
    pub fn friction(&mut self, a: &mut Body<S, L>, b: &mut Body<S, L>) {
        let (normal, zero) = (self.normal, Wide::of(0.0));
        let none = V([zero; 3]);
        let (arm_a, arm_b) = (self.middle, self.middle - self.apart);
        let (mut press, mut lever) = (zero, zero);
        for spot in &self.spots[..(self.len as usize).min(4)] {
            press = press + spot.push;
            lever = lever + spot.push * spot.lever;
        }
        let turning = (b.angular - a.angular).dot(normal);
        let most = self.friction * lever;
        let twist = (self.twist - turning * self.turning)
            .min(most)
            .max(zero - most);
        let change = normal.by(twist - self.twist);
        self.twist = twist;
        a.spin(none - change);
        b.spin(change);

        let (u, v) = normal.across();
        let sliding = b.at(arm_b) - a.at(arm_a);
        let (su, sv) = (sliding.dot(u), sliding.dot(v));
        let [uu, uv, vv] = self.sliding;
        let grip = self.grip + u.by(uv * sv - vv * su) + v.by(uv * su - uu * sv);
        let most = self.friction * press;
        let long = grip.dot(grip);
        let short = long.above(most * most, most / long.root(), Wide::of(1.0));
        let grip = grip.by(short);
        let change = grip - self.grip;
        self.grip = grip;
        a.push(arm_a, none - change);
        b.push(arm_b, change);
    }
}

impl<S: Num, R: Record<S>, const L: usize> Block<S, R, L> for Row<S, L> {
    fn new(scene: &World, movers: &Movers<R>, order: &[u32], h: Real) -> Self {
        Self::with_bodies(scene, movers, order, h).0
    }

    #[inline(always)]
    fn warm_start(&self, movers: &Movers<R>) {
        let [mut a, mut b] = self.bodies.each_ref().map(|side| Body::read(movers, side));
        let zero = V([Wide::of(0.0); 3]);
        for spot in &self.spots[..(self.len as usize).min(4)] {
            let impulse = self.normal.by(spot.push);
            a.push(spot.arm, zero - impulse);
            b.push(spot.arm - self.apart, impulse);
        }
        a.push(self.middle, zero - self.grip);
        b.push(self.middle - self.apart, self.grip);
        let twist = self.normal.by(self.twist);
        a.spin(zero - twist);
        b.spin(twist);
        a.write(movers, &self.bodies[0]);
        b.write(movers, &self.bodies[1]);
    }

    #[inline(always)]
    fn normals<const PASS: u8>(&mut self, movers: &Movers<R>, limits: [Wide<S, L>; 2]) {
        let [mut a, mut b] = self.bodies.each_ref().map(|side| Body::read(movers, side));
        let [gone_a, gone_b] =
            (self.bodies.each_ref()).map(|side| Gone(gather(&movers.shift, side)));
        let (normal, zero) = (self.normal, Wide::of(0.0));
        let none = V([zero; 3]);
        let len = (self.len as usize).min(4);
        for i in 0..len {
            // Back in the relax pass, so no corner always comes first.
            let spot = &mut self.spots[if PASS == RELAX { len - 1 - i } else { i }];
            let (arm_a, arm_b) = (spot.arm, spot.arm - self.apart);
            let gap = spot.separation + (gone_b.at(arm_b) - gone_a.at(arm_a)).dot(normal);
            let speed = (b.at(arm_b) - a.at(arm_a)).dot(normal);
            let pushed =
                pushed::<S, L, PASS>([spot.mass, spot.push, gap, speed], self.soft, limits);
            let impulse = normal.by(pushed - spot.push);
            spot.push = pushed;
            spot.most = spot.most.max(pushed);
            a.push(arm_a, none - impulse);
            b.push(arm_b, impulse);
        }
        if PASS == RELAX {
            self.friction(&mut a, &mut b);
        }
        a.write(movers, &self.bodies[0]);
        b.write(movers, &self.bodies[1]);
    }

    fn holds(&self, lane: usize) -> bool {
        self.bodies[0][lane] != self.bodies[1][lane]
    }

    fn give(&self, lane: usize, contact: &mut Contact) {
        for (point, spot) in contact.points.iter_mut().zip(&self.spots) {
            point.push = spot.push.0[lane].real();
            point.most = spot.most.0[lane].real();
        }
        contact.grip = Vec3::from_array(self.grip.0.map(|x| x.0[lane].real()));
        contact.twist = self.twist.0[lane].real();
    }
}

/// The parts of a solve that are timed.
pub const PARTS: [&str; 6] = [
    "before",
    "warm start",
    "springs",
    "relax",
    "bodies",
    "after",
]; // fixed: the columns of the table

/// How long each took. `before` makes the colours, the bodies and the rows; `after` gives the
/// bodies and the contacts back.
pub type Times = [Duration; PARTS.len()];

pub type Solve = fn(&mut World) -> Times;

/// The solve of a step: `B` is the kind of row, `R` the memory of the bodies and `L` how many
/// contacts go side by side.
pub fn solve<S: Num, R: Record<S>, B: Block<S, R, L>, const L: usize>(world: &mut World) -> Times {
    let start = Instant::now();
    let h = world.settings.dt / f64::from(world.settings.solver.substeps) as Real;
    let (order, groups) = world.colour();
    let movers: Movers<R> = world.movers();
    let mut rows: Vec<B> = Vec::with_capacity(world.contacts.len() / L + groups.len());
    let mut left = order.as_slice();
    for (group, size) in groups.into_iter().enumerate() {
        let (now, later) = left.split_at(size);
        left = later;
        // The first group found no colour: one after the other.
        let lanes = if group == 0 { 1 } else { L };
        rows.extend(now.chunks(lanes).map(|o| B::new(world, &movers, o, h)));
    }
    let mut times = Times::default();
    let mut now = start;
    let mut lap = |part: usize| {
        let before = std::mem::replace(&mut now, Instant::now());
        times[part] += now - before;
    };
    lap(0);
    let limits = [
        (1.0 + world.noise) / h,
        world.settings.solver.depenetration_speed,
    ]
    .map(Wide::of);
    let (pull, h) = ((h * world.settings.gravity).to_array().map(S::of), S::of(h));
    for _ in 0..world.settings.solver.substeps {
        for velocity in &movers.velocity[1..] {
            let [x, y, z, u, v, w, ..] = velocity.get();
            let none = S::default();
            velocity.set([x + pull[0], y + pull[1], z + pull[2], u, v, w, none, none]);
        }
        lap(4);
        for row in &rows {
            row.warm_start(&movers);
        }
        lap(1);
        for row in &mut rows {
            if world.smooth {
                row.normals::<SMOOTH>(&movers, limits);
            } else {
                row.normals::<SPRINGS>(&movers, limits);
            }
        }
        lap(2);
        advance(&movers, h);
        lap(4);
        for row in &mut rows {
            row.normals::<RELAX>(&movers, limits);
        }
        lap(3);
    }
    world.store(&movers);
    let lanes = rows
        .iter()
        .flat_map(|row| (0..L).map(move |lane| (row, lane)));
    // The lanes that hold a contact are in the order of the colours.
    let used = lanes.filter(|(row, lane)| row.holds(*lane));
    for ((row, lane), index) in used.zip(order) {
        row.give(lane, &mut world.contacts[index as usize]);
    }
    lap(5);
    times
}

pub fn advance<S: Num, R: Record<S>>(movers: &Movers<R>, h: S) {
    for (velocity, shift) in movers.velocity.iter().zip(&movers.shift).skip(1) {
        let [x, y, z, turn @ ..] = velocity.get();
        let half = S::of(0.5) * h;
        let [a, b, c] = [turn[0] * half, turn[1] * half, turn[2] * half];
        let [px, py, pz, i, j, k, r, _] = shift.get();
        let [i, j, k, r] = [
            i + (a * r + b * k - c * j),
            j + (b * r + c * i - a * k),
            k + (c * r + a * j - b * i),
            r - (a * i + b * j + c * k),
        ];
        let long = S::of(1.0) / (i * i + j * j + k * k + r * r).root();
        let [i, j, k, r] = [i, j, k, r].map(|x| x * long);
        let moved = [px + h * x, py + h * y, pz + h * z];
        let none = S::default();
        shift.set([moved[0], moved[1], moved[2], i, j, k, r, none]);
    }
}
