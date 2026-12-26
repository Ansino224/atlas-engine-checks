//! Tests of the span of a ray through a shape, of surfaces and of the ray that carries power.

#![expect(
    clippy::float_cmp,
    reason = "the compared values are exact by construction"
)]

use crate::test_real::real;
use crate::test_real::tol;
use atlas_jobs::JobSystem;
use atlas_math::Real;
use proptest::prelude::*;

use crate::{
    Broadphase, Collider, CollisionWorld, Outcome, QueryFilter, Shape, Surface, SurfaceTable,
};

const CONCRETE: u32 = 1;
const WOOD: u32 = 2;
const GLASS: u32 = 3;
const ARMOUR: u32 = 4;

fn table() -> SurfaceTable {
    SurfaceTable::new()
        .with(CONCRETE, Surface::resisting(400.0))
        .with(WOOD, Surface::resisting(100.0).with_entry_loss(5.0))
        .with(GLASS, Surface::TRANSPARENT)
        .with(ARMOUR, Surface::IMPENETRABLE)
}

/// A wall `thickness` thick whose front face is at `x`, tall and wide enough to be hit.
fn wall(id: u32, x: Real, thickness: Real, material: u32) -> Collider<3> {
    Collider::new(
        id,
        Shape::cuboid([thickness / 2.0, 5.0, 5.0]),
        [x + thickness / 2.0, 0.0, 0.0],
    )
    .material(material)
}

fn world(colliders: &[Collider<3>]) -> CollisionWorld<3> {
    let mut world = CollisionWorld::new(Broadphase::Bvh);
    for c in colliders {
        world.add(*c).unwrap();
    }
    world
}

fn shoot(world: &CollisionWorld<3>, power: Real) -> crate::Penetration {
    world.raycast_penetrating(
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        100.0,
        power,
        QueryFilter::default(),
        &table(),
    )
}

fn close(a: Real, b: Real) -> bool {
    (a - b).abs() < tol(1e-9)
}

// --- spans ---------------------------------------------------------------------------------

#[test]
fn a_ray_enters_and_leaves_a_box_and_a_ball() {
    let b = Shape::<3>::cuboid([1.0, 1.0, 1.0]);
    let (enter, exit) = b
        .ray_span([5.0, 0.0, 0.0], [0.0; 3], [1.0, 0.0, 0.0], 100.0)
        .unwrap();
    assert!(close(enter, 4.0) && close(exit, 6.0), "{enter} {exit}");
    let ball = Shape::<3>::ball(2.0);
    let (enter, exit) = ball
        .ray_span([10.0, 0.0, 0.0], [0.0; 3], [2.0, 0.0, 0.0], 100.0)
        .unwrap();
    // The direction has length 2, so the same distances take half the time.
    assert!(close(enter, 4.0) && close(exit, 6.0), "{enter} {exit}");
}

#[test]
fn from_inside_the_span_starts_at_zero_and_a_miss_or_a_shape_behind_is_none() {
    for shape in [Shape::<2>::cuboid([1.0, 1.0]), Shape::<2>::ball(1.0)] {
        let (enter, exit) = shape
            .ray_span([0.0, 0.0], [0.0, 0.0], [1.0, 0.0], 10.0)
            .unwrap();
        assert!(close(enter, 0.0) && close(exit, 1.0), "{shape:?}");
        // Behind the origin.
        assert!(shape
            .ray_span([-5.0, 0.0], [0.0, 0.0], [1.0, 0.0], 10.0)
            .is_none());
        // Beside it.
        assert!(shape
            .ray_span([5.0, 3.0], [0.0, 0.0], [1.0, 0.0], 10.0)
            .is_none());
        // Too far for max_t, but the exit is not limited by it.
        assert!(shape
            .ray_span([5.0, 0.0], [0.0, 0.0], [1.0, 0.0], 3.0)
            .is_none());
        let (_, exit) = shape
            .ray_span([5.0, 0.0], [0.0, 0.0], [1.0, 0.0], 4.5)
            .unwrap();
        assert!(close(exit, 6.0), "{exit}");
        // A zero direction touches nothing.
        assert!(shape
            .ray_span([0.0, 0.0], [0.0, 0.0], [0.0, 0.0], 10.0)
            .is_none());
    }
}

#[test]
fn a_ray_parallel_to_a_face_hits_only_inside_the_slab() {
    let b = Shape::<3>::cuboid([1.0, 1.0, 1.0]);
    assert!(b
        .ray_span([5.0, 0.0, 0.0], [0.0, 0.5, 0.0], [1.0, 0.0, 0.0], 100.0)
        .is_some());
    assert!(b
        .ray_span([5.0, 0.0, 0.0], [0.0, 1.5, 0.0], [1.0, 0.0, 0.0], 100.0)
        .is_none());
}

proptest! {
    #[test]
    fn the_start_of_the_span_is_what_ray_cast_returns(
        px in -5.0..(5.0 as Real), py in -5.0..(5.0 as Real),
        ox in -10.0..(10.0 as Real), oy in -10.0..(10.0 as Real),
        dx in -1.0..(1.0 as Real), dy in -1.0..(1.0 as Real),
        half in 0.2..(3.0 as Real), ball in any::<bool>(), max_t in 0.5..(30.0 as Real),
    ) {
        let shape = if ball { Shape::<2>::ball(half) } else { Shape::<2>::cuboid([half, half * 0.6]) };
        let span = shape.ray_span([px, py], [ox, oy], [dx, dy], max_t);
        let cast = shape.ray_cast([px, py], [ox, oy], [dx, dy], max_t);
        // The two compute the same distance in different orders (a division, a product with
        // the inverse), so they may differ in the last digit.
        match (span.map(|s| s.0), cast) {
            (Some(a), Some(b)) => prop_assert!((a - b).abs() < tol(1e-9), "{a} {b}"),
            (a, b) => prop_assert_eq!(a, b),
        }
        if let Some((enter, exit)) = span {
            prop_assert!(exit >= enter);
        }
    }
}

// --- surfaces ------------------------------------------------------------------------------

#[test]
fn the_cost_of_a_surface_grows_with_the_thickness() {
    let wood = Surface::resisting(100.0).with_entry_loss(5.0);
    assert!(close(wood.cost(0.0), 5.0));
    assert!(close(wood.cost(0.5), 55.0));
    assert!(
        close(wood.cost(-1.0), 5.0),
        "a negative thickness counts as none"
    );
    assert!(close(wood.cost(Real::NAN), 5.0));
    assert_eq!(Surface::TRANSPARENT.cost(10.0), 0.0);
    assert_eq!(Surface::IMPENETRABLE.cost(0.0), Real::INFINITY);
    // Negative numbers in a surface cannot give power back.
    let odd = Surface {
        entry_loss: -3.0,
        loss_per_unit: -2.0,
        impenetrable: false,
    };
    assert_eq!(odd.cost(4.0), 0.0);
}

#[test]
fn the_table_gives_the_default_to_unknown_materials() {
    let t = table();
    assert_eq!(t.surface(CONCRETE), Surface::resisting(400.0));
    assert_eq!(
        t.surface(99),
        Surface::IMPENETRABLE,
        "unknown things stop rays"
    );
    let open = SurfaceTable::new().with_default(Surface::TRANSPARENT);
    assert_eq!(open.surface(99), Surface::TRANSPARENT);
    let replaced = SurfaceTable::new()
        .with(1, Surface::resisting(1.0))
        .with(1, Surface::resisting(2.0));
    assert_eq!(replaced.surface(1), Surface::resisting(2.0));
}

// --- the ray with power --------------------------------------------------------------------

#[test]
fn enough_power_goes_through_a_wall_and_pays_for_the_thickness() {
    // 0.25 of concrete costs 100.
    let w = world(&[wall(1, 10.0, 0.25, CONCRETE)]);
    let path = shoot(&w, 250.0);
    assert!(path.went_through());
    assert!(close(path.power_left, 150.0), "{}", path.power_left);
    let hit = path.hits[0];
    assert_eq!(hit.id, 1);
    assert!(close(hit.t_enter, 10.0) && close(hit.t_exit, 10.25));
    assert!(close(hit.power_in, 250.0) && close(hit.power_out, 150.0));
    assert_eq!(hit.outcome, Outcome::Passed);
}

#[test]
fn too_little_power_stops_inside_at_the_depth_it_reaches() {
    let w = world(&[wall(1, 10.0, 0.25, CONCRETE)]);
    let path = shoot(&w, 40.0);
    assert_eq!(path.stopped_by(), Some(1));
    assert!(!path.went_through());
    // 40 units of power at 400 per unit reach 0.1.
    let Outcome::Stopped { depth } = path.hits[0].outcome else {
        panic!("expected the ray to stop")
    };
    assert!(close(depth, 0.1), "{depth}");
    assert_eq!(path.power_left, 0.0);
    assert_eq!(path.hits[0].power_out, 0.0);
}

#[test]
fn power_equal_to_the_cost_does_not_get_through() {
    let w = world(&[wall(1, 10.0, 0.25, CONCRETE)]);
    assert!(
        shoot(&w, 100.0).stopped_by().is_some(),
        "needs more than the cost"
    );
    assert!(shoot(&w, 100.0 + tol(1e-6)).went_through());
}

#[test]
fn walls_in_a_row_each_take_their_share_and_the_third_may_stop_the_ray() {
    let w = world(&[
        wall(1, 5.0, 0.25, CONCRETE),
        wall(2, 8.0, 0.1, WOOD),
        wall(3, 12.0, 0.25, CONCRETE),
    ]);
    // 100 for the first, 5 + 10 for the second; 135 left against 100 for the third.
    let path = shoot(&w, 250.0);
    let ids: Vec<u32> = path.hits.iter().map(|h| h.id).collect();
    assert_eq!(ids, [1, 2, 3]);
    assert!(path.went_through());
    assert!(close(path.power_left, 35.0), "{}", path.power_left);
    // With 200 the third wall stops it: 200 - 100 - 15 = 85 left against 100.
    let path = shoot(&w, 200.0);
    assert_eq!(path.stopped_by(), Some(3));
    let Outcome::Stopped { depth } = path.hits[2].outcome else {
        panic!("expected the third wall to stop the ray")
    };
    assert!(close(depth, 85.0 / 400.0), "{depth}");
    assert!(close(path.hits[2].power_in, 85.0));
}

#[test]
fn glass_is_reported_but_free_and_armour_stops_everything() {
    let w = world(&[
        wall(1, 4.0, 0.01, GLASS),
        wall(2, 8.0, 0.5, ARMOUR),
        wall(3, 12.0, 0.1, WOOD),
    ]);
    let path = shoot(&w, 1.0e9);
    let ids: Vec<u32> = path.hits.iter().map(|h| h.id).collect();
    assert_eq!(ids, [1, 2], "nothing after the armour is reached");
    assert_eq!(path.hits[0].outcome, Outcome::Passed);
    assert_eq!(path.hits[0].power_out, 1.0e9, "glass cost nothing");
    assert_eq!(path.hits[1].outcome, Outcome::Stopped { depth: 0.0 });
    assert_eq!(path.stopped_by(), Some(2));
}

#[test]
fn a_ray_with_no_power_still_crosses_what_costs_nothing() {
    let w = world(&[wall(1, 4.0, 0.5, GLASS), wall(2, 8.0, 0.1, WOOD)]);
    for power in [0.0, -5.0, Real::NAN] {
        let path = shoot(&w, power);
        assert_eq!(path.hits.len(), 2, "{power}");
        assert_eq!(path.hits[0].outcome, Outcome::Passed);
        assert_eq!(path.hits[0].power_in, 0.0, "{power}");
        assert_eq!(path.stopped_by(), Some(2), "{power}");
        assert_eq!(path.power_left, 0.0);
    }
}

#[test]
fn the_filter_and_the_length_of_the_ray_decide_what_it_can_reach() {
    let w = world(&[
        wall(1, 5.0, 0.25, CONCRETE).layers(0b10),
        wall(2, 20.0, 0.25, CONCRETE),
    ]);
    let only_first_layer = QueryFilter {
        mask: 0b01,
        ..QueryFilter::default()
    };
    let path = w.raycast_penetrating(
        [0.0; 3],
        [1.0, 0.0, 0.0],
        100.0,
        1000.0,
        only_first_layer,
        &table(),
    );
    let ids: Vec<u32> = path.hits.iter().map(|h| h.id).collect();
    assert_eq!(
        ids,
        [2],
        "the wall on another layer does not exist for this ray"
    );
    // A short ray that ends inside the wall pays only for the part it crossed.
    let path = w.raycast_penetrating(
        [0.0; 3],
        [1.0, 0.0, 0.0],
        5.1,
        1000.0,
        QueryFilter::default(),
        &table(),
    );
    assert_eq!(path.hits.len(), 1);
    assert!(close(path.hits[0].t_exit, 5.1));
    assert!(
        close(path.power_left, 1000.0 - 0.1 * 400.0),
        "{}",
        path.power_left
    );
}

#[test]
fn the_length_of_the_direction_does_not_change_the_cost() {
    let w = world(&[wall(1, 10.0, 0.25, CONCRETE)]);
    let slow = w.raycast_penetrating(
        [0.0; 3],
        [1.0, 0.0, 0.0],
        100.0,
        250.0,
        QueryFilter::default(),
        &table(),
    );
    let fast = w.raycast_penetrating(
        [0.0; 3],
        [4.0, 0.0, 0.0],
        25.0,
        250.0,
        QueryFilter::default(),
        &table(),
    );
    assert!(close(slow.power_left, fast.power_left));
    assert!(close(fast.hits[0].t_enter * 4.0, 10.0));
}

#[test]
fn an_invalid_ray_or_an_empty_world_gives_an_empty_path() {
    let w = world(&[wall(1, 10.0, 0.25, CONCRETE)]);
    for dir in [[Real::NAN, 0.0, 0.0], [0.0, 0.0, 0.0]] {
        let path =
            w.raycast_penetrating([0.0; 3], dir, 100.0, 50.0, QueryFilter::default(), &table());
        assert!(path.hits.is_empty() && path.went_through());
        assert_eq!(path.power_left, 50.0);
    }
    let empty = CollisionWorld::<3>::new(Broadphase::Bvh);
    let path = shoot(&empty, 10.0);
    assert!(path.hits.is_empty());
    assert_eq!(path.power_left, 10.0);
}

#[test]
fn the_same_path_with_a_fresh_structure_and_without_one() {
    let colliders: Vec<Collider<3>> = (0..40_u32)
        .map(|i| {
            let material = [CONCRETE, WOOD, GLASS][(i % 3) as usize];
            wall(i, 2.0 + real(i) * 1.5, 0.3, material)
        })
        .collect();
    let mut w = world(&colliders);
    let stale = shoot(&w, 400.0);
    w.step(&JobSystem::new(3).unwrap()).unwrap();
    let fresh = shoot(&w, 400.0);
    assert_eq!(stale, fresh);
    assert!(stale.hits.len() > 3);
}

#[test]
fn equal_distances_are_ordered_by_identifier() {
    // Two walls with their front faces at the same place: the lower id is reached first.
    let w = world(&[wall(7, 10.0, 0.1, WOOD), wall(3, 10.0, 0.1, WOOD)]);
    let path = shoot(&w, 1000.0);
    let ids: Vec<u32> = path.hits.iter().map(|h| h.id).collect();
    assert_eq!(ids, [3, 7]);
}

proptest! {
    #[test]
    fn power_never_grows_and_every_hit_is_ordered(
        walls in proptest::collection::vec((1.0..(30.0 as Real), 0.05..(1.0 as Real), 0_u32..5), 1..12),
        power in 0.0..(2000.0 as Real),
    ) {
        let colliders: Vec<Collider<3>> = walls
            .iter()
            .enumerate()
            .map(|(i, (x, t, m))| wall(i as u32, *x, *t, *m))
            .collect();
        let w = world(&colliders);
        let path = shoot(&w, power);
        let mut previous_t = 0.0;
        let mut previous_power = power;
        for hit in &path.hits {
            prop_assert!(hit.t_enter >= previous_t);
            prop_assert!(hit.power_out <= hit.power_in + tol(1e-9));
            prop_assert!((hit.power_in - previous_power).abs() < tol(1e-9));
            previous_t = hit.t_enter;
            previous_power = hit.power_out;
        }
        prop_assert!(path.power_left <= power + tol(1e-9));
        prop_assert!(path.power_left >= 0.0);
    }
}

#[test]
fn the_entry_cost_is_paid_before_the_depth_is_counted() {
    // Wood: 5 to enter and 100 per unit. With 8 the ray gets (8 - 5) / 100 inside.
    let w = world(&[wall(1, 10.0, 0.1, WOOD)]);
    let path = shoot(&w, 8.0);
    let Outcome::Stopped { depth } = path.hits[0].outcome else {
        panic!("expected the ray to stop")
    };
    assert!(close(depth, 0.03), "{depth}");
    // With less than the entry cost it stops at the surface.
    let path = shoot(&w, 3.0);
    assert_eq!(path.hits[0].outcome, Outcome::Stopped { depth: 0.0 });
}

#[test]
fn an_impenetrable_surface_stops_at_the_surface_whatever_else_it_says() {
    let odd = Surface {
        entry_loss: 0.0,
        loss_per_unit: 100.0,
        impenetrable: true,
    };
    let w = world(&[wall(1, 10.0, 0.5, 9)]);
    let table = SurfaceTable::new().with(9, odd);
    let path = w.raycast_penetrating(
        [0.0; 3],
        [1.0, 0.0, 0.0],
        100.0,
        1.0e9,
        QueryFilter::default(),
        &table,
    );
    assert_eq!(path.hits[0].outcome, Outcome::Stopped { depth: 0.0 });
}

#[test]
fn a_negative_or_missing_power_is_zero_even_with_nothing_in_the_way() {
    let empty = CollisionWorld::<3>::new(Broadphase::Bvh);
    for power in [-3.0, Real::NAN] {
        assert_eq!(shoot(&empty, power).power_left, 0.0, "{power}");
    }
}
