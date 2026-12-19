//! The skeleton and clip products as `atlas-anim` types (AN-4).

#![expect(
    clippy::float_cmp,
    reason = "the values are the file's own, copied without arithmetic"
)]

use atlas_anim::{sample, Pose};

use super::testkit::{import, triangle_gltf, Rig, RigTrack};
use super::{anim_clip, anim_skeleton, model_animation};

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
