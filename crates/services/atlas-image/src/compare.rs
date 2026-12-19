// fixed-constants: constants of the SSIM definition
//! Measuring how different two images are.
//!
//! One number is not enough: a single wrong pixel and a slightly shifted shadow can have the same
//! error. The metrics are complementary: `max_diff` and `differing_pixels` catch isolated
//! mistakes, PSNR measures the overall error energy, and SSIM measures whether the structure
//! (edges, gradients) survived. Alpha is ignored by PSNR and SSIM; `max_diff` and
//! `differing_pixels` look at all four channels.

use atlas_core::{err, Result};

use crate::errors::SIZE_MISMATCH;
use crate::Image;

/// Side of the SSIM window and the step between windows, in pixels.
const WINDOW: usize = 8;
const STEP: usize = 4;

/// How two images differ.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// Largest difference of any channel of any pixel (0 to 255).
    pub max_diff: u8,
    /// Number of pixels in which any channel differs.
    pub differing_pixels: usize,
    /// Mean squared error over the red, green and blue channels (0 when the colour is equal).
    pub mse: f64,
    /// Peak signal-to-noise ratio in decibels over red, green and blue; infinite for equal
    /// colours. Higher is more alike; 40 dB is usually invisible, below 30 dB is clearly seen.
    pub psnr: f64,
    /// Mean structural similarity of the luminance over 8x8 windows (step 4): 1 for equal
    /// images, falling towards 0 (and, for inverted structure, below it).
    pub ssim: f64,
}

fn luminance(image: &Image) -> Vec<f64> {
    image
        .rgba()
        .chunks_exact(4)
        .map(|p| 0.299 * f64::from(p[0]) + 0.587 * f64::from(p[1]) + 0.114 * f64::from(p[2]))
        .collect()
}

/// A luminance plane: one value per pixel, row-major.
struct Plane<'a> {
    values: &'a [f64],
    width: usize,
    height: usize,
}

/// Running sums over one window of two planes.
#[derive(Default)]
struct Sums {
    first: f64,
    second: f64,
    first_squared: f64,
    second_squared: f64,
    cross: f64,
}

impl Sums {
    fn over(
        first: &Plane<'_>,
        second: &Plane<'_>,
        left: usize,
        top: usize,
        size: (usize, usize),
    ) -> Self {
        let mut sums = Self::default();
        for row in top..top + size.1 {
            for column in left..left + size.0 {
                let index = row * first.width + column;
                let (p, q) = (first.values[index], second.values[index]);
                sums.first += p;
                sums.second += q;
                sums.first_squared += p * p;
                sums.second_squared += q * q;
                sums.cross += p * q;
            }
        }
        sums
    }

    /// SSIM of the window with the standard constants for an 8-bit range.
    fn ssim(&self, count: f64) -> f64 {
        const C1: f64 = (0.01 * 255.0) * (0.01 * 255.0);
        const C2: f64 = (0.03 * 255.0) * (0.03 * 255.0);
        let (mean_first, mean_second) = (self.first / count, self.second / count);
        let variance_first = self.first_squared / count - mean_first * mean_first;
        let variance_second = self.second_squared / count - mean_second * mean_second;
        let covariance = self.cross / count - mean_first * mean_second;
        ((2.0 * mean_first * mean_second + C1) * (2.0 * covariance + C2))
            / ((mean_first * mean_first + mean_second * mean_second + C1)
                * (variance_first + variance_second + C2))
    }
}

/// Mean SSIM of two planes of the same size. Images smaller than the window use one window over
/// the whole image.
fn ssim(first: &Plane<'_>, second: &Plane<'_>) -> f64 {
    let size = (WINDOW.min(first.width), WINDOW.min(first.height));
    let count = (size.0 * size.1) as f64;
    let (mut total, mut windows) = (0.0, 0_usize);
    for top in (0..=first.height - size.1).step_by(STEP) {
        for left in (0..=first.width - size.0).step_by(STEP) {
            total += Sums::over(first, second, left, top, size).ssim(count);
            windows += 1;
        }
    }
    total / windows.max(1) as f64
}

/// Measures the difference between two images of the same size. Symmetric.
///
/// # Errors
/// `ATL-IMAGE-0003` if the sizes differ.
pub fn compare(a: &Image, b: &Image) -> Result<Metrics> {
    if (a.width(), a.height()) != (b.width(), b.height()) {
        return Err(err!(
            SIZE_MISMATCH,
            expected = format!("{}x{}", a.width(), a.height()),
            actual = format!("{}x{}", b.width(), b.height())
        ));
    }
    let (mut max_diff, mut differing, mut squared) = (0_u8, 0_usize, 0.0_f64);
    for (p, q) in a.rgba().chunks_exact(4).zip(b.rgba().chunks_exact(4)) {
        let mut differs = false;
        for channel in 0..4 {
            let d = p[channel].abs_diff(q[channel]);
            if d > 0 {
                differs = true;
                max_diff = max_diff.max(d);
                if channel < 3 {
                    squared += f64::from(d) * f64::from(d);
                }
            }
        }
        differing += usize::from(differs);
    }
    let samples = f64::from(a.width()) * f64::from(a.height()) * 3.0;
    let mse = squared / samples;
    let psnr = if mse == 0.0 {
        f64::INFINITY
    } else {
        10.0 * (255.0_f64 * 255.0 / mse).log10() // api-style: allow(float) a diagnostic measure compared with a tolerance, never simulation state; a platform difference of one ulp is far below any tolerance
    };
    let (values_a, values_b) = (luminance(a), luminance(b));
    let (width, height) = (a.width() as usize, a.height() as usize);
    let plane = |values| Plane {
        values,
        width,
        height,
    };
    Ok(Metrics {
        max_diff,
        differing_pixels: differing,
        mse,
        psnr,
        ssim: ssim(&plane(&values_a), &plane(&values_b)),
    })
}

/// A picture of where two images differ: equal pixels are dark, differing pixels are red with a
/// brightness proportional to the largest channel difference (amplified so that a difference of
/// 1 is still visible).
///
/// # Errors
/// `ATL-IMAGE-0003` if the sizes differ.
pub fn diff_image(a: &Image, b: &Image) -> Result<Image> {
    compare(a, b)?;
    let mut rgba = Vec::with_capacity(a.rgba().len());
    for (p, q) in a.rgba().chunks_exact(4).zip(b.rgba().chunks_exact(4)) {
        let d = (0..4).map(|c| p[c].abs_diff(q[c])).max().unwrap_or(0);
        if d == 0 {
            rgba.extend_from_slice(&[16, 16, 16, 255]);
        } else {
            let level = u8::try_from(80 + (u32::from(d) * 175).div_ceil(255)).unwrap_or(255);
            rgba.extend_from_slice(&[level, 0, 0, 255]);
        }
    }
    Image::new(a.width(), a.height(), rgba)
}

#[cfg(test)]
#[path = "compare_tests.rs"]
mod tests;
