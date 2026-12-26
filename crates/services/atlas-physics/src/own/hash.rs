//! The hash of the simulated state, and that of a stage of a step.

use atlas_math::{StateHasher, Vec3};

use super::bodies::Bodies;
use super::contacts::Contact;

fn put(hasher: &mut StateHasher, x: impl Into<f64>) {
    hasher.write_f64(x.into());
}

fn put3(hasher: &mut StateHasher, v: Vec3) {
    for x in v.to_array() {
        put(hasher, x);
    }
}

/// The tick and the id, pose and velocities of every body, in the order of their slots, then
/// what the grid of places holds back of the dynamic ones, and who sleeps.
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
    // Nothing while all are awake.
    for slot in bodies.sleepers() {
        hasher.write_u32(slot);
    }
    hasher.finish()
}

fn put_contact(hasher: &mut StateHasher, contact: &Contact) {
    for name in contact.names {
        hasher.write_u32(name.collider);
        hasher.write_u32(name.part);
    }
    hasher.write_u8(contact.link.colour.unwrap_or(u8::MAX));
    for v in [contact.normal, contact.surface, contact.grip] {
        put3(hasher, v);
    }
    let [round_a, round_b] = contact.round;
    let (friction, restitution) = (contact.friction, contact.restitution);
    for x in [
        round_a,
        round_b,
        friction,
        restitution,
        contact.hertz,
        contact.twist,
    ] {
        put(hasher, x);
    }
    for point in contact.points() {
        put3(hasher, point.arm_a);
        put3(hasher, point.arm_b);
        put(hasher, point.separation);
        put(hasher, point.push);
    }
}

/// What the next stage of a step starts from: the state, the loads, how long the bodies have been
/// still, and the contacts, those of the sleepers too.
pub(super) fn of_stage<'a>(
    bodies: &Bodies,
    contacts: impl Iterator<Item = &'a Contact>,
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
        for v in [load.acceleration, load.force, load.torque] {
            put3(&mut hasher, v);
        }
        for (drag, push) in [
            (load.drag, load.drag_push),
            (load.angular_drag, load.angular_push),
        ] {
            put(&mut hasher, drag);
            put3(&mut hasher, push);
        }
    }
    for contact in contacts {
        put_contact(&mut hasher, contact);
    }
    hasher.finish()
}
