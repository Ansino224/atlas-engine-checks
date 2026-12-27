//! Tests of the sweep: against a slow sure method made of the distance of the general solids
//! ([`crate::separation`]), which shares no code with it, and the cases with a known answer.

#![expect(clippy::float_cmp, reason = "the compared values are exact")]

use atlas_math::{Real, Vec3};

use super::{sweep, Swept};
use crate::test_real::{real, tol};
use crate::{separation, Rotation, Separation, Shape, Solid};

const NONE: [Real; 3] = [0.0; 3];

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    /// From `lo` to `hi`.
    fn roll(&mut self, lo: f64, hi: f64) -> Real {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let part = ((x ^ (x >> 31)) >> 11) as f64 / (1_u64 << 53) as f64;
        real(lo + (hi - lo) * part)
    }

    fn place(&mut self, reach: f64) -> [Real; 3] {
        [0; 3].map(|_| self.roll(-reach, reach))
    }

    fn turn(&mut self) -> Rotation<3> {
        let [x, y, z] = self.place(1.0);
        Rotation::from_quaternion([x, y, z, self.roll(-1.0, 1.0) + real(1e-3)])
    }

    fn shape(&mut self) -> Shape<3> {
        let size = |dice: &mut Self| dice.roll(0.05, 1.0);
        match self.roll(0.0, 5.0) as u8 {
            0 => Shape::ball(size(self)),
            1 | 2 => Shape::capsule(size(self), size(self)),
            _ => Shape::cuboid([0; 3].map(|_| size(self))),
        }
    }
}

/// Two shapes and a way for the first.
#[derive(Clone, Copy, Debug)]
struct Case {
    a: (Shape<3>, Rotation<3>),
    b: (Shape<3>, Rotation<3>),
    offset: [Real; 3],
    dir: [Real; 3],
    max_t: Real,
}

impl Case {
    /// Aimed at or past the second shape, from beside it or from inside.
    fn random(dice: &mut Dice) -> Self {
        let offset = dice.place(4.0);
        let beside = Vec3::from_array(offset) + Vec3::from_array(dice.place(1.5));
        let speed = dice.roll(0.2, 1.5);
        Self {
            a: (dice.shape(), dice.turn()),
            b: (dice.shape(), dice.turn()),
            offset,
            dir: (beside * speed).to_array(),
            max_t: dice.roll(0.3, 6.0),
        }
    }

    fn sweep(&self) -> Option<Swept<3>> {
        let (a, b) = ((&self.a.0, &self.a.1), (&self.b.0, &self.b.1));
        sweep(a, b, self.offset, self.dir, self.max_t)
    }

    /// The second shape from the first after `t`.
    fn offset_at(&self, t: Real) -> Vec3 {
        Vec3::from_array(self.offset) - Vec3::from_array(self.dir) * t
    }

    fn apart(&self, t: Real) -> Separation {
        let (a, b) = ((&self.a.0 as &dyn Solid, &self.a.1), &self.b);
        separation(a, (&b.0, &b.1), self.offset_at(t).to_array())
    }

    /// The first time they touch and the least gap on the way. The gap is a convex function of
    /// the time, so a search by thirds finds the least of it and halving the way there the first
    /// time it is not above zero: slow, and sure.
    fn slowly(&self) -> (Option<Real>, Real) {
        let gap = |t| self.apart(t).distance;
        let (mut lo, mut hi) = (0.0, self.max_t);
        for _ in 0..90 {
            let (a, b) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
            if gap(a) < gap(b) {
                hi = b;
            } else {
                lo = a;
            }
        }
        let ends = [0.0, 0.5 * (lo + hi), self.max_t].map(|t| (gap(t), t));
        let (least, at) = ends
            .into_iter()
            .reduce(|x, y| if y.0 < x.0 { y } else { x })
            .unwrap();
        if least > 0.0 {
            return (None, least);
        }
        if gap(0.0) <= 0.0 {
            return (Some(0.0), least);
        }
        let (mut out, mut touching) = (0.0, at);
        for _ in 0..80 {
            let mid = 0.5 * (out + touching);
            if gap(mid) > 0.0 {
                out = mid;
            } else {
                touching = mid;
            }
        }
        (Some(touching), least)
    }

    /// The gap after `t` between the two planes that hold the shapes along `normal`: never more
    /// than the true gap, and zero where they touch only if `normal` is right.
    fn gap_along(&self, normal: Vec3, t: Real) -> Real {
        let far = |(shape, turn): &(Shape<3>, Rotation<3>), way: Vec3| {
            let local = Vec3::from_array(turn.apply_inverse(way.to_array()));
            shape.support(local).dot(local) + shape.rounding()
        };
        -self.offset_at(t).dot(normal) - far(&self.a, -normal) - far(&self.b, normal)
    }

    /// How far a point, told from the start of the first shape, is from the surfaces.
    fn off(&self, point: Vec3, t: Real) -> Real {
        let dot = Shape::ball(0.0);
        let id = Rotation::identity();
        let from = |(shape, turn): &(Shape<3>, Rotation<3>), centre: Vec3| {
            let at = (point - centre).to_array();
            separation((shape, turn), (&dot, &id), at).distance.abs()
        };
        let moved = Vec3::from_array(self.dir) * t;
        from(&self.a, moved).max(from(&self.b, Vec3::from_array(self.offset)))
    }
}

/// The largest errors of many sweeps.
#[derive(Debug, Default)]
struct Worst {
    hits: u32,
    inside: u32,
    /// Of the time, as a way (m), where the shapes close by at least a tenth of the speed.
    time: Real,
    /// Between the planes along the normal at the time of the hit (m).
    normal: Real,
    /// Of the point, from either surface (m).
    point: Real,
}

fn compare(count: u32, seed: u64) -> Worst {
    let mut dice = Dice(seed);
    let mut worst = Worst::default();
    for index in 0..count {
        let case = Case::random(&mut dice);
        let hit = case.sweep();
        let (wanted, least) = case.slowly();
        // A touch by less than this is a matter of rounding.
        let hair = tol(1e-9);
        let Some(hit) = hit else {
            assert!(
                least > -hair,
                "{index}: missed {wanted:?} by {least}: {case:?}"
            );
            continue;
        };
        assert!(least < hair, "{index}: {hit:?} is not there: {case:?}");
        let Some(wanted) = wanted else { continue };
        worst.hits += 1;
        let normal = Vec3::from_array(hit.normal);
        assert!((normal.length() - 1.0).abs() < tol(1e-12), "{hit:?}");
        if hit.t == 0.0 && case.apart(0.0).distance < -hair {
            worst.inside += 1;
            // Moving it so far along the normal takes it out, and no way is shorter.
            assert!((hit.depth + case.apart(0.0).distance).abs() < tol(1e-9));
            let out = case.gap_along(normal, 0.0) + hit.depth;
            assert!(out.abs() < tol(1e-9), "{index}: {hit:?} {case:?}");
            continue;
        }
        assert_eq!(hit.depth, 0.0);
        let dir = Vec3::from_array(case.dir);
        let closing = -normal.dot(dir);
        assert!(closing > 0.0, "{index}: {hit:?} {case:?}");
        if closing > 0.1 * dir.length() {
            worst.time = worst.time.max((hit.t - wanted).abs() * dir.length());
        }
        worst.normal = worst.normal.max(case.gap_along(normal, hit.t).abs());
        worst.point = worst
            .point
            .max(case.off(Vec3::from_array(hit.point), hit.t));
    }
    worst
}

#[test]
fn a_sweep_misses_nothing_the_slow_method_finds() {
    let worst = compare(1_500, 5);
    println!("{worst:?}");
    assert!(worst.hits > 500 && worst.inside > 25, "{worst:?}");
    // Of places up to ten metres away; in `f32` a tenth of the speed makes ten times the error.
    let most = |wide, least: f64| {
        if tol(1e-12) < real(1e-6) {
            real(wide)
        } else {
            real(least)
        }
    };
    assert!(worst.time < most(1e-11, 1e-3), "{worst:?}");
    assert!(worst.normal < most(1e-12, 1e-4), "{worst:?}");
    assert!(worst.point < most(1e-10, 1e-3), "{worst:?}");
}

/// A long run for the figures of the module page.
#[test]
#[ignore = "minutes long; run by hand for the figures"]
fn a_sweep_against_the_slow_method_at_length() {
    println!("{:?}", compare(200_000, 77));
}

const SIDE: [Real; 3] = [1.0, 0.0, 0.0];

fn plain<const D: usize>(
    a: &Shape<D>,
    b: &Shape<D>,
    offset: [Real; D],
    dir: [Real; D],
) -> Option<Swept<D>> {
    let id = Rotation::identity();
    sweep((a, &id), (b, &id), offset, dir, 100.0)
}

/// Every pair of shapes one metre wide, five metres apart.
#[test]
fn every_pair_stops_where_it_touches() {
    let shapes = [
        Shape::ball(0.5),
        Shape::capsule(0.25, 0.5),
        Shape::cuboid([0.5; 3]),
    ];
    for a in &shapes {
        for b in &shapes {
            for speed in [1.0, 4.0] {
                let hit = plain(a, b, [5.0, 0.0, 0.0], [speed, 0.0, 0.0]).unwrap();
                assert!((hit.t - 4.0 / speed).abs() < tol(1e-12), "{hit:?}");
                assert_eq!((hit.normal, hit.depth), ([-1.0, 0.0, 0.0], 0.0));
                assert!(
                    (hit.point[0] - 4.5).abs() < tol(1e-9),
                    "{a:?} {b:?} {hit:?}"
                );
                assert!(hit.point[1].abs() <= 0.5, "{hit:?}");
            }
            // Away from it, past it and not far enough.
            assert_eq!(plain(a, b, [5.0, 0.0, 0.0], [-1.0, 0.0, 0.0]), None);
            assert_eq!(plain(a, b, [5.0, 1.51, 0.0], SIDE), None);
            assert_eq!(plain(a, b, [5.0, 0.0, 0.0], NONE), None);
            let id = Rotation::identity();
            let until = |t| sweep((a, &id), (b, &id), [5.0, 0.0, 0.0], SIDE, t).is_some();
            assert!(until(4.0) && !until(real(3.999)));
        }
    }
}

/// A box that goes past the corner of another by a hair, and one that meets it by a hair.
#[test]
fn a_box_meets_a_corner_by_a_hair() {
    let cube = Shape::cuboid([0.5; 3]);
    let hair = tol(1e-9);
    assert_eq!(plain(&cube, &cube, [5.0, 1.0 + hair, 0.0], SIDE), None);
    let hit = plain(&cube, &cube, [5.0, 1.0 - hair, 0.0], SIDE).unwrap();
    assert_eq!((hit.t, hit.normal), (4.0, [-1.0, 0.0, 0.0]));
    assert!((hit.point[1] - 0.5).abs() < tol(1e-8), "{hit:?}");
}

/// The middle of what touches: a small face on a large one, two crossed edges.
#[test]
fn the_point_is_in_the_middle_of_what_touches() {
    let (small, large) = (Shape::cuboid([0.5; 3]), Shape::cuboid([2.0; 3]));
    let near = |hit: Swept<3>, wanted: [f64; 3]| {
        let off = Vec3::from_array(hit.point) - Vec3::from_array(wanted.map(real));
        assert!(off.length() < tol(1e-9), "{hit:?}");
    };
    for (a, b) in [(&small, &large), (&large, &small)] {
        near(
            plain(a, b, [5.0, 0.0, 0.0], SIDE).unwrap(),
            if a == &small {
                [3.0, 0.0, 0.0]
            } else {
                [4.5, 0.0, 0.0]
            },
        );
    }
    // Half on, half beside: the middle of the part they share.
    near(
        plain(&small, &large, [5.0, 2.0, 0.0], SIDE).unwrap(),
        [3.0, 0.25, 0.0],
    );
    let half_turn = std::f64::consts::FRAC_PI_4;
    let (a, b) = ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]);
    let [a, b] = [a, b].map(|axis| Rotation::from_axis_angle(axis, real(half_turn)));
    let hit = sweep((&small, &a), (&small, &b), [5.0, 0.0, 0.0], SIDE, 10.0).unwrap();
    let corner = 0.5 * std::f64::consts::SQRT_2;
    assert!(
        (hit.t - real(5.0 - 2.0 * corner)).abs() < tol(1e-12),
        "{hit:?}"
    );
    near(hit, [5.0 - corner, 0.0, 0.0]);
}

/// Shapes that touch without overlapping: the way in is closed, along and away are free.
#[test]
fn a_sweep_that_starts_touching_is_free_to_slide_and_to_leave() {
    let shapes = [
        Shape::ball(0.5),
        Shape::capsule(0.25, 0.5),
        Shape::cuboid([0.5; 3]),
    ];
    let turn = Rotation::from_axis_angle([0.0, 0.0, 1.0], real(0.3));
    let floor = Shape::cuboid([50.0, 0.5, 50.0]);
    for shape in &shapes {
        for turn in [Rotation::identity(), turn] {
            let up = Vec3::from_array(turn.axis(1));
            let reach = 0.5 + shape.half_extents(&Rotation::identity())[1];
            let sweep = |way: Vec3| {
                let offset = (-up * reach).to_array();
                sweep(
                    (shape, &turn),
                    (&floor, &turn),
                    offset,
                    way.to_array(),
                    10.0,
                )
            };
            let into = sweep(-up).unwrap();
            assert!(into.t.abs() < tol(1e-14) && into.depth == 0.0, "{into:?}");
            assert!((Vec3::from_array(into.normal) - up).length() < tol(1e-12));
            assert_eq!(sweep(up), None, "{shape:?}");
            assert_eq!(sweep(Vec3::from_array(turn.axis(0))), None, "{shape:?}");
            assert_eq!(sweep(Vec3::from_array(turn.axis(2))), None, "{shape:?}");
        }
    }
}

#[test]
fn a_sweep_that_starts_inside_gives_the_shortest_way_out_whichever_way_it_goes() {
    let cube = Shape::cuboid([0.5; 3]);
    let capsule = Shape::capsule(0.5, 0.25);
    // The first sinks 0.1 into the top of the second, whichever of the two is the capsule.
    for (a, b, reach) in [
        (&cube, &cube, 1.0),
        (&capsule, &cube, 1.25),
        (&cube, &capsule, 1.25),
    ] {
        for dir in [NONE, [0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [3.0, 0.0, 0.0]] {
            let hit = plain(a, b, [0.0, real(-reach + 0.1), 0.0], dir).unwrap();
            assert_eq!(hit.t, 0.0);
            assert!((hit.depth - real(0.1)).abs() < tol(1e-12), "{hit:?}");
            assert!((hit.normal[1] - 1.0).abs() < tol(1e-12), "{hit:?}");
            // On the top of the second, a tenth over the bottom of the first.
            let top = if a == &capsule { -0.65 } else { -0.4 };
            assert!((hit.point[1] - real(top)).abs() < tol(1e-12), "{hit:?}");
        }
    }
}

/// Two capsules that lie side by side but for a hair of an angle: the nearer ends decide.
#[test]
fn nearly_parallel_capsules_touch_at_their_nearer_ends() {
    let capsule = Shape::capsule(1.0, 0.25);
    let id = Rotation::identity();
    for angle in [0.0, 1e-9, 1e-7, 5e-7, 2e-6, 1e-4] {
        let lean = Rotation::from_axis_angle([0.0, 0.0, 1.0], real(angle));
        for (a, b) in [(&id, &lean), (&lean, &id)] {
            let offset = [5.0, 0.0, 0.0];
            let hit = sweep((&capsule, a), (&capsule, b), offset, SIDE, 10.0).unwrap();
            // The end of the leaning one is nearer by the sine of the angle.
            let error = (hit.t - real(4.5 - angle)).abs();
            assert!(error < tol(1e-12), "{angle}: {hit:?} {error}");
        }
    }
}

/// The same shapes in the plane and in space, with a depth that decides nothing.
#[test]
fn a_sweep_in_the_plane_is_the_one_in_space() {
    let mut dice = Dice(9);
    let mut hits = 0;
    for _ in 0..2_000 {
        let mut shapes = || {
            let [x, y] = [0; 2].map(|_| dice.roll(0.1, 1.0));
            let angle = dice.roll(-3.0, 3.0);
            let turns = (
                Rotation::<2>::from_angle(angle),
                Rotation::from_axis_angle([0.0, 0.0, 1.0], angle),
            );
            match dice.roll(0.0, 3.0) as u8 {
                0 => (Shape::ball(x), Shape::ball(x), turns),
                1 => (Shape::capsule(x, y), Shape::capsule(x, y), turns),
                _ => (Shape::cuboid([x, y]), Shape::cuboid([x, y, 1.0]), turns),
            }
        };
        let (a, b) = (shapes(), shapes());
        let [x, y, _] = dice.place(4.0);
        let (dx, dy) = (x + dice.roll(-1.0, 1.0), y + dice.roll(-1.0, 1.0));
        let flat = sweep((&a.0, &a.2 .0), (&b.0, &b.2 .0), [x, y], [dx, dy], 3.0);
        let deep = sweep(
            (&a.1, &a.2 .1),
            (&b.1, &b.2 .1),
            [x, y, 0.0],
            [dx, dy, 0.0],
            3.0,
        );
        assert_eq!(flat.is_some(), deep.is_some(), "{a:?} {b:?} {x} {y}");
        let (Some(flat), Some(deep)) = (flat, deep) else {
            continue;
        };
        hits += 1;
        assert!((flat.t - deep.t).abs() < tol(1e-10), "{flat:?} {deep:?}");
        assert!((flat.depth - deep.depth).abs() < tol(1e-10));
        if flat.t > 0.0 {
            let along = |n: &[Real], m: &[Real]| n[0] * m[0] + n[1] * m[1];
            let same = along(&flat.normal, &deep.normal);
            assert!(same > 1.0 - tol(1e-8), "{flat:?} {deep:?}");
        }
    }
    assert!(hits > 500, "{hits}");
}

#[test]
fn what_is_not_a_number_touches_nothing() {
    let cube = Shape::cuboid([0.5; 3]);
    let ball = Shape::ball(0.5);
    let bad = Real::NAN;
    for (a, b) in [
        (&cube, &cube),
        (&ball, &cube),
        (&cube, &ball),
        (&ball, &ball),
    ] {
        assert_eq!(plain(a, b, [bad, 0.0, 0.0], SIDE), None);
        assert_eq!(plain(a, b, [5.0, 0.0, 0.0], [bad, 0.0, 0.0]), None);
        let id = Rotation::identity();
        let far = |t| sweep((a, &id), (b, &id), [5.0, 0.0, 0.0], SIDE, t);
        assert_eq!(far(bad), None);
        assert!(far(Real::INFINITY).is_some() && far(Real::MAX).is_some());
    }
}

/// A point is a ball without a radius: it meets what a ray meets.
#[test]
fn a_point_that_moves_is_a_ray() {
    let mut dice = Dice(31);
    let (point, id) = (Shape::ball(0.0), Rotation::identity());
    let mut hits = 0;
    for _ in 0..2_000 {
        let (shape, turn, offset) = (dice.shape(), dice.turn(), dice.place(3.0));
        let dir = Vec3::from_array(offset) + Vec3::from_array(dice.place(0.8));
        let dir = dir.to_array();
        let hit = sweep((&point, &id), (&shape, &turn), offset, dir, 5.0);
        let ray = shape.ray_cast_posed(offset, &turn, NONE, dir, 5.0);
        assert_eq!(hit.is_some(), ray.is_some(), "{shape:?} {offset:?} {dir:?}");
        if let (Some(hit), Some(ray)) = (hit, ray) {
            hits += 1;
            assert!((hit.t - ray).abs() < tol(1e-7), "{hit:?} {ray}");
        }
    }
    assert!(hits > 1_000, "{hits}");
}

/// Where two faces are met at once, the first of them; where a corner is only passed, nothing.
#[test]
fn a_way_through_a_corner_has_one_answer() {
    let cube = Shape::cuboid([0.5; 3]);
    let hit = plain(&cube, &cube, [3.0, 3.0, 0.0], [1.0, 1.0, 0.0]).unwrap();
    assert_eq!((hit.t, hit.normal), (2.0, [-1.0, 0.0, 0.0]));
    let hit = plain(&Shape::ball(0.0), &cube, [2.5, 2.5, 0.0], [1.0, 1.0, 0.0]).unwrap();
    assert_eq!((hit.t, hit.normal), (2.0, [-1.0, 0.0, 0.0]));
    // They touch at an edge, and the one goes by.
    assert_eq!(plain(&cube, &cube, [1.0, 1.0, 0.0], [1.0, -1.0, 0.0]), None);
    // It sinks into the row it slides along by less than rounding does.
    let sunk = 1.0 - 4.0 * Real::EPSILON;
    assert_eq!(plain(&cube, &cube, [5.0, sunk, 0.0], SIDE), None);
}

#[test]
fn two_capsules_side_by_side_touch_in_the_middle() {
    let capsule = Shape::capsule(1.0, 0.25);
    let hit = plain(&capsule, &capsule, [5.0, 0.0, 0.0], SIDE).unwrap();
    assert_eq!(hit.point, [4.75, 0.0, 0.0]);
}

/// A leaning line without a radius, in the plane, meets the corner of a box with its side.
#[test]
fn a_line_in_the_plane_meets_a_corner_with_its_side() {
    let (line, cube) = (Shape::<2>::capsule(2.0, 0.0), Shape::cuboid([0.5; 2]));
    let (lean, id) = (Rotation::from_angle(real(0.3)), Rotation::identity());
    let hit = sweep((&line, &lean), (&cube, &id), [5.0, 0.0], [1.0, 0.0], 9.0).unwrap();
    let (sin, cos) = 0.3_f64.sin_cos();
    assert!(
        (hit.t - real(4.5 - 0.5 * sin / cos)).abs() < tol(1e-12),
        "{hit:?}"
    );
    let off = (hit.normal[0] + real(cos)).abs() + (hit.normal[1] + real(sin)).abs();
    assert!(off < tol(1e-12), "{hit:?}");
    assert!((hit.point[1] + 0.5).abs() < tol(1e-9), "{hit:?}");
}
