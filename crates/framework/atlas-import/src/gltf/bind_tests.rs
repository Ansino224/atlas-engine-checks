//! The skeleton and clip products as `atlas-anim` types (AN-4).

#![expect(
    clippy::float_cmp,
    reason = "the values are the file's own, copied without arithmetic"
)]

use atlas_anim::{local_to_model, sample, Matrix, Pose};

use super::testkit::{import, triangle_gltf, Rig, RigTrack};
use super::{anim_clip, anim_skeleton, model_animation, ModelAsset};

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

/// The standard rig with one more track, on `J3` (a node that is not a joint of the skin).
fn rig_with_a_prop_track() -> Rig {
    let mut rig = Rig::standard();
    rig.tracks.push(RigTrack {
        node: 3,
        path: "translation",
        interpolation: "LINEAR",
        times: vec![0.0, 1.0],
        values: vec![1.0, 0.0, 0.0, 2.0, 0.0, 0.0],
    });
    rig
}

#[test]
fn skeleton_product_becomes_an_anim_skeleton() {
    let model = import(Rig::standard().gltf().as_bytes()).unwrap();
    let skeleton = anim_skeleton(&model.skeletons[0]).unwrap();
    assert_eq!(skeleton.len(), 2);
    let hip = skeleton.find("Hip").unwrap();
    let knee = skeleton.find("Knee").unwrap();
    assert_eq!(skeleton.parents()[knee], Some(hip));
    assert_eq!(skeleton.parents()[hip], None);
    assert_eq!(skeleton.source_of(hip), Some(0));
    assert_eq!(skeleton.source_of(knee), Some(1));
    let rest = skeleton.rest_pose();
    assert_eq!(rest.bone(hip).unwrap().translation, [0.0, 1.0, 0.0]);
    assert_eq!(rest.bone(knee).unwrap().rotation, [0.0, 0.0, 0.6, 0.8]);
    assert_eq!(skeleton.inverse_binds()[knee][13], -1.5);
}

#[test]
fn clip_tracks_map_joint_nodes_to_source_indices() {
    let model = import(rig_with_a_prop_track().gltf().as_bytes()).unwrap();
    let product = &model.skeletons[0];
    let skeleton = anim_skeleton(product).unwrap();
    let clip = anim_clip(product, &skeleton, &model.clips[0]).unwrap();
    // The track on `J3` moves no joint of the skin and is left out.
    assert_eq!(model.clips[0].tracks.len(), 4);
    assert_eq!(clip.track_count(), 3);
    assert_eq!(clip.duration(), 1.5);
    let mut pose = Pose::new(skeleton.len());
    sample(&clip, 0.5, &mut pose).unwrap();
    let hip = skeleton.find("Hip").unwrap();
    assert_eq!(pose.bone(hip).unwrap().translation, [0.0, 1.25, 0.0]);
    let knee = skeleton.find("Knee").unwrap();
    assert_eq!(pose.bone(knee).unwrap().rotation, [0.0, 0.0, 0.0, 1.0]);
    sample(&clip, 0.75, &mut pose).unwrap();
    assert_eq!(pose.bone(knee).unwrap().rotation, [0.0, 0.0, 0.6, 0.8]);
}

#[test]
fn model_animation_finds_the_clip_by_name_or_label() {
    let model = import(Rig::standard().gltf().as_bytes()).unwrap();
    let (skeleton, by_name) = model_animation(&model, "models/rig.gltf", "Walk").unwrap();
    let (_, by_label) = model_animation(&model, "models/rig.gltf", "clip/Walk").unwrap();
    assert_eq!(skeleton.len(), 2);
    assert_eq!(by_name, by_label);
    assert_eq!(by_name.track_count(), 3);
}

#[test]
fn model_without_a_skin_has_no_skeleton_to_animate() {
    let model = import(triangle_gltf().as_bytes()).unwrap();
    assert!(model.skeletons.is_empty());
    let error = model_animation(&model, "models/plain.gltf", "Walk").unwrap_err();
    assert_eq!(code(&error), "ATL-ANIM-0007");
    assert!(error.to_string().contains("models/plain.gltf"), "{error}");
}

#[test]
fn missing_clip_names_the_clips_the_model_has() {
    let model = import(Rig::standard().gltf().as_bytes()).unwrap();
    let error = model_animation(&model, "models/rig.gltf", "Run").unwrap_err();
    assert_eq!(code(&error), "ATL-ANIM-0008");
    let text = error.to_string();
    assert!(text.contains("`Run`") && text.contains("Walk"), "{text}");
}

/// A rig whose tracks move `Hip` along a curve and turn it, and turn `Knee`.
fn moving_rig() -> Rig {
    let track = |node, path, interpolation, values: &[f32]| RigTrack {
        node,
        path,
        interpolation,
        times: vec![0.0, 1.0],
        values: values.to_vec(),
    };
    let curve = [
        [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 2.0, 0.0],
        [0.0, -1.0, 2.0, 0.5, 1.5, 0.25, 0.0, 0.0, 0.0],
    ];
    Rig {
        tracks: vec![
            track(1, "translation", "CUBICSPLINE", curve.as_flattened()),
            track(
                1,
                "rotation",
                "LINEAR",
                &[0.0, 0.0, 0.0, 1.0, 0.0, 0.6, 0.0, 0.8],
            ),
            track(
                2,
                "rotation",
                "LINEAR",
                &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.6, 0.8],
            ),
        ],
        ..Rig::standard()
    }
}

/// `rig` with its hip under the node `J6`, which has the transform `above`.
fn under(rig: &Rig, above: &str) -> ModelAsset {
    let text = rig
        .gltf()
        .replace("\"nodes\":[0,1]", "\"nodes\":[0,6]")
        .replace("\"children\":[3,4,5,6]", "\"children\":[3,4,5]")
        .replace(
            "{\"name\":\"J6\"}",
            &format!("{{\"name\":\"J6\",\"children\":[1],{above}}}"),
        );
    import(text.as_bytes()).unwrap()
}

/// The matrix of each joint in the model's space at `time` of the clip `Walk`.
fn joints_at(model: &ModelAsset, time: f32) -> Vec<Matrix> {
    let (skeleton, clip) = model_animation(model, "models/rig.gltf", "Walk").unwrap();
    let mut pose = skeleton.rest_pose().clone();
    sample(&clip, time, &mut pose).unwrap();
    let mut matrices = Vec::new();
    local_to_model(&skeleton, &pose, &mut matrices).unwrap();
    matrices
}

#[test]
fn the_nodes_above_the_root_joint_place_the_skeleton() {
    // What a modelling tool writes for an armature that works in another unit with z up: the
    // node over the bones is scaled and turned, and glTF places the skin by the whole chain.
    let rig = moving_rig();
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let above =
        format!("\"translation\":[0,0,3],\"rotation\":[{half},0,0,{half}],\"scale\":[0.5,0.5,0.5]");
    let (plain, placed) = (import(rig.gltf().as_bytes()).unwrap(), under(&rig, &above));
    for time in [0.0, 0.3, 0.75, 1.0] {
        let (own, seen) = (joints_at(&plain, time), joints_at(&placed, time));
        assert_eq!(own.len(), seen.len());
        for (joint, (m, got)) in own.iter().zip(&seen).enumerate() {
            for column in 0..4 {
                // Half the size, a quarter turn about x (y to z, z to -y) and 3 along z.
                let [x, y, z] = [m[column * 4], m[column * 4 + 1], m[column * 4 + 2]];
                let far = if column == 3 { 3.0 } else { 0.0 };
                let expected = [0.5 * x, -0.5 * z, 0.5 * y + far];
                for (row, e) in expected.iter().enumerate() {
                    let g = got[column * 4 + row];
                    assert!(
                        (g - e).abs() < 1e-5,
                        "joint {joint}, column {column}, row {row} at {time}: {g}, not {e}"
                    );
                }
            }
        }
    }
}

#[test]
fn every_node_above_the_root_joint_takes_part() {
    // `J5` holds `J6`, which holds the hip: together they do what one node does.
    let rig = moving_rig();
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let turn = format!("\"rotation\":[{half},0,0,{half}]");
    let one = under(
        &rig,
        &format!("\"translation\":[0,0,4],{turn},\"scale\":[0.5,0.5,0.5]"),
    );
    // The upper node turns the metre along y of the lower one to z.
    let text = rig
        .gltf()
        .replace("\"nodes\":[0,1]", "\"nodes\":[0,5]")
        .replace("\"children\":[3,4,5,6]", "\"children\":[3,4]")
        .replace(
            "{\"name\":\"J5\"}",
            &format!("{{\"name\":\"J5\",\"children\":[6],\"translation\":[0,0,3],{turn}}}"),
        )
        .replace(
            "{\"name\":\"J6\"}",
            "{\"name\":\"J6\",\"children\":[1],\"translation\":[0,1,0],\"scale\":[0.5,0.5,0.5]}",
        );
    let two = import(text.as_bytes()).unwrap();
    for time in [0.0, 0.3, 0.75, 1.0] {
        let (want, seen) = (joints_at(&one, time), joints_at(&two, time));
        assert_eq!(want.len(), seen.len());
        for (joint, (w, s)) in want.iter().zip(&seen).enumerate() {
            let apart = w.iter().zip(s).any(|(w, s)| (w - s).abs() > 1e-5);
            assert!(!apart, "joint {joint} at {time}: {s:?}, not {w:?}");
        }
    }
}

#[test]
fn a_node_between_two_joints_carries_the_lower_one() {
    // The skin lists `Hip` and `J3`; `Knee`, half a metre up and turned, is only a node.
    let rig = Rig {
        joint_nodes: vec![1, 3],
        tracks: moving_rig().tracks[..2].to_vec(),
        ..Rig::standard()
    };
    let model = import(rig.gltf().as_bytes()).unwrap();
    let joints = joints_at(&model, 0.0);
    // At the first key the hip is at (0, 1, 0), not turned.
    assert!((joints[1][13] - 1.5).abs() < 1e-6, "{:?}", joints[1]);
    // The first column of a turn of (0, 0, 0.6, 0.8): cos 0.28, sin 0.96.
    assert!((joints[1][0] - 0.28).abs() < 1e-6, "{:?}", joints[1]);
    assert!((joints[1][1] - 0.96).abs() < 1e-6, "{:?}", joints[1]);
}
