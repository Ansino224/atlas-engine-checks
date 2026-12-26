//! The cost of a pair in the plane: contacts of circles, capsules, boxes and polygons of eight
//! corners, at rest on a side and at random places. The time of a pair is the result / 1 000.

use atlas_collision::{contact_posed, flat_manifold, Polygon, Rotation, Shape};
use atlas_math::{Real, Vec2};

fn main() {
    divan::main();
}

/// A reproducible pseudo-random number from 0 to 1.
fn part(i: usize, shift: u32) -> Real {
    let h = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    ((h >> shift) & 0xFFFF) as Real / 65_535.0
}

type Pair = (Rotation<2>, Rotation<2>, Vec2);

/// A thousand places: `rest` puts the second solid flat on the first, about `up` over it.
fn places(up: Real, rest: bool) -> Vec<Pair> {
    (0..1_000)
        .map(|i| {
            let turn = |shift: u32| (part(i, shift) - 0.5) * if rest { 1e-3 } else { 6.25 };
            let (a, b) = (
                Rotation::from_angle(turn(0)),
                Rotation::from_angle(turn(16)),
            );
            let offset = if rest {
                Vec2::new(0.8 * (part(i, 32) - 0.5), up + 0.01 * (part(i, 48) - 0.5))
            } else {
                Vec2::new(2.4 * (part(i, 32) - 0.5), 2.4 * (part(i, 48) - 0.5))
            };
            (a, b, offset)
        })
        .collect()
}

fn polygon(kind: &str) -> Option<Polygon> {
    match kind {
        "circle" => Polygon::try_from(Shape::ball(0.5)).ok(),
        "capsule" => Polygon::try_from(Shape::capsule(0.25, 0.25)).ok(),
        "box" => Polygon::try_from(Shape::cuboid([0.5; 2])).ok(),
        _ => {
            let turn = |i: u8| (f64::from(i) + 0.5) as Real * std::f64::consts::FRAC_PI_4 as Real;
            let corner = |i| Rotation::from_angle(turn(i)).axis(0).map(|x| 0.5 * x);
            Polygon::new(&[0, 1, 2, 3, 4, 5, 6, 7].map(corner), 0.0).ok()
        }
    }
}

fn run(bencher: divan::Bencher<'_, '_>, kind: &str, rest: bool) {
    let Some(solid) = polygon(kind) else {
        return;
    };
    let up = if kind == "eight" { 0.9239 } else { 1.0 };
    let places = places(up, rest);
    bencher.bench_local(|| {
        let points = |(a, b, offset): &Pair| {
            let found = flat_manifold((&solid, a), (&solid, b), *offset, 0.02);
            found.map_or(0, |m| m.spots().len())
        };
        places.iter().map(points).sum::<usize>()
    });
}

#[divan::bench(args = ["circle", "capsule", "box", "eight"], sample_count = 1000)]
fn at_rest_1000_pairs(bencher: divan::Bencher<'_, '_>, kind: &str) {
    run(bencher, kind, true);
}

#[divan::bench(args = ["circle", "capsule", "box", "eight"], sample_count = 1000)]
fn anywhere_1000_pairs(bencher: divan::Bencher<'_, '_>, kind: &str) {
    run(bencher, kind, false);
}

/// The one point of two boxes as [`Shape`], for comparison.
#[divan::bench(sample_count = 1000)]
fn box_shapes_one_point_1000_pairs(bencher: divan::Bencher<'_, '_>) {
    let shape = Shape::cuboid([0.5; 2]);
    let places = places(1.0, false);
    bencher.bench_local(|| {
        let meets = |(a, b, offset): &&Pair| {
            contact_posed(&shape, [0.0; 2], a, &shape, offset.to_array(), b).is_some()
        };
        places.iter().filter(meets).count()
    });
}
