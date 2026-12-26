//! Any two convex solids against slow methods that cannot miss (T-405): every vertex, edge and
//! face of both where they have them, and every direction there is where they are round.
#![expect(
    clippy::unwrap_used,
    clippy::many_single_char_names,
    reason = "a test may unwrap; the formulas keep the names of the literature"
)]

use std::fmt::Debug;

use atlas_collision::{
    contact_posed, separation, ConvexHull, Cylinder, Rotation, Rounded, Separation, Shape, Solid,
};
use atlas_math::{Pcg32, Real, Vec3};

use crate::real;

/// How far the answers may be from the slow ones, as a part of the size of the pair.
fn near() -> Real {
    if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        1e-12
    } else {
        5e-5
    }
}

/// The same where one of the two is round: both methods stop when they are near enough.
fn near_round() -> Real {
    if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        1e-7
    } else {
        3e-4
    }
}

struct Dice(Pcg32);

impl Dice {
    fn new(seed: u64) -> Self {
        Self(Pcg32::new(seed, 30))
    }

    fn unit(&mut self) -> Real {
        real(self.0.next_u32() >> 8) / 16_777_216.0
    }

    fn between(&mut self, low: Real, high: Real) -> Real {
        low + (high - low) * self.unit()
    }

    fn vector(&mut self, reach: Real) -> Vec3 {
        Vec3::new(
            self.between(-reach, reach),
            self.between(-reach, reach),
            self.between(-reach, reach),
        )
    }

    fn turn(&mut self) -> Rotation<3> {
        let mut q = [0.0; 4];
        for x in &mut q {
            *x = self.between(-1.0, 1.0);
        }
        q[3] += 1e-3;
        Rotation::from_quaternion(q)
    }

    fn pick(&mut self, of: u32) -> u32 {
        self.0.next_u32() % of
    }
}

/// A solid with a finite list of corners, and that list: the points of its core.
#[derive(Debug)]
struct Cornered {
    solid: Box<dyn Solid>,
    corners: Vec<Vec3>,
}

fn box_corners(half: [Real; 3]) -> Vec<Vec3> {
    (0..8)
        .map(|i| {
            let at = |bit: usize| {
                if i >> bit & 1 == 0 {
                    -half[bit]
                } else {
                    half[bit]
                }
            };
            Vec3::new(at(0), at(1), at(2))
        })
        .collect()
}

fn cornered(dice: &mut Dice) -> Cornered {
    let sizes: [Real; 3] = std::array::from_fn(|_| dice.between(0.1, 1.5));
    match dice.pick(5) {
        0 => Cornered {
            solid: Box::new(Shape::<3>::ball(sizes[0])),
            corners: vec![Vec3::ZERO],
        },
        1 => Cornered {
            solid: Box::new(Shape::<3>::capsule(sizes[0], sizes[1])),
            corners: vec![Vec3::Y * sizes[0], Vec3::Y * -sizes[0]],
        },
        2 => Cornered {
            solid: Box::new(Shape::cuboid(sizes)),
            corners: box_corners(sizes),
        },
        3 => Cornered {
            solid: Box::new(Rounded::new(Shape::cuboid(sizes), 0.1).unwrap()),
            corners: box_corners(sizes),
        },
        _ => loop {
            let count = 4 + dice.pick(6);
            let corners: Vec<_> = (0..count).map(|_| dice.vector(1.2)).collect();
            let points: Vec<_> = corners.iter().map(Vec3::to_array).collect();
            if let Ok(hull) = ConvexHull::new(&points) {
                let solid = Box::new(hull);
                break Cornered { solid, corners };
            }
        },
    }
}

fn placed(points: &[Vec3], turn: &Rotation<3>, at: Vec3) -> Vec<Vec3> {
    let turned = |p: &Vec3| Vec3::from_array(turn.apply(p.to_array())) + at;
    points.iter().map(turned).collect()
}

/// Every pair of points, a point with itself too: every edge there may be.
fn edges(p: &[Vec3]) -> Vec<(Vec3, Vec3)> {
    let from = |i: usize| p[i..].iter().map(move |b| (p[i], *b));
    (0..p.len()).flat_map(from).collect()
}

fn faces(p: &[Vec3]) -> Vec<[Vec3; 3]> {
    let mut all = Vec::new();
    for i in 0..p.len() {
        for j in 0..i {
            for k in 0..j {
                all.push([p[i], p[j], p[k]]);
            }
        }
    }
    all
}

fn point_to_edge(p: Vec3, (a, b): (Vec3, Vec3)) -> Real {
    let along = b - a;
    let t = (p - a).dot(along) / along.length_squared().max(Real::MIN_POSITIVE);
    (p - a - along * t.clamp(0.0, 1.0)).length()
}

/// The ends of each against the other, and where the two lines are nearest when it is inside both.
fn edge_to_edge(e: (Vec3, Vec3), f: (Vec3, Vec3)) -> Real {
    let ends = [
        point_to_edge(e.0, f),
        point_to_edge(e.1, f),
        point_to_edge(f.0, e),
        point_to_edge(f.1, e),
    ];
    let mut least = ends.into_iter().fold(Real::INFINITY, Real::min);
    let (u, v, r) = (e.1 - e.0, f.1 - f.0, f.0 - e.0);
    let normal = u.cross(v);
    let square = normal.length_squared();
    if square > 0.0 {
        let (s, t) = (
            r.cross(v).dot(normal) / square,
            r.cross(u).dot(normal) / square,
        );
        if (0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t) {
            least = least.min((r.dot(normal) / square.sqrt()).abs());
        }
    }
    least
}

/// The distance to the inside of a triangle; its edges are asked on their own.
fn point_to_face(p: Vec3, [a, b, c]: [Vec3; 3]) -> Real {
    let normal = (b - a).cross(c - a);
    let square = normal.length_squared();
    let side = |x: Vec3, y: Vec3| (y - x).cross(p - x).dot(normal) >= 0.0;
    if square > 0.0 && side(a, b) && side(b, c) && side(c, a) {
        (p - a).dot(normal).abs() / square.sqrt()
    } else {
        Real::INFINITY
    }
}

/// How far apart two sets of corners are, when they are apart.
fn slow_distance(p: &[Vec3], q: &[Vec3]) -> Real {
    let mut least = Real::INFINITY;
    for e in edges(p) {
        for f in edges(q) {
            least = least.min(edge_to_edge(e, f));
        }
    }
    for (points, others) in [(p, q), (q, p)] {
        for face in faces(others) {
            for point in points {
                least = least.min(point_to_face(*point, face));
            }
        }
    }
    least
}

/// How far `q` must move along the unit `n` to leave `p`.
fn push(p: &[Vec3], q: &[Vec3], n: Vec3) -> Real {
    let far = p
        .iter()
        .map(|x| x.dot(n))
        .fold(Real::NEG_INFINITY, Real::max);
    let back = q.iter().map(|x| x.dot(n)).fold(Real::INFINITY, Real::min);
    far - back
}

/// The least push over the normals of every face there may be and every two edges, and its way.
fn slow_depth(p: &[Vec3], q: &[Vec3]) -> (Real, Vec3) {
    let mut least = (Real::INFINITY, Vec3::ZERO);
    let mut ask = |n: Vec3| {
        if n.length() > 1e-7 {
            for n in [n.normalize(), -n.normalize()] {
                let depth = push(p, q, n);
                if depth < least.0 {
                    least = (depth, n);
                }
            }
        }
    };
    for [a, b, c] in faces(p).into_iter().chain(faces(q)) {
        ask((b - a).cross(c - a));
    }
    for e in edges(p) {
        for f in edges(q) {
            ask((e.1 - e.0).cross(f.1 - f.0));
        }
    }
    least
}

/// Two solids at random, `spread` apart at most on each axis.
#[derive(Debug)]
struct Case {
    a: Cornered,
    b: Cornered,
    ra: Rotation<3>,
    rb: Rotation<3>,
    offset: Vec3,
}

impl Case {
    fn new(dice: &mut Dice, spread: Real) -> Self {
        Self {
            a: cornered(dice),
            b: cornered(dice),
            ra: dice.turn(),
            rb: dice.turn(),
            offset: dice.vector(spread),
        }
    }

    fn answer(&self) -> Separation {
        let (a, b) = ((&*self.a.solid, &self.ra), (&*self.b.solid, &self.rb));
        separation(a, b, self.offset.to_array())
    }

    fn corners(&self) -> (Vec<Vec3>, Vec<Vec3>) {
        let q = placed(&self.b.corners, &self.rb, self.offset);
        (placed(&self.a.corners, &self.ra, Vec3::ZERO), q)
    }

    fn rounding(&self) -> Real {
        self.a.solid.rounding() + self.b.solid.rounding()
    }
}

/// What holds for every answer: a unit normal, points `distance` apart along it, and no part of
/// either solid beyond them.
fn sound(s: &Separation, what: &dyn Debug, within: Real) {
    assert!(s.settled, "{s:?} {what:?}");
    assert!((s.normal.length() - 1.0).abs() < within, "{s:?} {what:?}");
    let gap = s.on_b - s.on_a;
    let miss = (gap - s.normal * s.distance).length();
    assert!(miss < within.sqrt(), "{miss} {s:?} {what:?}");
}

#[test]
fn distance_equals_the_slow_method_on_random_solids() {
    let mut dice = Dice::new(1);
    let (mut apart, mut worst): (u32, Real) = (0, 0.0);
    let mut normal: Real = 0.0;
    for _ in 0..3_000 {
        let case = Case::new(&mut dice, 5.0);
        let (p, q) = case.corners();
        if slow_depth(&p, &q).0 > 0.0 {
            continue;
        }
        apart += 1;
        let slow = slow_distance(&p, &q) - case.rounding();
        let fast = case.answer();
        sound(&fast, &case, near());
        worst = worst.max((fast.distance - slow).abs());
        assert!(
            (fast.distance - slow).abs() < near(),
            "{slow} {fast:?} {case:?}"
        );
        // The normal is the way of the distance: along it nothing of the cores is nearer.
        let along = -push(&p, &q, fast.normal) - case.rounding();
        normal = normal.max((along - slow).abs());
        assert!((along - slow).abs() < near(), "{along} {slow} {case:?}");
    }
    println!(
        "{apart} pairs apart, the distance at most {worst:e} off, along the normal {normal:e}"
    );
    assert!(apart > 1_000);
}

#[test]
fn depth_equals_the_slow_method() {
    let mut dice = Dice::new(2);
    let (mut deep, mut worst): (u32, Real) = (0, 0.0);
    for _ in 0..3_000 {
        let case = Case::new(&mut dice, 1.2);
        let (p, q) = case.corners();
        // Two balls, or two capsules that do not cross, are deep by their rounding alone.
        let volume =
            p.len().min(q.len()) > 1 && p.len().max(q.len()) > 2 || p.len().max(q.len()) > 3;
        let (depth, _) = slow_depth(&p, &q);
        if !volume || depth <= 0.0 {
            continue;
        }
        deep += 1;
        let slow = -depth - case.rounding();
        let fast = case.answer();
        sound(&fast, &case, near());
        worst = worst.max((fast.distance - slow).abs());
        assert!(
            (fast.distance - slow).abs() < near(),
            "{slow} {fast:?} {case:?}"
        );
        // Moved along the normal by the depth, they no longer meet.
        let along = push(&p, &q, fast.normal);
        assert!((along - depth).abs() < near(), "{along} {depth} {case:?}");
    }
    println!("{deep} pairs deep, the depth at most {worst:e} off");
    assert!(deep > 1_000);
}

/// The largest of `f` over every direction: a net over the ball, then the best places closer.
fn best_over_directions(f: &dyn Fn(Vec3) -> Real) -> Real {
    let count = 6_000_u32;
    let mut net: Vec<(Real, Vec3)> = (0..count)
        .map(|i| {
            // Points on a ball at even areas, a golden angle apart.
            let y = 1.0 - 2.0 * (real(i) + 0.5) / real(count);
            let (sin, cos) = (real(i) * 2.399_963_2).sin_cos();
            let ring = (1.0 - y * y).sqrt();
            let n = Vec3::new(cos * ring, y, sin * ring);
            (f(n), n)
        })
        .collect();
    net.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut best = Real::NEG_INFINITY;
    for (mut value, mut n) in net.into_iter().take(8) {
        // A smaller net around the best place each time: it follows a sharp ridge, where asking
        // a few ways and halving the step would stop.
        let mut width: Real = 0.06;
        while width > Real::EPSILON.sqrt() * 0.05 {
            let side = n.any_orthonormal_vector();
            let other = n.cross(side);
            for i in 0..121_u8 {
                let at = |x: u8| (real(x) * 0.2 - 1.0) * width;
                let near = (n + side * at(i % 11) + other * at(i / 11)).normalize();
                let there = f(near);
                if there > value {
                    (value, n) = (there, near);
                }
            }
            width *= 0.6;
        }
        best = best.max(value);
    }
    best
}

/// How far a solid reaches along a unit vector from its own centre, by the formula of its kind.
type Reach = Box<dyn Fn(Vec3) -> Real>;

/// A solid at random, half of them cylinders, with its reach.
fn round_or_cornered(dice: &mut Dice, turn: Rotation<3>) -> (Box<dyn Solid>, Reach) {
    if dice.pick(2) == 0 {
        let (h, r) = (dice.between(0.1, 1.5), dice.between(0.1, 1.5));
        let up = Vec3::from_array(turn.axis(1));
        let reach = move |n: Vec3| h * up.dot(n).abs() + r * (n - up * up.dot(n)).length();
        return (Box::new(Cylinder::new(h, r).unwrap()), Box::new(reach));
    }
    let Cornered { solid, corners } = cornered(dice);
    let (corners, rounding) = (placed(&corners, &turn, Vec3::ZERO), solid.rounding());
    let far = move |n: Vec3| {
        corners
            .iter()
            .map(|x| x.dot(n))
            .fold(Real::NEG_INFINITY, Real::max)
    };
    (solid, Box::new(move |n| far(n) + rounding))
}

#[test]
fn round_solids_are_as_far_as_no_direction_can_better() {
    let mut dice = Dice::new(3);
    let (mut deep, mut worst): (u32, Real) = (0, 0.0);
    let mut aside: Real = 0.0;
    // The slow search takes nearly all the time, so it sees the first of them only.
    let (all, slow_too) = (7_000, 400);
    for i in 0..all {
        let (ra, rb) = (dice.turn(), dice.turn());
        let (a, reach_a) = round_or_cornered(&mut dice, ra);
        let (b, reach_b) = round_or_cornered(&mut dice, rb);
        let offset = dice.vector(if i % 2 == 0 { 1.0 } else { 2.5 });
        let gap = |n: Vec3| offset.dot(n) - reach_a(n) - reach_b(-n);
        let fast = separation((&*a, &ra), (&*b, &rb), offset.to_array());
        let what = (i, &a, &b, ra, rb, offset);
        sound(&fast, &what, near_round());
        let miss = (fast.on_b - fast.on_a - fast.normal * fast.distance).length();
        aside = aside.max(miss);
        // The gap is there along the normal, by the formulas; and no other way has a larger one.
        let along = gap(fast.normal);
        worst = worst.max((along - fast.distance).abs());
        assert!(
            (along - fast.distance).abs() < near_round(),
            "{along} {fast:?} {what:?}"
        );
        if i >= slow_too {
            continue;
        }
        let slow = best_over_directions(&gap);
        assert!(
            slow < fast.distance + near_round(),
            "{slow} {fast:?} {what:?}"
        );
        // The slow search is a sure floor and comes close, so it would have seen a better way.
        assert!(slow > fast.distance - 1e-2, "{slow} {fast:?} {what:?}");
        deep += u32::from(slow < 0.0);
    }
    println!("{deep} of {slow_too} deep, the gap along the normal at most {worst:e} off");
    println!("all settled, their points at most {aside:e} aside");
    assert!(aside < near_round().sqrt() * 0.2, "{aside}");
    assert!((100..300).contains(&deep), "{deep}");
}

/// A solid and how it is turned.
type Placed<'a> = (&'a dyn Solid, &'a Rotation<3>);

/// Nine numbers as a rotation, row by row.
fn rows(m: [[f64; 3]; 3]) -> Rotation<3> {
    Rotation::from_matrix(m.map(|row| row.map(real)))
}

/// Pairs where the way out is nearly as long all around a round side, found in long runs. The
/// first told points 3.5 cm aside in f32; in f64 the others folded the growing solid over
/// itself, never settled, and told a depth 4 and 0.1 mm too large.
#[test]
fn a_side_as_far_all_around_gives_the_points_of_its_way_out() {
    let boxed = Shape::cuboid([0.427_564_8, 1.243_777_6, 0.509_992_84].map(real));
    let boxed = Rounded::new(boxed, 0.1).unwrap();
    let disc = Cylinder::new(real(0.160_055_86), real(1.268_689_5)).unwrap();
    let barrel = Cylinder::new(real(1.151_471_495_628_357), real(1.109_268_176_555_633_6)).unwrap();
    let drum = Cylinder::new(real(1.384_918_510_913_848_9), real(1.401_437_246_799_469)).unwrap();
    let balls =
        [0.884_681_677_818_298_3, 0.640_809_023_380_279_5].map(|r| Shape::<3>::ball(real(r)));
    let id = Rotation::identity();
    let turns = [
        rows([
            [-0.064_182_64, 0.043_945_163, 0.996_970_2],
            [-0.683_408, -0.729_941_1, -0.011_821_3],
            [0.727_209_9, -0.682_096_1, 0.076_881_886],
        ]),
        rows([
            [-0.141_047_48, 0.450_378_42, 0.881_626_3],
            [0.301_968_63, -0.828_520_4, 0.471_559_97],
            [0.942_825_85, 0.332_735_87, -0.019_139_29],
        ]),
        rows([
            [
                -0.536_911_951_921_601,
                0.662_177_811_924_309_1,
                0.522_729_472_364_884_2,
            ],
            [
                0.011_096_165_774_565_792,
                0.625_102_580_995_755_4,
                -0.780_463_732_877_798_9,
            ],
            [
                -0.843_565_309_261_138,
                -0.413_240_013_342_826_1,
                -0.342_972_681_687_013_1,
            ],
        ]),
        rows([
            [
                -0.344_666_100_568_689_96,
                0.364_074_109_642_846_75,
                0.865_248_705_174_727_3,
            ],
            [
                0.868_828_864_203_323_3,
                -0.225_287_862_522_022_26,
                0.440_887_495_544_409_26,
            ],
            [
                0.355_445_753_731_757,
                0.903_712_023_649_141_6,
                -0.238_669_006_085_910_24,
            ],
        ]),
    ];
    let pairs: [(Placed<'_>, Placed<'_>, [f64; 3], f64); 3] = [
        (
            (&boxed, &turns[0]),
            (&disc, &turns[1]),
            [0.201_850_18, 0.116_085_17, -0.113_712_43],
            -1.271_89,
        ),
        (
            (&barrel, &turns[2]),
            (&balls[0], &id),
            [
                0.071_649_193_763_732_91,
                0.112_074_613_571_166_99,
                0.014_262_437_820_434_57,
            ],
            -1.920_185,
        ),
        (
            (&balls[1], &id),
            (&drum, &turns[3]),
            [
                -0.152_906_417_846_679_7,
                -0.241_698_384_284_973_14,
                -0.174_508_452_415_466_3,
            ],
            -1.747_297,
        ),
    ];
    for (a, b, offset, distance) in pairs {
        let s = separation(a, b, offset.map(real));
        assert!(s.settled, "{s:?}");
        assert!(
            (s.distance - real(distance)).abs() < 1e-4,
            "{distance} {s:?}"
        );
        let miss = (s.on_b - s.on_a - s.normal * s.distance).length();
        assert!(miss < near_round() * 10.0, "{miss} {s:?}");
    }
}

#[test]
fn a_flat_or_tiny_solid_gives_an_answer() {
    let id = Rotation::identity();
    let plate = Shape::cuboid([1.0, 0.0, 1.0]);
    let needle = Shape::cuboid([1.0, 0.0, 0.0]);
    let grain = Shape::cuboid([0.0; 3]);
    let ball = Shape::ball(0.25);
    let ask = |a: &Shape<3>, b: &Shape<3>, offset| {
        let s = separation((a, &id), (b, &id), offset);
        assert!(s.settled, "{a:?} {b:?} {offset:?} {s:?}");
        assert!((s.normal.length() - 1.0).abs() < near(), "{s:?}");
        s
    };
    let is = |x: Real, y: Real| (x - y).abs() < near();
    // On each other in one plane, one line, one place: the push is nothing, the way is across.
    for (a, b) in [
        (plate, plate),
        (plate, needle),
        (needle, plate),
        (grain, plate),
    ] {
        let s = ask(&a, &b, [0.25, 0.0, 0.0]);
        assert!(is(s.distance, 0.0) && is(s.normal.y.abs(), 1.0), "{s:?}");
    }
    for (a, b) in [(needle, needle), (needle, grain), (grain, needle)] {
        let s = ask(&a, &b, [0.25, 0.0, 0.0]);
        assert!(is(s.distance, 0.0) && is(s.normal.x, 0.0), "{s:?}");
    }
    assert!(is(ask(&grain, &grain, [0.0; 3]).distance, 0.0));
    assert!(is(ask(&ball, &ball, [0.0; 3]).distance, -0.5));
    // In one plane but apart, and one over the other.
    let s = ask(&plate, &plate, [3.0, 0.0, 0.0]);
    assert!(is(s.distance, 1.0) && is(s.normal.x, 1.0), "{s:?}");
    let s = ask(&plate, &needle, [0.5, -2.0, 0.5]);
    assert!(is(s.distance, 2.0) && is(s.normal.y, -1.0), "{s:?}");
    // A ball in the middle of a sheet leaves by either side, by its radius.
    let s = ask(&ball, &plate, [0.5, 0.0, 0.0]);
    assert!(is(s.distance, -0.25) && is(s.normal.y.abs(), 1.0), "{s:?}");
    // The same pair a million times smaller or larger: the same answer, as much smaller.
    for scale in [1e-6, 1e6] {
        let half = 0.5 * scale;
        let cube = Shape::cuboid([half; 3]);
        for (at, distance) in [(0.75, -0.25), (1.0, 0.0), (1.5, 0.5)] {
            let s = ask(&cube, &cube, [0.1 * scale, at * scale, 0.0]);
            assert!(is(s.distance / scale, distance), "{scale} {s:?}");
            assert!(is(s.normal.y, 1.0), "{scale} {s:?}");
        }
    }
    // A grain against a hill, and places that are no number: an answer, and no touch.
    let hill = Shape::cuboid([1e6; 3]);
    let s = ask(&grain, &hill, [0.0, -1e6 - 1.0, 0.0]);
    assert!((s.distance - 1.0).abs() < near() * 1e6, "{s:?}");
    for bad in [Real::NAN, Real::INFINITY] {
        let s = separation((&plate, &id), (&ball, &id), [0.0, bad, 0.0]);
        assert!(!s.settled && s.contact().is_none(), "{s:?}");
        let s = separation((&plate, &id), (&Shape::ball(bad), &id), [0.0; 3]);
        assert!(!s.settled && s.contact().is_none(), "{s:?}");
    }
}

#[test]
fn no_point_of_a_core_is_beyond_its_reach() {
    let mut dice = Dice::new(8);
    for _ in 0..200 {
        let turn = Rotation::identity();
        let solid = round_or_cornered(&mut dice, turn).0;
        let mut far: Real = 0.0;
        for _ in 0..200 {
            far = far.max(solid.support(dice.vector(1.0)).length());
        }
        // Nor is the reach told much too long: it sets the size a pair is worked out at.
        let reach = solid.reach();
        assert!(
            far <= reach + near() && reach <= 2.0 * far,
            "{far} {reach} {solid:?}"
        );
    }
}

#[test]
fn a_rounded_box_is_its_core_and_a_radius() {
    let mut dice = Dice::new(4);
    let mut met = 0;
    for _ in 0..500 {
        let core = Shape::cuboid([dice.between(0.1, 1.0), 0.4, dice.between(0.1, 1.0)]);
        let radius = dice.between(0.01, 0.5);
        let rounded = Rounded::new(core, radius).unwrap();
        let (ra, rb) = (dice.turn(), dice.turn());
        let offset = dice.vector(1.6);
        let other = cornered(&mut dice);
        let far = |s: &dyn Solid| separation((s, &ra), (&*other.solid, &rb), offset.to_array());
        let (inner, outer) = (far(&core), far(&rounded));
        assert_eq!(inner.normal, outer.normal);
        assert!((inner.distance - radius - outer.distance).abs() < near());
        assert!((inner.on_a + inner.normal * radius - outer.on_a).length() < near());
        assert!((inner.on_b - outer.on_b).length() < near());
        // A ball is a rounded point: the same as the pair test of a ball and a box.
        let ball = Shape::ball(radius);
        let (a, b) = ((&core, &ra), (&ball, &rb));
        let s = separation((&core, &ra), (&ball, &rb), offset.to_array()).contact();
        let old = contact_posed(a.0, [0.0; 3], a.1, b.0, offset.to_array(), b.1);
        assert_eq!(s.is_some(), old.is_some());
        if let (Some(s), Some(old)) = (s, old) {
            met += 1;
            assert!((s.depth - old.depth).abs() < near(), "{s:?} {old:?}");
            let miss = (0..3)
                .map(|i| (s.normal[i] - old.normal[i]).abs() + (s.point[i] - old.point[i]).abs());
            assert!(miss.fold(0.0, Real::max) < near().sqrt(), "{s:?} {old:?}");
        }
    }
    assert!(met > 50, "{met}");
    let refused = |radius| {
        Rounded::new(Shape::<3>::ball(1.0), radius)
            .err()
            .map(|e| e.to_string())
    };
    assert_eq!(refused(0.0), None);
    for bad in [-0.1, Real::NAN, Real::INFINITY] {
        assert!(
            refused(bad).is_some_and(|text| text.contains("ATL-COLL-0009")),
            "{bad}"
        );
    }
}

#[test]
fn the_order_of_the_pair_does_not_matter() {
    let mut dice = Dice::new(5);
    for i in 0..1_000 {
        let mut case = Case::new(&mut dice, 2.0);
        if i % 10 == 0 {
            case.offset = Vec3::ZERO;
        }
        let (a, b) = ((&*case.a.solid, &case.ra), (&*case.b.solid, &case.rb));
        let one = separation(a, b, case.offset.to_array());
        let other = separation(b, a, (-case.offset).to_array());
        // Bit for bit: a pair told the other way round is the same work.
        assert_eq!(one.distance.to_bits(), other.distance.to_bits(), "{case:?}");
        assert_eq!(one.normal, -other.normal, "{case:?}");
        assert_eq!(one.settled, other.settled);
        let same = (one.on_a - (other.on_b + case.offset)).length();
        assert!(same < near(), "{same} {case:?}");
    }
}

#[test]
fn a_pair_far_away_is_the_one_at_the_origin() {
    // 1 000 000 km in f64, 1 km in f32.
    let far = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        1e9
    } else {
        1e3
    };
    let mut dice = Dice::new(6);
    for _ in 0..300 {
        let case = Case::new(&mut dice, 2.0);
        let here = Vec3::new(far, -far, 0.5 * far);
        let there = here + case.offset;
        // The place in the world is rounded; what is left of it is all the pair knows.
        let offset = there - here;
        let (a, b) = ((&*case.a.solid, &case.ra), (&*case.b.solid, &case.rb));
        let one = separation(a, b, offset.to_array());
        let (p, _) = case.corners();
        let q = placed(&case.b.corners, &case.rb, offset);
        let (depth, _) = slow_depth(&p, &q);
        if depth <= 0.0 {
            let slow = slow_distance(&p, &q) - case.rounding();
            assert!(
                (one.distance - slow).abs() < near(),
                "{slow} {one:?} {case:?}"
            );
        }
    }
}

#[test]
fn solids_that_touch_are_apart_by_nothing() {
    let id = Rotation::identity();
    let mut dice = Dice::new(7);
    for _ in 0..500 {
        let (p, q) = (cornered(&mut dice), cornered(&mut dice));
        let (ra, rb) = (dice.turn(), dice.turn());
        let (a, b) = ((&*p.solid, &ra), (&*q.solid, &rb));
        let offset = dice.vector(1.0) + Vec3::X * 6.0;
        // Moved by what is between them they touch; a hair less or more shows as that hair.
        let first = separation(a, b, offset.to_array());
        for hair in [0.0, 1e-3, -1e-3, 1e-6, -1e-6, 1e-9, -1e-9, 1e-13, -1e-13] {
            let at = offset - first.normal * (first.distance - real(hair));
            let s = separation(a, b, at.to_array());
            // Moved in by a hair they are at most as deep, or slide past each other.
            let most = real(hair).abs();
            let range = real(hair) - near() * 4.0..=most + near() * 4.0;
            assert!(range.contains(&s.distance), "{hair} {s:?}");
            assert!((s.normal.length() - 1.0).abs() < near(), "{hair} {s:?}");
        }
    }
    // Faces that touch: the normal stays whole however thin the gap is.
    let cube = Shape::cuboid([0.5; 3]);
    for hair in [0.0, 1e-15, -1e-15, 1e-12, -1e-12, 1e-8, -1e-8] {
        let s = separation((&cube, &id), (&cube, &id), [0.3, 0.2, 1.0 + real(hair)]);
        assert!((s.normal - Vec3::Z).length() < near(), "{hair} {s:?}");
    }
}
