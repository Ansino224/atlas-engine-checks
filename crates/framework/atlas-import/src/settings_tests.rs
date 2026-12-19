//! Tests of the settings document.

use atlas_format::StableId;
use proptest::prelude::*;

use crate::{ColourSpace, ImportSettings, TextureFilter, TextureSampler, TextureWrap};

fn code(text: &str) -> String {
    ImportSettings::parse("a.png.atl", text)
        .unwrap_err()
        .code()
        .to_string()
}

#[test]
fn settings_roundtrip_canonical() {
    let settings = ImportSettings {
        id: Some(StableId::parse("tex_k3m4n5p6q7r8").unwrap()),
        colour_space: ColourSpace::Linear,
        max_side: 2048,
        max_size: 1024,
        sampler: TextureSampler {
            mag: TextureFilter::Nearest,
            min: TextureFilter::Nearest,
            mip: TextureFilter::Nearest,
            wrap_u: TextureWrap::Clamp,
            wrap_v: TextureWrap::Mirror,
            anisotropy: 8,
        },
        unit_scale: 0.01,
        #[cfg(feature = "audio")]
        sound: crate::sound_settings_tests::every_setting(),
    };
    let text = settings.to_text().unwrap();
    assert!(text.starts_with("//! atlas import 1\n"), "{text}");
    let back = ImportSettings::parse("a.png.atl", &text).unwrap();
    assert_eq!(back, settings);
    assert_eq!(back.to_text().unwrap(), text);
}

#[test]
fn the_default_settings_roundtrip_without_an_id() {
    let text = ImportSettings::default().to_text().unwrap();
    assert!(!text.contains("id:"), "{text}");
    assert_eq!(
        ImportSettings::parse("a.png.atl", &text).unwrap(),
        ImportSettings::default()
    );
}

#[test]
fn missing_keys_take_the_defaults() {
    let text = "//! atlas import 1\n{ colour_space: \"linear\" }\n";
    let settings = ImportSettings::parse("a.png.atl", text).unwrap();
    assert_eq!(settings.colour_space, ColourSpace::Linear);
    assert_eq!(settings.max_side, ImportSettings::default().max_side);
}

#[test]
fn bad_documents_are_coded_errors() {
    for text in [
        "//! atlas scene 1\n{ }\n",
        "//! atlas import 1\n{ speed: 1 }\n",
        "//! atlas import 1\n{ colour_space: \"purple\" }\n",
        "//! atlas import 1\n{ colour_space: 3 }\n",
        "//! atlas import 1\n{ max_side: 0 }\n",
        "//! atlas import 1\n{ max_side: -4 }\n",
        "//! atlas import 1\n{ max_side: \"big\" }\n",
        "//! atlas import 1\n{ id: \"Bad Id\" }\n",
        "//! atlas import 1\n{ id: 7 }\n",
    ] {
        assert_eq!(code(text), "ATL-IMPORT-0005", "{text}");
    }
    // Text that is not a document at all is an error of the format, not of the settings.
    assert!(code("not a document").starts_with("ATL-FORMAT-"));
}

#[test]
fn invalid_settings_are_not_written() {
    let settings = ImportSettings {
        max_side: 0,
        ..ImportSettings::default()
    };
    assert_eq!(
        settings.to_text().unwrap_err().code().to_string(),
        "ATL-IMPORT-0005"
    );
}

proptest! {
    #[test]
    fn any_valid_settings_roundtrip(
        linear in any::<bool>(),
        side in 1_u32..=65_536,
        id in proptest::option::of("[a-z]{1,8}_[a-z0-9]{5,16}"),
    ) {
        let settings = ImportSettings {
            id: id.map(|text| StableId::parse(&text).unwrap()),
            colour_space: if linear { ColourSpace::Linear } else { ColourSpace::Srgb },
            max_side: side,
            max_size: side / 2,
            sampler: TextureSampler::default(),
            unit_scale: 1.0,
            #[cfg(feature = "audio")]
            sound: atlas_audio::SoundSettings::default(),
        };
        let text = settings.to_text().unwrap();
        let back = ImportSettings::parse("x.atl", &text).unwrap();
        prop_assert_eq!(&back, &settings);
        prop_assert_eq!(back.to_text().unwrap(), text);
    }
}

#[test]
fn the_defaults_are_srgb_and_8192() {
    let settings = ImportSettings::default();
    assert_eq!(settings.colour_space, ColourSpace::Srgb);
    assert_eq!(settings.max_side, 8192);
    assert_eq!(settings.id, None);
}

#[test]
fn a_sampler_and_max_size_are_read_and_the_default_text_is_unchanged() {
    let text = "//! atlas import 1
{ max_size: 512, sampler: { filter: \"bilinear\", wrap_v: \"clamp\" } }
";
    let settings = ImportSettings::parse("a.png.atl", text).unwrap();
    assert_eq!(settings.max_size, 512);
    assert_eq!(
        settings.sampler,
        TextureSampler {
            mip: TextureFilter::Nearest,
            wrap_v: TextureWrap::Clamp,
            ..TextureSampler::default()
        }
    );
    let plain = ImportSettings::default().to_text().unwrap();
    assert!(
        !plain.contains("sampler") && !plain.contains("max_size"),
        "{plain}"
    );
    // Filters a glTF sampler can name but the settings cannot are not written.
    let mixed = ImportSettings {
        sampler: TextureSampler {
            mag: TextureFilter::Nearest,
            ..TextureSampler::default()
        },
        ..ImportSettings::default()
    };
    assert_eq!(
        mixed.to_text().unwrap_err().code().to_string(),
        "ATL-IMPORT-0005"
    );
}
