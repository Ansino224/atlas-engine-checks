//! Tests of skins and animations (AN-1): the skeleton, the vertex influences and the clips a
//! skinned model made by the test kit becomes, and what is refused.

#![expect(
    clippy::float_cmp,
    reason = "keys, rest poses and weights that sum to one are kept exactly, so the tests compare bits"
)]

use atlas_core::fuzz::mutations;

use super::testkit::{import, import_with, translation, Files, Rig, RigTrack};
use super::{ClipTrack, GltfImporter, Interpolation, ModelAsset, TrackPath};
use crate::ImportSettings;

fn rig_model(rig: &Rig) -> ModelAsset {
    import(rig.gltf().as_bytes()).unwrap()
}

fn rig_code(rig: &Rig) -> String {
    import(rig.gltf().as_bytes())
        .unwrap_err()
        .code()
        .to_string()
}

fn near(a: &[f32], b: &[f32], tolerance: f32) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance)
}

fn has_note(model: &ModelAsset, words: &[&str]) -> bool {
    model.notes.iter().any(|note| {
        let text = format!("{} {:?}", note.message, note.args);
        words.iter().all(|word| text.contains(word))
    })
}

#[test]
fn gltf_skin_imports_joints_and_inverse_binds() {
    let rig = Rig::standard();
    let model = rig_model(&rig);
    assert_eq!(model.skeletons.len(), 1);
    let skeleton = &model.skeletons[0];
    assert_eq!(skeleton.label, "skeleton/Armature");
    let names: Vec<&str> = skeleton.joints.iter().map(|j| j.name.as_str()).collect();
    assert_eq!(names, ["Hip", "Knee"]);
    let nodes: Vec<usize> = skeleton.joints.iter().map(|j| j.node).collect();
    assert_eq!(nodes, [1, 2]);
    let parents: Vec<Option<usize>> = skeleton.joints.iter().map(|j| j.parent).collect();
    assert_eq!(parents, [None, Some(0)]);
    let (hip, knee) = (&skeleton.joints[0], &skeleton.joints[1]);
    assert_eq!(hip.translation, [0.0, 1.0, 0.0]);
    assert_eq!(hip.rotation, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(hip.scale, [1.0; 3]);
    assert_eq!(knee.translation, [0.0, 0.5, 0.0]);
    assert!(near(&knee.rotation, &[0.0, 0.0, 0.6, 0.8], 1e-7));
    assert_eq!(hip.inverse_bind, rig.inverse_binds[0]);
    assert_eq!(knee.inverse_bind, rig.inverse_binds[1]);
    let mesh = &model.meshes[0];
    assert_eq!(mesh.skeleton.as_deref(), Some("skeleton/Armature"));
    assert_eq!(mesh.joints, [[0, 1, 0, 0], [1, 0, 0, 0], [0, 1, 0, 0]]);
    assert_eq!(
        mesh.weights,
        [
            [0.75, 0.25, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.5, 0.5, 0.0, 0.0]
        ]
    );
    assert!(model.notes.is_empty(), "{:?}", model.notes);

    // The unit factor reaches rest translations and the translation of inverse binds.
    let settings = ImportSettings {
        unit_scale: 2.0,
        ..ImportSettings::default()
    };
    let scaled = import_with(
        &GltfImporter::default(),
        &mut Files::default(),
        rig.gltf().as_bytes(),
        &settings,
    )
    .unwrap();
    let hip = &scaled.skeletons[0].joints[0];
    assert_eq!(hip.translation, [0.0, 2.0, 0.0]);
    assert_eq!(hip.inverse_bind, translation(0.0, -2.0, 0.0));

    // Without inverse binds every joint has the identity, and byte joints read the same.
    let plain = Rig {
        inverse_binds: Vec::new(),
        byte_joints: true,
        ..Rig::standard()
    };
    let plain = rig_model(&plain);
    assert_eq!(
        plain.skeletons[0].joints[1].inverse_bind,
        translation(0.0, 0.0, 0.0)
    );
    assert_eq!(plain.meshes[0].joints, mesh.joints);
}

#[test]
fn gltf_weights_are_normalised_to_one() {
    let rig = Rig {
        weight_sets: vec![vec![
            [0.2, 0.2, 0.0, 0.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.0, 0.0, 0.0, 0.0],
        ]],
        joint_sets: vec![vec![[0, 1, 0, 0], [0, 1, 0, 1], [1, 0, 0, 0]]],
        ..Rig::standard()
    };
    let model = rig_model(&rig);
    let mesh = &model.meshes[0];
    for weights in &mesh.weights {
        let sum: f32 = weights.iter().sum();
        assert!((sum - 1.0).abs() < 1e-6, "{weights:?}");
    }
    assert_eq!(mesh.weights[0], [0.5, 0.5, 0.0, 0.0]);
    assert_eq!(mesh.weights[1], [0.25; 4]);
    // A vertex with no weight is bound fully to its first joint, with a note.
    assert_eq!(mesh.weights[2], [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(mesh.joints[2][0], 1);
    assert!(has_note(&model, &["no weight"]), "{:?}", model.notes);
    // Exactly four influences (vertex 1) are not "more than four".
    assert!(!has_note(&model, &["more than four"]), "{:?}", model.notes);

    // A negative weight is refused.
    let negative = Rig {
        weight_sets: vec![vec![
            [-0.5, 1.5, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.5, 0.5, 0.0, 0.0],
        ]],
        ..Rig::standard()
    };
    assert_eq!(rig_code(&negative), "ATL-IMPORT-0007");
}

#[test]
fn gltf_more_than_four_influences_keeps_the_largest_with_a_note() {
    let rig = Rig {
        joint_nodes: vec![1, 2, 3, 4, 5, 6],
        joint_sets: vec![
            vec![[0, 1, 2, 3], [0, 1, 0, 0], [0, 1, 0, 0]],
            vec![[4, 5, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0]],
        ],
        weight_sets: vec![
            vec![
                [0.1, 0.05, 0.3, 0.05],
                [0.5, 0.5, 0.0, 0.0],
                [0.5, 0.5, 0.0, 0.0],
            ],
            vec![[0.4, 0.1, 0.0, 0.0], [0.0; 4], [0.0; 4]],
        ],
        inverse_binds: Vec::new(),
        ..Rig::standard()
    };
    let model = rig_model(&rig);
    let mesh = &model.meshes[0];
    // Largest first; a tie keeps the order of the sets.
    assert_eq!(mesh.joints[0], [4, 2, 0, 5]);
    let kept = [0.4_f32, 0.3, 0.1, 0.1];
    let sum: f32 = kept.iter().sum();
    let expected: Vec<f32> = kept.iter().map(|w| w / sum).collect();
    assert!(
        near(&mesh.weights[0], &expected, 1e-6),
        "{:?}",
        mesh.weights[0]
    );
    assert_eq!(mesh.joints[1], [0, 1, 0, 0]);
    assert!(has_note(&model, &["more than four"]), "{:?}", model.notes);
}

#[test]
fn joint_sets_over_eight_are_refused() {
    let with = |sets: usize| {
        let one = Rig::standard();
        Rig {
            joint_sets: vec![one.joint_sets[0].clone(); sets],
            weight_sets: vec![one.weight_sets[0].clone(); sets],
            ..one
        }
    };
    assert_eq!(rig_model(&with(8)).meshes[0].weights.len(), 3);
    let error = import(with(9).gltf().as_bytes()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-IMPORT-0008", "{error}");
    assert!(error.to_string().contains("joint_sets"), "{error}");
}

fn track(model: &ModelAsset, path: TrackPath) -> &ClipTrack {
    model.clips[0]
        .tracks
        .iter()
        .find(|t| t.path == path)
        .unwrap()
}

#[test]
fn gltf_animation_channels_become_clip_tracks() {
    let model = rig_model(&Rig::standard());
    assert_eq!(model.clips.len(), 1);
    let clip = &model.clips[0];
    assert_eq!(clip.label, "clip/Walk");
    assert_eq!(clip.duration, 1.5);
    // The duration is the longest track's, wherever it is.
    let mut reversed = Rig::standard();
    reversed.tracks.reverse();
    assert_eq!(rig_model(&reversed).clips[0].duration, 1.5);
    let targets: Vec<(usize, &str, TrackPath)> = clip
        .tracks
        .iter()
        .map(|t| (t.node, t.target.as_str(), t.path))
        .collect();
    assert_eq!(
        targets,
        [
            (1, "Hip", TrackPath::Translation),
            (2, "Knee", TrackPath::Rotation),
            (2, "Knee", TrackPath::Scale),
        ]
    );
    let moved = track(&model, TrackPath::Translation);
    assert_eq!(moved.times, [0.0, 0.5, 1.0]);
    assert_eq!(moved.values, [0.0, 1.0, 0.0, 0.0, 1.25, 0.0, 0.0, 1.0, 0.0]);

    // Translations are lengths: the unit factor scales them, and only them.
    let settings = ImportSettings {
        unit_scale: 2.0,
        ..ImportSettings::default()
    };
    let scaled = import_with(
        &GltfImporter::default(),
        &mut Files::default(),
        Rig::standard().gltf().as_bytes(),
        &settings,
    )
    .unwrap();
    assert_eq!(
        track(&scaled, TrackPath::Translation).values,
        [0.0, 2.0, 0.0, 0.0, 2.5, 0.0, 0.0, 2.0, 0.0]
    );
    assert_eq!(
        track(&scaled, TrackPath::Scale).values,
        track(&model, TrackPath::Scale).values
    );
}

#[test]
fn gltf_step_linear_and_cubic_spline_keys_are_kept() {
    let rig = Rig::standard();
    let model = rig_model(&rig);
    for (path, interpolation, source) in [
        (
            TrackPath::Translation,
            Interpolation::Linear,
            &rig.tracks[0],
        ),
        (TrackPath::Rotation, Interpolation::Step, &rig.tracks[1]),
        (TrackPath::Scale, Interpolation::CubicSpline, &rig.tracks[2]),
    ] {
        let track = track(&model, path);
        assert_eq!(track.interpolation, interpolation);
        assert_eq!(track.times, source.times);
        assert_eq!(track.values, source.values, "{path:?}");
    }
    // A cubic spline keeps in-tangent, value and out-tangent: three groups per key.
    let cubic = track(&model, TrackPath::Scale);
    assert_eq!(cubic.values.len(), cubic.times.len() * 3 * 3);

    // Keys that do not increase are refused.
    for times in [vec![0.0, 1.0, 0.5], vec![0.0, 0.5, 0.5]] {
        let mut back = Rig::standard();
        back.tracks[0].times = times;
        assert_eq!(rig_code(&back), "ATL-IMPORT-0007");
    }
    // A cubic spline without its tangents is refused.
    let mut short = Rig::standard();
    short.tracks[2].values.truncate(6);
    assert_eq!(rig_code(&short), "ATL-IMPORT-0007");
}

#[test]
fn gltf_morph_weight_channel_is_a_note_not_an_error() {
    let mut rig = Rig::standard();
    rig.tracks.push(RigTrack {
        node: 0,
        path: "weights",
        interpolation: "LINEAR",
        times: vec![0.0, 2.0],
        values: vec![0.0, 1.0],
    });
    let model = rig_model(&rig);
    assert_eq!(model.clips[0].tracks.len(), 3);
    assert_eq!(model.clips[0].duration, 1.5);
    assert!(has_note(&model, &["weights"]), "{:?}", model.notes);

    // An animation of morph weights only is left out, with the same note.
    let only = Rig {
        tracks: vec![rig.tracks[3].clone()],
        ..Rig::standard()
    };
    let model = rig_model(&only);
    assert!(model.clips.is_empty());
    assert!(has_note(&model, &["weights"]), "{:?}", model.notes);
}

#[test]
fn gltf_skin_with_missing_joint_node_is_a_coded_error() {
    // The rig has seven nodes, so 7 is the first index that is not a node.
    let rig = Rig {
        joint_nodes: vec![1, 7],
        ..Rig::standard()
    };
    assert_eq!(rig_code(&rig), "ATL-IMPORT-0018");
    let last = Rig {
        joint_nodes: vec![1, 6],
        ..Rig::standard()
    };
    assert_eq!(rig_model(&last).skeletons[0].joints[1].name, "J6");
    // A joint index past the skin's joints is refused too.
    let rig = Rig {
        joint_sets: vec![vec![[0, 2, 0, 0], [1, 0, 0, 0], [0, 1, 0, 0]]],
        ..Rig::standard()
    };
    assert_eq!(rig_code(&rig), "ATL-IMPORT-0007");
}

#[test]
fn gltf_weight_accessor_of_the_wrong_type_is_a_coded_error() {
    for weight_type in [("VEC3", 5126), ("VEC4", 5122), ("VEC4", 5125)] {
        let rig = Rig {
            weight_type,
            ..Rig::standard()
        };
        assert_eq!(rig_code(&rig), "ATL-IMPORT-0019", "{weight_type:?}");
    }
}

#[test]
fn gltf_channel_on_a_missing_node_is_a_coded_error() {
    // The rig has seven nodes, so 7 is the first index that is not a node.
    let mut rig = Rig::standard();
    rig.tracks[1].node = 7;
    assert_eq!(rig_code(&rig), "ATL-IMPORT-0020");
    rig.tracks[1].node = 6;
    assert_eq!(rig_model(&rig).clips[0].tracks[1].target, "J6");
}

/// The rig a model came from, written back from its products.
fn rig_of(model: &ModelAsset) -> Rig {
    let (mesh, skeleton) = (&model.meshes[0], &model.skeletons[0]);
    let name = |path: TrackPath| match path {
        TrackPath::Translation => "translation",
        TrackPath::Rotation => "rotation",
        TrackPath::Scale => "scale",
    };
    let kind = |interpolation: Interpolation| match interpolation {
        Interpolation::Step => "STEP",
        Interpolation::Linear => "LINEAR",
        Interpolation::CubicSpline => "CUBICSPLINE",
    };
    Rig {
        positions: mesh.positions.clone(),
        joint_sets: vec![mesh.joints.clone()],
        weight_sets: vec![mesh.weights.clone()],
        joint_nodes: skeleton.joints.iter().map(|j| j.node).collect(),
        inverse_binds: skeleton.joints.iter().map(|j| j.inverse_bind).collect(),
        tracks: model.clips[0]
            .tracks
            .iter()
            .map(|t| RigTrack {
                node: t.node,
                path: name(t.path),
                interpolation: kind(t.interpolation),
                times: t.times.clone(),
                values: t.values.clone(),
            })
            .collect(),
        ..Rig::standard()
    }
}

#[test]
fn skinned_product_round_trips() {
    let first = rig_model(&Rig::standard());
    let again = rig_model(&rig_of(&first));
    assert_eq!(again.meshes, first.meshes);
    assert_eq!(again.skeletons, first.skeletons);
    assert_eq!(again.clips, first.clips);
    assert_eq!(again.content_hash, first.content_hash);
    // The same rig as a `.glb` gives the same products.
    let binary = import(&Rig::standard().glb()).unwrap();
    assert_eq!(binary, first);
    // The hashes see the skin and the keys.
    let mut moved = Rig::standard();
    moved.tracks[0].values[4] = 1.5;
    let moved = rig_model(&moved);
    assert_ne!(moved.clips[0].content_hash, first.clips[0].content_hash);
    assert_ne!(moved.content_hash, first.content_hash);
    let mut heavier = Rig::standard();
    heavier.weight_sets[0][0] = [0.5, 0.5, 0.0, 0.0];
    let heavier = rig_model(&heavier);
    assert_ne!(heavier.meshes[0].content_hash, first.meshes[0].content_hash);
}

/// What any imported skinned model must hold.
fn valid(model: &ModelAsset) {
    for mesh in &model.meshes {
        let count = mesh.positions.len();
        assert_eq!(mesh.joints.len(), mesh.weights.len());
        assert!(mesh.joints.is_empty() || mesh.joints.len() == count);
        if let Some(label) = &mesh.skeleton {
            let skeleton = model.skeletons.iter().find(|s| &s.label == label).unwrap();
            for (joints, weights) in mesh.joints.iter().zip(&mesh.weights) {
                assert!(joints
                    .iter()
                    .all(|j| usize::from(*j) < skeleton.joints.len()));
                let sum: f32 = weights.iter().sum();
                assert!((sum - 1.0).abs() < 1e-4 && weights.iter().all(|w| *w >= 0.0));
            }
        } else {
            assert!(mesh.joints.is_empty());
        }
    }
    for skeleton in &model.skeletons {
        for (at, joint) in skeleton.joints.iter().enumerate() {
            assert!(joint
                .parent
                .is_none_or(|p| p < skeleton.joints.len() && p != at));
            assert!(joint.inverse_bind.iter().all(|v| v.is_finite()));
        }
    }
    for clip in &model.clips {
        assert!(clip.duration.is_finite() && !clip.tracks.is_empty());
        for track in &clip.tracks {
            let groups = if track.interpolation == Interpolation::CubicSpline {
                3
            } else {
                1
            };
            assert_eq!(
                track.values.len(),
                track.times.len() * groups * track.path.width()
            );
            assert!(track.times.windows(2).all(|w| w[0] < w[1]));
            assert!(track.values.iter().all(|v| v.is_finite()));
        }
    }
}

#[test]
fn damaged_skin_and_animation_data_never_panic() {
    let rig = Rig::standard();
    let mut imported = 0_u64;
    let mut total = 0_u64;
    for sample in [rig.gltf().into_bytes(), rig.glb()] {
        for bytes in mutations(&sample, 4_000) {
            total += 1;
            match import(&bytes) {
                Ok(model) => {
                    valid(&model);
                    imported += 1;
                }
                Err(error) => assert!(error.code().to_string().starts_with("ATL-IMPORT-")),
            }
        }
    }
    // The binary chunk alone: every byte of the skin, weight and key data set to awkward values.
    let glb = rig.glb();
    let json_length = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    for at in 28 + json_length..glb.len() {
        for value in [0x00_u8, 0xff, 0x7f, 0x80] {
            let mut bytes = glb.clone();
            bytes[at] = value;
            total += 1;
            match import(&bytes) {
                Ok(model) => {
                    valid(&model);
                    imported += 1;
                }
                Err(error) => assert!(error.code().to_string().starts_with("ATL-IMPORT-")),
            }
        }
    }
    assert!(total > 8_000, "only {total} damaged inputs");
    assert!(imported > 100, "only {imported} damaged files still import");
}
