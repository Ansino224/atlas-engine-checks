//! The hash of the simulated state, and that of a stage of a step.

use atlas_math::StateHasher;

use super::bodies::Bodies;
use super::contacts::Contact;
use super::space::{Load, Numbers, Space};

fn put(hasher: &mut StateHasher, x: impl Into<f64>) {
    hasher.write_f64(x.into());
}

fn put_all(hasher: &mut StateHasher, numbers: impl Numbers) {
    numbers.each(|x| put(hasher, x));
}

/// The tick and the id, pose and velocities of every body, in the order of their slots, then
/// what the grid of places holds back of the dynamic ones, and who sleeps.
pub(super) fn of<S: Space>(bodies: &Bodies<S>, tick: u64) -> u64 {
    let mut hasher = StateHasher::new();
    hasher.write_u64(tick);
    hasher.write_u64(bodies.len() as u64);
    for (id, state) in bodies.states() {
        hasher.write_u64(id.raw());
        put_all(&mut hasher, state.position);
        put_all(&mut hasher, state.rotation);
        put_all(&mut hasher, state.linear_velocity);
        put_all(&mut hasher, state.angular_velocity);
    }
    for rest in bodies.rests() {
        put_all(&mut hasher, rest);
    }
    // Nothing while all are awake.
    for slot in bodies.sleepers() {
        hasher.write_u32(slot);
    }
    hasher.finish()
}

fn put_contact<S: Space>(hasher: &mut StateHasher, contact: &Contact<S>) {
    for name in contact.names {
        hasher.write_u32(name.collider);
        hasher.write_u32(name.part);
    }
    hasher.write_u8(contact.link.colour.unwrap_or(u8::MAX));
    put_all(hasher, contact.normal);
    put_all(hasher, contact.surface);
    put_all(hasher, contact.grip);
    let [round_a, round_b] = contact.round;
    let (friction, restitution) = (contact.friction, contact.restitution);
    for x in [round_a, round_b, friction, restitution, contact.hertz] {
        put(hasher, x);
    }
    put_all(hasher, contact.twist);
    for point in contact.points() {
        put_all(hasher, point.arm_a);
        put_all(hasher, point.arm_b);
        put(hasher, point.separation);
        put(hasher, point.push);
    }
}

/// What the next stage of a step starts from: the state, the loads, how long the bodies have been
/// still, and the contacts, those of the sleepers too.
pub(super) fn of_stage<'a, S: Space>(
    bodies: &Bodies<S>,
    contacts: impl Iterator<Item = &'a Contact<S>>,
    tick: u64,
) -> u64 {
    let mut hasher = StateHasher::new();
    hasher.write_u64(of(bodies, tick));
    let (awake, asleep) = (&bodies.dynamic, &bodies.asleep);
    for still in awake.still.iter().flatten() {
        hasher.write_u32(*still);
    }
    for load in [&awake.loads, &asleep.loads, &asleep.held]
        .into_iter()
        .flatten()
    {
        let load = load.acting();
        put_all(&mut hasher, load.acceleration);
        put_all(&mut hasher, load.force);
        put_all(&mut hasher, load.torque);
        put(&mut hasher, load.drag);
        put_all(&mut hasher, load.drag_push);
        put(&mut hasher, load.angular_drag);
        put_all(&mut hasher, load.angular_push);
    }
    for contact in contacts {
        put_contact(&mut hasher, contact);
    }
    hasher.finish()
}
