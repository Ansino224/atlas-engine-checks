//! The arithmetic of the inspector's value editors, with no UI: the step of a number by field,
//! the scale Ctrl and Shift give it, a drag in pixels to a value, rotation as Euler degrees and
//! colours as hex text.

use std::fmt::Write as _;

use atlas_math::Quat;
use atlas_ui::input::Modifiers;

/// Ctrl: a fine step.
const FINE: f64 = 0.1; // fixed: a tenth of the step, as Blender and Unity
/// Shift: a coarse step.
const COARSE: f64 = 10.0; // fixed: ten steps, as Blender and Unity
/// Decimal places a changed value keeps (no binary noise such as `0.30000000000000004`).
const PLACES: i32 = 9; // fixed: far below any step, exact for every value a person types

/// What a number is, for its step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberKind {
    /// A position (metres).
    Position,
    /// An Euler angle (degrees).
    Angle,
    /// A scale factor.
    Scale,
    /// Any other real number.
    Real,
    /// A whole number.
    Integer,
}

impl NumberKind {
    /// The change of one step: per pixel of a drag, per wheel notch and per arrow press.
    #[must_use]
    pub fn step(self) -> f64 {
        match self {
            Self::Position | Self::Scale | Self::Real => 0.01,
            Self::Angle => 0.5,
            Self::Integer => 1.0,
        }
    }

    /// The kind of the field `field` of `component` with the declared type `type_name`.
    #[must_use]
    pub fn of(component: &str, field: &str, type_name: Option<&str>, integer: bool) -> Self {
        match (component, field) {
            ("transform", "position") => Self::Position,
            ("transform", "rotation") => Self::Angle,
            ("transform", "scale") => Self::Scale,
            _ if integer || type_name.is_some_and(|t| t.starts_with('i') || t.starts_with('u')) => {
                Self::Integer
            }
            _ => Self::Real,
        }
    }
}

/// The factor the held modifiers give a step: Ctrl a tenth, Shift ten.
#[must_use]
pub fn scale(modifiers: Modifiers) -> f64 {
    if modifiers.contains(Modifiers::CTRL) {
        FINE
    } else if modifiers.contains(Modifiers::SHIFT) {
        COARSE
    } else {
        1.0
    }
}

/// `start` moved by `steps` steps of `step` with `modifiers` held; an integer stays whole.
#[must_use]
pub fn stepped(start: f64, steps: f64, step: f64, integer: bool, modifiers: Modifiers) -> f64 {
    let v = start + steps * step * scale(modifiers);
    if integer {
        v.round()
    } else {
        tidy(v)
    }
}

/// The value after a horizontal drag of `pixels` logical pixels from `start` (one step per
/// whole pixel).
#[must_use]
pub fn dragged(start: f64, pixels: f32, step: f64, integer: bool, modifiers: Modifiers) -> f64 {
    stepped(start, f64::from(pixels.round()), step, integer, modifiers)
}

/// `v` rounded to [`PLACES`] decimals.
#[must_use]
pub fn tidy(v: f64) -> f64 {
    let f = 10f64.powi(PLACES);
    let r = (v * f).round() / f;
    if r.is_finite() {
        r
    } else {
        v
    }
}

/// The text of a number: whole numbers without decimals, others with up to four.
#[must_use]
pub fn show(v: f64, integer: bool) -> String {
    if integer {
        return format!("{v:.0}");
    }
    let t = format!("{v:.4}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" {
        "0".to_owned()
    } else {
        t.to_owned()
    }
}

/// Euler angles in degrees `[x, y, z]` of the quaternion `[x, y, z, w]`: the rotation turns
/// about X first, then Y, then Z (`q = qz * qy * qx`). Every turn has two such triples; when both
/// X and Z of the one are past a quarter turn the other is given, whose X and Z are the smaller: a
/// half turn about Y is Y 180, not X 180 and Z 180.
#[must_use]
pub fn euler_degrees(q: [f64; 4]) -> [f64; 3] {
    let quat = Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize();
    let mat = atlas_math::Mat3::from_quat(quat);
    // R = Rz Ry Rx: R[2][0] = -sin y, R[2][1] = cos y sin x, R[2][2] = cos y cos x,
    // R[1][0] = sin z cos y, R[0][0] = cos z cos y (columns are the axes).
    let sin_y = (-mat.x_axis.z).clamp(-1.0, 1.0);
    let about_y = sin_y.asin();
    let (about_x, about_z) = if sin_y.abs() < 1.0 - 1e-12 {
        (
            mat.y_axis.z.atan2(mat.z_axis.z),
            mat.x_axis.y.atan2(mat.x_axis.x),
        )
    } else {
        // Gimbal lock: Z carries the turn about the shared axis.
        (0.0, (-mat.y_axis.x).atan2(mat.y_axis.y))
    };
    let [x, y, z] = [about_x, about_y, about_z].map(f64::to_degrees);
    if x.abs() > 90.0 && z.abs() > 90.0 {
        let half = |a: f64| a - 180.0_f64.copysign(a);
        // By comparison, not by sign: the Y of an exact half turn is a negative zero.
        let turn = if y < 0.0 { -180.0 } else { 180.0 };
        return [half(x), turn - y, half(z)];
    }
    [x, y, z]
}

/// The quaternion `[x, y, z, w]` of Euler angles in degrees (see [`euler_degrees`]).
#[must_use]
pub fn quat_from_euler_degrees(e: [f64; 3]) -> [f64; 4] {
    let q = Quat::from_rotation_z(e[2].to_radians())
        * Quat::from_rotation_y(e[1].to_radians())
        * Quat::from_rotation_x(e[0].to_radians());
    [q.x, q.y, q.z, q.w]
}

/// A channel of a linear colour as a screen has it (sRGB).
#[must_use]
pub fn srgb_channel(linear: f64) -> f64 {
    if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

/// The channels of a linear colour as a screen and a hex text have them (sRGB); the fourth, its
/// opacity, as it is.
#[must_use]
pub fn to_srgb(linear: &[f64]) -> Vec<f64> {
    let encode = |(i, c): (usize, &f64)| if i > 2 { *c } else { srgb_channel(*c) };
    linear.iter().enumerate().map(encode).collect()
}

/// The linear channels, as a scene file has them, of sRGB ones.
#[must_use]
pub fn to_linear(srgb: &[f64]) -> Vec<f64> {
    let decode = |(i, c): (usize, &f64)| match *c {
        c if i > 2 => c,
        c if c <= 0.040_45 => c / 12.92,
        c => ((c + 0.055) / 1.055).powf(2.4),
    };
    srgb.iter().enumerate().map(decode).map(tidy).collect()
}

/// `#rrggbb` (or `#rrggbbaa` with a fourth channel) of colour channels from 0 to 1; empty for
/// no channels.
#[must_use]
pub fn hex(channels: &[f64]) -> String {
    if channels.is_empty() {
        return String::new();
    }
    let mut out = String::from("#");
    for c in channels.iter().take(4) {
        // The channel is clamped to 0..=1 first, so the byte fits.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=255 before the cast"
        )]
        let byte = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The channels of `#rgb`, `#rrggbb` or `#rrggbbaa` (the `#` is optional), each 0 to 1; empty
/// text is no channels; anything else is `None`.
#[must_use]
pub fn parse_hex(text: &str) -> Option<Vec<f64>> {
    let t = text.trim();
    let t = t.strip_prefix('#').unwrap_or(t);
    if t.is_empty() {
        return Some(Vec::new());
    }
    if !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let pairs: Vec<String> = match t.len() {
        3 => t.chars().map(|c| format!("{c}{c}")).collect(),
        6 | 8 => t
            .as_bytes()
            .chunks(2)
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .collect(),
        _ => return None,
    };
    pairs
        .iter()
        .map(|p| u8::from_str_radix(p, 16).ok().map(|b| f64::from(b) / 255.0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(clippy::float_cmp, reason = "the steps are tidied to exact decimals")]
    fn steps_follow_the_kind_and_the_modifiers() {
        let none = Modifiers::NONE;
        assert_eq!(
            NumberKind::of("transform", "rotation", None, false).step(),
            0.5
        );
        assert_eq!(
            NumberKind::of("Camera", "priority", Some("i64"), false),
            NumberKind::Integer
        );
        assert_eq!(
            NumberKind::of("Camera", "fov_y", Some("f64"), false),
            NumberKind::Real
        );
        let position = NumberKind::Position.step();
        assert_eq!(dragged(1.0, 100.0, position, false, none), 2.0);
        assert_eq!(dragged(1.0, 100.0, position, false, Modifiers::CTRL), 1.1);
        assert_eq!(dragged(1.0, 10.0, position, false, Modifiers::SHIFT), 2.0);
        assert_eq!(dragged(1.0, 7.4, 1.0, true, none), 8.0);
        assert_eq!(
            stepped(0.1, 2.0, NumberKind::Real.step(), false, none),
            0.12
        );
        assert_eq!(stepped(60.0, 3.0, 0.5, false, none), 61.5);
        assert_eq!(show(2.5, false), "2.5");
        assert_eq!(show(3.0, false), "3");
        assert_eq!(show(-0.00001, false), "0");
        assert_eq!(show(7.0, true), "7");
    }

    #[test]
    fn hex_round_trips_bytes() {
        assert_eq!(hex(&[1.0, 0.5, 0.0]), "#ff8000");
        assert_eq!(parse_hex("#ff8000"), Some(vec![1.0, 128.0 / 255.0, 0.0]));
        assert_eq!(parse_hex("f80"), Some(vec![1.0, 136.0 / 255.0, 0.0]));
        assert_eq!(parse_hex(""), Some(Vec::new()));
        assert_eq!(parse_hex("#ff80"), None);
        assert_eq!(parse_hex("#gg0000"), None);
        assert_eq!(hex(&[]), "");
        assert_eq!(hex(&[2.0, -1.0, 0.0, 1.0]), "#ff0000ff");
    }

    #[test]
    fn a_half_turn_reads_as_one_axis() {
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
        assert!(near(euler_degrees([0.0, 1.0, 0.0, 0.0]), [0.0, 180.0, 0.0]));
        for turn in [
            [0.0, 100.0, 0.0],
            [0.0, -170.0, 0.0],
            [20.0, 135.0, -30.0],
            [180.0, 0.0, 0.0],
            [0.0, 0.0, 180.0],
            [170.0, 10.0, 20.0],
        ] {
            let read = euler_degrees(quat_from_euler_degrees(turn));
            assert!(near(read, turn), "{turn:?} reads {read:?}");
        }
        // Whatever is shown is the turn that is stored, and X and Z are never both past a quarter.
        for step in 0..1_728_i32 {
            let angle = |n: i32| f64::from(n % 12) * 30.0 - 165.0;
            let q = quat_from_euler_degrees([angle(step), angle(step / 12), angle(step / 144)]);
            let read = euler_degrees(q);
            let back = quat_from_euler_degrees(read);
            let dot: f64 = q.iter().zip(back.iter()).map(|(a, b)| a * b).sum();
            assert!(dot.abs() > 1.0 - 1e-9, "{q:?} {read:?}");
            assert!(read[0].abs() < 90.0 + 1e-6 || read[2].abs() < 90.0 + 1e-6);
            assert!(read.iter().all(|a| a.abs() <= 180.0 + 1e-9), "{read:?}");
        }
    }

    #[test]
    fn a_locked_rotation_still_round_trips() {
        for y in [90.0, -90.0] {
            let q = quat_from_euler_degrees([20.0, y, 0.0]);
            let back = quat_from_euler_degrees(euler_degrees(q));
            let dot: f64 = q.iter().zip(back.iter()).map(|(a, b)| a * b).sum();
            assert!(dot.abs() > 1.0 - 1e-9, "{y}: {q:?} {back:?}");
        }
    }
}
