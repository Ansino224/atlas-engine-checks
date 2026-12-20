//! The icon of an export: which pictures are taken, the sizes made of one and their layout.

use atlas_image::brand::app_icon;
use atlas_image::Image;
use proptest::prelude::*;

use super::{bitmap, icon_resources, read_icon};
use crate::export::export_project_with;
use crate::export_tests::Rig;
use crate::pe_resources::{read, Id, Resource, GROUP_ICON, ICON};

const SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];

fn plain(width: u32, height: u32, colour: [u8; 4]) -> Image {
    let pixels = width as usize * height as usize;
    Image::new(width, height, colour.repeat(pixels)).unwrap()
}

fn half(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// The pictures of an icon in the order of its group.
fn pictures(resources: &[Resource]) -> Vec<&[u8]> {
    resources
        .iter()
        .filter(|r| r.kind == Id::Number(ICON))
        .map(|r| r.bytes.as_slice())
        .collect()
}

#[test]
fn a_bad_icon_is_a_coded_error() {
    let png = |w, h| plain(w, h, [1, 2, 3, 255]).to_png().unwrap();
    let whole = png(256, 256);
    let cases: Vec<(Vec<u8>, &str)> = vec![
        (Vec::new(), "PNG or JPEG"),
        (b"GIF89a".to_vec(), "PNG or JPEG"),
        (png(256, 255), "square"),
        (png(255, 256), "square"),
        (png(255, 255), "256 to 1024"),
        (png(1025, 1025), "256 to 1024"),
        (whole[..whole.len() / 2].to_vec(), "ATL-IMAGE"),
        (whole[..20].to_vec(), "ATL-IMAGE"),
    ];
    for (bytes, why) in cases {
        let error = read_icon("art/icon.png", &bytes).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-EXPORT-0014", "{error}");
        assert!(error.to_string().contains(why), "{why}: {error}");
        assert!(error.to_string().contains("art/icon.png"), "{error}");
    }
    for side in [256, 1024] {
        let icon = read_icon("art/icon.png", &png(side, side)).unwrap();
        assert_eq!(icon.width(), side);
    }
}

#[test]
fn an_icon_has_every_size_and_its_group() {
    let resources = icon_resources(&plain(300, 300, [10, 20, 30, 255])).unwrap();
    let group = resources
        .iter()
        .find(|r| r.kind == Id::Number(GROUP_ICON))
        .unwrap();
    assert_eq!(group.name, Id::Number(1));
    assert_eq!(
        (
            half(&group.bytes, 0),
            half(&group.bytes, 2),
            half(&group.bytes, 4)
        ),
        (0, 1, 6)
    );
    assert_eq!(group.bytes.len(), 6 + 6 * 14);
    let pictures = pictures(&resources);
    assert_eq!(pictures.len(), 6);
    for (i, (size, picture)) in SIZES.iter().zip(&pictures).enumerate() {
        let entry = &group.bytes[6 + i * 14..];
        // A side of 256 is written as 0.
        assert_eq!(
            (u32::from(entry[0]), u32::from(entry[1])),
            (size % 256, size % 256)
        );
        assert_eq!((half(entry, 4), half(entry, 6)), (1, 32));
        assert_eq!(word(entry, 8) as usize, picture.len());
        assert_eq!(usize::from(half(entry, 12)), i + 1);
        assert_eq!(
            resources.iter().find(|r| r.bytes == *picture).unwrap().name,
            Id::Number(half(entry, 12))
        );
        if *size == 256 {
            let image = Image::from_png(picture).unwrap();
            assert_eq!((image.width(), image.height()), (256, 256));
            assert_eq!(image.pixel(100, 100), Some([10, 20, 30, 255]));
            continue;
        }
        assert_eq!(word(picture, 0), 40);
        assert_eq!((word(picture, 4), word(picture, 8)), (*size, size * 2));
        assert_eq!((half(picture, 12), half(picture, 14)), (1, 32));
        assert_eq!(
            picture[40..44],
            [30, 20, 10, 255],
            "blue, green, red, alpha"
        );
        let mask = size.div_ceil(32) * 4 * size;
        assert_eq!(picture.len() as u32, 40 + size * size * 4 + mask);
        assert!(picture[(40 + size * size * 4) as usize..]
            .iter()
            .all(|b| *b == 0));
    }
}

#[test]
fn rows_run_upwards_and_clear_pixels_are_masked() {
    // The upper half is red, the lower half clear.
    let mut rgba = [255, 0, 0, 255].repeat(256 * 128);
    rgba.extend([9, 9, 9, 0].repeat(256 * 128));
    let resources = icon_resources(&Image::new(256, 256, rgba).unwrap()).unwrap();
    let small = pictures(&resources)[0];
    assert_eq!(small[40..44], [0, 0, 0, 0], "the last row first");
    let last = 40 + 15 * 16 * 4;
    assert_eq!(small[last..last + 4], [0, 0, 255, 255]);
    let mask = &small[40 + 16 * 16 * 4..];
    assert_eq!(mask[..4], [0xff, 0xff, 0, 0]);
    assert_eq!(mask[15 * 4..], [0, 0, 0, 0]);
}

/// The first pixel of a row is the highest bit of its mask.
#[test]
fn the_mask_runs_from_the_highest_bit() {
    let rgba: Vec<u8> = (0..256 * 256)
        .flat_map(|i| [1, 2, 3, if i % 256 < 16 { 0 } else { 255 }])
        .collect();
    let resources = icon_resources(&Image::new(256, 256, rgba).unwrap()).unwrap();
    let mask = &pictures(&resources)[0][40 + 16 * 16 * 4..];
    assert_eq!(mask[..4], [0x80, 0, 0, 0]);
}

/// The colour of a clear pixel does not bleed into its neighbours.
#[test]
fn a_smaller_size_weighs_colours_by_their_alpha() {
    let mut rgba = Vec::new();
    for _ in 0..256 {
        for x in 0..256_u32 {
            rgba.extend(if x % 2 == 0 {
                [200, 100, 50, 255]
            } else {
                [0, 0, 0, 0]
            });
        }
    }
    let resources = icon_resources(&Image::new(256, 256, rgba).unwrap()).unwrap();
    for (size, picture) in SIZES.iter().zip(pictures(&resources)).take(5) {
        if matches!(size, 16 | 32 | 64) {
            assert_eq!(picture[40..44], [50, 100, 200, 128], "{size}");
        }
        assert_eq!(picture[40..43], [50, 100, 200], "{size}");
    }
}

/// An export with no picture of its own carries the engine's app icon, drawn at each size (not
/// one picture scaled down), so the export and the Studio show one mark.
#[test]
fn default_export_icon_is_the_app_icon() {
    let rig = Rig::new();
    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    let exe = std::fs::read(report.out.join("fall.exe")).unwrap();
    let mut icons: Vec<Resource> = read(&exe)
        .unwrap()
        .into_iter()
        .filter(|r| r.kind == Id::Number(ICON))
        .collect();
    icons.sort_by_key(|r| match r.name {
        Id::Number(n) => n,
        Id::Text(_) => u16::MAX,
    });
    assert_eq!(icons.len(), SIZES.len());
    for (side, icon) in SIZES.iter().zip(&icons) {
        let drawn = app_icon(*side).unwrap();
        if *side == 256 {
            assert_eq!(Image::from_png(&icon.bytes).unwrap(), drawn);
        } else {
            assert_eq!(icon.bytes, bitmap(&drawn), "{side}");
        }
    }
}

proptest! {
    #[test]
    fn a_damaged_icon_never_panics(
        cut in 0_usize..263_000,
        edits in prop::collection::vec((0_usize..200, any::<u8>()), 0..8),
        other in prop::collection::vec(any::<u8>(), 0..200),
    ) {
        let mut bytes = plain(256, 256, [1, 2, 3, 255]).to_png().unwrap();
        for (at, value) in edits {
            bytes[at] = value;
        }
        let _ = read_icon("a.png", &bytes);
        let _ = read_icon("a.png", &bytes[..cut.min(bytes.len())]);
        let _ = read_icon("a.png", &other);
        let _ = read_icon("a.jpg", &[&[0xff, 0xd8, 0xff], other.as_slice()].concat());
    }
}
