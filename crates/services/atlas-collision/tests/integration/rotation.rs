//! World tests with rotated boxes and capsules: the step against all pairs, determinism across
//! thread counts, rotation seen by the pair cache, and rewinding rotated colliders.
#![expect(
    clippy::unwrap_used,
    reason = "a test may unwrap; benchmarks and test files are not public API"
)]

use crate::real;
use atlas_collision::{
    contact_posed, Broadphase, Collider, CollisionSettings, CollisionWorld, QueryFilter, Response,
    ResponseMatrix, Rotation, Shape,
};
use atlas_jobs::JobSystem;
use atlas_math::Real;
use atlas_spatial::BoxN;

fn hash(i: u64, salt: u64) -> u64 {
    let mut x = i.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ salt.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 31;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 29)
}

fn unit(h: u64, shift: u32) -> Real {
    real(((h >> shift) & 0xFFFF) as u32) / 65535.0
}

fn rotation(i: u64, step: u64) -> Rotation<3> {
    let h = hash(i, 77 + step);
    Rotation::from_quaternion([
        unit(h, 0) - 0.5,
        unit(h, 16) - 0.5,
        unit(h, 32) - 0.5,
        unit(h, 48) - 0.4,
    ])
}

fn shape(i: u64) -> Shape<3> {
    let h = hash(i, 5);
    match i % 3 {
        0 => Shape::ball(0.3 + 0.4 * unit(h, 0)),
        1 => Shape::cuboid([
            0.2 + 0.5 * unit(h, 0),
            0.2 + 0.5 * unit(h, 16),
            0.2 + 0.5 * unit(h, 32),
        ]),
        _ => Shape::capsule(0.6 * unit(h, 0), 0.2 + 0.3 * unit(h, 16)),
    }
}

fn place(i: u64, step: u64) -> [Real; 3] {
    let h = hash(i, 11);
    let drift = 0.05 * real(u32::try_from(step).unwrap_or(0));
    [
        8.0 * unit(h, 0) + drift,
        8.0 * unit(h, 16),
        8.0 * unit(h, 32) - drift,
    ]
}

/// A crowded scene of balls, rotated boxes and rotated capsules on three layers, a few of them
/// sensors and fixed.
fn scene(settings: &CollisionSettings, n: u64) -> CollisionWorld<3> {
    let mut world = CollisionWorld::with_settings(settings);
    for i in 0..n {
        let mut c = Collider::new(u32::try_from(i).unwrap_or(0), shape(i), place(i, 0))
            .rotated(rotation(i, 0))
            .layers(1 << (i % 3));
        if i % 17 == 0 {
            c = c.sensor();
        }
        if i % 13 == 0 {
            c = c.fixed();
        }
        world.add(c).unwrap();
    }
    world
}

fn matrix() -> ResponseMatrix {
    let mut m = ResponseMatrix::new();
    m.set(0, 1, Response::Sense);
    m.set(2, 2, Response::Ignore);
    m
}

/// Everything a run produces, as exact bits.
type Trace = Vec<Vec<u64>>;

/// The exact bits of a scalar of either precision, widened to `f64` first.
fn bits(x: impl Into<f64>) -> u64 {
    let wide: f64 = x.into();
    wide.to_bits()
}

fn run(threads: usize, kind: Broadphase) -> Trace {
    let jobs = JobSystem::new(threads).unwrap();
    let settings = CollisionSettings {
        broadphase: kind,
        response: matrix(),
        history_capacity: 4,
        ..CollisionSettings::default()
    };
    let n = 300;
    let mut world = scene(&settings, n);
    let mut trace = Trace::new();
    let rays: Vec<([Real; 3], [Real; 3])> = (0..500)
        .map(|i| {
            let h = hash(i, 99);
            (
                [-1.0, 8.0 * unit(h, 0), 8.0 * unit(h, 16)],
                [1.0, unit(h, 32) - 0.5, unit(h, 48) - 0.5],
            )
        })
        .collect();
    for step in 0..6_u64 {
        for i in 0..n {
            if i % 13 != 0 {
                let id = u32::try_from(i).unwrap_or(0);
                world.set_position(id, place(i, step));
                if step % 2 == 1 {
                    world.set_rotation(id, rotation(i, step));
                }
            }
        }
        world.step(&jobs).unwrap();
        world.record_history(step);
        let mut row = Vec::new();
        for c in world.contacts() {
            row.extend([u64::from(c.a), u64::from(c.b), bits(c.contact.depth)]);
            row.extend(c.contact.normal.iter().map(|x| bits(*x)));
            row.extend(c.contact.point.iter().map(|x| bits(*x)));
        }
        for e in world.take_events() {
            row.extend([
                u64::from(e.sensor),
                u64::from(e.other),
                u64::from(e.kind == atlas_collision::SensorEventKind::Enter),
            ]);
        }
        for hit in world.raycast_batch(&jobs, &rays, 20.0, QueryFilter::default()) {
            row.extend(hit.map_or([u64::MAX, 0], |h| [u64::from(h.id), bits(h.t)]));
        }
        let mut found = Vec::new();
        world.overlap_box(
            &BoxN::from_center_half([4.0; 3], [1.5; 3]),
            QueryFilter::default(),
            &mut found,
        );
        world.overlap_ball([2.0, 5.0, 3.0], 1.7, QueryFilter::default(), &mut found);
        row.extend(found.iter().map(|x| u64::from(*x)));
        let swept = world.shape_cast_ball(
            [-1.0, 4.0, 4.0],
            [1.0, 0.1, 0.0],
            0.4,
            20.0,
            QueryFilter::default(),
        );
        row.extend(swept.map_or([u64::MAX, 0], |h| [u64::from(h.id), bits(h.t)]));
        trace.push(row);
    }
    trace
}

#[test]
fn queries_are_identical_at_1_2_4_8_threads() {
    for kind in [Broadphase::Bvh, Broadphase::Grid { cell_size: None }] {
        let one = run(1, kind);
        assert!(
            one.iter().all(|row| row.len() > 1100),
            "the scene has contacts and hits"
        );
        for threads in [2, 4, 8] {
            assert_eq!(run(threads, kind), one, "{threads} threads, {kind:?}");
        }
    }
}

#[test]
fn step_matches_all_pairs_with_rotated_boxes_and_capsules() {
    let jobs = JobSystem::new(3).unwrap();
    for kind in [Broadphase::Bvh, Broadphase::Grid { cell_size: None }] {
        let settings = CollisionSettings {
            broadphase: kind,
            ..CollisionSettings::default()
        };
        let mut world = scene(&settings, 250);
        world.step(&jobs).unwrap();
        let all: Vec<Collider<3>> = (0..250).filter_map(|id| world.get(id).copied()).collect();
        let mut expected = Vec::new();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                if a.sensor || b.sensor || (a.fixed && b.fixed) || !a.interacts_with(b) {
                    continue;
                }
                if let Some(c) = contact_posed(
                    &a.shape,
                    a.position,
                    &a.rotation,
                    &b.shape,
                    b.position,
                    &b.rotation,
                ) {
                    expected.push((a.id, b.id, c));
                }
            }
        }
        let got: Vec<_> = world
            .contacts()
            .iter()
            .map(|c| (c.a, c.b, c.contact))
            .collect();
        assert!(expected.len() > 50, "a crowded scene: {}", expected.len());
        assert_eq!(got, expected, "{kind:?}");
    }
}

#[test]
fn rotating_in_place_is_seen_by_the_pair_cache() {
    let jobs = JobSystem::new(2).unwrap();
    let mut world = CollisionWorld::<2>::new(Broadphase::Bvh);
    // A long plank lying flat and a ball above its end, out of reach.
    world
        .add(Collider::new(1, Shape::cuboid([3.0, 0.2]), [0.0, 0.0]))
        .unwrap();
    world
        .add(Collider::new(2, Shape::ball(0.5), [0.0, 2.0]))
        .unwrap();
    for _ in 0..3 {
        world.step(&jobs).unwrap();
        assert!(world.contacts().is_empty());
    }
    // Standing the plank up, without moving its centre, makes it reach the ball.
    assert!(world.set_rotation(1, Rotation::from_angle(std::f64::consts::FRAC_PI_2 as Real)));
    world.step(&jobs).unwrap();
    assert_eq!(
        world.contacts().len(),
        1,
        "the cached pairs must not hide the new contact"
    );
    assert!(
        !world.set_rotation(9, Rotation::identity()),
        "no such collider"
    );
    assert!(
        !world.set_rotation(1, Rotation::from_matrix([[2.0, 0.0], [0.0, 1.0]])),
        "not a rotation"
    );
    let error = world
        .add(
            Collider::new(3, Shape::ball(1.0), [0.0, 0.0])
                .rotated(Rotation::from_matrix([[1.0, 1.0], [0.0, 1.0]])),
        )
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-COLL-0005");
}

#[test]
fn rewind_restores_rotated_colliders() {
    let jobs = JobSystem::new(2).unwrap();
    let mut world = CollisionWorld::<3>::new(Broadphase::Bvh);
    world.set_history_capacity(8);
    let lying = Rotation::from_axis_angle([0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2 as Real);
    world
        .add(Collider::new(1, Shape::capsule(2.0, 0.5), [0.0; 3]).rotated(lying))
        .unwrap();
    world
        .add(Collider::new(
            2,
            Shape::cuboid([3.0, 0.2, 0.2]),
            [0.0, -5.0, 0.0],
        ))
        .unwrap();
    world.step(&jobs).unwrap();
    world.record_history(10);
    // Then the capsule stands up and the box turns.
    world.set_rotation(1, Rotation::identity());
    world.set_rotation(2, lying);
    world.step(&jobs).unwrap();
    world.record_history(11);
    let ray = |w: &CollisionWorld<3>| {
        w.raycast(
            [-10.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            100.0,
            QueryFilter::default(),
        )
    };
    let now = ray(&world).unwrap();
    assert!((now.t - 9.5).abs() < 1e-9, "standing: the side at x = -0.5");
    let mut past = world.rewound(10).unwrap();
    assert_eq!(past.get(1).unwrap().rotation, lying);
    assert_eq!(past.get(2).unwrap().rotation, Rotation::identity());
    let then = ray(&past).unwrap();
    assert!(
        (then.t - 7.5).abs() < 1e-9,
        "lying: the cap at x = -2.5, {then:?}"
    );
    past.refresh(&jobs);
    assert_eq!(
        ray(&past),
        Some(then),
        "the same answer with a fresh structure"
    );
    // A box query near where the box stood up later sees only the present.
    let mut found = Vec::new();
    world.overlap_box(
        &BoxN::from_center_half([0.0, -3.5, 0.0], [0.1; 3]),
        QueryFilter::default(),
        &mut found,
    );
    assert_eq!(found, vec![2]);
    found.clear();
    past.overlap_box(
        &BoxN::from_center_half([0.0, -3.5, 0.0], [0.1; 3]),
        QueryFilter::default(),
        &mut found,
    );
    assert!(found.is_empty());
}
