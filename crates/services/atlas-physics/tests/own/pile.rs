//! The scene of the pile bench, on our backend and on Rapier.

use atlas_math::Real;
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{BodyId, BodyState, PhysicsBackend, PhysicsSettings};

use crate::common::{run, world};
use crate::pile_scene::{descs, LAYERS};

/// The pile of the bench with 5 x 5 columns, after `steps`: the cubes, without the ground.
fn piled(world: &mut dyn PhysicsBackend, steps: u32) -> Vec<BodyState> {
    let bodies: Vec<BodyId> = descs(5, 5, false)
        .iter()
        .map(|desc| world.add_body(desc).unwrap())
        .collect();
    run(world, steps);
    let cubes = bodies.iter().skip(1);
    cubes.map(|body| world.body(*body).unwrap()).collect()
}

fn both(steps: u32) -> [Vec<BodyState>; 2] {
    let mut rapier = RapierBackend::new(PhysicsSettings::default()).unwrap();
    [piled(&mut world(), steps), piled(&mut rapier, steps)]
}

/// The bench compares like with like: the same cubes, that end at rest in the same places.
#[test]
fn both_backends_run_the_same_pile() {
    let [ours, theirs] = both(300);
    assert_eq!(ours.len(), 25 * usize::from(LAYERS));
    assert_eq!(ours.len(), theirs.len());
    let (mut far, mut fast): (Real, Real) = (0.0, 0.0);
    for (a, b) in ours.iter().zip(&theirs) {
        assert!((a.mass / b.mass - 1.0).abs() < 1e-5, "{a:?} {b:?}");
        far = far.max(a.position.distance(b.position));
        fast = fast.max(a.linear_velocity.length().max(b.linear_velocity.length()));
    }
    assert!(far < 0.02, "a cube ends {far} m from its twin");
    assert!(fast < 0.01, "a cube still moves at {fast} m/s");
}

/// A sleeping pile costs nothing, so a bench of one would compare nothing.
#[test]
fn the_awake_pile_never_sleeps() {
    for states in both(240) {
        assert!(!states.is_empty());
        assert!(states.iter().all(|state| !state.sleeping));
    }
}
