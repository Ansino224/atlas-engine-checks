//! Fuzz-lite: damaged PNG files never panic and never claim more pixels than they carry.

use atlas_core::fuzz::mutations;

use crate::png::{decode_png, encode_png};

#[test]
fn damaged_pngs_never_panic_and_sizes_agree() {
    let (width, height) = (9_u32, 5_u32);
    let rgba: Vec<u8> = (0..width * height * 4)
        .map(|i| (i * 7 % 251) as u8)
        .collect();
    let valid = encode_png(width, height, &rgba).unwrap();
    let mut decoded = 0_u32;
    for bytes in mutations(&valid, 30_000) {
        if let Ok((w, h, pixels)) = decode_png(&bytes) {
            decoded += 1;
            assert_eq!(pixels.len() as u64, u64::from(w) * u64::from(h) * 4);
        }
    }
    assert!(decoded > 10, "only {decoded} damaged files still decode");
}

#[test]
fn damaged_low_depth_and_interlaced_pngs_never_panic_and_sizes_agree() {
    // Every image of tests/data/depths (sub-byte depths, 16-bit, colour keys, Adam7) damaged in
    // turn: at least 20 000 copies in all. The output must always match the size it claims.
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/depths");
    let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "png"))
        .collect();
    paths.sort();
    let per_file = 20_000 / paths.len() as u64 + 1;
    let mut total = 0_u64;
    for path in &paths {
        let valid = std::fs::read(path).unwrap();
        for bytes in mutations(&valid, per_file) {
            total += 1;
            if let Ok((w, h, pixels)) = decode_png(&bytes) {
                assert_eq!(pixels.len() as u64, u64::from(w) * u64::from(h) * 4);
            }
        }
    }
    assert!(total >= 20_000, "only {total} copies");
}

#[test]
fn damaged_compressed_pngs_never_panic_and_sizes_agree() {
    let mut total = 0_u32;
    for name in [
        "pillow_rgba",
        "pillow_palette",
        "filters_rgb",
        "pillow_graya",
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data")
            .join(format!("{name}.png"));
        let valid = std::fs::read(path).unwrap();
        for bytes in mutations(&valid, 5_000) {
            total += 1;
            if let Ok((w, h, pixels)) = decode_png(&bytes) {
                assert_eq!(pixels.len() as u64, u64::from(w) * u64::from(h) * 4);
            }
        }
    }
    assert_eq!(total, 20_000);
}
