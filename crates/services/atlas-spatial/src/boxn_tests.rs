//! Tests of `boxn`.

#![expect(clippy::float_cmp, reason = "the compared values are exact")]

use super::BoxN;

#[test]
fn new_orders_the_corners() {
    let b = BoxN::new([3.0, -1.0], [1.0, 2.0]);
    assert_eq!((b.min, b.max), ([1.0, -1.0], [3.0, 2.0]));
}

#[test]
fn point_and_center_constructors() {
    let p = BoxN::from_point([1.0, 2.0, 3.0]);
    assert_eq!((p.min, p.max), ([1.0, 2.0, 3.0], [1.0, 2.0, 3.0]));
    let c = BoxN::from_center_half([0.0, 0.0], [2.0, 1.0]);
    assert_eq!((c.min, c.max), ([-2.0, -1.0], [2.0, 1.0]));
    assert_eq!(c.center(), [0.0, 0.0]);
}

#[test]
fn a_box_contains_another_when_it_covers_it_even_touching() {
    let b = BoxN::new([0.0, 0.0], [2.0, 2.0]);
    assert!(b.contains_box(&b), "a box contains itself");
    assert!(
        b.contains_box(&BoxN::new([0.0, 1.0], [2.0, 1.5])),
        "touching edges"
    );
    assert!(
        !b.contains_box(&BoxN::new([-0.1, 0.0], [1.0, 1.0])),
        "sticks out below"
    );
    assert!(
        !b.contains_box(&BoxN::new([1.0, 1.0], [2.1, 2.0])),
        "sticks out above"
    );
    assert!(
        !BoxN::new([1.0, 1.0], [2.0, 2.0]).contains_box(&b),
        "not symmetric"
    );
}

#[test]
fn contains_and_intersects_include_the_boundary() {
    let b = BoxN::new([0.0, 0.0], [2.0, 2.0]);
    assert!(b.contains_point([0.0, 2.0]));
    assert!(!b.contains_point([2.1, 1.0]));
    assert!(
        b.intersects(&BoxN::new([2.0, 2.0], [3.0, 3.0])),
        "touching corners"
    );
    assert!(
        b.intersects(&BoxN::new([1.0, 1.0], [1.5, 1.5])),
        "contained"
    );
    assert!(!b.intersects(&BoxN::new([2.1, 0.0], [3.0, 1.0])));
}

#[test]
fn union_and_expand() {
    let a = BoxN::new([0.0, 0.0], [1.0, 1.0]);
    let b = BoxN::new([2.0, -1.0], [3.0, 0.5]);
    let u = a.union(&b);
    assert_eq!((u.min, u.max), ([0.0, -1.0], [3.0, 1.0]));
    let e = a.expanded(0.5);
    assert_eq!((e.min, e.max), ([-0.5, -0.5], [1.5, 1.5]));
}

#[test]
fn distance_to_a_point_is_zero_inside_and_euclidean_outside() {
    let b = BoxN::new([0.0, 0.0], [2.0, 2.0]);
    assert!(b.distance_sq_to_point([1.0, 1.0]).abs() < f64::EPSILON as _);
    assert!(
        (b.distance_sq_to_point([5.0, 6.0]) - 25.0).abs() < 1e-9,
        "3 and 4 away"
    );
    assert!((b.distance_sq_to_point([-1.0, 1.0]) - 1.0).abs() < 1e-9);
}

#[test]
fn longest_axis_picks_the_largest_extent() {
    assert_eq!(
        BoxN::new([0.0, 0.0, 0.0], [1.0, 5.0, 2.0]).longest_axis(),
        1
    );
    assert_eq!(
        BoxN::new([0.0, 0.0], [3.0, 3.0]).longest_axis(),
        0,
        "ties go to the first axis"
    );
}

#[test]
fn rays_hit_miss_and_report_the_entry_distance() {
    let b = BoxN::new([2.0, -1.0, -1.0], [4.0, 1.0, 1.0]);
    let hit = b
        .ray_enter([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 100.0)
        .unwrap();
    assert!((hit - 2.0).abs() < 1e-9);
    assert!(
        b.ray_enter([0.0, 5.0, 0.0], [1.0, 0.0, 0.0], 100.0)
            .is_none(),
        "passes above"
    );
    assert!(
        b.ray_enter([10.0, 0.0, 0.0], [1.0, 0.0, 0.0], 100.0)
            .is_none(),
        "box is behind"
    );
    assert_eq!(
        b.ray_enter([3.0, 0.0, 0.0], [1.0, 0.0, 0.0], 100.0),
        Some(0.0),
        "origin inside"
    );
    assert!(
        b.ray_enter([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 1.5).is_none(),
        "beyond max distance"
    );
    assert!(
        b.ray_enter([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], 100.0)
            .is_none(),
        "zero direction"
    );
    let diagonal = b
        .ray_enter([0.0, -3.0, 0.0], [1.0, 1.0, 0.0], 100.0)
        .unwrap();
    assert!((diagonal - 2.0).abs() < 1e-9);
}

#[test]
fn rays_work_in_two_dimensions_and_parallel_to_an_axis() {
    let b = BoxN::new([0.0, 0.0], [1.0, 1.0]);
    assert!(
        b.ray_enter([-1.0, 0.5], [1.0, 0.0], 10.0).is_some(),
        "parallel inside the slab"
    );
    assert!(
        b.ray_enter([-1.0, 1.5], [1.0, 0.0], 10.0).is_none(),
        "parallel outside the slab"
    );
}
