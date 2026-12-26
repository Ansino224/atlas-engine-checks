//! Tests of `broadphase`.

use crate::test_real::tol;
use atlas_jobs::JobSystem;
use atlas_math::Real;
use proptest::prelude::*;

use super::{brute_force_pairs, candidate_pairs, Broadphase};
use crate::{Collider, Shape};

fn ball(id: u32, x: Real, y: Real, r: Real) -> Collider<2> {
    Collider::new(id, Shape::ball(r), [x, y])
}

fn ids(pairs: &[(u32, u32)], colliders: &[Collider<2>]) -> Vec<(u32, u32)> {
    pairs
        .iter()
        .map(|&(a, b)| (colliders[a as usize].id, colliders[b as usize].id))
        .collect()
}

fn kinds() -> [Broadphase; 3] {
    [
        Broadphase::Bvh,
        Broadphase::Grid { cell_size: None },
        Broadphase::Grid {
            cell_size: Some(3.0),
        },
    ]
}

#[test]
fn overlapping_boxes_become_pairs_ordered_by_id() {
    // Ids deliberately unordered: the pair is always (lower, higher).
    let colliders = vec![
        ball(9, 0.0, 0.0, 1.0),
        ball(2, 1.5, 0.0, 1.0),
        ball(5, 10.0, 0.0, 1.0),
        ball(7, 11.0, 0.5, 1.0),
    ];
    let jobs = JobSystem::new(2).unwrap();
    for kind in kinds() {
        let pairs = candidate_pairs(&jobs, &colliders, kind);
        assert_eq!(ids(&pairs, &colliders), [(2, 9), (5, 7)], "{kind:?}");
    }
}

#[test]
fn touching_boxes_are_candidates_and_distant_ones_are_not() {
    let colliders = vec![
        ball(1, 0.0, 0.0, 1.0),
        ball(2, 2.0, 0.0, 1.0),
        ball(3, 4.5, 0.0, 1.0),
    ];
    let jobs = JobSystem::new(1).unwrap();
    for kind in kinds() {
        let pairs = candidate_pairs(&jobs, &colliders, kind);
        assert_eq!(ids(&pairs, &colliders), [(1, 2)], "{kind:?}");
    }
}

#[test]
fn layers_and_masks_filter_pairs_before_the_narrow_phase() {
    let colliders = vec![
        ball(1, 0.0, 0.0, 1.0).layers(0b01).mask(0b10),
        ball(2, 0.5, 0.0, 1.0).layers(0b10).mask(0b01),
        ball(3, 0.0, 0.5, 1.0).layers(0b01).mask(0b01),
    ];
    let jobs = JobSystem::new(1).unwrap();
    for kind in kinds() {
        let pairs = candidate_pairs(&jobs, &colliders, kind);
        assert_eq!(ids(&pairs, &colliders), [(1, 2)], "{kind:?}");
    }
}

#[test]
fn empty_and_single_worlds_have_no_pairs() {
    let jobs = JobSystem::new(1).unwrap();
    for kind in kinds() {
        assert!(candidate_pairs(&jobs, &[] as &[Collider<2>], kind).is_empty());
        assert!(candidate_pairs(&jobs, &[ball(1, 0.0, 0.0, 1.0)], kind).is_empty());
    }
}

#[test]
fn mixed_sizes_are_found_by_the_grid_even_with_a_tiny_cell() {
    let colliders = vec![
        ball(1, 0.0, 0.0, 0.1),
        Collider::new(2, Shape::cuboid([20.0, 20.0]), [15.0, 0.0]),
        ball(3, 100.0, 100.0, 0.1),
    ];
    let jobs = JobSystem::new(2).unwrap();
    let pairs = candidate_pairs(
        &jobs,
        &colliders,
        Broadphase::Grid {
            cell_size: Some(0.5),
        },
    );
    assert_eq!(ids(&pairs, &colliders), [(1, 2)]);
}

fn colliders_strategy() -> impl Strategy<Value = Vec<Collider<3>>> {
    proptest::collection::vec(
        (
            proptest::array::uniform3(-30.0..(30.0 as Real)),
            prop_oneof![
                (0.2..(4.0 as Real)).prop_map(Shape::ball),
                proptest::array::uniform3(0.2..(4.0 as Real)).prop_map(Shape::cuboid)
            ],
            (1_u32..8, 1_u32..8),
        ),
        0..80,
    )
    .prop_map(|items| {
        items
            .into_iter()
            .enumerate()
            .map(|(i, (position, shape, (layers, mask)))| {
                Collider::new(u32::try_from(i * 3 + 1).unwrap(), shape, position)
                    .layers(layers)
                    .mask(mask)
            })
            .collect()
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn every_strategy_matches_brute_force_with_any_thread_count(colliders in colliders_strategy(), threads in 1_usize..5) {
        let jobs = JobSystem::new(threads).unwrap();
        let expected = brute_force_pairs(&colliders);
        for kind in [Broadphase::Bvh, Broadphase::Grid { cell_size: None }, Broadphase::Grid { cell_size: Some(2.5) }] {
            let got = candidate_pairs(&jobs, &colliders, kind);
            prop_assert_eq!(&got, &expected, "{:?}", kind);
        }
    }
}

fn mixed_strategy() -> impl Strategy<Value = Vec<Collider<3>>> {
    (
        colliders_strategy(),
        proptest::collection::vec(any::<bool>(), 80),
    )
        .prop_map(|(colliders, flags)| {
            colliders
                .into_iter()
                .zip(flags)
                .map(|(c, fixed)| if fixed { c.fixed() } else { c })
                .collect()
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Fixed colliders see the moving ones but never each other; everything else is unchanged.
    #[test]
    fn fixed_colliders_pair_only_with_moving_ones(colliders in mixed_strategy(), threads in 1_usize..5) {
        let jobs = JobSystem::new(threads).unwrap();
        let free: Vec<Collider<3>> = colliders.iter().map(|c| Collider { fixed: false, ..*c }).collect();
        let expected: Vec<(u32, u32)> = brute_force_pairs(&free)
            .into_iter()
            .filter(|&(a, b)| !(colliders[a as usize].fixed && colliders[b as usize].fixed))
            .collect();
        for kind in [Broadphase::Bvh, Broadphase::Grid { cell_size: None }, Broadphase::Grid { cell_size: Some(2.5) }] {
            let got = candidate_pairs(&jobs, &colliders, kind);
            prop_assert_eq!(&got, &expected, "{:?}", kind);
        }
    }
}

#[test]
fn the_margin_also_reaches_pairs_that_are_only_close_when_fixed_colliders_are_present() {
    use super::{candidate_pairs_in, BroadphaseScratch, MAX_MARGIN};
    let jobs = JobSystem::new(2).unwrap();
    // Two moving balls of radius 1 with a gap of 0.5 between them, and a fixed wall far away.
    let colliders = [
        ball(1, 0.0, 0.0, 1.0),
        ball(2, 2.5, 0.0, 1.0),
        ball(3, 50.0, 0.0, 1.0).fixed(),
    ];
    for kind in kinds() {
        let (without, _) = candidate_pairs_in(
            &jobs,
            &colliders,
            kind,
            &mut BroadphaseScratch::new(),
            (0.0, MAX_MARGIN),
        );
        assert!(without.is_empty(), "{kind:?}: no pair without a margin");
        let (with, used) = candidate_pairs_in(
            &jobs,
            &colliders,
            kind,
            &mut BroadphaseScratch::new(),
            (0.4, MAX_MARGIN),
        );
        assert!((used - 0.4).abs() < tol(1e-12), "{kind:?}: margin {used}");
        assert_eq!(
            ids(&with, &colliders),
            [(1, 2)],
            "{kind:?}: the margin should bring the close pair in"
        );
    }
}
