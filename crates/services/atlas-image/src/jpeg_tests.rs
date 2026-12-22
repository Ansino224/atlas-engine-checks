//! JPEG through the decoder trait: fixtures made by Pillow (`tests/data/make_jpeg_fixtures.py`)
//! decode to the pixels libjpeg gives within a stated tolerance, the size limit applies before
//! the pixels are decoded, and damaged files are errors, never a panic.

use crate::{decoder_for, Image, Jpeg, PictureDecoder, Png};

const RED: &[u8] = include_bytes!("../tests/data/red_8x8.jpg");
const LIMIT: u32 = 1 << 14; // fixed: far above every fixture

/// The largest channel difference between two RGBA buffers of the same length.
fn largest_difference(a: &[u8], b: &[u8]) -> u8 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0)
}

#[test]
fn a_red_jpeg_decodes_to_red_pixels() {
    let image = Image::from_jpeg(RED, LIMIT).unwrap();
    assert_eq!((image.width(), image.height()), (8, 8));
    for pixel in image.rgba().chunks_exact(4) {
        assert!(
            pixel[0] >= 250 && pixel[1] <= 5 && pixel[2] <= 5,
            "{pixel:?}"
        );
        assert_eq!(pixel[3], 255, "opaque");
    }
}

#[test]
fn baseline_progressive_and_grey_jpegs_match_libjpeg_within_the_tolerance() {
    // fixed: inverse DCT and chroma upsampling differ between decoders by a few levels
    const TOLERANCE: u8 = 4;
    for (jpeg, rgba, size) in [
        (
            &include_bytes!("../tests/data/gradient_420.jpg")[..],
            &include_bytes!("../tests/data/gradient_420.rgba")[..],
            (24, 16),
        ),
        (
            include_bytes!("../tests/data/gradient_prog.jpg"),
            include_bytes!("../tests/data/gradient_prog.rgba"),
            (24, 16),
        ),
        (
            include_bytes!("../tests/data/grey.jpg"),
            include_bytes!("../tests/data/grey.rgba"),
            (16, 8),
        ),
    ] {
        let image = Image::from_jpeg(jpeg, LIMIT).unwrap();
        assert_eq!((image.width(), image.height()), size);
        let difference = largest_difference(image.rgba(), rgba);
        assert!(difference <= TOLERANCE, "differs by {difference}");
    }
}

#[test]
fn the_same_jpeg_decodes_to_the_same_bytes_every_time() {
    let first = Image::from_jpeg(RED, LIMIT).unwrap();
    for _ in 0..3 {
        assert_eq!(Image::from_jpeg(RED, LIMIT).unwrap(), first);
    }
}

#[test]
fn the_size_comes_from_the_header_and_the_limit_refuses_before_decoding() {
    assert_eq!(Jpeg.size(RED).unwrap(), (8, 8));
    let error = Image::from_jpeg(RED, 7).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-IMAGE-0007");
    assert!(Image::from_jpeg(RED, 8).is_ok(), "the limit is inclusive");
}

#[test]
fn the_decoder_is_chosen_by_the_first_bytes() {
    assert_eq!(decoder_for(RED).map(PictureDecoder::format), Some("jpeg"));
    let png = crate::encode_png(1, 1, &[1, 2, 3, 4]).unwrap();
    assert_eq!(decoder_for(&png).map(PictureDecoder::format), Some("png"));
    assert_eq!(Png.size(&png).unwrap(), (1, 1));
    assert_eq!(Png.decode(&png, LIMIT).unwrap().rgba(), [1, 2, 3, 4]);
    assert!(decoder_for(b"GIF89a").is_none());
    assert!(decoder_for(&[]).is_none());
}

#[test]
fn damaged_jpegs_are_coded_errors_never_a_panic() {
    assert_eq!(
        Image::from_jpeg(b"not a jpeg", LIMIT)
            .unwrap_err()
            .code()
            .to_string(),
        "ATL-IMAGE-0007"
    );
    for cut in 0..RED.len() {
        let _ = Image::from_jpeg(&RED[..cut], 64);
    }
    let mut state = 0x2545_f491_u32;
    for _ in 0..400 {
        let mut bytes = RED.to_vec();
        for _ in 0..4 {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let at = state as usize % bytes.len();
            bytes[at] ^= (state >> 24) as u8 | 1;
        }
        // A flipped size field must not make the test allocate gigabytes: a small limit.
        if let Ok(image) = Image::from_jpeg(&bytes, 64) {
            assert_eq!(
                image.rgba().len(),
                image.width() as usize * image.height() as usize * 4
            );
        }
    }
}
