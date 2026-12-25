//! The hash of the simulated state.

use atlas_math::{StateHasher, Vec3};

use super::bodies::Bodies;

fn put(hasher: &mut StateHasher, x: impl Into<f64>) {
    hasher.write_f64(x.into());
}

fn put3(hasher: &mut StateHasher, v: Vec3) {
    for x in v.to_array() {
        put(hasher, x);
    }
}

/// The tick and the id, pose and velocities of every body, in the order of their slots, then
/// what the grid of places holds back of the dynamic ones.
pub(super) fn of(bodies: &Bodies, tick: u64) -> u64 {
    let mut hasher = StateHasher::new();
    hasher.write_u64(tick);
    hasher.write_u64(bodies.len() as u64);
    for (id, state) in bodies.states() {
        hasher.write_u64(id.raw());
        put3(&mut hasher, state.position);
        for x in state.rotation.to_array() {
            put(&mut hasher, x);
        }
        put3(&mut hasher, state.linear_velocity);
        put3(&mut hasher, state.angular_velocity);
    }
    for rest in bodies.rests() {
        put3(&mut hasher, rest);
    }
    hasher.finish()
}
