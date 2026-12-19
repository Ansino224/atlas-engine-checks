//! Animation products: the same skeleton and clip come back, and damaged bytes are coded errors.

use atlas_anim::{BoneDesc, BoneTransform, Channel, Clip, Interpolation, Skeleton, TrackDesc};
use atlas_core::fuzz::mutations;

use crate::animation::{decode_clip, decode_skeleton, encode_clip, encode_skeleton};
use crate::product::encode_picture;
use crate::product_tests::picture;

/// Three bones, the child of the second before it, with numbers a matrix would not give back.
fn bones() -> Vec<BoneDesc> {
    let bone = |name: &str, parent, x: f32| BoneDesc {
        name: name.to_owned(),
        parent,
        rest: BoneTransform {
            translation: [x, -0.0, 1e-30],
            rotation: [0.0, 0.6, 0.0, 0.8],
            scale: [1.0, 2.0, 0.1],
        },
        inverse_bind: std::array::from_fn(|i| x + i as f32 * 0.1),
    };
    vec![
        bone("foot", Some(2), 0.1),
        bone("hip", None, 0.2),
        bone("pierna", Some(1), 0.3),
    ]
}

/// A track of every channel and interpolation.
fn tracks() -> Vec<TrackDesc> {
    let track = |bone, channel: Channel, interpolation: Interpolation, keys: usize| TrackDesc {
        bone,
        channel,
        interpolation,
        times: (0..keys).map(|k| 0.1 * (k as f32 + 1.0)).collect(),
        values: (0..keys * channel.width() * interpolation.groups())
            .map(|v| v as f32 * 0.3 - 1.0)
            .collect(),
    };
    vec![
        track(0, Channel::Translation, Interpolation::Step, 1),
        track(2, Channel::Rotation, Interpolation::Linear, 3),
        track(1, Channel::Scale, Interpolation::CubicSpline, 2),
    ]
}

fn skeleton() -> Skeleton {
    Skeleton::new(&bones()).unwrap()
}

fn refused<T: std::fmt::Debug>(result: atlas_core::Result<T>) -> String {
    let error = result.unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PACK-0013", "{error}");
    assert!(error.to_string().contains("`the/entry`"), "{error}");
    error.to_string()
}

#[test]
fn an_animation_product_gives_the_skeleton_and_the_clip_back() {
    let back = decode_skeleton("the/entry", &encode_skeleton(&bones())).unwrap();
    assert_eq!(back, skeleton());
    let bytes = encode_clip(3, &tracks());
    let clip = decode_clip("the/entry", &back, &bytes).unwrap();
    assert_eq!(clip, Clip::new(&skeleton(), tracks()).unwrap());
    // Two clips that differ in one bit differ, and one without tracks is the rest pose.
    let mut other = tracks();
    other[1].values[0] = -other[1].values[0];
    assert_ne!(clip, Clip::new(&skeleton(), other).unwrap());
    let still = decode_clip("the/entry", &back, &encode_clip(3, &[])).unwrap();
    assert_eq!(still, Clip::new(&skeleton(), Vec::new()).unwrap());
}

#[test]
fn a_truncated_animation_product_is_a_coded_error() {
    let bytes = encode_skeleton(&bones());
    assert!(bytes.len() > 300, "{}", bytes.len());
    for end in 0..bytes.len() {
        refused(decode_skeleton("the/entry", &bytes[..end]));
    }
    refused(decode_skeleton("the/entry", &[&bytes[..], &[0]].concat()));
    let clip = encode_clip(3, &tracks());
    assert!(clip.len() > 150, "{}", clip.len());
    for end in 0..clip.len() {
        refused(decode_clip("the/entry", &skeleton(), &clip[..end]));
    }
    let more = [&clip[..], &[0]].concat();
    refused(decode_clip("the/entry", &skeleton(), &more));
    // One kind is not the other.
    refused(decode_skeleton("the/entry", &clip));
    refused(decode_clip("the/entry", &skeleton(), &bytes));
    refused(decode_skeleton("the/entry", &encode_picture(&picture())));
}

#[test]
fn a_newer_animation_product_is_refused_naming_its_version() {
    for version in [0_u32, 2] {
        let mut bytes = encode_skeleton(&bones());
        bytes[8..12].copy_from_slice(&version.to_le_bytes());
        let text = refused(decode_skeleton("the/entry", &bytes));
        assert!(text.contains(&format!("version {version}")), "{text}");
        let mut bytes = encode_clip(3, &tracks());
        bytes[8..12].copy_from_slice(&version.to_le_bytes());
        let text = refused(decode_clip("the/entry", &skeleton(), &bytes));
        assert!(text.contains(&format!("version {version}")), "{text}");
    }
}

/// What the layout cannot say by itself.
#[test]
fn an_animation_product_that_contradicts_itself_is_refused() {
    let with_bones = |change: &dyn Fn(&mut Vec<BoneDesc>)| {
        let mut bones = bones();
        change(&mut bones);
        refused(decode_skeleton("the/entry", &encode_skeleton(&bones)))
    };
    let text = with_bones(&Vec::clear);
    assert!(text.contains("no bones"), "{text}");
    let text = with_bones(&|b| b[1].parent = Some(0));
    assert!(text.contains("own ancestor"), "{text}");
    with_bones(&|b| b[1].parent = Some(3));
    with_bones(&|b| b[0].rest.rotation[3] = f32::NAN);
    with_bones(&|b| b[2].inverse_bind[15] = f32::INFINITY);
    let with_tracks = |count: usize, change: &dyn Fn(&mut Vec<TrackDesc>)| {
        let mut tracks = tracks();
        change(&mut tracks);
        refused(decode_clip(
            "the/entry",
            &skeleton(),
            &encode_clip(count, &tracks),
        ))
    };
    let text = with_tracks(2, &|_| ());
    assert!(text.contains("2 bones"), "{text}");
    with_tracks(3, &|t| t[0].bone = 3);
    with_tracks(3, &|t| t[1].times[2] = 0.0);
    with_tracks(3, &|t| t[1].values[2] = f32::NAN);
    with_tracks(3, &|t| t[0].values.truncate(2));
    with_tracks(3, &|t| t[0].times.clear());
    with_tracks(3, &|t| t.push(t[0].clone()));
    // More tracks than the channels of the bones: refused before any is read.
    let text = with_tracks(3, &|t| *t = vec![t[0].clone(); 10]);
    assert!(text.contains("10 tracks"), "{text}");
    // A count far past the bytes allocates nothing.
    let mut bytes = encode_clip(3, &tracks());
    bytes[16..24].copy_from_slice(&u64::MAX.to_le_bytes());
    refused(decode_clip("the/entry", &skeleton(), &bytes));
    let mut bytes = encode_skeleton(&bones());
    bytes[12..20].copy_from_slice(&u64::MAX.to_le_bytes());
    refused(decode_skeleton("the/entry", &bytes));
    // A channel and an interpolation that are none.
    let clip = encode_clip(3, &tracks());
    for at in [28, 29] {
        let mut bytes = clip.clone();
        bytes[at] = 3;
        refused(decode_clip("the/entry", &skeleton(), &bytes));
    }
}

/// Fuzz-lite of both kinds: a damaged product is refused with the code or is a whole product, and
/// it never panics.
#[test]
fn damaged_animation_products_are_refused_or_whole() {
    let whole = encode_skeleton(&bones());
    let mut accepted = 0;
    for bytes in mutations(&whole, 10_000) {
        match decode_skeleton("the/entry", &bytes) {
            Ok(_) => accepted += 1,
            Err(error) => assert_eq!(error.code().to_string(), "ATL-PACK-0013"),
        }
    }
    assert!(accepted > 0, "a changed coordinate is a whole product");
    let whole = encode_clip(3, &tracks());
    let mut accepted = 0;
    for bytes in mutations(&whole, 10_000) {
        match decode_clip("the/entry", &skeleton(), &bytes) {
            Ok(_) => accepted += 1,
            Err(error) => assert_eq!(error.code().to_string(), "ATL-PACK-0013"),
        }
    }
    assert!(accepted > 0, "a changed coordinate is a whole product");
}
