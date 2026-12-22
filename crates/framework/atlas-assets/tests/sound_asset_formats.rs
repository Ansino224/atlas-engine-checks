//! Old `sound_asset` and sound product fixtures still load (docs/design/foundations/format-upgrades.md).

use atlas_assets::{decode_sound_product, encode_sound_product, sound_asset_of, SoundProduct};
use atlas_audio::{encode_qoa, Bus, Clip, LoadType, PickMode, Span, StealRule};

#[test]
fn old_sound_asset_fixtures_load() {
    let text = include_str!("fixtures/formats/sound_asset/v1/steps.atl");
    let asset = sound_asset_of("steps.atl", text).unwrap();
    assert_eq!(asset.clips.len(), 2);
    assert_eq!(asset.clips[1].sound, "sounds/step_b.wav");
    assert_eq!(asset.mode, PickMode::Random);
    assert!(!asset.avoid_repeat);
    assert_eq!(
        asset.pitch,
        Span {
            min: 0.95,
            max: 1.05
        }
    );
    assert_eq!(asset.max_instances, Some(4));
    assert_eq!(
        (asset.steal, asset.bus),
        (StealRule::Quietest, Some(Bus::Effects))
    );
}

#[test]
fn old_sound_product_fixtures_load() {
    let bytes = include_bytes!("fixtures/formats/sound_product/v1/loop.sound");
    let samples = (0..64_u8).map(|n| f32::from(n) / 128.0).collect();
    let clip = Clip::new(22_050, 2, samples).unwrap();
    let expected = SoundProduct {
        rate: 22_050,
        channels: 2,
        frames: 32,
        load: LoadType::Streamed,
        loop_points: Some([4, 30]),
        data: encode_qoa(&clip).unwrap(),
    };
    let product = decode_sound_product("loop.sound", bytes).unwrap();
    assert_eq!(product, expected);
    // While the version is 1 the same product is the same bytes.
    assert_eq!(encode_sound_product(&product), bytes);
}
