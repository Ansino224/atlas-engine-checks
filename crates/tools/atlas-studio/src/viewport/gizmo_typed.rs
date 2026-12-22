//! A value typed during a gizmo drag (studio-ux-v2 TT-3, Godot's numeric input) and the axis
//! keys: the text of each part, the number it reads as with either decimal mark, and the move it
//! gives on a handle.

use atlas_math::Vec3;

use super::gizmo::{Axis, Delta, Frame, Handle};

/// The most characters of one typed part.
const TYPED_MAX: usize = 24; // fixed: more digits than an f64 holds

/// The number of a typed text: `.` and `,` are both the decimal mark (English and Spanish);
/// none for an empty or unfinished text (`-`, `.`).
#[must_use]
pub fn typed_number(text: &str) -> Option<f64> {
    text.replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

/// A value typed during a drag, Godot's numeric input: one text per part (the axes of a plane or
/// of a free move take one each) and the part being typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Typed {
    pub(super) parts: [String; 3],
    pub(super) at: usize,
}

impl Typed {
    /// Takes a digit, a decimal mark (`.` or `,`, once) or a minus (`-`, or `/`: the place of
    /// the minus on a Spanish keyboard), which turns the sign; false for any other character.
    pub(super) fn push(&mut self, c: char) -> bool {
        let part = &mut self.parts[self.at];
        match c {
            '0'..='9' if part.len() < TYPED_MAX => part.push(c),
            '.' | ',' if !part.contains(['.', ',']) && part.len() < TYPED_MAX => part.push(c),
            '-' | '/' => {
                if part.starts_with('-') {
                    part.remove(0);
                } else {
                    part.insert(0, '-');
                }
            }
            '0'..='9' | '.' | ',' => {}
            _ => return false,
        }
        true
    }

    /// Takes the last character of the part back.
    pub(super) fn pop(&mut self) {
        self.parts[self.at].pop();
    }

    pub(super) fn is_empty(&self) -> bool {
        self.parts.iter().all(String::is_empty)
    }

    /// The number of part `i`, if typed.
    pub(super) fn number(&self, i: usize) -> Option<f64> {
        self.parts.get(i).and_then(|p| typed_number(p))
    }

    /// The number of part `i`; zero for a part not typed.
    pub(super) fn value(&self, i: usize) -> f64 {
        self.number(i).unwrap_or(0.0)
    }

    /// The first `n` parts as typed (an empty part shows `0`).
    pub(super) fn text(&self, n: usize) -> String {
        let shown: Vec<&str> = self.parts[..n.clamp(1, 3)]
            .iter()
            .map(|p| if p.is_empty() { "0" } else { p.as_str() })
            .collect();
        shown.join(", ")
    }
}

/// The frame axes a typed move takes one part for: the axis, the two of a plane, or all three.
pub(super) fn typed_axes(handle: Handle) -> Vec<Axis> {
    match handle {
        Handle::Axis(a) => vec![a],
        Handle::Plane(normal) => Axis::ALL.into_iter().filter(|a| *a != normal).collect(),
        Handle::Center | Handle::View => Axis::ALL.to_vec(),
    }
}

/// The axis of a letter key, `x`, `y` or `z`.
#[must_use]
pub fn axis_of(c: char) -> Option<Axis> {
    match c.to_ascii_lowercase() {
        'x' => Some(Axis::X),
        'y' => Some(Axis::Y),
        'z' => Some(Axis::Z),
        _ => None,
    }
}

/// The world move of a typed value on `handle` of `frame` (one part per axis of the frame it
/// moves along) and its readout.
pub(super) fn typed_move(frame: Frame, handle: Handle, typed: &Typed) -> (Vec3, Delta) {
    let mut world = Vec3::ZERO;
    for (i, axis) in typed_axes(handle).into_iter().enumerate() {
        world += frame.dir(axis) * typed.value(i);
    }
    match handle {
        Handle::Axis(axis) => {
            let reached = (frame.orient.inverse() * (frame.at + world)).to_array()[axis.index()];
            (world, Delta::MoveAxis(typed.value(0), reached))
        }
        _ => (world, Delta::Move(world, frame.at + world)),
    }
}
