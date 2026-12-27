//! Tests of rotated shapes and capsules: rays, spans, sweeps, bounds and overlaps, checked
//! against hand-computed values and against a box built from its rotated corners.

use crate::test_real::{real, tol};
use atlas_math::Real;
use atlas_spatial::BoxN;
use proptest::prelude::*;

use crate::{contact_posed, Broadphase, Collider, CollisionWorld, Rotation, Shape};

fn near(a: Real, b: Real) -> bool {
    (a - b).abs() <= tol(1e-9) * (1.0 + a.abs().max(b.abs()))
}

fn quarter_turn_z() -> Rotation<3> {
    Rotation::from_axis_angle([0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2 as Real)
}

#[test]
fn ray_hits_a_rotated_box_on_the_right_face() {
    // A long thin 2D box turned a quarter: it now stands along y.
    let standing = Rotation::from_angle(std::f64::consts::FRAC_PI_2 as Real);
    let plank = Shape::<2>::cuboid([2.0, 0.5]);
    let t = plank.ray_cast_posed([0.0, 0.0], &standing, [-5.0, 1.5], [1.0, 0.0], 100.0);
    assert!(near(t.unwrap(), 4.5), "the side face at x = -0.5: {t:?}");
    assert!(
        plank
            .ray_cast_posed([0.0, 0.0], &standing, [-5.0, 2.5], [1.0, 0.0], 100.0)
            .is_none(),
        "above the turned box"
    );
    assert!(
        plank
            .ray_cast([0.0, 0.0], [-5.0, 1.5], [1.0, 0.0], 100.0)
            .is_none(),
        "the same ray misses the unturned box"
    );
    // A square turned 45 degrees is hit on its corner.
    let diamond = Rotation::from_angle(std::f64::consts::FRAC_PI_4 as Real);
    let t = Shape::<2>::cuboid([1.0, 1.0])
        .ray_cast_posed([0.0, 0.0], &diamond, [-5.0, 0.0], [1.0, 0.0], 100.0)
        .unwrap();
    assert!(near(t, 5.0 - Real::sqrt(2.0)), "{t}");
    // 3D: local x becomes world y, so the box is 4 wide along x and 2 along y.
    let cuboid = Shape::<3>::cuboid([1.0, 2.0, 3.0]);
    let turned = quarter_turn_z();
    let along_x = cuboid
        .ray_cast_posed([0.0; 3], &turned, [-10.0, 0.0, 0.0], [1.0, 0.0, 0.0], 100.0)
        .unwrap();
    let along_y = cuboid
        .ray_cast_posed([0.0; 3], &turned, [0.0, -10.0, 0.0], [0.0, 1.0, 0.0], 100.0)
        .unwrap();
    let down = cuboid
        .ray_cast_posed([0.0; 3], &turned, [0.0, 0.0, 10.0], [0.0, 0.0, -1.0], 100.0)
        .unwrap();
    assert!(near(along_x, 8.0) && near(along_y, 9.0) && near(down, 7.0));
    let (enter, exit) = cuboid
        .ray_span_posed([0.0; 3], &turned, [-10.0, 0.0, 0.0], [1.0, 0.0, 0.0], 100.0)
        .unwrap();
    assert!(near(enter, 8.0) && near(exit, 12.0));
}

#[test]
fn ray_hits_a_capsule_cap_and_side() {
    let capsule = Shape::<3>::capsule(2.0, 0.5);
    let id = Rotation::identity();
    let side = capsule.ray_cast_posed([0.0; 3], &id, [-5.0, 0.0, 0.0], [1.0, 0.0, 0.0], 100.0);
    assert!(near(side.unwrap(), 4.5), "side: {side:?}");
    let top = capsule.ray_cast_posed([0.0; 3], &id, [0.0, 10.0, 0.0], [0.0, -1.0, 0.0], 100.0);
    assert!(near(top.unwrap(), 7.5), "top cap: {top:?}");
    let cap = capsule.ray_cast_posed([0.0; 3], &id, [-5.0, 2.3, 0.0], [1.0, 0.0, 0.0], 100.0);
    assert!(near(cap.unwrap(), 4.6), "the rounded cap: {cap:?}");
    assert!(capsule
        .ray_cast_posed([0.0; 3], &id, [-5.0, 2.6, 0.0], [1.0, 0.0, 0.0], 100.0)
        .is_none());
    assert_eq!(
        capsule.ray_cast_posed([0.0; 3], &id, [0.0, 1.0, 0.2], [1.0, 0.0, 0.0], 100.0),
        Some(0.0),
        "from inside"
    );
    assert!(capsule
        .ray_cast_posed([0.0; 3], &id, [-5.0, 0.0, 0.0], [1.0, 0.0, 0.0], 4.0)
        .is_none());
    let (enter, exit) = capsule
        .ray_span_posed([0.0; 3], &id, [-5.0, 0.0, 0.0], [2.0, 0.0, 0.0], 100.0)
        .unwrap();
    assert!(
        near(enter, 2.25) && near(exit, 2.75),
        "in units of the direction"
    );
    let (enter, exit) = capsule
        .ray_span_posed([0.0; 3], &id, [0.0, -10.0, 0.0], [0.0, 1.0, 0.0], 100.0)
        .unwrap();
    assert!(
        near(enter, 7.5) && near(exit, 12.5),
        "along the axis, cap to cap"
    );
    // Turned a quarter about z, the capsule lies along x.
    let lying = capsule.ray_cast_posed(
        [0.0; 3],
        &quarter_turn_z(),
        [-10.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        100.0,
    );
    assert!(near(lying.unwrap(), 7.5), "{lying:?}");
    // The unrotated helpers agree with the posed ones.
    assert_eq!(
        capsule.ray_cast([0.0; 3], [-5.0, 0.0, 0.0], [1.0, 0.0, 0.0], 100.0),
        side
    );
    assert!(capsule.contains_point([0.0; 3], [0.0, 2.4, 0.0]));
    assert!(!capsule.contains_point([0.0; 3], [0.0, 2.6, 0.0]));
    let b = capsule.aabb([1.0, 1.0, 1.0]);
    assert_eq!((b.min, b.max), ([0.5, -1.5, 0.5], [1.5, 3.5, 1.5]));
}

#[test]
fn sweep_ball_against_a_rotated_capsule() {
    let capsule = Shape::<3>::capsule(2.0, 0.5);
    let lying = quarter_turn_z();
    let hit = |x: Real| {
        capsule.sweep_ball_posed(
            [0.0; 3],
            &lying,
            [x, 5.0, 0.0],
            [0.0, -1.0, 0.0],
            0.5,
            100.0,
        )
    };
    assert!(near(hit(0.0).unwrap(), 4.0), "onto the side");
    assert!(near(hit(2.0).unwrap(), 4.0), "where side and end meet");
    assert!(
        near(hit(2.8).unwrap(), 4.4),
        "onto the rounded end at x = 2"
    );
    // At x = 3 the ball only grazes the end: the turn puts the end one rounding short of x = 2 or
    // past it, and a rounding decides between a miss and a hit. Either side of that is decided.
    assert!(hit(2.999).is_some(), "just inside the end and both radii");
    assert!(hit(3.001).is_none(), "just beyond them");
    assert!(
        capsule
            .sweep_ball([0.0; 3], [3.0, 5.0, 0.0], [0.0, -1.0, 0.0], 0.5, 100.0)
            .is_none(),
        "standing up, the capsule is not under x = 3"
    );
    // A rotated box: the sweep is the same as in its own frame.
    let diamond = Rotation::from_angle(std::f64::consts::FRAC_PI_4 as Real);
    let t = Shape::<2>::cuboid([1.0, 1.0])
        .sweep_ball_posed([0.0, 0.0], &diamond, [-5.0, 0.0], [1.0, 0.0], 0.5, 100.0)
        .unwrap();
    // The corner at x = -sqrt(2) points at the ball: it touches when its centre is 0.5 away.
    assert!(near(t, 5.0 - Real::sqrt(2.0) - 0.5), "{t}");
}

#[test]
fn bounds_of_rotated_shapes_hold_every_corner_and_nothing_more() {
    let turned = Shape::<2>::cuboid([2.0, 1.0]).aabb_posed(
        [10.0, 0.0],
        &Rotation::from_angle(std::f64::consts::FRAC_PI_2 as Real),
    );
    assert!(near(turned.min[0], 9.0) && near(turned.max[1], 2.0));
    let diamond = Shape::<2>::cuboid([1.0, 1.0]).aabb_posed(
        [0.0, 0.0],
        &Rotation::from_angle(std::f64::consts::FRAC_PI_4 as Real),
    );
    assert!(near(diamond.max[0], Real::sqrt(2.0)));
    let lying = Shape::<3>::capsule(2.0, 0.5).aabb_posed([0.0; 3], &quarter_turn_z());
    assert!(near(lying.max[0], 2.5) && near(lying.max[1], 0.5) && near(lying.max[2], 0.5));
    // Identity bounds are exactly the old ones.
    let b = Shape::<3>::cuboid([1.0, 2.0, 3.0]);
    assert_eq!(
        b.aabb_posed([0.5; 3], &Rotation::identity()),
        b.aabb([0.5; 3])
    );
}

/// Far away the ends of a box are rounded. An end that is past another one is never rounded to
/// before it, and boxes that only touch are a pair, so the tree still has every pair. Two boxes
/// here come nearer by the smallest step their places have, with the pairs of an earlier step
/// used again or not.
#[test]
fn the_tree_misses_no_pair_far_away() {
    let wide = Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS;
    let far: Real = if wide { 1e9 } else { 1e3 };
    let step = (far.next_up() - far) * 2.0;
    let jobs = atlas_jobs::JobSystem::new(1).unwrap();
    let id = Rotation::identity();
    let mut touched = 0;
    for k in 1..60_u32 {
        let shapes = [0.29, 0.31].map(|half| Shape::<3>::cuboid([half + real(k) * 0.0013; 3]));
        for (sign, fixed) in [(1.0, false), (-1.0, false), (1.0, true), (-1.0, true)] {
            let first = Collider::new(0, shapes[0], [far, -far, 0.0]);
            let first = if fixed { first.fixed() } else { first };
            let reach = ((0.6 + real(k) * 0.0026) / step).round() * step;
            let at = |n: i32| [far + sign * (reach + real(4 - n) * step), -far, 0.0];
            let mut world = CollisionWorld::new(Broadphase::Bvh);
            world.add(first).unwrap();
            world.add(Collider::new(1, shapes[1], at(0))).unwrap();
            for n in 0..9 {
                world.set_position(1, at(n));
                world.step(&jobs).unwrap();
                let exact = contact_posed(&shapes[0], first.position, &id, &shapes[1], at(n), &id);
                let found = world.contacts().first().map(|pair| pair.contact);
                assert_eq!(found, exact, "{k}, {sign}, {fixed}, step {n}");
                touched += u32::from(exact.is_some());
            }
        }
    }
    assert!(touched > 500, "{touched}");
}

/// A contact depends on where one shape is from the other, and on nothing else.
#[test]
fn a_contact_far_away_is_the_one_at_the_origin() {
    if Real::MANTISSA_DIGITS == f32::MANTISSA_DIGITS {
        return; // no digits left for a place far away
    }
    let shapes = [
        Shape::<3>::ball(0.6),
        Shape::cuboid([0.5, 0.3, 0.7]),
        Shape::capsule(0.4, 0.3),
    ];
    let turn = Rotation::from_quaternion([0.1, 0.3, -0.2, 1.0]);
    let far = [1e9, -1e9, 1e9];
    for a in &shapes {
        for b in &shapes {
            for (ra, rb) in [
                (Rotation::identity(), Rotation::identity()),
                (turn, turn),
                (turn, Rotation::identity()),
            ] {
                let from: [Real; 3] = [0.375, 0.25, -0.125];
                let near = contact_posed(a, [0.0; 3], &ra, b, from, &rb).unwrap();
                let there = std::array::from_fn(|i| far[i] + from[i]);
                let away = contact_posed(a, far, &ra, b, there, &rb).unwrap();
                assert_eq!((near.normal, near.depth), (away.normal, away.depth));
            }
        }
    }
}

#[test]
fn rotations_from_angles_quaternions_and_matrices() {
    let r = Rotation::<3>::from_quaternion([0.0, 0.0, 0.0, 2.0]);
    assert!(r.is_orthonormal() && r.is_identity(), "normalised first");
    assert!(!Rotation::<3>::from_quaternion([0.0; 4]).is_orthonormal());
    assert!(!Rotation::<2>::from_matrix([[1.0, 0.0], [0.0, 2.0]]).is_orthonormal());
    assert!(!Rotation::<2>::from_matrix([[Real::NAN, 0.0], [0.0, 1.0]]).is_orthonormal());
    assert!(
        Rotation::<2>::from_matrix([[0.0, 1.0], [1.0, 0.0]]).is_orthonormal(),
        "a reflection"
    );
    let swap = Rotation::<4>::from_matrix([
        [0.0, 1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    assert!(!swap.is_orthonormal(), "beyond 3D only the identity");
    let quarter = Rotation::from_angle(std::f64::consts::FRAC_PI_2 as Real);
    let v = quarter.apply([1.0, 0.0]);
    assert!(near(v[0], 0.0) && near(v[1], 1.0));
    let back = quarter.apply_inverse(v);
    assert!(near(back[0], 1.0) && near(back[1], 0.0));
    let up = Rotation::<3>::identity().axis(2);
    assert!(near(up[0], 0.0) && near(up[1], 0.0) && near(up[2], 1.0));
}

/// The 8 corners of a 3D box placed with a rotation.
fn corners(position: [Real; 3], r: &Rotation<3>, half: [Real; 3]) -> Vec<[Real; 3]> {
    let mut out = Vec::new();
    for k in 0..8 {
        let s = [
            if k & 1 == 0 { -1.0 } else { 1.0 },
            if k & 2 == 0 { -1.0 } else { 1.0 },
            if k & 4 == 0 { -1.0 } else { 1.0 },
        ];
        let local = [s[0] * half[0], s[1] * half[1], s[2] * half[2]];
        let w = r.apply(local);
        out.push([w[0] + position[0], w[1] + position[1], w[2] + position[2]]);
    }
    out
}

fn sub3(a: [Real; 3], b: [Real; 3]) -> [Real; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot3(a: [Real; 3], b: [Real; 3]) -> Real {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [Real; 3], b: [Real; 3]) -> [Real; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The six outward face planes `(normal, offset)` of the box, found from its corners alone.
fn planes(c: &[[Real; 3]]) -> Vec<([Real; 3], Real)> {
    let centre = c.iter().fold([0.0; 3], |acc, p| {
        [
            acc[0] + p[0] / 8.0,
            acc[1] + p[1] / 8.0,
            acc[2] + p[2] / 8.0,
        ]
    });
    let mut out = Vec::new();
    for bit in [1, 2, 4] {
        for side in [0, bit] {
            let face: Vec<[Real; 3]> = (0..8).filter(|k| k & bit == side).map(|k| c[k]).collect();
            let mut n = cross3(sub3(face[1], face[0]), sub3(face[2], face[0]));
            if dot3(n, sub3(face[0], centre)) < 0.0 {
                n = [-n[0], -n[1], -n[2]];
            }
            out.push((n, dot3(n, face[0])));
        }
    }
    out
}

/// Cyrus-Beck clipping of the ray against the planes: the first `t >= 0` inside.
fn ray_by_planes(
    planes: &[([Real; 3], Real)],
    o: [Real; 3],
    d: [Real; 3],
    max_t: Real,
) -> Option<Real> {
    let (mut lo, mut hi): (Real, Real) = (0.0, Real::INFINITY);
    for (n, off) in planes {
        let (num, den) = (off - dot3(*n, o), dot3(*n, d));
        if den == 0.0 {
            if num < 0.0 {
                return None;
            }
        } else if den < 0.0 {
            lo = lo.max(num / den);
        } else {
            hi = hi.min(num / den);
        }
    }
    (lo <= hi && lo <= max_t).then_some(lo)
}

/// The separation of two point sets along every face normal and edge cross product of the two
/// boxes, found from their corners: the largest gap (positive means apart).
fn largest_gap(a: &[[Real; 3]], b: &[[Real; 3]]) -> Real {
    let edges = |c: &[[Real; 3]]| vec![sub3(c[1], c[0]), sub3(c[2], c[0]), sub3(c[4], c[0])];
    let (ea, eb) = (edges(a), edges(b));
    let mut axes: Vec<[Real; 3]> = ea.iter().chain(eb.iter()).copied().collect();
    for x in &ea {
        for y in &eb {
            axes.push(cross3(*x, *y));
        }
    }
    let mut gap = Real::NEG_INFINITY;
    for axis in axes {
        let len = dot3(axis, axis).sqrt();
        if len < tol(1e-9) {
            continue;
        }
        let n = [axis[0] / len, axis[1] / len, axis[2] / len];
        let span = |c: &[[Real; 3]]| {
            c.iter()
                .fold((Real::INFINITY, Real::NEG_INFINITY), |(lo, hi), p| {
                    let x = dot3(n, *p);
                    (lo.min(x), hi.max(x))
                })
        };
        let ((alo, ahi), (blo, bhi)) = (span(a), span(b));
        gap = gap.max(blo - ahi).max(alo - bhi);
    }
    gap
}

fn rotation3() -> impl Strategy<Value = Rotation<3>> {
    (
        -1.0..(1.0 as Real),
        -1.0..(1.0 as Real),
        -1.0..(1.0 as Real),
        -1.0..(1.0 as Real),
    )
        .prop_filter("not near zero", |(x, y, z, w)| {
            x * x + y * y + z * z + w * w > 0.01
        })
        .prop_map(|(x, y, z, w)| Rotation::from_quaternion([x, y, z, w]))
}

fn vec3(range: Real) -> impl Strategy<Value = [Real; 3]> {
    [-range..range, -range..range, -range..range]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn a_rotated_box_and_the_box_of_its_corners_agree_on_rays(
        r in rotation3(),
        half in [0.1..(3.0 as Real), 0.1..(3.0 as Real), 0.1..(3.0 as Real)],
        position in vec3(5.0),
        origin in vec3(10.0),
        dir in vec3(1.0),
    ) {
        let shape = Shape::cuboid(half);
        let reference = ray_by_planes(&planes(&corners(position, &r, half)), origin, dir, 100.0);
        let got = shape.ray_cast_posed(position, &r, origin, dir, 100.0);
        match (got, reference) {
            (Some(a), Some(b)) => prop_assert!((a - b).abs() <= tol(1e-7) * (1.0 + b.abs()), "{a} {b}"),
            (None, None) => {}
            // Grazing an edge can go either way within rounding: the other side must be close.
            (a, b) => {
                let t = a.or(b).unwrap_or(0.0);
                let p = [origin[0] + t * dir[0], origin[1] + t * dir[1], origin[2] + t * dir[2]];
                let inside = shape.contains_point_posed(position, &r, p);
                let local = r.apply_inverse(sub3(p, position));
                let margin = (0..3).map(|i| half[i] - local[i].abs()).fold(Real::INFINITY, Real::min);
                prop_assert!(margin.abs() < tol(1e-7) || !inside, "{a:?} {b:?} margin {margin}");
            }
        }
    }

    #[test]
    fn a_rotated_box_and_the_box_of_its_corners_agree_on_overlaps(
        r in rotation3(),
        half in [0.1..(3.0 as Real), 0.1..(3.0 as Real), 0.1..(3.0 as Real)],
        position in vec3(4.0),
        query_centre in vec3(4.0),
        query_half in [0.05..(2.0 as Real), 0.05..(2.0 as Real), 0.05..(2.0 as Real)],
    ) {
        let query = BoxN::from_center_half(query_centre, query_half);
        let gap = largest_gap(
            &corners(position, &r, half),
            &corners(query_centre, &Rotation::identity(), query_half),
        );
        prop_assume!(gap.abs() > tol(1e-9));
        prop_assert_eq!(Shape::cuboid(half).overlaps_box_posed(position, &r, &query), gap < 0.0);
    }

    #[test]
    fn a_point_is_inside_a_rotated_box_exactly_when_it_is_inside_every_corner_plane(
        r in rotation3(),
        half in [0.1..(3.0 as Real), 0.1..(3.0 as Real), 0.1..(3.0 as Real)],
        position in vec3(4.0),
        p in vec3(6.0),
    ) {
        let worst = planes(&corners(position, &r, half))
            .iter()
            .map(|(n, off)| (dot3(*n, p) - off) / dot3(*n, *n).sqrt())
            .fold(Real::NEG_INFINITY, Real::max);
        prop_assume!(worst.abs() > tol(1e-9));
        prop_assert_eq!(Shape::cuboid(half).contains_point_posed(position, &r, p), worst < 0.0);
    }
}

#[test]
#[expect(clippy::float_cmp, reason = "the numbers are exact")]
fn the_normal_at_a_point_points_out_of_the_surface_there() {
    // A quarter turn about z: the local x axis is the world's y, the local y its -x.
    let turn = Rotation::<3>::from_matrix([[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]);
    let cube = Shape::cuboid([1.0, 2.0, 3.0]);
    for (point, normal) in [
        ([0.5, 1.0, 0.25], [0.0, 1.0, 0.0]),
        ([0.5, -1.0, 2.0], [0.0, -1.0, 0.0]),
        ([-2.0, 0.5, 0.0], [-1.0, 0.0, 0.0]),
        ([1.5, 0.5, -3.0], [0.0, 0.0, -1.0]),
        // On an edge, the first of its faces.
        ([2.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
    ] {
        assert_eq!(cube.normal_at(&turn, point), normal);
    }
    let capsule = Shape::capsule(1.0, 0.5);
    for (point, normal) in [
        ([0.75, 0.5, 0.0], [0.0, 1.0, 0.0]),
        ([0.75, 0.0, -0.5], [0.0, 0.0, -1.0]),
        ([1.5, 0.0, 0.0], [1.0, 0.0, 0.0]),
        // On its core there is none.
        ([0.25, 0.0, 0.0], [0.0; 3]),
    ] {
        assert_eq!(capsule.normal_at(&turn, point), normal);
    }
    let ball = Shape::ball(5.0);
    assert_eq!(
        ball.normal_at(&turn, [0.0, 3.0, 4.0]),
        [0.0, real(0.6), real(0.8)]
    );
}
