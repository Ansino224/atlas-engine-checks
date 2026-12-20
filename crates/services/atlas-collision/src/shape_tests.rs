//! Tests of `shape`.

#![expect(clippy::float_cmp, reason = "the compared values are exact")]

use crate::test_real::real;
use crate::test_real::tol;
use atlas_math::Real;

use super::{Collider, Shape};

#[test]
fn aabb_of_each_shape() {
    let ball = Shape::<3>::ball(2.0);
    let b = ball.aabb([1.0, 2.0, 3.0]);
    assert_eq!((b.min, b.max), ([-1.0, 0.0, 1.0], [3.0, 4.0, 5.0]));
    let cuboid = Shape::<2>::cuboid([1.0, 3.0]);
    let b = cuboid.aabb([10.0, 0.0]);
    assert_eq!((b.min, b.max), ([9.0, -3.0], [11.0, 3.0]));
    assert_eq!(cuboid.max_half_extent(), 3.0);
    assert_eq!(ball.max_half_extent(), 2.0);
}

#[test]
fn negative_sizes_are_treated_as_their_absolute_value() {
    assert_eq!(Shape::<2>::ball(-2.0).max_half_extent(), 2.0);
    assert_eq!(
        Shape::<2>::cuboid([-1.0, 2.0]).aabb([0.0, 0.0]).min,
        [-1.0, -2.0]
    );
}

#[test]
fn contains_point_includes_the_surface() {
    let ball = Shape::<2>::ball(1.0);
    assert!(ball.contains_point([0.0, 0.0], [1.0, 0.0]));
    assert!(!ball.contains_point([0.0, 0.0], [1.0, 0.1]));
    let cuboid = Shape::<2>::cuboid([1.0, 1.0]);
    assert!(cuboid.contains_point([0.0, 0.0], [1.0, -1.0]));
    assert!(!cuboid.contains_point([0.0, 0.0], [1.1, 0.0]));
}

#[test]
fn rays_hit_a_ball_at_its_surface() {
    let ball = Shape::<3>::ball(1.0);
    let t = ball.ray_cast([5.0, 0.0, 0.0], [-3.0, 5.0, 2.0], [-1.0, 0.0, 0.0], 100.0);
    assert!(t.is_none(), "offset ball: {t:?}");
    let t = ball
        .ray_cast([0.0, 0.0, 0.0], [5.0, 0.0, 0.0], [-1.0, 0.0, 0.0], 100.0)
        .unwrap();
    assert!((t - 4.0).abs() < tol(1e-9));
    let t = ball
        .ray_cast([0.0, 0.0, 0.0], [5.0, 0.0, 0.0], [-2.0, 0.0, 0.0], 100.0)
        .unwrap();
    assert!(
        (t - 2.0).abs() < tol(1e-9),
        "the direction does not need to be unit length"
    );
}

#[test]
fn rays_miss_behind_beyond_max_distance_and_when_tangent_outside() {
    let ball = Shape::<2>::ball(1.0);
    assert!(
        ball.ray_cast([0.0, 0.0], [5.0, 0.0], [1.0, 0.0], 100.0)
            .is_none(),
        "ball behind"
    );
    assert!(
        ball.ray_cast([0.0, 0.0], [5.0, 0.0], [-1.0, 0.0], 3.0)
            .is_none(),
        "too far"
    );
    assert!(
        ball.ray_cast([0.0, 0.0], [5.0, 1.5], [-1.0, 0.0], 100.0)
            .is_none(),
        "passes above"
    );
    assert!(
        ball.ray_cast([0.0, 0.0], [5.0, 0.0], [0.0, 0.0], 100.0)
            .is_none(),
        "zero direction"
    );
    let tangent = ball
        .ray_cast([0.0, 0.0], [5.0, 1.0], [-1.0, 0.0], 100.0)
        .unwrap();
    assert!((tangent - 5.0).abs() < tol(1e-6), "grazing counts as a hit");
}

#[test]
fn a_ray_starting_inside_hits_at_zero() {
    assert_eq!(
        Shape::<2>::ball(2.0).ray_cast([0.0, 0.0], [0.5, 0.5], [1.0, 0.0], 10.0),
        Some(0.0)
    );
    assert_eq!(
        Shape::<2>::cuboid([1.0, 1.0]).ray_cast([0.0, 0.0], [0.5, 0.5], [1.0, 0.0], 10.0),
        Some(0.0)
    );
}

#[test]
fn rays_hit_a_box_like_its_aabb() {
    let cuboid = Shape::<3>::cuboid([1.0, 1.0, 1.0]);
    let t = cuboid
        .ray_cast([0.0, 0.0, 0.0], [-5.0, 0.0, 0.0], [1.0, 0.0, 0.0], 100.0)
        .unwrap();
    assert!((t - 4.0).abs() < tol(1e-9));
    assert!(cuboid
        .ray_cast([0.0, 0.0, 0.0], [-5.0, 2.0, 0.0], [1.0, 0.0, 0.0], 100.0)
        .is_none());
}

#[test]
fn colliders_default_to_solid_everything_and_interact_by_layers() {
    let a = Collider::new(1, Shape::<2>::ball(1.0), [0.0, 0.0]);
    let b = Collider::new(2, Shape::<2>::ball(1.0), [0.0, 0.0]);
    assert!(!a.sensor);
    assert!(a.interacts_with(&b));
    let mover = Collider::new(3, Shape::<2>::ball(1.0), [0.0, 0.0])
        .layers(0b01)
        .mask(0b10);
    let wall = Collider::new(4, Shape::<2>::ball(1.0), [0.0, 0.0])
        .layers(0b10)
        .mask(0b01);
    let other = Collider::new(5, Shape::<2>::ball(1.0), [0.0, 0.0])
        .layers(0b01)
        .mask(0b01);
    assert!(mover.interacts_with(&wall) && wall.interacts_with(&mover));
    assert!(
        !mover.interacts_with(&other),
        "the mover does not look at layer 0b01"
    );
    let one_way = Collider::new(6, Shape::<2>::ball(1.0), [0.0, 0.0])
        .layers(0b10)
        .mask(0b00);
    assert!(
        !mover.interacts_with(&one_way) && !one_way.interacts_with(&mover),
        "both must agree"
    );
    let _: Real = 0.0;
}

fn dist_to_box(half: [Real; 3], p: [Real; 3]) -> Real {
    let mut sq = 0.0;
    for i in 0..3 {
        let d = (p[i].abs() - half[i]).max(0.0);
        sq += d * d;
    }
    sq.sqrt()
}

#[test]
fn ball_sweep_against_ball_uses_the_summed_radius() {
    let target = Shape::<2>::ball(1.0);
    let t = target.sweep_ball([0.0, 0.0], [-10.0, 0.0], [1.0, 0.0], 1.0, 100.0);
    assert_eq!(t, Some(8.0));
    assert_eq!(
        target.sweep_ball([0.0, 0.0], [-10.0, 0.0], [1.0, 0.0], 1.0, 7.0),
        None
    );
}

#[test]
fn ball_sweep_against_box_rounds_the_corner() {
    let target = Shape::<2>::cuboid([1.0, 1.0]);
    // At y = 1.5 the ball (radius 1) touches the rounded corner first, not the expanded box.
    let t = target
        .sweep_ball([0.0, 0.0], [-10.0, 1.5], [1.0, 0.0], 1.0, 100.0)
        .unwrap();
    let expected = 9.0 - (0.75 as Real).sqrt();
    assert!((t - expected).abs() < tol(1e-9), "{t} vs {expected}");
}

#[test]
fn ball_sweep_starting_inside_or_touching_returns_zero() {
    let target = Shape::<2>::cuboid([1.0, 1.0]);
    assert_eq!(
        target.sweep_ball([0.0, 0.0], [0.5, 0.5], [1.0, 0.0], 0.2, 5.0),
        Some(0.0)
    );
    assert_eq!(
        target.sweep_ball([0.0, 0.0], [0.0, 0.0], [0.0, 0.0], 0.2, 5.0),
        Some(0.0)
    );
    assert_eq!(
        target.sweep_ball([0.0, 0.0], [5.0, 5.0], [0.0, 0.0], 0.2, 5.0),
        None
    );
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(200))]

    #[test]
    fn ball_sweep_against_box_matches_fine_sampling(
        half in proptest::array::uniform3(0.2..(3.0 as Real)),
        origin in proptest::array::uniform3(-8.0..(8.0 as Real)),
        dir in proptest::array::uniform3(-1.0..(1.0 as Real)),
        radius in 0.1..(2.0 as Real),
    ) {
        let shape = Shape::<3>::cuboid(half);
        let max_t = 30.0;
        let at = |t: Real| [origin[0] + dir[0] * t, origin[1] + dir[1] * t, origin[2] + dir[2] * t];
        let hit = shape.sweep_ball([0.0; 3], origin, dir, radius, max_t);
        if let Some(t) = hit {
            proptest::prop_assert!(t >= 0.0 && t <= max_t);
            // At the impact time the ball touches (distance = radius) or was already inside.
            let d = dist_to_box(half, at(t));
            proptest::prop_assert!((d - radius).abs() < tol(1e-7) || (t == 0.0 && d <= radius), "d {d} r {radius} t {t}");
            // Before the impact it never penetrates.
            for k in 0..if t > 0.0 { 200 } else { 0 } {
                let s = t * real(k) / 200.0;
                proptest::prop_assert!(dist_to_box(half, at(s)) >= radius - tol(1e-7), "penetrates at {s}");
            }
        }
        // If fine sampling finds penetration, the query must have hit.
        let sampled = (0..=3000).any(|k| dist_to_box(half, at(max_t * real(k) / 3000.0)) <= radius);
        if sampled {
            proptest::prop_assert!(hit.is_some());
        }
    }
}
