//! Old product fixtures still load (docs/design/foundations/format-upgrades.md): every released
//! version of the imported products under `tests/fixtures/formats/` reads, with its content, and
//! version 1 is still written as it was.

#![expect(
    clippy::float_cmp,
    reason = "the numbers of a fixture are read exactly"
)]

use atlas_anim::{Channel, Clip, Interpolation, Skeleton, TrackDesc};
use atlas_render::{AddressMode, AlphaMode, FilterMode};
use atlas_scene_render::animation::{decode_clip, decode_skeleton, encode_clip};
use atlas_scene_render::product::{decode_model, decode_picture, encode_model, encode_picture};

const MODEL: &[u8] = include_bytes!("fixtures/formats/model_product/v1/mixed.model");

const PICTURE: &[u8] = include_bytes!("fixtures/formats/picture_product/v1/small.picture");

const SKELETON: &[u8] = include_bytes!("fixtures/formats/skeleton_product/v1/leg.skeleton");

const CLIP: &[u8] = include_bytes!("fixtures/formats/clip_product/v1/leg.clip");

#[expect(clippy::unwrap_used, reason = "a test helper may unwrap")]
fn leg() -> Skeleton {
    decode_skeleton("leg.skeleton", SKELETON).unwrap()
}

#[test]
fn old_skeleton_product_fixtures_load() {
    let leg = leg();
    assert_eq!(leg.len(), 3);
    // Parents first; the skin's order is kept for the palette.
    let names: Vec<&str> = (0..3).filter_map(|b| leg.name(b)).collect();
    assert_eq!(names, ["hip", "pierna", "foot"]);
    assert_eq!(leg.parents(), [None, Some(0), Some(1)]);
    assert_eq!(leg.source_of(2), Some(0));
    let foot = leg.rest_pose().bone(2).unwrap();
    assert_eq!(foot.translation, [0.1, 0.0, 1e-30]);
    assert_eq!(foot.rotation, [0.0, 0.6, 0.0, 0.8]);
    assert_eq!(foot.scale, [1.0, 2.0, 0.1]);
    assert_eq!(leg.inverse_binds()[0][0], 0.2);
}

#[test]
fn old_clip_product_fixtures_load() {
    let clip = decode_clip("leg.clip", &leg(), CLIP).unwrap();
    let track = |bone, channel, interpolation, times: &[f32], count| TrackDesc {
        bone,
        channel,
        interpolation,
        times: times.to_vec(),
        values: (0..count).map(|v: u8| f32::from(v) * 0.3 - 1.0).collect(),
    };
    let first = 0.1_f32;
    let tracks = vec![
        track(0, Channel::Translation, Interpolation::Step, &[first], 3),
        track(
            2,
            Channel::Rotation,
            Interpolation::Linear,
            &[first, first * 2.0, first * 3.0],
            12,
        ),
        track(
            1,
            Channel::Scale,
            Interpolation::CubicSpline,
            &[first, first * 2.0],
            18,
        ),
    ];
    assert!(
        encode_clip(3, &tracks) == CLIP,
        "version 1 is written as it was"
    );
    assert_eq!(clip, Clip::new(&leg(), tracks).unwrap());
}

#[test]
fn old_model_product_fixtures_load() {
    let model = decode_model("mixed.model", "hero", MODEL).unwrap();
    let names: Vec<&str> = model.textures.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(names, ["hero/paint", "hero/grid"]);
    let names: Vec<&str> = model.materials.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(names, ["hero/full", "hero/plain"]);
    let full = &model.materials[0].1;
    assert_eq!(full.material.emissive, [4.0, 0.0, 0.25]);
    assert_eq!(full.normal_texture.as_deref(), Some("hero/paint"));
    assert_eq!(full.occlusion_texture, None);
    assert_eq!(model.parts.len(), 3);
    let [plain, skinned, glass] = &model.parts[..] else {
        unreachable!("three parts")
    };
    assert_eq!(plain.texture.as_deref(), Some("hero/paint"));
    assert_eq!(plain.color, [0.25, 0.5, 0.75, 1.0]);
    assert_eq!(plain.mesh.indices, [0, 1, 2, 2, 1, 0]);
    assert_eq!(skinned.material.as_deref(), Some("hero/full"));
    assert_eq!(skinned.mesh.alpha, AlphaMode::Mask { cutoff: 0.375 });
    assert_eq!(skinned.mesh.uvs[1], [0.5, 0.25]);
    let skin = skinned.mesh.skin.as_ref().unwrap();
    assert_eq!(skin.joints[2], [0, 1, 2, 65_535]);
    assert_eq!(skin.weights[0], [0.5, 0.25, 0.25, 0.0]);
    assert_eq!(glass.mesh.alpha, AlphaMode::Blend);
    let again = encode_model(&decode_model("mixed.model", "", MODEL).unwrap());
    assert!(again == MODEL, "version 1 is written as it was");
}

#[test]
fn old_picture_product_fixtures_load() {
    let picture = decode_picture("small.picture", PICTURE).unwrap();
    assert_eq!((picture.width, picture.height), (2, 3));
    assert_eq!(picture.rgba, (0..24).collect::<Vec<u8>>());
    assert!(picture.srgb);
    assert_eq!(picture.sampler.mag_filter, FilterMode::Nearest);
    assert_eq!(picture.sampler.min_filter, FilterMode::Linear);
    assert_eq!(picture.sampler.address_u, AddressMode::Mirror);
    assert_eq!(picture.sampler.anisotropy, 16);
    assert!(
        encode_picture(&picture) == PICTURE,
        "version 1 is written as it was"
    );
}
