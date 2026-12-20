//! Tests of `compare`.

use proptest::prelude::*;

use super::{compare, diff_image};
use crate::Image;

fn image(width: u32, height: u32, seed: u32) -> Image {
    let rgba = (0..width * height * 4)
        .map(|i| {
            if i % 4 == 3 {
                255
            } else {
                (i.wrapping_add(seed).wrapping_mul(2_654_435_761) >> 12) as u8
            }
        })
        .collect();
    Image::new(width, height, rgba).unwrap()
}

#[test]
fn equal_images_have_no_error_and_perfect_similarity() {
    let a = image(16, 16, 1);
    let m = compare(&a, &a.clone()).unwrap();
    assert_eq!((m.max_diff, m.differing_pixels), (0, 0));
    assert!((m.mse).abs() < f64::EPSILON && m.psnr.is_infinite());
    assert!((m.ssim - 1.0).abs() < 1e-12);
}

#[test]
fn one_changed_channel_gives_the_exact_error_values() {
    let a = Image::new(2, 2, vec![0; 16]).unwrap();
    let mut bytes = vec![0; 16];
    bytes[0] = 10; // red of the first pixel
    bytes[7] = 200; // alpha of the second pixel: counted as differing, not in the colour error
    let b = Image::new(2, 2, bytes).unwrap();
    let m = compare(&a, &b).unwrap();
    assert_eq!((m.max_diff, m.differing_pixels), (200, 2));
    // 10^2 summed over 4 pixels x 3 channels.
    assert!((m.mse - 100.0 / 12.0).abs() < 1e-12, "{}", m.mse);
    assert!((m.psnr - 10.0 * (255.0_f64 * 255.0 / m.mse).log10()).abs() < 1e-12);
}

#[test]
fn known_answers_by_hand() {
    // Every colour channel one level apart: mse 1, PSNR 10 log10(255^2) = 48.1308 dB.
    let flat = |v: u8| {
        let mut rgba = Vec::new();
        for _ in 0..8 * 8 {
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
        Image::new(8, 8, rgba).unwrap()
    };
    let m = compare(&flat(100), &flat(101)).unwrap();
    assert!((m.mse - 1.0).abs() < 1e-12);
    assert!((m.psnr - 48.130_803).abs() < 1e-5, "{}", m.psnr);
    // Two flat greys have no variance, so SSIM has a closed form: (2ab + C1) / (a^2 + b^2 + C1).
    let c1 = (0.01_f64 * 255.0).powi(2);
    let (a, b) = (100.0_f64, 110.0_f64);
    let expected = (2.0 * a * b + c1) / (a * a + b * b + c1);
    // Luminance of a grey is the grey itself (the weights add up to 1).
    let m = compare(&flat(100), &flat(110)).unwrap();
    assert!(
        (m.ssim - expected).abs() < 1e-9,
        "{} against {expected}",
        m.ssim
    );
}

#[test]
fn the_metrics_are_symmetric() {
    let (a, b) = (image(20, 12, 1), image(20, 12, 99));
    let (ab, ba) = (compare(&a, &b).unwrap(), compare(&b, &a).unwrap());
    assert_eq!(ab, ba);
}

#[test]
fn more_noise_means_lower_psnr_and_lower_ssim() {
    let base = image(32, 32, 5);
    let noisy = |amplitude: u8| {
        let rgba = base
            .rgba()
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                if i % 4 == 3 {
                    v
                } else if (i / 4) % 2 == 0 {
                    v.saturating_add(amplitude)
                } else {
                    v.saturating_sub(amplitude)
                }
            })
            .collect();
        Image::new(32, 32, rgba).unwrap()
    };
    let small = compare(&base, &noisy(2)).unwrap();
    let large = compare(&base, &noisy(40)).unwrap();
    assert!(small.psnr > large.psnr);
    assert!(small.ssim > large.ssim);
    assert!(small.ssim < 1.0 && large.ssim > -1.0);
}

#[test]
fn structure_matters_more_than_brightness_for_ssim() {
    // The same flat grey gradient, brightened a little, stays similar; a flipped one does not.
    let ramp = |flip: bool, lift: u8| {
        let mut rgba = Vec::new();
        for _y in 0..16_u32 {
            for x in 0..16_u32 {
                let v = u8::try_from(if flip { 15 - x } else { x } * 16).unwrap_or(255);
                let v = v.saturating_add(lift);
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        Image::new(16, 16, rgba).unwrap()
    };
    let original = ramp(false, 0);
    let brighter = compare(&original, &ramp(false, 8)).unwrap();
    let flipped = compare(&original, &ramp(true, 0)).unwrap();
    assert!(brighter.ssim > 0.9, "{}", brighter.ssim);
    assert!(flipped.ssim < brighter.ssim - 0.5, "{}", flipped.ssim);
}

#[test]
fn images_smaller_than_a_window_still_compare() {
    let (a, b) = (image(3, 2, 1), image(3, 2, 2));
    let m = compare(&a, &b).unwrap();
    assert!(m.ssim.is_finite() && m.ssim <= 1.0);
    assert!((compare(&a, &a).unwrap().ssim - 1.0).abs() < 1e-12);
}

#[test]
fn different_sizes_are_an_error() {
    let error = compare(&image(2, 2, 0), &image(3, 2, 0))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("IMAGE-0003") && error.contains("2x2") && error.contains("3x2"),
        "{error}"
    );
    assert!(diff_image(&image(2, 2, 0), &image(3, 2, 0)).is_err());
}

#[test]
fn the_diff_picture_marks_only_the_pixels_that_differ() {
    let a = Image::new(2, 1, vec![5, 5, 5, 255, 5, 5, 5, 255]).unwrap();
    let b = Image::new(2, 1, vec![5, 5, 5, 255, 5, 6, 5, 255]).unwrap();
    let diff = diff_image(&a, &b).unwrap();
    assert_eq!(diff.pixel(0, 0), Some([16, 16, 16, 255]));
    let marked = diff.pixel(1, 0).unwrap();
    assert!(
        marked[0] > 80 && marked[1] == 0,
        "a difference of 1 is still visible: {marked:?}"
    );
}

proptest! {
    #[test]
    fn ssim_stays_in_range_and_equal_images_are_exactly_one(
        w in 1_u32..20, h in 1_u32..20, s1 in any::<u32>(), s2 in any::<u32>()
    ) {
        let (a, b) = (image(w, h, s1), image(w, h, s2));
        let m = compare(&a, &b).unwrap();
        prop_assert!(m.ssim <= 1.0 + 1e-9 && m.ssim >= -1.0 - 1e-9, "{}", m.ssim);
        prop_assert!((compare(&a, &a).unwrap().ssim - 1.0).abs() < 1e-9);
        prop_assert!(m.psnr > 0.0 || m.psnr.is_infinite());
    }
}
