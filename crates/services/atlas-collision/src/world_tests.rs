//! Tests of `world`.

#![expect(clippy::float_cmp, reason = "the compared values are exact")]

use crate::test_real::tol;
use atlas_jobs::JobSystem;
use atlas_math::Real;
use atlas_spatial::BoxN;
use proptest::prelude::*;

use super::{CollisionWorld, QueryFilter, SensorEvent, SensorEventKind};
use crate::{contact, Broadphase, Collider, Shape};

pub(super) fn jobs() -> JobSystem {
    JobSystem::new(3).unwrap()
}

pub(super) fn ball(id: u32, x: Real, y: Real, r: Real) -> Collider<2> {
    Collider::new(id, Shape::ball(r), [x, y])
}

pub(super) fn world<const D: usize>(
    kind: Broadphase,
    colliders: &[Collider<D>],
) -> CollisionWorld<D> {
    let mut w = CollisionWorld::new(kind);
    for c in colliders {
        w.add(*c).unwrap();
    }
    w
}

#[test]
fn add_remove_move_and_lookup() {
    let mut w = CollisionWorld::new(Broadphase::Bvh);
    w.add(ball(10, 0.0, 0.0, 1.0)).unwrap();
    w.add(ball(20, 5.0, 0.0, 1.0)).unwrap();
    assert_eq!(w.len(), 2);
    assert_eq!(w.get(20).map(|c| c.position), Some([5.0, 0.0]));
    assert!(w.set_position(20, [6.0, 1.0]));
    assert_eq!(w.get(20).map(|c| c.position), Some([6.0, 1.0]));
    assert!(!w.set_position(99, [0.0, 0.0]));
    assert!(w.remove(10));
    assert!(!w.remove(10));
    assert!(w.get(10).is_none());
    assert_eq!(
        w.get(20).map(|c| c.id),
        Some(20),
        "the moved collider is still found by id"
    );
    assert_eq!(w.len(), 1);
}

#[test]
fn duplicate_ids_are_rejected_with_a_code() {
    let mut w = CollisionWorld::new(Broadphase::Bvh);
    w.add(ball(1, 0.0, 0.0, 1.0)).unwrap();
    let error = w.add(ball(1, 5.0, 5.0, 1.0)).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-COLL-0001");
    assert_eq!(w.len(), 1);
}

#[test]
fn overlapping_solid_colliders_produce_one_contact_from_the_lower_id() {
    for kind in [Broadphase::Bvh, Broadphase::Grid { cell_size: None }] {
        let mut w = world(
            kind,
            &[
                ball(7, 1.5, 0.0, 1.0),
                ball(3, 0.0, 0.0, 1.0),
                ball(9, 50.0, 0.0, 1.0),
            ],
        );
        w.step(&jobs()).unwrap();
        let pairs = w.contacts();
        assert_eq!(pairs.len(), 1, "{kind:?}");
        assert_eq!((pairs[0].a, pairs[0].b), (3, 7));
        assert_eq!(
            pairs[0].contact.normal,
            [1.0, 0.0],
            "from the lower id towards the higher"
        );
        assert!((pairs[0].contact.depth - 0.5).abs() < tol(1e-9));
    }
}

#[test]
fn moving_colliders_apart_clears_the_contact_on_the_next_step() {
    let mut w = world(
        Broadphase::Bvh,
        &[ball(1, 0.0, 0.0, 1.0), ball(2, 1.0, 0.0, 1.0)],
    );
    w.step(&jobs()).unwrap();
    assert_eq!(w.contacts().len(), 1);
    w.set_position(2, [10.0, 0.0]);
    w.step(&jobs()).unwrap();
    assert!(w.contacts().is_empty());
}

#[test]
fn layers_prevent_contacts() {
    let mut w = world(
        Broadphase::Bvh,
        &[
            ball(1, 0.0, 0.0, 1.0).layers(0b01).mask(0b01),
            ball(2, 0.5, 0.0, 1.0).layers(0b10).mask(0b10),
        ],
    );
    w.step(&jobs()).unwrap();
    assert!(w.contacts().is_empty());
}

#[test]
fn sensors_report_enter_and_exit_but_never_a_solid_contact() {
    let mut w = world(
        Broadphase::Bvh,
        &[ball(1, 0.0, 0.0, 2.0).sensor(), ball(2, 10.0, 0.0, 1.0)],
    );
    w.step(&jobs()).unwrap();
    assert!(w.take_events().is_empty());
    w.set_position(2, [1.0, 0.0]);
    w.step(&jobs()).unwrap();
    assert_eq!(
        w.take_events(),
        [SensorEvent {
            kind: SensorEventKind::Enter,
            sensor: 1,
            other: 2
        }]
    );
    assert!(w.contacts().is_empty(), "a sensor is not solid");
    w.step(&jobs()).unwrap();
    assert!(w.take_events().is_empty(), "still inside: no new event");
    w.set_position(2, [10.0, 0.0]);
    w.step(&jobs()).unwrap();
    assert_eq!(
        w.take_events(),
        [SensorEvent {
            kind: SensorEventKind::Exit,
            sensor: 1,
            other: 2
        }]
    );
}

#[test]
fn removing_an_overlapping_collider_reports_an_exit() {
    let mut w = world(
        Broadphase::Bvh,
        &[ball(1, 0.0, 0.0, 2.0).sensor(), ball(2, 1.0, 0.0, 1.0)],
    );
    w.step(&jobs()).unwrap();
    w.take_events();
    w.remove(2);
    w.step(&jobs()).unwrap();
    assert_eq!(
        w.take_events(),
        [SensorEvent {
            kind: SensorEventKind::Exit,
            sensor: 1,
            other: 2
        }]
    );
}

#[test]
fn two_sensors_see_each_other_and_events_come_sorted() {
    let mut w = world(
        Broadphase::Bvh,
        &[
            ball(5, 0.0, 0.0, 2.0).sensor(),
            ball(3, 1.0, 0.0, 2.0).sensor(),
            ball(4, 0.5, 0.0, 0.5),
        ],
    );
    w.step(&jobs()).unwrap();
    let events = w.take_events();
    let key = |e: &SensorEvent| (e.sensor, e.other);
    assert!(
        events.windows(2).all(|p| key(&p[0]) <= key(&p[1])),
        "{events:?}"
    );
    assert!(events.contains(&SensorEvent {
        kind: SensorEventKind::Enter,
        sensor: 3,
        other: 5
    }));
    assert!(events.contains(&SensorEvent {
        kind: SensorEventKind::Enter,
        sensor: 5,
        other: 3
    }));
    assert!(events.contains(&SensorEvent {
        kind: SensorEventKind::Enter,
        sensor: 5,
        other: 4
    }));
}

#[test]
fn raycasts_hit_the_nearest_exact_shape_and_honour_the_filter() {
    let mut w = world(
        Broadphase::Bvh,
        &[
            ball(1, 10.0, 0.0, 1.0),
            ball(2, 20.0, 0.0, 1.0).layers(0b10),
            ball(3, 5.0, 0.0, 0.5).sensor(),
        ],
    );
    w.step(&jobs()).unwrap();
    let hit = w
        .raycast([0.0, 0.0], [1.0, 0.0], 100.0, QueryFilter::default())
        .unwrap();
    assert_eq!(hit.id, 1, "the sensor in front is ignored by default");
    assert!((hit.t - 9.0).abs() < tol(1e-9));
    let with_sensors = w
        .raycast(
            [0.0, 0.0],
            [1.0, 0.0],
            100.0,
            QueryFilter {
                sensors: true,
                ..QueryFilter::default()
            },
        )
        .unwrap();
    assert_eq!(with_sensors.id, 3);
    let only_layer_two = w
        .raycast(
            [0.0, 0.0],
            [1.0, 0.0],
            100.0,
            QueryFilter {
                mask: 0b10,
                ..QueryFilter::default()
            },
        )
        .unwrap();
    assert_eq!(only_layer_two.id, 2);
    assert!(w
        .raycast([0.0, 5.0], [1.0, 0.0], 100.0, QueryFilter::default())
        .is_none());
    // A corner box: the exact shape, not its box, decides the hit.
    let mut corner = world(Broadphase::Bvh, &[ball(1, 0.0, 0.0, 1.0)]);
    corner.step(&jobs()).unwrap();
    assert!(corner
        .raycast([-5.0, 0.95], [1.0, 0.0], 100.0, QueryFilter::default())
        .is_some());
    assert!(
        corner
            .raycast([-5.0, 0.99], [1.0, 1.0], 100.0, QueryFilter::default())
            .is_none(),
        "inside the AABB corner, outside the ball"
    );
}

#[test]
fn overlap_queries_return_ids_in_order() {
    let mut w = world(
        Broadphase::Bvh,
        &[
            ball(30, 0.0, 0.0, 1.0),
            ball(10, 3.0, 0.0, 1.0),
            ball(20, 20.0, 0.0, 1.0),
        ],
    );
    w.step(&jobs()).unwrap();
    let mut out = Vec::new();
    w.overlap_ball([1.5, 0.0], 1.0, QueryFilter::default(), &mut out);
    assert_eq!(out, [10, 30]);
    out.clear();
    w.overlap_box(
        &BoxN::new([-1.0, -1.0], [1.0, 1.0]),
        QueryFilter::default(),
        &mut out,
    );
    assert_eq!(out, [30]);
}

#[test]
fn queries_stay_correct_after_changes_before_the_next_step() {
    let mut w = world(Broadphase::Bvh, &[ball(1, 0.0, 0.0, 1.0)]);
    w.step(&jobs()).unwrap();
    assert!(!w.is_stale());
    w.set_position(1, [50.0, 0.0]);
    assert!(w.is_stale());
    let mut out = Vec::new();
    w.overlap_ball([0.0, 0.0], 1.0, QueryFilter::default(), &mut out);
    assert!(
        out.is_empty(),
        "the stale structure must not answer for the old position"
    );
    w.overlap_ball([50.0, 0.0], 1.0, QueryFilter::default(), &mut out);
    assert_eq!(out, [1]);
    w.refresh(&jobs());
    assert!(!w.is_stale());
}

pub(super) fn scene3() -> impl Strategy<Value = Vec<Collider<3>>> {
    proptest::collection::vec(
        (
            proptest::array::uniform3(-20.0..(20.0 as Real)),
            prop_oneof![
                (0.3..(3.0 as Real)).prop_map(Shape::ball),
                proptest::array::uniform3(0.3..(3.0 as Real)).prop_map(Shape::cuboid)
            ],
            (1_u32..8, 1_u32..8, any::<bool>()),
        ),
        0..60,
    )
    .prop_map(|items| {
        items
            .into_iter()
            .enumerate()
            .map(|(i, (position, shape, (layers, mask, sensor)))| {
                let c = Collider::new(u32::try_from(i * 2 + 1).unwrap(), shape, position)
                    .layers(layers)
                    .mask(mask);
                if sensor && i % 4 == 0 {
                    c.sensor()
                } else {
                    c
                }
            })
            .collect()
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn the_step_matches_all_pairs_brute_force_for_any_broadphase_and_thread_count(
        colliders in scene3(), threads in 1_usize..5,
    ) {
        let jobs = JobSystem::new(threads).unwrap();
        let mut expected = Vec::new();
        let mut by_id = colliders.clone();
        by_id.sort_by_key(|c| c.id);
        for (i, a) in by_id.iter().enumerate() {
            for b in &by_id[i + 1..] {
                if a.interacts_with(b) && !a.sensor && !b.sensor {
                    if let Some(c) = contact(&a.shape, a.position, &b.shape, b.position) {
                        expected.push((a.id, b.id, c));
                    }
                }
            }
        }
        for kind in [Broadphase::Bvh, Broadphase::Grid { cell_size: None }] {
            let mut w = CollisionWorld::new(kind);
            for c in &colliders {
                w.add(*c).unwrap();
            }
            w.step(&jobs).unwrap();
            let got: Vec<_> = w.contacts().iter().map(|p| (p.a, p.b, p.contact)).collect();
            prop_assert_eq!(&got, &expected, "{:?}", kind);
        }
    }

    #[test]
    fn queries_match_brute_force_fresh_and_stale(
        colliders in scene3(),
        origin in proptest::array::uniform3(-25.0..(25.0 as Real)),
        dir in proptest::array::uniform3(-1.0..(1.0 as Real)),
        center in proptest::array::uniform3(-25.0..(25.0 as Real)),
        radius in 0.1..(12.0 as Real),
    ) {
        let jobs = JobSystem::new(2).unwrap();
        let mut w = CollisionWorld::new(Broadphase::Bvh);
        for c in &colliders {
            w.add(*c).unwrap();
        }
        let filter = QueryFilter::default();
        let stale_ray = w.raycast(origin, dir, 60.0, filter);
        let mut stale_overlap = Vec::new();
        w.overlap_ball(center, radius, filter, &mut stale_overlap);
        w.step(&jobs).unwrap();
        let fresh_ray = w.raycast(origin, dir, 60.0, filter);
        let mut fresh_overlap = Vec::new();
        w.overlap_ball(center, radius, filter, &mut fresh_overlap);
        prop_assert_eq!(stale_ray.map(|h| (h.id, h.t.to_bits())), fresh_ray.map(|h| (h.id, h.t.to_bits())));
        prop_assert_eq!(&stale_overlap, &fresh_overlap);
        let expected: Vec<u32> = {
            let mut ids: Vec<u32> = colliders
                .iter()
                .filter(|c| !c.sensor && c.layers & filter.mask != 0)
                .filter(|c| Shape::ball(radius).aabb(center).intersects(&c.shape.aabb(c.position)))
                .filter(|c| crate::contact(&Shape::ball(radius), center, &c.shape, c.position).is_some() || c.shape.contains_point(c.position, center))
                .map(|c| c.id)
                .collect();
            ids.sort_unstable();
            ids
        };
        // Exact limits (touching) may or may not count; queries include the border.
        for id in &expected {
            prop_assert!(fresh_overlap.contains(id), "missing {id}");
        }
    }
}
