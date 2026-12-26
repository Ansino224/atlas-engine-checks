//! Rows told in the frame of their contact: two directions across the normal, then the normal.
//!
//! A push along the normal turns a body about the first two only, and moves it along the third
//! only, so most of the products of the solver in world axes are with a zero. The inertia is in
//! the row, in that frame. What the row does to a body is added up and given to it once, as a
//! change, so the turn into the frame and back costs a velocity none of its digits.

use atlas_math::{Real, Vec3};

use super::lanes::{Num, Wide, V};
use super::movers::{gather, Movers, Record};
use super::rows::{pushed, Block, Row, RELAX};
use super::world::{Contact, World};

#[derive(Clone, Copy)]
struct Spot<S, const L: usize> {
    /// From the first body, in the frame.
    arm: V<S, L>,
    separation: Wide<S, L>,
    mass: Wide<S, L>,
    push: Wide<S, L>,
    most: Wide<S, L>,
    lever: Wide<S, L>,
}

/// What a body feels of a row.
#[derive(Clone, Copy)]
struct Side<S, const L: usize> {
    light: Wide<S, L>,
    /// The inverse inertia in the frame: xx, xy, xz, yy, yz, zz.
    turns: [Wide<S, L>; 6],
}

#[derive(Clone, Copy)]
pub struct Framed<S, const L: usize> {
    bodies: [[u32; L]; 2],
    len: u32,
    /// The frame, in world axes. The second axis is the normal by the first.
    normal: V<S, L>,
    across: V<S, L>,
    apart: V<S, L>,
    middle: V<S, L>,
    sides: [Side<S, L>; 2],
    soft: [Wide<S, L>; 4],
    friction: Wide<S, L>,
    grip: [Wide<S, L>; 2],
    twist: Wide<S, L>,
    turning: Wide<S, L>,
    sliding: [Wide<S, L>; 3],
    spots: [Spot<S, L>; 4],
}

/// The velocity a body turns with, and the turn a row gives it, in the frame.
struct Spin<S, const L: usize> {
    now: [Wide<S, L>; 3],
    turn: [Wide<S, L>; 3],
}

impl<S: Num, const L: usize> Side<S, L> {
    /// What the turn `x`, `y` of a push along the normal does to the speeds about the first two.
    #[inline(always)]
    fn leaned(&self, x: Wide<S, L>, y: Wide<S, L>) -> [Wide<S, L>; 2] {
        let [xx, xy, _, yy, ..] = self.turns;
        [xx * x + xy * y, xy * x + yy * y]
    }

    #[inline(always)]
    fn turned(&self, [x, y, z]: [Wide<S, L>; 3]) -> V<S, L> {
        let [xx, xy, xz, yy, yz, zz] = self.turns;
        V([
            xx * x + xy * y + xz * z,
            xy * x + yy * y + yz * z,
            xz * x + yz * y + zz * z,
        ])
    }
}

/// Where the normal goes when the body turns back by what it has turned, less the normal, in the
/// frame.
#[inline(always)]
fn tilt<S: Num, const L: usize>(V([i, j, k]): V<S, L>, real: Wide<S, L>) -> V<S, L> {
    let (x, y) = (Wide::of(0.0) - (j + j), i + i);
    V([real * x + k * y, real * y - k * x, j * x - i * y])
}

impl<S: Num, const L: usize> Framed<S, L> {
    #[inline(always)]
    fn axes(&self) -> [V<S, L>; 3] {
        [self.across, self.normal.cross(self.across), self.normal]
    }

    #[inline(always)]
    fn spots(&self) -> &[Spot<S, L>] {
        &self.spots[..(self.len as usize).min(4)]
    }

    /// Gives the bodies what the row did to them, told in the frame.
    #[inline(always)]
    fn apply<R: Record<S>>(
        &self,
        movers: &Movers<R>,
        [x, y, z]: [V<S, L>; 3],
        velocities: [[Wide<S, L>; 8]; 2],
        push: [Wide<S, L>; 3],
        turns: [[Wide<S, L>; 3]; 2],
    ) {
        let out = |V([a, b, c]): V<S, L>| x.by(a) + y.by(b) + z.by(c);
        let push = out(V(push));
        let zero = Wide::of(0.0);
        for (i, side) in self.sides.iter().enumerate() {
            let light = if i == 0 {
                zero - side.light
            } else {
                side.light
            };
            let [vx, vy, vz, wx, wy, wz, ..] = velocities[i];
            let linear = V([vx, vy, vz]) + push.by(light);
            let angular = V([wx, wy, wz]) + out(side.turned(turns[i]));
            let ([x, y, z], [u, v, w]) = (linear.0, angular.0);
            let none = S::default();
            for (lane, &body) in self.bodies[i].iter().enumerate() {
                if side.light.0[lane] > none {
                    let [x, y, z, u, v, w] = [x, y, z, u, v, w].map(|wide| wide.0[lane]);
                    movers.velocity[body as usize].set([x, y, z, u, v, w, none, none]);
                }
            }
        }
    }

    #[inline(always)]
    fn friction(
        &mut self,
        [x, y]: [Wide<S, L>; 2],
        push: &mut [Wide<S, L>; 3],
        [a, b]: [&mut Spin<S, L>; 2],
    ) {
        let zero = Wide::of(0.0);
        let (mut press, mut lever) = (zero, zero);
        for spot in self.spots() {
            press = press + spot.push;
            lever = lever + spot.push * spot.lever;
        }
        for (spin, side) in [&mut *a, &mut *b].into_iter().zip(&self.sides) {
            let [_, _, xz, _, yz, _] = side.turns;
            spin.now[2] = spin.now[2] + xz * spin.turn[0] + yz * spin.turn[1];
        }
        let most = self.friction * lever;
        let twist = (self.twist - (b.now[2] - a.now[2]) * self.turning)
            .min(most)
            .max(zero - most);
        let change = twist - self.twist;
        self.twist = twist;
        for (spin, (side, change)) in [&mut *a, &mut *b]
            .into_iter()
            .zip(self.sides.iter().zip([zero - change, change]))
        {
            let [_, _, xz, _, yz, zz] = side.turns;
            for (now, by) in spin.now.iter_mut().zip([xz, yz, zz]) {
                *now = *now + by * change;
            }
            spin.turn[2] = spin.turn[2] + change;
        }

        let (V([ax, ay, az]), V([bx, by, bz])) = (self.middle, self.middle - self.apart);
        let ([au, av, aw], [bu, bv, bw]) = (a.now, b.now);
        let su = x + (bv * bz - bw * by) - (av * az - aw * ay);
        let sv = y + (bw * bx - bu * bz) - (aw * ax - au * az);
        let [uu, uv, vv] = self.sliding;
        let u = self.grip[0] + (uv * sv - vv * su);
        let v = self.grip[1] + (uv * su - uu * sv);
        let most = self.friction * press;
        let long = u * u + v * v;
        let short = long.above(most * most, most / long.root(), Wide::of(1.0));
        let (u, v) = (u * short, v * short);
        let (du, dv) = (u - self.grip[0], v - self.grip[1]);
        self.grip = [u, v];
        push[0] = push[0] + du;
        push[1] = push[1] + dv;
        a.turn = lean(a.turn, [ax, ay, az], zero - du, zero - dv);
        b.turn = lean(b.turn, [bx, by, bz], du, dv);
    }
}

/// `turn` and that of a push across the normal at an arm.
#[inline(always)]
fn lean<S: Num, const L: usize>(
    [tx, ty, tz]: [Wide<S, L>; 3],
    [x, y, z]: [Wide<S, L>; 3],
    u: Wide<S, L>,
    v: Wide<S, L>,
) -> [Wide<S, L>; 3] {
    [tx - z * v, ty + z * u, tz + (x * v - y * u)]
}

impl<S: Num, R: Record<S>, const L: usize> Block<S, R, L> for Framed<S, L> {
    fn new(scene: &World, movers: &Movers<R>, order: &[u32], h: Real) -> Self {
        let (row, bodies) = Row::with_bodies(scene, movers, order, h);
        let (x, y) = row.normal.across();
        let to = |v: V<S, L>| V([x.dot(v), y.dot(v), row.normal.dot(v)]);
        let V([u, v, _]) = to(row.grip);
        Self {
            bodies: row.bodies,
            len: row.len,
            normal: row.normal,
            across: x,
            apart: to(row.apart),
            middle: to(row.middle),
            sides: bodies.map(|body| {
                let [ix, iy, iz] = [x, y, row.normal].map(|axis| to(body.turned(axis)).0);
                Side {
                    light: body.light,
                    turns: [ix[0], ix[1], ix[2], iy[1], iy[2], iz[2]],
                }
            }),
            soft: row.soft,
            friction: row.friction,
            grip: [u, v],
            twist: row.twist,
            turning: row.turning,
            sliding: row.sliding,
            spots: row.spots.map(|spot| Spot {
                arm: to(spot.arm),
                separation: spot.separation,
                mass: spot.mass,
                push: spot.push,
                most: spot.most,
                lever: spot.lever,
            }),
        }
    }

    #[inline(always)]
    fn warm_start(&self, movers: &Movers<R>) {
        let zero = Wide::of(0.0);
        let (mut press, mut tx, mut ty) = (zero, zero, zero);
        for spot in self.spots() {
            press = press + spot.push;
            tx = tx + spot.arm.0[1] * spot.push;
            ty = ty - spot.arm.0[0] * spot.push;
        }
        // The arms of the second body are less by `apart`, all of them.
        let V([ax, ay, _]) = self.apart;
        let turns = [
            [zero - tx, zero - ty, zero - self.twist],
            [tx - ay * press, ty + ax * press, self.twist],
        ];
        let [u, v] = self.grip;
        let far = self.middle - self.apart;
        let turns = [
            lean(turns[0], self.middle.0, zero - u, zero - v),
            lean(turns[1], far.0, u, v),
        ];
        let velocities = (self.bodies.each_ref()).map(|side| gather(&movers.velocity, side));
        self.apply(movers, self.axes(), velocities, [u, v, press], turns);
    }

    #[inline(always)]
    fn normals<const PASS: u8>(&mut self, movers: &Movers<R>, limits: [Wide<S, L>; 2]) {
        let axes = self.axes();
        let to = |v: V<S, L>| axes.map(|axis| axis.dot(v));
        let velocities = (self.bodies.each_ref()).map(|side| gather(&movers.velocity, side));
        let linear = |[x, y, z, ..]: [Wide<S, L>; 8]| V([x, y, z]);
        let zero = Wide::of(0.0);
        let [mut a, mut b] = velocities.map(|[_, _, _, u, v, w, ..]| Spin {
            now: to(V([u, v, w])),
            turn: [zero; 3],
        });
        let [x, y, mut speed] = to(linear(velocities[1]) - linear(velocities[0]));

        // The gap is a sum of products with the arm, all but the arm the same for every point.
        let shifts = (self.bodies.each_ref()).map(|side| gather(&movers.shift, side));
        let [tilt_a, tilt_b] =
            shifts.map(|[_, _, _, i, j, k, real, _]| tilt(V(to(V([i, j, k]))), real));
        let gone = (linear(shifts[1]) - linear(shifts[0])).dot(self.normal);
        let gone = gone - self.apart.dot(tilt_b);
        let tilted = tilt_b - tilt_a;

        let light = self.sides[0].light + self.sides[1].light;
        let V([apart_x, apart_y, _]) = self.apart;
        let (mut press, mut turn_x, mut turn_y) = (zero, zero, zero);
        let len = (self.len as usize).min(4);
        for i in 0..len {
            // Back in the relax pass, so no corner always comes first.
            let spot = &mut self.spots[if PASS == RELAX { len - 1 - i } else { i }];
            let V([ax, ay, _]) = spot.arm;
            let (bx, by) = (ax - apart_x, ay - apart_y);
            let gap = spot.separation + (gone + spot.arm.dot(tilted));
            let turning = (b.now[0] * by - b.now[1] * bx) - (a.now[0] * ay - a.now[1] * ax);
            let faster = speed + turning;
            let pushed =
                pushed::<S, L, PASS>([spot.mass, spot.push, gap, faster], self.soft, limits);
            let change = pushed - spot.push;
            spot.push = pushed;
            spot.most = spot.most.max(pushed);

            speed = speed + change * light;
            press = press + change;
            let (tx, ty) = (ay * change, ax * change);
            turn_x = turn_x + tx;
            turn_y = turn_y - ty;
            let [u, v] = self.sides[0].leaned(tx, zero - ty);
            a.now = [a.now[0] - u, a.now[1] - v, a.now[2]];
            let [u, v] = self.sides[1].leaned(by * change, zero - bx * change);
            b.now = [b.now[0] + u, b.now[1] + v, b.now[2]];
        }
        a.turn = [zero - turn_x, zero - turn_y, zero];
        b.turn = [turn_x - apart_y * press, turn_y + apart_x * press, zero];
        let mut push = [zero, zero, press];
        if PASS == RELAX {
            self.friction([x, y], &mut push, [&mut a, &mut b]);
        }
        self.apply(movers, axes, velocities, push, [a.turn, b.turn]);
    }

    fn holds(&self, lane: usize) -> bool {
        self.bodies[0][lane] != self.bodies[1][lane]
    }

    fn give(&self, lane: usize, contact: &mut Contact) {
        for (point, spot) in contact.points.iter_mut().zip(&self.spots) {
            point.push = spot.push.0[lane].real();
            point.most = spot.most.0[lane].real();
        }
        let [x, y, _] = self.axes();
        let grip = x.by(self.grip[0]) + y.by(self.grip[1]);
        contact.grip = Vec3::from_array(grip.0.map(|x| x.0[lane].real()));
        contact.twist = self.twist.0[lane].real();
    }
}
