//! The own baseline JPEG encoder (HS-15b): what it writes is read back by the adopted reader
//! (`zune-jpeg`) close to the original, the same input gives the same bytes, any size encodes,
//! a flat picture stays flat, and a quality outside 1 to 100 is refused.

use proptest::prelude::*;

use crate::jpeg_encode::{entropy_coded, forward_dct, Planes, HUFFMAN_TABLES, ZIGZAG};
use crate::{compare, Image};

const LIMIT: u32 = 1 << 14; // fixed: far above every picture these tests make

/// Subsamples per pixel side of [`render_like`]: 16 samples a pixel, like an anti-aliased render.
const SUB: i64 = 4; // fixed: the anti-aliasing of the fixture

/// The scene of [`render_like`] at one subsample `(x, y)`, in subsample units of a picture
/// `w` by `h` subsamples.
fn scene(x: i64, y: i64, w: i64, h: i64) -> [i64; 3] {
    let horizon = h * 3 / 5;
    let (cx, cy, radius) = (w / 2, h / 2, h.min(w) / 4);
    let mut colour = if y < horizon {
        // sky: blue at the top, pale near the horizon
        let height = y * 255 / horizon.max(1);
        [
            60 + height * 120 / 255,
            110 + height * 100 / 255,
            200 + height * 40 / 255,
        ]
    } else {
        // floor: a checker of two greys with a gentle falloff
        let fall = (y - horizon) * 60 / (h - horizon).max(1);
        let cell = ((x * 8 / w.max(1)) + (y * 8 / h.max(1))) % 2;
        let base = if cell == 0 { 150 } else { 110 };
        [base - fall / 2, base - fall / 3, base - fall / 4]
    };
    let (dx, dy) = (x - cx, y - cy);
    if dx * dx + dy * dy <= radius * radius {
        // ball: orange, lit from the top left
        let light = 255 - ((dx + radius) * 60 + (dy + radius) * 90) / (2 * radius).max(1);
        colour = [light.clamp(40, 255), (light * 6 / 10).clamp(20, 255), 30];
    }
    // a pale pole two pixels wide, off the pixel grid
    if (w / 5..w / 5 + 2 * SUB).contains(&(x + SUB / 2)) {
        colour = [250, 250, 245];
    }
    colour
}

/// A render-like picture: a sky gradient, a lit ball, a checkered floor and a thin pale pole,
/// anti-aliased with 16 samples a pixel as an editor render is. Built from integer arithmetic
/// only, so it is the same on every machine.
fn render_like(width: u32, height: u32) -> Image {
    let (w, h) = (i64::from(width), i64::from(height));
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0_i64; 3];
            for sy in 0..SUB {
                for sx in 0..SUB {
                    let colour = scene(x * SUB + sx, y * SUB + sy, w * SUB, h * SUB);
                    for (total, value) in sum.iter_mut().zip(colour) {
                        *total += value.clamp(0, 255);
                    }
                }
            }
            let count = SUB * SUB;
            rgba.extend(sum.map(|total| ((total + count / 2) / count) as u8));
            rgba.push(255);
        }
    }
    Image::new(width, height, rgba).unwrap()
}

/// [`render_like`] in grey: chroma is flat, so only the luma path (DCT, quantisation, entropy
/// coding) is measured.
fn grey_like(width: u32, height: u32) -> Image {
    let grey = render_like(width, height)
        .rgba()
        .chunks_exact(4)
        .flat_map(|p| {
            let v = ((u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])) / 3) as u8;
            [v, v, v, 255]
        })
        .collect();
    Image::new(width, height, grey).unwrap()
}

fn round_trip(image: &Image, quality: u8) -> Image {
    let bytes = image.to_jpeg(quality).unwrap();
    Image::from_jpeg(&bytes, LIMIT).unwrap()
}

#[test]
fn jpeg_round_trip_keeps_psnr_above_38_db() {
    let image = render_like(320, 184);
    let bytes = image.to_jpeg(85).unwrap();
    assert_eq!(&bytes[..2], &[0xFF, 0xD8], "starts with SOI");
    assert_eq!(&bytes[bytes.len() - 2..], &[0xFF, 0xD9], "ends with EOI");
    assert!(
        bytes.windows(2).any(|w| w == [0xFF, 0xC0]),
        "a baseline frame (SOF0)"
    );
    let back = Image::from_jpeg(&bytes, LIMIT).unwrap();
    assert_eq!((back.width(), back.height()), (320, 184));
    let metrics = compare(&image, &back).unwrap();
    assert!(metrics.psnr >= 38.0, "PSNR {} dB", metrics.psnr);
    assert!(metrics.ssim >= 0.97, "SSIM {}", metrics.ssim);
    // every pixel is opaque: JPEG has no alpha
    assert!(back.rgba().chunks_exact(4).all(|p| p[3] == 255));
}

#[test]
fn jpeg_higher_quality_is_larger_and_closer() {
    let image = render_like(256, 160);
    let (low, mid, high) = (
        image.to_jpeg(30).unwrap(),
        image.to_jpeg(85).unwrap(),
        image.to_jpeg(90).unwrap(),
    );
    assert!(low.len() < mid.len() && mid.len() < high.len());
    let psnr = |q| compare(&image, &round_trip(&image, q)).unwrap().psnr;
    assert!(psnr(30) < psnr(85) && psnr(85) < psnr(90) && psnr(90) < psnr(100));
}

#[test]
fn jpeg_luma_at_quality_100_is_nearly_lossless() {
    // quality 100 divides by one everywhere and a grey picture has flat chroma, so only the
    // rounding of the integer DCT and of the reader is left
    let grey = grey_like(320, 184);
    let metrics = compare(&grey, &round_trip(&grey, 100)).unwrap();
    assert!(metrics.psnr >= 60.0, "PSNR {} dB", metrics.psnr);
    assert!(
        metrics.max_diff <= 3,
        "largest difference {}",
        metrics.max_diff
    );
    let metrics = compare(&grey, &round_trip(&grey, 85)).unwrap();
    assert!(metrics.psnr >= 44.0, "PSNR {} dB at 85", metrics.psnr);
}

#[test]
fn jpeg_encode_is_deterministic() {
    let image = render_like(97, 61);
    let first = image.to_jpeg(85).unwrap();
    let second = image.clone().to_jpeg(85).unwrap();
    assert_eq!(first, second);
    assert_ne!(
        first,
        image.to_jpeg(86).unwrap(),
        "the quality reaches the file"
    );
}

#[test]
fn jpeg_odd_sizes_encode() {
    for (width, height) in [
        (1, 1),
        (2, 1),
        (1, 40),
        (7, 3),
        (8, 8),
        (15, 17),
        (16, 16),
        (17, 9),
        (33, 31),
    ] {
        let image = render_like(width, height);
        let back = round_trip(&image, 90);
        assert_eq!((back.width(), back.height()), (width, height));
    }
    // a smooth picture of an odd size is still close at the edges the padding touches
    let mut rgba = Vec::new();
    for y in 0..21_u32 {
        for x in 0..19_u32 {
            rgba.extend([(x * 10) as u8, (y * 9) as u8, 128, 255]);
        }
    }
    let smooth = Image::new(19, 21, rgba).unwrap();
    let metrics = compare(&smooth, &round_trip(&smooth, 90)).unwrap();
    assert!(metrics.psnr >= 38.0, "PSNR {} dB", metrics.psnr);
}

#[test]
fn jpeg_of_one_colour_is_one_colour() {
    for colour in [[200_u8, 100, 50], [0, 0, 0], [255, 255, 255], [12, 240, 99]] {
        let rgba = colour
            .iter()
            .chain(&[255])
            .copied()
            .cycle()
            .take(37 * 23 * 4)
            .collect();
        let image = Image::new(37, 23, rgba).unwrap();
        let back = round_trip(&image, 85);
        let first = back.pixel(0, 0).unwrap();
        assert!(
            back.rgba().chunks_exact(4).all(|p| p == first),
            "{colour:?} is not flat after the round trip"
        );
        for channel in 0..3 {
            assert!(
                first[channel].abs_diff(colour[channel]) <= 2,
                "{colour:?} came back as {first:?}"
            );
        }
    }
}

#[test]
fn jpeg_quality_out_of_range_is_refused() {
    let image = render_like(16, 16);
    for quality in [0, 101, 255] {
        let error = image.to_jpeg(quality).unwrap_err().to_string();
        assert!(error.contains("ATL-IMAGE-0001"), "{error}");
        assert!(error.contains(&quality.to_string()), "{error}");
    }
    for quality in [1, 50, 100] {
        assert!(image.to_jpeg(quality).is_ok(), "quality {quality}");
    }
}

#[test]
fn jpeg_side_over_the_frame_limit_is_refused() {
    let wide = Image::new(65_536, 1, vec![0; 65_536 * 4]).unwrap();
    let error = wide.to_jpeg(85).unwrap_err().to_string();
    assert!(
        error.contains("ATL-IMAGE-0001") && error.contains("65535"),
        "{error}"
    );
    let widest = Image::new(65_535, 1, vec![0; 65_535 * 4]).unwrap();
    assert!(widest.to_jpeg(85).is_ok());
}

#[test]
fn jpeg_zigzag_is_a_permutation_in_diagonal_order() {
    let mut seen = [false; 64];
    for &index in &ZIGZAG {
        seen[usize::from(index)] = true;
    }
    assert!(seen.iter().all(|&s| s));
    // neighbours along the scan are one step apart on an anti-diagonal or turn at an edge
    for pair in ZIGZAG.windows(2) {
        let (a, b) = (i32::from(pair[0]), i32::from(pair[1]));
        let (ax, ay, bx, by) = (a % 8, a / 8, b % 8, b / 8);
        assert!((ax - bx).abs() <= 1 && (ay - by).abs() <= 1, "{a} -> {b}");
    }
    assert_eq!(&ZIGZAG[..6], &[0, 1, 8, 16, 9, 2]);
}

#[test]
fn jpeg_standard_huffman_tables_are_complete() {
    for (index, table) in HUFFMAN_TABLES.iter().enumerate() {
        let counted: usize = table.counts.iter().map(|&c| usize::from(c)).sum();
        assert_eq!(counted, table.symbols.len(), "table {index}");
        // a valid prefix code that leaves the all-ones code free (Annex C)
        let mut space = 1_u32 << 16;
        for (length, &count) in table.counts.iter().enumerate() {
            space -= u32::from(count) << (15 - length);
        }
        assert!(space > 0, "table {index} uses the all-ones code");
        let mut symbols = table.symbols.to_vec();
        symbols.sort_unstable();
        symbols.dedup();
        assert_eq!(
            symbols.len(),
            table.symbols.len(),
            "table {index} repeats a symbol"
        );
    }
    // DC tables code the sizes 0 to 11; AC tables every run 0 to 15 with size 1 to 10, EOB, ZRL
    for table in &HUFFMAN_TABLES[..2] {
        assert_eq!(table.symbols, &(0..12).collect::<Vec<u8>>()[..]);
    }
    for table in &HUFFMAN_TABLES[2..] {
        for run in 0..16_u8 {
            for size in 1..=10_u8 {
                assert!(table.symbols.contains(&(run << 4 | size)));
            }
        }
        assert!(table.symbols.contains(&0x00) && table.symbols.contains(&0xF0));
    }
}

/// Packs a string of `0` and `1` as a scan ends: padded with ones, a zero after each `0xFF`.
fn packed(bits: &str) -> Vec<u8> {
    let mut bits: Vec<u8> = bits
        .bytes()
        .filter(|b| *b != b' ')
        .map(|b| b - b'0')
        .collect();
    while !bits.len().is_multiple_of(8) {
        bits.push(1);
    }
    let mut out = Vec::new();
    for byte in bits.chunks(8) {
        let value = byte.iter().fold(0_u8, |acc, bit| acc << 1 | bit);
        out.push(value);
        if value == 0xFF {
            out.push(0);
        }
    }
    out
}

#[test]
fn jpeg_entropy_coding_matches_the_standard_codes() {
    // block one: DC 0, sixteen zeros then 1 (one ZRL), end of block
    let mut first = [0; 64];
    first[17] = 1;
    // block two: DC -3 (a difference of -3), thirty-two zeros then -2 (two ZRL), end of block
    let mut second = [0; 64];
    second[0] = -3;
    second[33] = -2;
    // block three: DC -3 again (difference 0) and only zeros
    let mut third = [0; 64];
    third[0] = -3;
    // standard luma codes: DC size 0 `00`, size 2 `011`; AC 0x01 `00`, 0x02 `01`,
    // EOB `1010`, ZRL `11111111001`; a negative value is stored as its ones' complement
    let expected = packed(concat!(
        "00 11111111001 00 1 1010 ",
        "011 00 11111111001 11111111001 01 01 1010 ",
        "00 1010",
    ));
    assert_eq!(entropy_coded(&[first, second, third]), expected);
    // the last coefficient of a block, and the largest AC value a baseline file stores
    let mut last = [0; 64];
    last[63] = 1023;
    let ones = "1".repeat(10);
    let expected = packed(&format!(
        "00 11111111001 11111111001 11111111001 1111111111110100 {ones}"
    ));
    assert_eq!(entropy_coded(&[last]), expected);
}

#[test]
fn jpeg_colour_planes_are_exact() {
    // red and white columns: JFIF YCbCr of red is (76.2, 85.0, 255.5), of white (255, 128, 128)
    let red_white = [255, 0, 0, 255, 255, 255, 255, 255].repeat(2);
    let planes = Planes::of(2, 2, &red_white);
    assert_eq!(planes.width, 16, "padded to a whole 16 by 16 unit");
    assert_eq!(
        (planes.luma[0], planes.luma[1], planes.luma[15]),
        (76, 255, 255)
    );
    assert_eq!(planes.luma[16 * 15], 76, "the last row repeats");
    // chroma averages 2 by 2 and rounds half up: (85 + 128) / 2 = 106.5, (255 + 128) / 2 = 191.5
    assert_eq!((planes.blue[0], planes.red[0]), (107, 192));
    assert_eq!(
        (planes.blue[1], planes.red[1]),
        (128, 128),
        "padding is white"
    );
    assert_eq!(planes.blue.len(), 8 * 8);
}

#[test]
fn jpeg_dct_matches_the_exact_transform() {
    let samples: [i32; 64] =
        std::array::from_fn(|i| i32::from(((i * 37 + i * i * 11) % 256) as u8) - 128);
    let mut block = samples;
    forward_dct(&mut block);
    let mut worst = 0.0_f64;
    for v in 0..8 {
        for u in 0..8 {
            let scale = |k: usize| {
                if k == 0 {
                    std::f64::consts::FRAC_1_SQRT_2
                } else {
                    1.0
                }
            };
            let mut sum = 0.0;
            for y in 0..8 {
                for x in 0..8 {
                    let angle = |p: usize, k: usize| {
                        ((2 * p + 1) as f64 * k as f64 * std::f64::consts::PI / 16.0).cos()
                    };
                    sum += f64::from(samples[y * 8 + x]) * angle(x, u) * angle(y, v);
                }
            }
            // the integer transform returns eight times the orthonormal coefficient
            let exact = 8.0 * 0.25 * scale(u) * scale(v) * sum;
            worst = worst.max((f64::from(block[v * 8 + u]) - exact).abs());
        }
    }
    assert!(worst <= 3.0, "largest error {worst}");
}

#[test]
fn jpeg_sharpest_checker_survives_quality_100() {
    // a one-pixel black and white checker has AC values near 840 at quality 100: they must not
    // be cut to fit fewer bits
    let rgba = (0..32 * 32)
        .flat_map(|i| {
            let v = if (i % 32 + i / 32) % 2 == 0 { 0 } else { 255 };
            [v, v, v, 255]
        })
        .collect();
    let checker = Image::new(32, 32, rgba).unwrap();
    let metrics = compare(&checker, &round_trip(&checker, 100)).unwrap();
    assert!(
        metrics.max_diff <= 4,
        "largest difference {}",
        metrics.max_diff
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Any size and quality encodes to a file the reader takes back at the same size.
    #[test]
    fn jpeg_any_picture_reads_back_at_its_size(
        width in 1_u32..40,
        height in 1_u32..40,
        quality in 1_u8..=100,
        seed in any::<u32>(),
    ) {
        let mut state = seed | 1;
        let rgba = (0..width * height * 4)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 24) as u8
            })
            .collect();
        let image = Image::new(width, height, rgba).unwrap();
        let back = round_trip(&image, quality);
        prop_assert_eq!((back.width(), back.height()), (width, height));
    }
}

/// Prints the single-thread encode time of a 1920 by 1080 render (fastest of ten) and the file
/// size and PSNR at quality 85 and 90. Run in release:
/// `cargo test --release -p atlas-image --lib jpeg_encode_speed_report -- --ignored --nocapture`.
#[test]
#[ignore = "measurement, run by hand"]
fn jpeg_encode_speed_report() {
    let image = render_like(1920, 1080);
    for quality in [85, 90] {
        let best = (0..10)
            .map(|_| {
                let start = std::time::Instant::now();
                let bytes = image.to_jpeg(quality).unwrap();
                (start.elapsed().as_secs_f64(), bytes)
            })
            .fold((f64::MAX, Vec::new()), |a, b| if b.0 < a.0 { b } else { a });
        let back = Image::from_jpeg(&best.1, LIMIT).unwrap();
        println!(
            "jpeg 1920x1080 q{quality}: {:.1} ms, {} bytes, PSNR {:.2} dB",
            best.0 * 1e3,
            best.1.len(),
            compare(&image, &back).unwrap().psnr
        );
    }
}
