//! Spline costs: building a 1 km spline at the default interval, and 4 000 frames along it
//! (the sampling a 1 km sweep at 0.25 m needs, T-155).

#![expect(
    clippy::unwrap_used,
    reason = "a bench unwraps its own fixed data and fails loudly on a bug"
)]

use atlas_math::Vec3;
use atlas_spline::{Knot, Spline, SplineSettings};

fn main() {
    divan::main();
}

/// A winding road of 1 km: 41 knots 25 m apart with gentle hills and bends.
fn road_knots() -> Vec<Knot> {
    (0..41)
        .map(|i| {
            let x = f64::from(i) * 25.0;
            let z = if i % 2 == 0 { 0.0 } else { 6.0 };
            let y = if i % 4 < 2 { 0.0 } else { 2.0 };
            Knot::auto(Vec3::new(x as atlas_math::Real, y, z))
        })
        .collect()
}

#[divan::bench]
fn build_1km() -> Spline {
    Spline::new(
        divan::black_box(road_knots()),
        false,
        SplineSettings::default(),
    )
    .unwrap()
}

#[divan::bench]
fn frames_1km_at_quarter_metre(bencher: divan::Bencher<'_, '_>) {
    let spline = Spline::new(road_knots(), false, SplineSettings::default()).unwrap();
    let length = spline.length();
    bencher.bench(|| {
        let mut sum = Vec3::ZERO;
        let mut s = 0.0;
        while s <= length {
            sum += spline.frame_at(divan::black_box(s)).up;
            s += 0.25;
        }
        sum
    });
}
