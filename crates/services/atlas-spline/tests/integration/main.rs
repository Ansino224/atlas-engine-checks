//! The integration tests of `atlas-spline` in one test binary: knots and lengths, frames, and
//! the property tests of the maths laws.

#![expect(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "a test unwraps its own data, fails loudly on a bug and compares exact values"
)]

mod curve;
mod frames;
mod props;

use atlas_math::{Real, Vec3};
use atlas_spline::{Knot, Spline, SplineSettings};

/// The tolerance of a check: the first value in an `f64` build, the second with `precision-f32`.
pub(crate) fn tol(for_f64: f64, for_f32: f64) -> Real {
    if std::mem::size_of::<Real>() == 8 {
        for_f64 as Real
    } else {
        for_f32 as Real
    }
}

/// A point as `Real`.
pub(crate) fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x as Real, y as Real, z as Real)
}

/// Knots on a helix of radius 5 rising 4 m a turn, 8 knots a turn, for `turns` turns.
pub(crate) fn helix_knots(turns: u32) -> Vec<Knot> {
    let count = turns * 8;
    (0..=count)
        .map(|i| {
            let angle = f64::from(i) * std::f64::consts::TAU / 8.0;
            let (sin, cos) = angle.sin_cos();
            Knot::auto(v(5.0 * cos, f64::from(i) * 0.5, 5.0 * sin))
        })
        .collect()
}

/// A spline with the default settings.
pub(crate) fn build(knots: Vec<Knot>, closed: bool) -> Spline {
    Spline::new(knots, closed, SplineSettings::default()).unwrap()
}

/// The length of a spline from dense chords of every segment (Richardson extrapolation of
/// `n` and `2n` chords per segment, so the error falls as the fourth power of the step).
pub(crate) fn dense_length(spline: &Spline, n: u32) -> f64 {
    let mut total = 0.0;
    for index in 0..spline.segment_count() {
        let p = spline.segment(index).unwrap();
        let coarse = chords(&p, n);
        let fine = chords(&p, 2 * n);
        total += (4.0 * fine - coarse) / 3.0;
    }
    total
}

/// A point of a cubic Bezier segment, in `f64`.
pub(crate) fn bezier(p: &[Vec3; 4], t: f64) -> [f64; 3] {
    let u = 1.0 - t;
    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    let mut out = [0.0; 3];
    for (point, weight) in p.iter().zip(w) {
        out[0] += wide(point.x) * weight;
        out[1] += wide(point.y) * weight;
        out[2] += wide(point.z) * weight;
    }
    out
}

fn chords(p: &[Vec3; 4], n: u32) -> f64 {
    let mut sum = 0.0;
    let mut last = bezier(p, 0.0);
    for k in 1..=n {
        let next = bezier(p, f64::from(k) / f64::from(n));
        let d = [next[0] - last[0], next[1] - last[1], next[2] - last[2]];
        sum += (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        last = next;
    }
    sum
}

/// A small count as `Real`.
pub(crate) fn real(k: u16) -> Real {
    Real::from(k)
}

/// `Real` as `f64`.
#[cfg(not(feature = "precision-f32"))]
pub(crate) fn wide(x: Real) -> f64 {
    x
}

/// `Real` as `f64`.
#[cfg(feature = "precision-f32")]
pub(crate) fn wide(x: Real) -> f64 {
    f64::from(x)
}
