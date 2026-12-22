//! The mannequin of the sample `samples/third-person` (TP-2): the test kit writes it, the bytes
//! are pinned and equal the checked-in `models/mannequin.glb`, it imports with its skin and its
//! three clips, and the sample's locomotion graph compiles against those clips.

#![expect(
    clippy::float_cmp,
    reason = "the generator writes exact values and the importer keeps them, so the tests compare bits"
)]

use atlas_anim::{compile, Motion, Test};

use std::path::{Path, PathBuf};

use super::testkit::{fnv, import, mannequin_glb, translation};
use super::{model_animation, ModelAsset};
use crate::anim_graph_of;

/// The file `relative` of the sample `samples/third-person`.
pub(crate) fn sample_file(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../samples/third-person")
        .join(relative)
}

/// Checks that the sample's file `relative` holds exactly `bytes`; with `ATLAS_UPDATE_GOLDEN=1`
/// it writes them first (the generator is the source, the file is its checked-in output).
pub(crate) fn check_sample_file(relative: &str, bytes: &[u8]) {
    let path = sample_file(relative);
    let update = std::env::var("ATLAS_UPDATE_GOLDEN").is_ok_and(|v| v == "1" || v == "true");
    if update {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
    }
    let on_disk = std::fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {} ({error}); write it with ATLAS_UPDATE_GOLDEN=1",
            path.display()
        )
    });
    assert!(
        on_disk == bytes,
        "{} is not the generator's output; regenerate it with ATLAS_UPDATE_GOLDEN=1 and review",
        path.display()
    );
}

/// The fingerprint of the generator's output; it changes only on purpose (regenerate the file
/// with `ATLAS_UPDATE_GOLDEN=1` and review the model).
const MANNEQUIN_FNV: u64 = 2_458_402_012_853_145_641;

const JOINTS: [&str; 11] = [
    "Hips",
    "Spine",
    "Head",
    "UpperArm.L",
    "LowerArm.L",
    "UpperArm.R",
    "LowerArm.R",
    "UpperLeg.L",
    "LowerLeg.L",
    "UpperLeg.R",
    "LowerLeg.R",
];

#[test]
fn mannequin_generator_is_byte_stable() {
    let bytes = mannequin_glb();
    assert_eq!(bytes, mannequin_glb(), "the generator is a pure function");
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(fnv(&bytes), MANNEQUIN_FNV, "{} bytes", bytes.len());
    check_sample_file("models/mannequin.glb", &bytes);
}

#[test]
fn mannequin_imports_with_skin_and_three_clips() {
    let model = import(&mannequin_glb()).unwrap();
    assert!(model.notes.is_empty(), "{:?}", model.notes);
    // The skeleton: eleven joints, parents before children.
    assert_eq!(model.skeletons.len(), 1);
    let skeleton = &model.skeletons[0];
    assert_eq!(skeleton.label, "skeleton/Armature");
    let names: Vec<&str> = skeleton.joints.iter().map(|j| j.name.as_str()).collect();
    assert_eq!(names, JOINTS);
    let parents: Vec<Option<usize>> = skeleton.joints.iter().map(|j| j.parent).collect();
    let expected = [
        None,
        Some(0),
        Some(1),
        Some(1),
        Some(3),
        Some(1),
        Some(5),
        Some(0),
        Some(7),
        Some(0),
        Some(9),
    ];
    assert_eq!(parents, expected);
    // The bind pose is the rest pose: each inverse bind moves the joint's model-space rest
    // position back to the origin.
    let mut model_space: Vec<[f32; 3]> = Vec::new();
    for joint in &skeleton.joints {
        assert_eq!(joint.rotation, [0.0, 0.0, 0.0, 1.0], "{}", joint.name);
        let base = joint.parent.map_or([0.0; 3], |p| model_space[p]);
        let at = [
            base[0] + joint.translation[0],
            base[1] + joint.translation[1],
            base[2] + joint.translation[2],
        ];
        assert_eq!(
            joint.inverse_bind,
            translation(-at[0], -at[1], -at[2]),
            "{}",
            joint.name
        );
        model_space.push(at);
    }
    assert_eq!(model_space[0], [0.0, 0.95, 0.0], "the hips");
    assert_eq!(model_space[2][1], 1.5, "the neck");
    check_body(&model);
    check_clips(&model);
}

/// One skinned mesh of thirteen boxes, each bound to one joint, every face facing out.
fn check_body(model: &ModelAsset) {
    assert_eq!(model.meshes.len(), 1);
    let mesh = &model.meshes[0];
    assert_eq!(mesh.label, "mesh/Mannequin");
    assert_eq!(mesh.skeleton.as_deref(), Some("skeleton/Armature"));
    assert_eq!(mesh.positions.len(), 13 * 24);
    assert_eq!(mesh.normals.len(), 13 * 24);
    assert_eq!(mesh.indices.len(), 13 * 36);
    assert_eq!(mesh.material.as_deref(), Some("material/Mannequin"));
    assert!(mesh.weights.iter().all(|w| *w == [1.0, 0.0, 0.0, 0.0]));
    let lowest = mesh.positions.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
    let highest = mesh.positions.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
    assert_eq!(
        (lowest, highest),
        (0.0, 1.76),
        "feet on the origin, 1.76 m tall"
    );
    // The head's box is bound to the head, each foot to its lower leg.
    let joint_of = |x: f32, y: f32, z: f32| {
        let at = mesh.positions.iter().position(|p| *p == [x, y, z]).unwrap();
        JOINTS[usize::from(mesh.joints[at][0])]
    };
    assert_eq!(joint_of(0.09, 1.76, 0.1), "Head");
    assert_eq!(joint_of(0.16, 0.0, 0.17), "LowerLeg.L");
    assert_eq!(joint_of(-0.16, 0.0, 0.17), "LowerLeg.R");
    // Every face points out of its box: the normal of each triangle's winding is its normal.
    for triangle in mesh.indices.chunks_exact(3) {
        let corner = |k: usize| mesh.positions[triangle[k] as usize];
        let (first, second, third) = (corner(0), corner(1), corner(2));
        let edge = |to: [f32; 3]| [0, 1, 2].map(|k| to[k] - first[k]);
        let (along, across) = (edge(second), edge(third));
        let cross = [
            along[1] * across[2] - along[2] * across[1],
            along[2] * across[0] - along[0] * across[2],
            along[0] * across[1] - along[1] * across[0],
        ];
        let normal = mesh.normals[triangle[0] as usize];
        let dot: f32 = (0..3).map(|k| cross[k] * normal[k]).sum();
        assert!(dot > 0.0, "a triangle winds against its normal");
    }
}

/// Three clips: a looping idle, a walk cycle of two steps and a jump.
fn check_clips(model: &ModelAsset) {
    let clips: Vec<(&str, f32)> = model
        .clips
        .iter()
        .map(|c| (c.label.as_str(), c.duration))
        .collect();
    assert_eq!(
        clips,
        [("clip/Idle", 2.0), ("clip/Walk", 0.8), ("clip/Jump", 0.8)]
    );
    for name in ["Idle", "Walk", "Jump"] {
        let (bones, clip) = model_animation(model, "models/mannequin.glb", name).unwrap();
        assert_eq!(bones.len(), 11, "{name}");
        assert!(clip.track_count() >= 5, "{name}");
    }
    // The walk swings the legs in opposite phase, and a cycle ends where it starts.
    let walk = &model.clips[1];
    let thigh = |name: &str| {
        let track = walk
            .tracks
            .iter()
            .find(|t| t.target == name && t.times.len() == 5)
            .unwrap();
        track.values.clone()
    };
    let (left, right) = (thigh("UpperLeg.L"), thigh("UpperLeg.R"));
    assert_eq!(
        left[..4],
        right[8..12],
        "the left leg leads by half a cycle"
    );
    assert_eq!(left[..4], left[16..], "the cycle loops");
    assert_eq!(left[0], -right[0], "the legs swing to opposite sides");
    assert!(left[0] < 0.0, "the left leg starts forward");
}

#[test]
fn locomotion_graph_compiles_against_the_mannequin_clips() {
    let path = sample_file("anims/locomotion.atl");
    let text = std::fs::read_to_string(&path).unwrap();
    let desc = anim_graph_of("anims/locomotion.atl", &text).unwrap();
    let states: Vec<&str> = desc.states.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(states, ["idle", "walk", "jump"]);
    let Motion::Blend1d { param, points } = &desc.states[1].motion else {
        panic!("walk is a 1D blend");
    };
    assert_eq!(param, "speed");
    let clips: Vec<&str> = points.iter().map(|p| p.clip.as_str()).collect();
    assert_eq!(clips, ["Idle", "Walk"]);
    assert_eq!(desc.states[2].motion, Motion::Clip("Jump".to_owned()));
    assert!(!desc.states[2].looping, "the jump plays once");
    // Entered on the trigger `jump`; left only when grounded, after the clip has played.
    for t in &desc.transitions {
        if t.to == "jump" {
            assert_eq!(t.conditions.len(), 1);
            assert_eq!(
                (t.conditions[0].param.as_str(), t.conditions[0].test),
                ("jump", Test::Trigger)
            );
        }
        if t.from == "jump" {
            assert_eq!(t.exit_time, Some(1.0), "{} waits for the clip", t.to);
            assert!(t
                .conditions
                .iter()
                .any(|c| c.param == "grounded" && c.test == Test::Bool(true)));
        }
    }
    let into_jump = desc.transitions.iter().filter(|t| t.to == "jump").count();
    let out_of_jump = desc.transitions.iter().filter(|t| t.from == "jump").count();
    assert_eq!((into_jump, out_of_jump), (2, 2));
    // The clips it names are the mannequin's.
    let model = import(&mannequin_glb()).unwrap();
    let names: Vec<&str> = model
        .clips
        .iter()
        .map(|c| c.label.strip_prefix("clip/").unwrap())
        .collect();
    compile(&desc, &names).unwrap();
    for name in ["Idle", "Walk", "Jump"] {
        model_animation(&model, "models/mannequin.glb", name).unwrap();
    }
}
