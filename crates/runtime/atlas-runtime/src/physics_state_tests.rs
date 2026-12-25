//! The `physics_state` section of a save: the fixture of every version reads, the text is
//! written as the fixture, values come back bit for bit, and a section that is not one is a
//! coded error.

use super::{
    physics_state_bytes, physics_state_of, BodyMotion, CharacterAt, GroundAt, PhysicsMotion,
};
use atlas_math::{Quat, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{PhysicsBackend, PhysicsSettings};

const V1: &str = include_str!("../tests/fixtures/formats/physics_state/v1/physics.atl");
const V2: &[u8] = include_bytes!("../tests/fixtures/formats/physics_state/v2/physics.state");

/// Reads `text`, a section without the backend's bytes.
fn text_of(text: &str) -> atlas_core::Result<PhysicsMotion> {
    physics_state_of("slot", text.as_bytes()).map(|(motion, _)| motion)
}

fn motion() -> PhysicsMotion {
    let mut motion = PhysicsMotion::default();
    motion.bodies.insert(
        (2, 0),
        BodyMotion {
            linear: Vec3::new(1.0, -2.5, 0.0),
            angular: Vec3::new(0.5, 1.0, 0.2),
            sleeping: false,
        },
    );
    motion.bodies.insert(
        (4, 1),
        BodyMotion {
            linear: Vec3::ZERO,
            angular: Vec3::ZERO,
            sleeping: true,
        },
    );
    motion.characters.insert(
        (3, 0),
        CharacterAt {
            position: Vec3::new(3.0, 0.92, -3.0),
            vertical_speed: 0.0,
            ground: Some(GroundAt {
                entity: (0, 0),
                normal: Vec3::Y,
                position: Vec3::new(0.0, -0.5, 0.0),
                rotation: Quat::IDENTITY,
            }),
        },
    );
    motion.characters.insert(
        (5, 0),
        CharacterAt {
            position: Vec3::new(-5.0, 60.25, 0.0),
            vertical_speed: -12.5,
            ground: None,
        },
    );
    motion
}

/// The motion of the version 2 fixture: that of version 1, the body of each entity and one
/// entity refused a body.
fn motion_v2() -> PhysicsMotion {
    let mut motion = motion();
    motion.handles.insert((0, 0), 0);
    motion.handles.insert((2, 0), 1);
    motion.refused.insert((6, 0));
    motion
}

#[test]
fn old_physics_state_fixtures_load() {
    // Version 1: the text alone, no backend's bytes.
    assert_eq!(
        physics_state_of("slot", V1.as_bytes()).unwrap(),
        (motion(), None)
    );
    // Version 2: the text, a zero byte, and Rapier's state, which this build still reads.
    let (read, exact) = physics_state_of("slot", V2).unwrap();
    assert_eq!(read, motion_v2());
    let exact = exact.unwrap();
    let mut world = RapierBackend::new(PhysicsSettings::default()).unwrap();
    let state = world.decode_state(exact).unwrap();
    world.restore_state(&state).unwrap();
    assert_eq!(world.tick(), 12);
    assert_eq!(
        physics_state_bytes(&motion_v2(), exact).unwrap(),
        V2,
        "as it is written"
    );
    let none = PhysicsMotion::default();
    let bytes = physics_state_bytes(&none, &[1, 2]).unwrap();
    assert_eq!(
        physics_state_of("slot", &bytes).unwrap(),
        (none, Some([1_u8, 2].as_slice()))
    );
}

#[test]
fn the_joints_of_a_section_are_read_back_and_bad_ones_refused() {
    let mut motion = motion_v2();
    motion.joints.insert((2, 0), Some(1 << 32));
    motion.joints.insert((7, 3), None);
    let bytes = physics_state_bytes(&motion, &[7]).unwrap();
    let (read, _) = physics_state_of("slot", &bytes).unwrap();
    assert_eq!(read, motion);
    let text = String::from_utf8(bytes).unwrap();
    for bad in ["joint: true", "joint: -1"] {
        let text = text.replace("joint: 4294967296", bad);
        assert!(text.contains(bad), "{text}");
        let error = physics_state_of("slot", text.as_bytes()).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-SAVE-0010", "{error}");
    }
}

#[test]
fn a_physics_state_keeps_every_bit() {
    let mut motion = PhysicsMotion::default();
    let odd = [
        0.1,
        -1e-300,
        1.0 / 3.0,
        -0.0,
        123_456.789_012_345_6,
        f64::MIN_POSITIVE,
    ];
    for (k, v) in odd.iter().enumerate() {
        let k = u32::try_from(k).unwrap();
        motion.bodies.insert(
            (k, k + 7),
            BodyMotion {
                linear: Vec3::new(*v, -v, v * 3.0),
                angular: Vec3::new(v / 7.0, *v, 0.0),
                sleeping: k % 2 == 0,
            },
        );
        motion.characters.insert(
            (k, 0),
            CharacterAt {
                position: Vec3::splat(*v),
                vertical_speed: -v,
                ground: None,
            },
        );
    }
    motion.handles.insert((1, 2), u64::MAX);
    motion.refused.insert((u32::MAX, u32::MAX));
    let bytes = physics_state_bytes(&motion, &[0, 255]).unwrap();
    let (back, exact) = physics_state_of("slot", &bytes).unwrap();
    assert_eq!(exact, Some([0_u8, 255].as_slice()));
    let bits = |m: &PhysicsMotion| -> Vec<u64> {
        m.bodies
            .values()
            .flat_map(|b| b.linear.to_array().into_iter().chain(b.angular.to_array()))
            .chain(
                m.characters
                    .values()
                    .flat_map(|c| c.position.to_array().into_iter().chain([c.vertical_speed])),
            )
            .map(f64::to_bits)
            .collect()
    };
    assert_eq!(bits(&back), bits(&motion));
    assert_eq!(back, motion);
}

#[test]
fn a_physics_state_that_is_not_one_is_a_coded_error() {
    let body = |rest: &str| format!("//! atlas physics_state 1\n{rest}\n");
    let one = |item: &str| body(&format!("{{ bodies: [{item}], characters: [] }}"));
    let walker = |item: &str| body(&format!("{{ bodies: [], characters: [{item}] }}"));
    let bad = [
        "//! atlas scene 1\n{ bodies: [], characters: [] }\n".to_owned(),
        body("{}"),
        body("{ bodies: [] }"),
        body("{ bodies: 3, characters: [] }"),
        one("3"),
        one("{ generation: 0, linear: [0, 0, 0], angular: [0, 0, 0], sleeping: false }"),
        one("{ index: 1, linear: [0, 0, 0], angular: [0, 0, 0], sleeping: false }"),
        one("{ index: 1, generation: 0, linear: [0, 0], angular: [0, 0, 0], sleeping: false }"),
        one("{ index: 1, generation: 0, linear: [0, 0, 0], sleeping: false }"),
        one("{ index: 1, generation: 0, linear: [0, 0, 0], angular: [0, 0, 0] }"),
        one("{ index: 1, generation: 0, linear: [0, 0, 0], angular: [0, 0, 0], sleeping: 1 }"),
        one("{ index: -1, generation: 0, linear: [0, 0, 0], angular: [0, 0, 0], sleeping: false }"),
        one("{ index: 1, generation: 0, linear: [nan, 0, 0], angular: [0, 0, 0], sleeping: false }"),
        one("{ index: 1, generation: 0, linear: [\"a\", 0, 0], angular: [0, 0, 0], sleeping: false }"),
        walker("{ index: 1, generation: 0, vertical_speed: 0.0 }"),
        walker("{ index: 1, generation: 0, position: [0, 0, 0] }"),
        walker("{ index: 1, generation: 0, position: [0, 0, 0], vertical_speed: 0.0, ground: 3 }"),
        walker(
            "{ index: 1, generation: 0, position: [0, 0, 0], vertical_speed: 0.0, ground: { \
             index: 0, generation: 0, normal: [0, 1, 0], position: [0, 0, 0], rotation: [0, 0, 0] } }",
        ),
    ];
    for text in &bad {
        let error = text_of(text).unwrap_err();
        assert!(error.code().to_string().starts_with("ATL-"), "{text}");
    }
    let error = physics_state_of("slot", b"\xff").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SAVE-0010");
    let newer = "//! atlas physics_state 3\n{ bodies: [], characters: [] }\n\0";
    assert!(text_of(newer).is_err());
    // Version 1 never has the backend's bytes; version 2 always has them, and its lists.
    let v1 = "//! atlas physics_state 1\n{ bodies: [], characters: [] }\n";
    assert!(text_of(v1).is_ok());
    assert_eq!(
        text_of(&format!("{v1}\0")).unwrap_err().code().to_string(),
        "ATL-SAVE-0010"
    );
    let v2 =
        |rest: &str| format!("//! atlas physics_state 2\n{{ bodies: [], characters: []{rest} }}\n");
    assert!(text_of(&format!("{}\0", v2(", handles: [], refused: []"))).is_ok());
    for bad in [
        v2(", handles: [], refused: []"),
        format!("{}\0", v2("")),
        format!("{}\0", v2(", handles: [], refused: 3")),
        format!(
            "{}\0",
            v2(", handles: [{ index: 1, generation: 0 }], refused: []")
        ),
        format!(
            "{}\0",
            v2(", handles: [{ index: 1, generation: 0, body: -1 }], refused: []")
        ),
        format!("{}\0", v2(", handles: [], refused: [{ index: 1 }]")),
    ] {
        let error = text_of(&bad).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-SAVE-0010", "{bad}");
    }
    // Whole numbers read as numbers, negative ones too.
    let whole =
        one("{ index: 1, generation: 0, linear: [1, -2, 0], angular: [0, 0, -3], sleeping: true }");
    let read = text_of(&whole).unwrap();
    assert_eq!(read.bodies[&(1, 0)].linear, Vec3::new(1.0, -2.0, 0.0));
    assert_eq!(read.bodies[&(1, 0)].angular, Vec3::new(0.0, 0.0, -3.0));
}
