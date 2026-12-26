//! Tests of contacts with rotations and capsules: hand-computed cases, closest points against
//! fine sampling, and the laws every contact keeps (moving along the normal by the depth
//! separates, swapping the shapes flips the normal).

use crate::shape_posed::capsule_segment;
use crate::test_real::real;
use crate::test_real::tol;
use atlas_math::Real;
use proptest::prelude::*;

use crate::{contact, contact_between, contact_posed, Rotation, Shape};

fn near(a: Real, b: Real) -> bool {
    (a - b).abs() <= tol(1e-9) * (1.0 + a.abs().max(b.abs()))
}

fn near3(a: [Real; 3], b: [Real; 3]) -> bool {
    (0..3).all(|i| near(a[i], b[i]))
}

const ID: fn() -> Rotation<3> = Rotation::identity;

fn about(axis: [Real; 3], degrees: Real) -> Rotation<3> {
    Rotation::from_axis_angle(axis, degrees.to_radians())
}

#[test]
fn capsule_capsule_contact_at_parallel_and_crossed_segments() {
    let capsule = Shape::<3>::capsule(1.0, 0.5);
    // Parallel, side by side and offset along the axis: the point is the middle of the overlap.
    let c = contact_posed(&capsule, [0.0; 3], &ID(), &capsule, [0.8, 0.5, 0.0], &ID()).unwrap();
    assert!(near3(c.normal, [1.0, 0.0, 0.0]), "{c:?}");
    assert!(near(c.depth, 0.2));
    assert!(near3(c.point, [0.4, 0.25, 0.0]), "{c:?}");
    // Crossed: one along x, one along z, 0.7 apart in y.
    let along_x = about([0.0, 0.0, 1.0], 90.0);
    let along_z = about([1.0, 0.0, 0.0], 90.0);
    let c = contact_posed(
        &capsule,
        [0.0; 3],
        &along_x,
        &capsule,
        [0.5, 0.7, 0.3],
        &along_z,
    )
    .unwrap();
    assert!(near3(c.normal, [0.0, 1.0, 0.0]), "{c:?}");
    assert!(near(c.depth, 0.3));
    assert!(near3(c.point, [0.5, 0.35, 0.0]), "{c:?}");
    // Swapped, the normal flips and the depth stays.
    let s = contact_posed(
        &capsule,
        [0.5, 0.7, 0.3],
        &along_z,
        &capsule,
        [0.0; 3],
        &along_x,
    )
    .unwrap();
    assert!(near3(s.normal, [0.0, -1.0, 0.0]) && near(s.depth, c.depth));
    // Apart, or merely touching (in f32, apart by a rounding step: the turned axes are not
    // exact there): no contact.
    assert!(contact_posed(
        &capsule,
        [0.0; 3],
        &along_x,
        &capsule,
        [0.5, 1.0 + tol(0.0), 0.3],
        &along_z
    )
    .is_none());
    assert!(contact_posed(&capsule, [0.0; 3], &ID(), &capsule, [1.2, 0.0, 0.0], &ID()).is_none());
    // End to end along the axis: the caps touch first.
    let c = contact_posed(&capsule, [0.0; 3], &ID(), &capsule, [0.0, 2.9, 0.0], &ID()).unwrap();
    assert!(near3(c.normal, [0.0, 1.0, 0.0]) && near(c.depth, 0.1));
}

#[test]
fn capsule_box_contact_matches_closest_points() {
    let capsule = Shape::<3>::capsule(1.0, 0.5);
    let cube = Shape::<3>::cuboid([1.0, 1.0, 1.0]);
    // Standing on the cube, 0.3 above its top face.
    let c = contact_posed(&capsule, [0.0, 2.3, 0.0], &ID(), &cube, [0.0; 3], &ID()).unwrap();
    assert!(
        near3(c.normal, [0.0, -1.0, 0.0]) && near(c.depth, 0.2),
        "{c:?}"
    );
    assert!(near3(c.point, [0.0, 0.9, 0.0]), "{c:?}");
    // The other order flips the normal.
    let s = contact_posed(&cube, [0.0; 3], &ID(), &capsule, [0.0, 2.3, 0.0], &ID()).unwrap();
    assert!(near3(s.normal, [0.0, 1.0, 0.0]) && near(s.depth, 0.2));
    // Lying across a cube turned 45 degrees about y: its top face is still level.
    let lying = about([0.0, 0.0, 1.0], 90.0);
    let c = contact_posed(
        &capsule,
        [0.0, 1.3, 0.0],
        &lying,
        &cube,
        [0.0; 3],
        &about([0.0, 1.0, 0.0], 45.0),
    )
    .unwrap();
    assert!(
        near3(c.normal, [0.0, -1.0, 0.0]) && near(c.depth, 0.2),
        "{c:?}"
    );
    // Through the cube: pushed out along the shortest way.
    let c = contact_posed(&capsule, [0.0, 0.2, 0.0], &lying, &cube, [0.0; 3], &ID()).unwrap();
    assert!(near3(c.normal, [0.0, -1.0, 0.0]), "{c:?}");
    assert!(near(c.depth, 1.0 + 0.5 - 0.2), "{c:?}");
}

#[test]
fn rotated_box_overlap_uses_the_separating_axes() {
    let square = Shape::<2>::cuboid([1.0, 1.0]);
    let diamond = Rotation::from_angle(std::f64::consts::FRAC_PI_4 as Real);
    let id = Rotation::identity();
    // Their bounding boxes overlap, but the diagonal axis of the diamond separates them.
    assert!(contact_posed(&square, [0.0, 0.0], &diamond, &square, [2.2, 2.2], &id).is_none());
    // The diamond's corner pokes into the square's left face.
    let c = contact_posed(&square, [0.0, 0.0], &diamond, &square, [2.3, 0.0], &id).unwrap();
    assert!(near(c.normal[0], 1.0) && near(c.normal[1], 0.0), "{c:?}");
    assert!(near(c.depth, Real::sqrt(2.0) - 1.3), "{c:?}");
    // 3D: a cube turned 45 degrees about z against an upright one on the diagonal.
    let cube = Shape::<3>::cuboid([1.0, 1.0, 1.0]);
    let turned = about([0.0, 0.0, 1.0], 45.0);
    assert!(contact_posed(&cube, [0.0; 3], &turned, &cube, [1.8, 1.8, 0.0], &ID()).is_none());
    let c = contact_posed(&cube, [0.0; 3], &turned, &cube, [1.6, 1.6, 0.0], &ID()).unwrap();
    let diagonal = 1.0 / Real::sqrt(2.0);
    assert!(near3(c.normal, [diagonal, diagonal, 0.0]), "{c:?}");
    assert!(near(c.depth, 1.0 - 0.6 * Real::sqrt(2.0)), "{c:?}");
    // Two boxes with the same rotation behave like aligned boxes in their frame.
    let same = contact_posed(&cube, [0.0; 3], &turned, &cube, [1.5, 0.0, 0.0], &turned).unwrap();
    let aligned = contact(
        &cube,
        [0.0; 3],
        &cube,
        [1.5 * diagonal, -1.5 * diagonal, 0.0],
    )
    .unwrap();
    assert!(near(same.depth, aligned.depth), "{same:?} {aligned:?}");
}

#[test]
fn touching_a_turned_box_is_an_overlap_for_queries_but_not_a_contact() {
    // An exact quarter turn: the plank spans x in [-0.5, 0.5] and y in [-2, 2].
    let quarter = Rotation::from_matrix([[0.0, -1.0], [1.0, 0.0]]);
    let plank = Shape::<2>::cuboid([2.0, 0.5]);
    let beside = atlas_spatial::BoxN::new([0.5, 0.0], [1.5, 1.0]);
    assert!(plank.overlaps_box_posed([0.0, 0.0], &quarter, &beside));
    let apart = atlas_spatial::BoxN::new([0.5 + tol(1e-12), 0.0], [1.5, 1.0]);
    assert!(!plank.overlaps_box_posed([0.0, 0.0], &quarter, &apart));
    let block = Shape::<2>::cuboid([0.5, 0.5]);
    let id = Rotation::identity();
    assert!(contact_posed(&plank, [0.0, 0.0], &quarter, &block, [1.0, 0.5], &id).is_none());
}

#[test]
fn a_2d_capsule_cutting_a_corner_is_pushed_out_along_its_own_normal() {
    // A capsule at 45 degrees cuts the corner (1, 1) of the square: the shortest way out is
    // along the capsule's normal, not along a face of the square.
    let capsule = Shape::<2>::capsule(1.0, 0.1);
    let tilted = Rotation::from_angle(std::f64::consts::FRAC_PI_4 as Real);
    let square = Shape::<2>::cuboid([1.0, 1.0]);
    let c = contact_posed(
        &capsule,
        [0.9, 0.9],
        &tilted,
        &square,
        [0.0, 0.0],
        &Rotation::identity(),
    )
    .unwrap();
    let root_half = 1.0 / Real::sqrt(2.0);
    assert!(
        near(c.depth, Real::sqrt(2.0) + 0.1 - 1.8 * root_half),
        "{c:?}"
    );
    assert!(
        near(c.normal[0], -root_half) && near(c.normal[1], -root_half),
        "{c:?}"
    );
}

#[test]
fn identity_poses_give_the_old_contacts_bit_for_bit() {
    let shapes = [Shape::<3>::ball(0.7), Shape::cuboid([0.5, 0.8, 0.3])];
    for a in &shapes {
        for b in &shapes {
            let (pa, pb) = ([0.1, 0.2, 0.3], [0.6, 0.5, 0.1]);
            assert_eq!(
                contact_posed(a, pa, &ID(), b, pb, &ID()),
                contact(a, pa, b, pb),
                "{a:?} {b:?}"
            );
        }
    }
}

/// The unit common perpendicular of two turned capsules' axes, `axis(a) × axis(b)`.
fn common_perpendicular(ha: Real, ra: &Rotation<3>, hb: Real, rb: &Rotation<3>) -> [Real; 3] {
    let (_, d1) = capsule_segment(ha, &[0.0; 3], ra);
    let (_, d2) = capsule_segment(hb, &[0.0; 3], rb);
    let c = [
        d1[1] * d2[2] - d1[2] * d2[1],
        d1[2] * d2[0] - d1[0] * d2[2],
        d1[0] * d2[1] - d1[1] * d2[0],
    ];
    let len = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    [c[0] / len, c[1] / len, c[2] / len]
}

#[test]
#[expect(clippy::float_cmp, reason = "the swap must flip the normal exactly")]
fn crossed_capsules_whose_axes_meet_are_pushed_apart_across_both_axes() {
    // One along x, one along z, both centred at the origin: the cores meet, so the normal
    // cannot come from the closest points; it is the common perpendicular, y.
    let capsule = Shape::<3>::capsule(1.0, 0.5);
    let (along_x, along_z) = (about([0.0, 0.0, 1.0], 90.0), about([1.0, 0.0, 0.0], 90.0));
    let c = contact_posed(&capsule, [0.0; 3], &along_x, &capsule, [0.0; 3], &along_z).unwrap();
    assert!((c.normal[1].abs() - 1.0).abs() <= tol(1e-9), "{c:?}");
    assert!(near(c.depth, 1.0), "{c:?}");
    let s = contact_posed(&capsule, [0.0; 3], &along_z, &capsule, [0.0; 3], &along_x).unwrap();
    assert_eq!(s.normal, c.normal.map(|x| -x), "{c:?} {s:?}");
}

#[test]
#[expect(clippy::float_cmp, reason = "the swap must flip the normal exactly")]
fn near_touching_crossed_capsule_cores_give_the_common_perpendicular_either_way() {
    // The f32 case proptest found (2026-12-06): the cores pass 2.4e-5 apart, so the
    // difference of the closest points lost about two digits of the normal in f32.
    let (short, long) = (
        Shape::<3>::capsule(0.672_228, 0.1),
        Shape::capsule(1.808_816_7, 0.1),
    );
    let ra = Rotation::from_matrix([
        [0.212_959_95, -0.768_974_84, -0.602_764_84],
        [-0.976_074_4, -0.195_149_9, -0.095_889_986],
        [-0.043_892_592, 0.608_764_1, -0.792_135_7],
    ]);
    let rb = Rotation::from_matrix([
        [-0.932_657_6, -0.131_177_51, 0.336_068_15],
        [0.346_583_28, -0.584_393_4, 0.733_732_94],
        [0.100_146_815, 0.800_797_34, 0.590_503_2],
    ]);
    let (pa, pb) = (
        [0.498_833_6, -0.152_473_91, 1.254_546],
        [0.880_452_9, 0.903_037_4, -0.259_894_25],
    );
    let ab = contact_posed(&short, pa, &ra, &long, pb, &rb).unwrap();
    let ba = contact_posed(&long, pb, &rb, &short, pa, &ra).unwrap();
    assert_eq!(ab.normal, ba.normal.map(|v| -v), "{ab:?} {ba:?}");
    assert_eq!(ab.depth, ba.depth, "{ab:?} {ba:?}");
    let n = common_perpendicular(0.672_228, &ra, 1.808_816_7, &rb);
    let sign = if ab.normal[0] * n[0] + ab.normal[1] * n[1] + ab.normal[2] * n[2] < 0.0 {
        -1.0
    } else {
        1.0
    };
    assert!(
        near3(ab.normal, n.map(|v| sign * v)),
        "{ab:?} against {n:?}"
    );
}

#[test]
#[expect(clippy::float_cmp, reason = "the swap must flip the normal exactly")]
fn capsule_cores_meeting_at_an_end_or_side_by_side_flip_exactly_when_swapped() {
    // The normal comes from the closest points here, not from a cross product: the end of a
    // tilted core beside the middle of an upright one (a T), and two parallel cores side by
    // side. Near, those points are nearly equal, and both orders must compute the same ones.
    let capsule = Shape::<3>::capsule(1.0, 0.5);
    // Turned about z, its axis leans away from the upright one: (sin 60°, cos 60°, 0).
    let leaning = about([0.0, 0.0, 1.0], -60.0);
    let tilted = about([0.3, 0.4, 0.866_025_4], -60.0);
    for gap in [1e-6, 1e-2] {
        let side = [3.0 * gap, 0.0, 2.0 * gap];
        let up = leaning.axis(1);
        let t_shape = [side[0] + up[0], 0.1 + up[1], side[2] + up[2]];
        let up = tilted.axis(1);
        let beside = [0.3 * up[0] + side[0], 0.3 * up[1], 0.3 * up[2] + side[2]];
        for (ra, rb, pb) in [(ID(), leaning, t_shape), (tilted, tilted, beside)] {
            let ab = contact_posed(&capsule, [0.0; 3], &ra, &capsule, pb, &rb).unwrap();
            let ba = contact_posed(&capsule, pb, &rb, &capsule, [0.0; 3], &ra).unwrap();
            assert_eq!(ab.normal, ba.normal.map(|v| -v), "{ab:?} {ba:?}");
            assert_eq!(ab.depth, ba.depth, "{ab:?} {ba:?}");
        }
        // The T: from the upright axis straight to the end, (3, 0, 2) / √13.
        let ab = contact_posed(&capsule, [0.0; 3], &ID(), &capsule, t_shape, &leaning).unwrap();
        if gap > 1e-3 {
            let n = [3.0, 0.0, 2.0].map(|v: Real| v / real(13.0).sqrt());
            assert!(near3(ab.normal, n), "{ab:?}");
            assert!(near(ab.depth, 1.0 - gap * real(13.0).sqrt()), "{ab:?}");
        }
    }
}

/// Distance from `p` to a box placed with a rotation (in its frame, clamping).
fn distance_to_box(half: [Real; 3], position: [Real; 3], r: &Rotation<3>, p: [Real; 3]) -> Real {
    let local = r.apply_inverse([p[0] - position[0], p[1] - position[1], p[2] - position[2]]);
    let mut sq = 0.0;
    for i in 0..3 {
        let over = (local[i].abs() - half[i]).max(0.0);
        sq += over * over;
    }
    sq.sqrt()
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

fn shape3() -> impl Strategy<Value = Shape<3>> {
    prop_oneof![
        (0.1..(2.0 as Real)).prop_map(Shape::ball),
        [0.1..(2.0 as Real), 0.1..(2.0 as Real), 0.1..(2.0 as Real)].prop_map(Shape::cuboid),
        (0.0..(2.0 as Real), 0.1..(1.5 as Real)).prop_map(|(h, r)| Shape::capsule(h, r)),
    ]
}

fn vec3(range: Real) -> impl Strategy<Value = [Real; 3]> {
    [-range..range, -range..range, -range..range]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn a_capsule_box_contact_matches_the_closest_points_found_by_sampling(
        hh in 0.0..(2.0 as Real),
        radius in 0.1..(1.0 as Real),
        rc in rotation3(),
        pc in vec3(3.0),
        half in [0.2..(2.0 as Real), 0.2..(2.0 as Real), 0.2..(2.0 as Real)],
        rb in rotation3(),
    ) {
        let axis = rc.axis(1);
        let mut closest = Real::INFINITY;
        for k in 0..=4000 {
            let s = real(k) / 2000.0 - 1.0;
            let p = [pc[0] + s * hh * axis[0], pc[1] + s * hh * axis[1], pc[2] + s * hh * axis[2]];
            closest = closest.min(distance_to_box(half, [0.0; 3], &rb, p));
        }
        // Sampling is off by at most half a step along the segment.
        let slack = 2.0 * hh / 4000.0 + tol(1e-9);
        prop_assume!(closest > slack);
        let found = contact_posed(&Shape::capsule(hh, radius), pc, &rc, &Shape::cuboid(half), [0.0; 3], &rb);
        if closest > radius + slack {
            prop_assert!(found.is_none(), "{found:?} at distance {closest}");
        } else if closest < radius - slack {
            let c = found.unwrap();
            prop_assert!((c.depth - (radius - closest)).abs() <= slack, "{c:?} {closest}");
        }
    }

    #[test]
    fn moving_along_the_normal_by_the_depth_separates_any_posed_pair(
        a in shape3(), ra in rotation3(), pa in vec3(1.5),
        b in shape3(), rb in rotation3(), pb in vec3(1.5),
    ) {
        if let Some(c) = contact_posed(&a, pa, &ra, &b, pb, &rb) {
            prop_assert!(c.depth > 0.0 && c.depth.is_finite());
            let len = (c.normal.iter().map(|x| x * x).sum::<Real>()).sqrt();
            prop_assert!((len - 1.0).abs() < tol(1e-9), "unit normal {c:?}");
            let push = c.depth * (1.0 + tol(1e-7)) + tol(1e-9);
            let moved = [pb[0] + c.normal[0] * push, pb[1] + c.normal[1] * push, pb[2] + c.normal[2] * push];
            let after = contact_posed(&a, pa, &ra, &b, moved, &rb);
            prop_assert!(after.is_none_or(|x| x.depth < tol(1e-6) * (1.0 + c.depth)), "{c:?} then {after:?}");
        }
    }

    #[test]
    fn swapping_posed_shapes_flips_the_normal_and_keeps_the_depth(
        a in shape3(), ra in rotation3(), pa in vec3(1.5),
        b in shape3(), rb in rotation3(), pb in vec3(1.5),
    ) {
        let ab = contact_posed(&a, pa, &ra, &b, pb, &rb);
        let ba = contact_posed(&b, pb, &rb, &a, pa, &ra);
        prop_assert_eq!(ab.is_some(), ba.is_some());
        if let (Some(x), Some(y)) = (ab, ba) {
            prop_assert!((x.depth - y.depth).abs() <= tol(1e-9) * (1.0 + x.depth), "{x:?} {y:?}");
            for i in 0..3 {
                prop_assert!((x.normal[i] + y.normal[i]).abs() <= tol(1e-9), "{x:?} {y:?}");
            }
        }
    }
}

/// Two capsules side by side but for a small angle: where their axes would cross is far from
/// certain, and a gap of metres is not.
#[test]
fn nearly_parallel_capsules_far_apart_do_not_touch() {
    let capsule = Shape::<3>::capsule(1.0, 0.25);
    let id = Rotation::identity();
    for step in 0..60 {
        let angle = real(1e-7) * real(1.3).powi(step);
        for axis in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.6, 0.0, 0.8]] {
            let lean = Rotation::from_axis_angle(axis, angle);
            for offset in [[5.0, 0.0, 0.0], [3.0, 0.1, 4.0], [0.0, 0.0, 0.76]] {
                for (a, b) in [(&id, &lean), (&lean, &id)] {
                    let touch = contact_between((&capsule, a), (&capsule, b), offset);
                    let near = angle > real(0.2) && offset[0] == 0.0;
                    assert!(touch.is_none() || near, "{angle} {offset:?}: {touch:?}");
                }
            }
        }
    }
}

/// The lines of two capsules cross a hair apart: the normal is square to both all the same.
#[test]
fn crossed_capsules_whose_lines_nearly_meet_have_an_exact_normal() {
    let capsule = Shape::<3>::capsule(1.0, 0.25);
    let lean = Rotation::from_axis_angle([0.0, 0.0, 1.0], real(0.3));
    let touch = contact_between(
        (&capsule, &Rotation::identity()),
        (&capsule, &lean),
        [real(0.1), 0.0, real(1e-9)],
    );
    assert!(near3(touch.unwrap().normal, [0.0, 0.0, 1.0]), "{touch:?}");
}
