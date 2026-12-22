#![expect(clippy::float_cmp, reason = "drift values and kept bits are exact")]

use proptest::prelude::*;

use super::{view_turn, Mat3Repair, QuatRepair};
use crate::{Mat3, Mat4, Quat, Real, Tol, Vec3};

/// A test tolerance for a repaired value against the exact rotation.
const CLOSE: Real = 1e3 * Real::EPSILON;

fn close(a: Mat3, b: Mat3) -> bool {
    (a - b).to_cols_array().iter().all(|d| d.abs() <= CLOSE)
}

fn quat_bits(q: Quat) -> impl PartialEq + std::fmt::Debug {
    q.to_array().map(Real::to_bits)
}

fn mat_bits(m: Mat3) -> impl PartialEq + std::fmt::Debug {
    m.to_cols_array().map(Real::to_bits)
}

/// A turn of 0.01 radians about a fixed oblique axis.
fn step() -> Quat {
    Quat::from_axis_angle(Vec3::new(1.0, 2.0, 3.0).normalize(), 0.01)
}

#[test]
fn a_million_composed_rotations_stay_unit_with_renormalisation() {
    let step = step();
    let (mut repaired, mut raw) = (Quat::IDENTITY, Quat::IDENTITY);
    let mut worst: Real = 0.0;
    for _ in 0..1_000_000 {
        repaired = (repaired * step).renormalize_if_drifted(Tol::UNIT).unwrap();
        worst = worst.max(repaired.drift());
        raw *= step;
    }
    assert!(worst <= Tol::UNIT.abs, "worst drift {worst}");
    // Without the repair the same product leaves the tolerance: the test can fail.
    assert!(raw.drift() > Tol::UNIT.abs, "raw drift {}", raw.drift());
    // The repair keeps the turn: both quaternions point the same way.
    assert!(repaired.dot(raw / raw.length()).abs() > 1.0 - CLOSE);
}

#[test]
fn quat_drift_is_the_distance_of_the_squared_length_from_one() {
    assert_eq!(Quat::IDENTITY.drift(), 0.0);
    assert_eq!(Quat::from_xyzw(2.0, 0.0, 0.0, 0.0).drift(), 3.0);
    assert_eq!(Quat::from_xyzw(0.0, 0.0, 0.0, 0.0).drift(), 1.0);
    assert_eq!(Quat::from_xyzw(0.0, 0.5, 0.0, 0.5).drift(), 0.5);
}

#[test]
fn a_unit_quaternion_is_kept_bit_for_bit() {
    let q = step();
    let kept = q.renormalize_if_drifted(Tol::UNIT).unwrap();
    assert_eq!(quat_bits(kept), quat_bits(q));
    // A wide tolerance keeps a drifted one as it is.
    let long = q * 1.001;
    let wide = Tol {
        abs: 0.01,
        rel: 0.0,
    };
    assert_eq!(
        quat_bits(long.renormalize_if_drifted(wide).unwrap()),
        quat_bits(long)
    );
}

#[test]
fn a_drifted_quaternion_is_divided_by_its_length() {
    let q = step();
    for scale in [1.001, 0.999, 3.0, 1e-3] {
        let fixed = (q * scale).renormalize_if_drifted(Tol::UNIT).unwrap();
        assert!(fixed.drift() <= Tol::UNIT.abs, "scale {scale}");
        for (a, b) in fixed.to_array().into_iter().zip(q.to_array()) {
            assert!((a - b).abs() <= CLOSE, "scale {scale}: {a} against {b}");
        }
    }
}

#[test]
fn a_quaternion_without_a_direction_is_refused() {
    let zero = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
    assert!(zero.renormalize_if_drifted(Tol::UNIT).is_none());
    let nan = Quat::from_xyzw(Real::NAN, 0.0, 0.0, 1.0);
    assert!(nan.renormalize_if_drifted(Tol::UNIT).is_none());
    let inf = Quat::from_xyzw(0.0, Real::INFINITY, 0.0, 1.0);
    assert!(inf.renormalize_if_drifted(Tol::UNIT).is_none());
}

#[test]
fn mat3_drift_is_the_largest_entry_of_mtm_minus_identity() {
    assert_eq!(Mat3::IDENTITY.drift(), 0.0);
    assert_eq!(Mat3::from_diagonal(Vec3::new(1.0, 2.0, 1.0)).drift(), 3.0);
    assert_eq!(Mat3::from_diagonal(Vec3::new(1.0, 1.0, 0.0)).drift(), 1.0);
    // A shear: the columns are unit or longer and not perpendicular.
    let shear = Mat3::from_cols(
        Vec3::new(1.0, 0.5, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    );
    assert_eq!(shear.drift(), 0.5);
    let shear = Mat3::from_cols(
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.25, 1.0),
    );
    assert_eq!(shear.drift(), 0.25);
    let mut nan = Mat3::IDENTITY;
    nan.y_axis.x = Real::NAN;
    assert!(nan.drift().is_nan());
    let mut inf = Mat3::IDENTITY;
    inf.z_axis.z = Real::INFINITY;
    assert!(inf.drift().is_nan());
}

#[test]
fn orthonormalize_gives_a_rotation_or_none() {
    let r = Mat3::from_quat(step());
    // Already a rotation: the same bits.
    assert_eq!(mat_bits(r.orthonormalize_polar().unwrap()), mat_bits(r));
    // A rotation times a stretch along its own axes gives the rotation back.
    let stretched = r * Mat3::from_diagonal(Vec3::new(1.5, 0.5, 1.0));
    let fixed = stretched.orthonormalize_polar().unwrap();
    assert!(close(fixed, r), "{fixed:?} against {r:?}");
    assert!(fixed.drift() <= Tol::UNIT.abs);
    assert!(fixed.determinant() > 0.0);
    // Far from unit scale on both sides.
    for scale in [1e6, 1e-6] {
        let fixed = (r * scale).orthonormalize_polar().unwrap();
        assert!(close(fixed, r), "scale {scale}: {fixed:?}");
    }
    // Not a rotation: singular, mirrored, empty, not finite.
    let flat = Mat3::from_cols(r.x_axis, r.y_axis, r.x_axis + r.y_axis);
    assert!(flat.orthonormalize_polar().is_none());
    assert!(Mat3::ZERO.orthonormalize_polar().is_none());
    let mirror = r * Mat3::from_diagonal(Vec3::new(-1.0, 1.0, 1.0));
    assert!(mirror.orthonormalize_polar().is_none());
    let mut nan = r;
    nan.y_axis.z = Real::NAN;
    assert!(nan.orthonormalize_polar().is_none());
    let mut inf = r;
    inf.z_axis.x = Real::INFINITY;
    assert!(inf.orthonormalize_polar().is_none());
}

#[test]
fn orthonormalize_keeps_a_basis_exactly_at_the_tolerance() {
    // `(1 + t/2)^2 - 1` rounds to exactly `t` = Tol::UNIT.abs (a power of two).
    let edge = Mat3::from_diagonal(Vec3::new(1.0 + Tol::UNIT.abs / 2.0, 1.0, 1.0));
    assert_eq!(edge.drift(), Tol::UNIT.abs);
    assert_eq!(
        mat_bits(edge.orthonormalize_polar().unwrap()),
        mat_bits(edge)
    );
    // One step past it is repaired to the identity.
    let past = Mat3::from_diagonal(Vec3::new(1.0 + Tol::UNIT.abs, 1.0, 1.0));
    assert!(past.drift() > Tol::UNIT.abs);
    assert_eq!(
        mat_bits(past.orthonormalize_polar().unwrap()),
        mat_bits(Mat3::IDENTITY)
    );
}

/// A rotation from four components, or `None` when they are too short to give a direction.
fn rotation(parts: [Real; 4]) -> Option<Quat> {
    let q = Quat::from_array(parts);
    (q.length() > 0.1).then(|| q.normalize())
}

fn parts() -> impl Strategy<Value = [Real; 4]> {
    proptest::array::uniform4(-1.0..1.0 as Real)
}

proptest! {
    #[test]
    fn any_drifted_quaternion_comes_back_unit(turn in parts(), scale in 0.01..100.0 as Real) {
        if let Some(q) = rotation(turn) {
            let fixed = (q * scale).renormalize_if_drifted(Tol::UNIT).unwrap();
            prop_assert!(fixed.drift() <= Tol::UNIT.abs);
            prop_assert!(fixed.dot(q) > 1.0 - CLOSE);
        }
    }

    #[test]
    fn a_stretched_rotation_comes_back_to_the_rotation(
        turn in parts(),
        frame in parts(),
        stretch in proptest::array::uniform3(0.25..4.0 as Real),
    ) {
        if let (Some(turn), Some(frame)) = (rotation(turn), rotation(frame)) {
            let r = Mat3::from_quat(turn);
            let q = Mat3::from_quat(frame);
            // A symmetric positive stretch along any frame: the polar factor is `r`.
            let stretch = q * Mat3::from_diagonal(Vec3::from_array(stretch)) * q.transpose();
            let fixed = (r * stretch).orthonormalize_polar().unwrap();
            prop_assert!(close(fixed, r), "{:?} against {:?}", fixed, r);
            prop_assert!(fixed.drift() <= Tol::UNIT.abs);
            prop_assert_eq!(mat_bits(fixed.orthonormalize_polar().unwrap()), mat_bits(fixed));
        }
    }
}

/// The turn a frame looks along: unit, its back the back of the frame, its up on the side and in
/// the plane of the frame's, whatever the scales over it; the rotation itself without them.
#[test]
fn view_turn_of_a_scaled_mirrored_or_sheared_frame_is_a_turn() {
    let own = Quat::from_rotation_y(0.7) * Quat::from_rotation_x(-0.4);
    for scale in [
        Vec3::ONE,
        Vec3::splat(3.0),
        Vec3::new(4.0, 1.0, 1.0),
        Vec3::new(1.0, 0.2, 3.0),
        Vec3::new(-2.0, 1.0, 1.0),
        Vec3::new(1.0, -1.0, 1.0),
    ] {
        let m = Mat4::from_scale(scale) * Mat4::from_quat(own);
        let turn = view_turn(&m).unwrap();
        assert!(turn.drift() <= CLOSE, "{scale:?}");
        let (back, up) = (m.z_axis.truncate().normalize(), m.y_axis.truncate());
        assert!((turn * Vec3::Z - back).length() <= CLOSE, "{scale:?}");
        assert!((turn * Vec3::X).dot(up).abs() <= CLOSE, "{scale:?}");
        assert!((turn * Vec3::Y).dot(up) > 0.0, "{scale:?}");
        if scale.x == scale.y && scale.y == scale.z {
            assert!(turn.dot(own).abs() >= 1.0 - CLOSE, "{scale:?}");
        }
    }
    assert_eq!(view_turn(&Mat4::IDENTITY), Some(Quat::IDENTITY));
}

#[test]
fn view_turn_is_none_without_a_back_or_an_up() {
    for scale in [
        Vec3::ZERO,
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(1.0, 0.0, 1.0),
        Vec3::splat(Real::NAN),
        Vec3::splat(Real::INFINITY),
    ] {
        let m = Mat4::from_cols(
            Vec3::X.extend(0.0) * scale.x,
            Vec3::Y.extend(0.0) * scale.y,
            Vec3::Z.extend(0.0) * scale.z,
            Vec3::ZERO.extend(1.0),
        );
        assert_eq!(view_turn(&m), None, "{scale:?}");
    }
    // The side is made from the other two.
    let flat = Mat4::from_scale(Vec3::new(0.0, 1.0, 1.0));
    assert_eq!(view_turn(&flat), Some(Quat::IDENTITY));
}
