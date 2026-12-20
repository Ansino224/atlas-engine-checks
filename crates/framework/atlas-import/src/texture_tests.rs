//! Tests of the texture importer.

use crate::testutil::{pixels, png};
use crate::{
    ChannelLayout, ColourSpace, ImportSettings, Imported, Importer, ImporterSet, TextureAsset,
    TextureImporter,
};

fn texture(bytes: &[u8], settings: &ImportSettings) -> TextureAsset {
    match TextureImporter.import(bytes, settings).unwrap() {
        Imported::Texture(texture) => texture,
        other => panic!("not a texture: {other:?}"),
    }
}

fn code(bytes: &[u8], settings: &ImportSettings) -> String {
    TextureImporter
        .import(bytes, settings)
        .unwrap_err()
        .code()
        .to_string()
}

#[test]
fn png_imports_to_expected_size_and_pixels() {
    let t = texture(&png(5, 3), &ImportSettings::default());
    assert_eq!((t.width, t.height), (5, 3));
    assert_eq!(t.channels, ChannelLayout::Rgba8);
    assert_eq!(t.colour_space, ColourSpace::Srgb);
    assert_eq!(t.data, pixels(5, 3));
}

#[test]
fn colour_space_comes_from_the_settings_and_changes_the_hash() {
    let linear = ImportSettings {
        colour_space: ColourSpace::Linear,
        ..ImportSettings::default()
    };
    let a = texture(&png(4, 4), &ImportSettings::default());
    let b = texture(&png(4, 4), &linear);
    assert_eq!(b.colour_space, ColourSpace::Linear);
    assert_eq!(a.data, b.data);
    assert_ne!(a.content_hash, b.content_hash);
}

#[test]
fn reimport_gives_identical_content_hash() {
    let bytes = png(6, 6);
    let a = texture(&bytes, &ImportSettings::default());
    let b = texture(&bytes, &ImportSettings::default());
    assert_eq!(a, b);
    assert_eq!(
        a.content_hash,
        TextureAsset::new(6, 6, ColourSpace::Srgb, pixels(6, 6))
            .unwrap()
            .content_hash
    );
}

#[test]
fn the_hash_depends_on_size_and_pixels() {
    // 2x4 and 4x2 hold the same bytes.
    let a = TextureAsset::new(2, 4, ColourSpace::Srgb, pixels(2, 4)).unwrap();
    let b = TextureAsset::new(4, 2, ColourSpace::Srgb, pixels(2, 4)).unwrap();
    assert_ne!(a.content_hash, b.content_hash);
    let mut changed = pixels(2, 4);
    changed[0] ^= 1;
    let c = TextureAsset::new(2, 4, ColourSpace::Srgb, changed).unwrap();
    assert_ne!(a.content_hash, c.content_hash);
}

#[test]
fn a_texture_with_the_wrong_data_length_is_refused() {
    assert!(TextureAsset::new(2, 2, ColourSpace::Srgb, vec![0; 15]).is_err());
}

#[test]
fn bad_signature_is_coded_error() {
    let mut bytes = png(3, 3);
    bytes[0] = b'X';
    assert_eq!(code(&bytes, &ImportSettings::default()), "ATL-IMPORT-0001");
    assert_eq!(
        code(b"GIF89a....", &ImportSettings::default()),
        "ATL-IMPORT-0001"
    );
    assert_eq!(code(b"", &ImportSettings::default()), "ATL-IMPORT-0001");
}

#[test]
fn truncated_png_is_coded_error() {
    let bytes = png(8, 8);
    for cut in [8, 20, 33, bytes.len() / 2, bytes.len() - 1] {
        assert_eq!(
            code(&bytes[..cut], &ImportSettings::default()),
            "ATL-IMPORT-0002",
            "cut at {cut}"
        );
    }
}

#[test]
fn a_damaged_checksum_is_coded_error() {
    let mut bytes = png(8, 8);
    let last = bytes.len() - 1;
    bytes[last - 20] ^= 0xff;
    assert_eq!(code(&bytes, &ImportSettings::default()), "ATL-IMPORT-0002");
}

#[test]
fn oversized_png_refused_by_limit() {
    let settings = ImportSettings {
        max_side: 8,
        ..ImportSettings::default()
    };
    assert_eq!(code(&png(9, 2), &settings), "ATL-IMPORT-0003");
    assert_eq!(code(&png(2, 9), &settings), "ATL-IMPORT-0003");
    assert_eq!(texture(&png(8, 8), &settings).width, 8);
}

#[test]
fn non_png_extension_not_accepted() {
    let set = ImporterSet::standard();
    let settings = ImportSettings::default();
    for name in ["a.tga", "a.png.txt", "png", "a.", "tex/a.fbx"] {
        let error = set.import(name, &png(2, 2), &settings).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-IMPORT-0004", "{name}");
    }
    let error = set.import("a.jpg", &png(2, 2), &settings).unwrap_err();
    assert_eq!(
        error.code().to_string(),
        "ATL-IMPORT-0016",
        "a PNG named .jpg goes to the JPEG importer, which refuses it"
    );
    assert!(set.import("a.png", &png(2, 2), &settings).is_ok());
    assert!(set.import("DIR/A.PNG", &png(2, 2), &settings).is_ok());
    assert_eq!(TextureImporter.extensions(), ["png"]);
    assert_eq!(TextureImporter.id(), "atlas.texture.png");
}

#[test]
fn a_compressed_png_imports() {
    // A palette PNG with filtered, deflate-compressed data, written by Pillow.
    let bytes = include_bytes!("../tests/data/compressed.png");
    let expected = include_bytes!("../tests/data/compressed.rgba");
    let t = texture(bytes, &ImportSettings::default());
    assert_eq!((t.width, t.height), (37, 23));
    assert_eq!(t.channels, ChannelLayout::Rgba8);
    assert!(t.data == expected, "the imported pixels differ");
}

#[test]
fn a_low_depth_interlaced_png_imports() {
    // A 4-bit palette image with Adam7 passes, written by make_fixtures.py (atlas-image).
    let bytes = include_bytes!("../tests/data/low_depth_interlaced.png");
    let expected = include_bytes!("../tests/data/low_depth_interlaced.rgba");
    let t = texture(bytes, &ImportSettings::default());
    assert_eq!((t.width, t.height), (13, 9));
    assert_eq!(t.channels, ChannelLayout::Rgba8);
    assert!(t.data == expected, "the imported pixels differ");
}

#[test]
fn texture_over_max_size_is_downsized_not_refused() {
    let settings = ImportSettings {
        max_size: 4,
        ..ImportSettings::default()
    };
    let t = texture(&png(8, 8), &settings);
    assert_eq!((t.width, t.height), (4, 4));
    let filtered = atlas_image::MipLevel::new(8, 8, pixels(8, 8))
        .unwrap()
        .fit(true, 4);
    assert_eq!(t.data, filtered.rgba(), "the mip filter, in linear light");
    // A side that is not a power of two halves until it fits: 9 by 3 is 4 by 1.
    let odd = texture(&png(9, 3), &settings);
    assert_eq!((odd.width, odd.height), (4, 1));
    // Within the size the pixels are kept as they are, and 0 keeps every size.
    assert_eq!(texture(&png(4, 2), &settings).data, pixels(4, 2));
    assert_eq!(texture(&png(8, 8), &ImportSettings::default()).width, 8);
    // A JPEG is downsized the same way.
    let jpeg = include_bytes!("../tests/data/red_8x8.jpg");
    match crate::JpegImporter.import(jpeg, &settings).unwrap() {
        Imported::Texture(t) => assert_eq!((t.width, t.height), (4, 4)),
        other => panic!("not a texture: {other:?}"),
    }
}

#[test]
fn hard_cap_still_refuses_with_its_code() {
    let settings = ImportSettings {
        max_side: 8,
        max_size: 4,
        ..ImportSettings::default()
    };
    assert_eq!(code(&png(9, 2), &settings), "ATL-IMPORT-0003");
    assert_eq!(code(&png(2, 9), &settings), "ATL-IMPORT-0003");
    assert_eq!(
        texture(&png(8, 8), &settings).width,
        4,
        "at the cap it is downsized"
    );
}

#[test]
fn the_sampler_of_the_settings_is_kept_and_hashed() {
    let nearest = ImportSettings {
        sampler: crate::TextureSampler {
            mag: crate::TextureFilter::Nearest,
            min: crate::TextureFilter::Nearest,
            mip: crate::TextureFilter::Nearest,
            wrap_u: crate::TextureWrap::Clamp,
            ..crate::TextureSampler::default()
        },
        ..ImportSettings::default()
    };
    let a = texture(&png(4, 4), &ImportSettings::default());
    let b = texture(&png(4, 4), &nearest);
    assert_eq!(b.sampler, nearest.sampler);
    assert_eq!(a.data, b.data);
    assert_ne!(a.content_hash, b.content_hash);
    // The default sampler adds nothing: the hash of a plain texture is what it was.
    assert_eq!(
        a.content_hash,
        TextureAsset::new(4, 4, ColourSpace::Srgb, pixels(4, 4))
            .unwrap()
            .content_hash
    );
}
