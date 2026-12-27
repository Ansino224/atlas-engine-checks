//! A saved state in bytes (SV-4): a world made from the bytes of another steps on bit for bit
//! as the world that saved, contacts, sleep, warm starts and joints included; bytes that are cut,
//! changed or written by another release are refused and change nothing.

use atlas_math::{Pcg32, Quat, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{BodyId, JointDesc, JointKind, PhysicsBackend, PhysicsState};

use crate::common::{pyramid, run, world};

/// The input of tick `tick`: a sideways kick to one body every 15 ticks.
fn input(world: &mut dyn PhysicsBackend, bodies: &[BodyId], tick: u64) {
    if tick % 15 == 7 {
        let body = bodies[(tick as usize / 15) % bodies.len()];
        world
            .apply_impulse_at_point(body, Vec3::new(400.0, 0.0, 150.0), Vec3::new(0.0, 0.4, 0.0))
            .unwrap();
    }
}

/// A new world holding the state `bytes` hold.
fn from_bytes(bytes: &[u8]) -> RapierBackend {
    let mut loaded = world();
    let state = loaded.decode_state(bytes).unwrap();
    loaded.restore_state(&state).unwrap();
    loaded
}

#[test]
fn a_state_in_bytes_steps_on_bit_for_bit_in_a_new_world() {
    // Save in the fall, while the pile settles, and once it is asleep.
    for save_at in [5_u64, 40, 90, 400] {
        let mut world = world();
        let bodies = pyramid(&mut world, 5);
        // Joints made by code are part of the state too: one of each kind of solver.
        for (a, b, multibody) in [(0, 5, false), (1, 6, true)] {
            let joint = JointDesc {
                body_a: bodies[a],
                body_b: bodies[b],
                anchor_a: Vec3::new(0.0, 0.5, 0.0),
                anchor_b: Vec3::new(0.0, -0.5, 0.0),
                rotation: Quat::IDENTITY,
                contacts: true,
                kind: JointKind::Spherical,
                multibody,
            };
            world.add_joint(&joint).unwrap();
        }
        for tick in 0..save_at {
            input(&mut world, &bodies, tick);
            world.step().unwrap();
        }
        let bytes = world.encode_state(&world.save_state().unwrap()).unwrap();
        let mut loaded = from_bytes(&bytes);
        assert_eq!(loaded.tick(), save_at);
        assert_eq!(loaded.state_hash(), world.state_hash(), "save at {save_at}");
        for tick in save_at..save_at + 150 {
            input(&mut world, &bodies, tick);
            input(&mut loaded, &bodies, tick);
            world.step().unwrap();
            loaded.step().unwrap();
            assert_eq!(
                loaded.state_hash(),
                world.state_hash(),
                "save at {save_at}, tick {tick}"
            );
            assert_eq!(
                loaded.contact_events(),
                world.contact_events(),
                "save at {save_at}, tick {tick}"
            );
        }
        // The next save of both is the same bytes.
        let again = |w: &RapierBackend| w.encode_state(&w.save_state().unwrap()).unwrap();
        assert!(again(&loaded) == again(&world), "save at {save_at}");
    }
}

#[test]
fn a_pile_asleep_in_bytes_stays_asleep() {
    let mut world = world();
    let bodies = pyramid(&mut world, 4);
    run(&mut world, 600);
    assert!(bodies.iter().all(|b| world.body(*b).unwrap().sleeping));
    let bytes = world.encode_state(&world.save_state().unwrap()).unwrap();
    let mut loaded = from_bytes(&bytes);
    for _ in 0..30 {
        world.step().unwrap();
        loaded.step().unwrap();
        for body in &bodies {
            assert!(loaded.body(*body).unwrap().sleeping);
        }
        assert_eq!(loaded.state_hash(), world.state_hash());
    }
}

/// The bytes of a settling pile, and the world they came from.
fn saved_pile() -> (RapierBackend, Vec<u8>) {
    let mut world = world();
    pyramid(&mut world, 3);
    run(&mut world, 20);
    let bytes = world.encode_state(&world.save_state().unwrap()).unwrap();
    (world, bytes)
}

fn code(result: atlas_core::Result<PhysicsState>) -> String {
    result.unwrap_err().code().to_string()
}

#[test]
fn bytes_cut_changed_or_foreign_are_refused_and_change_nothing() {
    let (mut world, bytes) = saved_pile();
    run(&mut world, 5);
    let before = world.state_hash();
    // Cut anywhere: damaged.
    for end in [0, 7, 8, 13, 20, 40, bytes.len() / 2, bytes.len() - 1] {
        let error = code(world.decode_state(&bytes[..end]));
        let expected = if end < 8 {
            "ATL-PHYS-0004"
        } else {
            "ATL-PHYS-0019"
        };
        assert_eq!(error, expected, "cut at {end}");
    }
    // A changed byte of the payload: its hash differs.
    let mut changed = bytes.clone();
    let last = changed.len() - 1;
    changed[last] ^= 1;
    assert_eq!(code(world.decode_state(&changed)), "ATL-PHYS-0019");
    // A byte after the state.
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(code(world.decode_state(&longer)), "ATL-PHYS-0019");
    // Another mark, layout, precision or release: foreign, named.
    for at in [0, 8, 12, 14] {
        let mut foreign = bytes.clone();
        foreign[at] ^= 0x10;
        let error = world.decode_state(&foreign).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PHYS-0004", "byte {at}");
        assert!(error.to_string().contains("rapier 0.36.1 f"), "{error}");
    }
    // Another backend's state cannot be written as Rapier's.
    let other = PhysicsState::new("other", 0, Box::new(()));
    let error = world.encode_state(&other).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PHYS-0004");
    assert_eq!(world.state_hash(), before);
    // The good bytes still read.
    assert!(world.decode_state(&bytes).is_ok());
}

/// Fuzz-lite: random changes of the payload behind a hash that agrees never panic the reader.
#[test]
fn changed_payloads_with_a_matching_hash_never_panic_the_reader() {
    let (world, bytes) = saved_pile();
    let header = 8 + 4 + 1 + 1 + 6 + 8;
    let mut rng = Pcg32::new(0x5a4e, 1);
    for case in 0..300 {
        let mut payload = bytes[header + 8..].to_vec();
        match case % 3 {
            0 => {
                for _ in 0..=rng.next_u64() % 8 {
                    let at = (rng.next_u64() % payload.len() as u64) as usize;
                    payload[at] = rng.next_u64() as u8;
                }
            }
            1 => payload.truncate((rng.next_u64() % payload.len() as u64) as usize),
            _ => {
                let at = (rng.next_u64() % payload.len() as u64) as usize;
                payload[at..].iter_mut().for_each(|b| *b = 0xff);
            }
        }
        let mut damaged = bytes[..header].to_vec();
        damaged.extend_from_slice(&atlas_math::fnv1a64(&payload).to_le_bytes());
        damaged.extend_from_slice(&payload);
        // Either refused, or a state: never a panic.
        let _ = world.decode_state(&damaged);
    }
}

/// A velocity past the range of the solver leaves `NaN`s in the contacts for a step; the processor
/// chose their sign, so the same save had other bytes on aarch64 (L-physics-47).
#[cfg(not(feature = "precision-f32"))]
#[test]
fn a_save_with_a_nan_in_it_has_the_same_bytes_on_every_machine() {
    const NAN: [u8; 8] = [0, 0, 0, 0, 0, 0, 0xf8, 0x7f];
    const NEGATIVE: [u8; 8] = [0, 0, 0, 0, 0, 0, 0xf8, 0xff];
    let mut world = world();
    let bodies = pyramid(&mut world, 3);
    run(&mut world, 60);
    let fast = Vec3::new(1e200, 1e200, -1e200);
    world.set_velocity(bodies[1], fast, fast).unwrap();
    world.step().unwrap();
    let bytes = world.encode_state(&world.save_state().unwrap()).unwrap();
    let count = |bits: [u8; 8]| bytes.windows(8).filter(|w| **w == bits).count();
    assert!(count(NAN) > 0, "no NaN is in the state: it proves nothing");
    assert_eq!(count(NEGATIVE), 0);
    // What the bytes hold is written alike, and steps on alike.
    let mut loaded = from_bytes(&bytes);
    let again = loaded.encode_state(&loaded.save_state().unwrap()).unwrap();
    assert!(again == bytes, "the second save has other bytes");
    run(&mut world, 5);
    run(&mut loaded, 5);
    assert_eq!(loaded.state_hash(), world.state_hash());
}
