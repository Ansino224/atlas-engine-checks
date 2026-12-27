//! Quantization of reals into few-bit integers, with a known maximum error.

use atlas_core::{err, Result};

use crate::errors::BAD_QUANTIZATION;

/// Returns the maximum levels (`2^bits - 1`) or `None` if the arguments are invalid.
fn levels(min: f64, max: f64, bits: u32) -> Option<f64> {
    // The distance is not finite when an end is not, or when it is past the largest number.
    let valid = (1..=32).contains(&bits) && min < max && (max - min).is_finite();
    valid.then(|| f64::from(u32::MAX >> (32 - bits)))
}

/// Quantizes `value` within `min..=max` into `bits` bits. Anything outside is clamped to the
/// end. The error when undoing is at most half a step: `(max - min) / (2^bits - 1) / 2`.
///
/// # Errors
/// `ATL-WIRE-0007` if the value or the length of the range is not finite, the range is empty or `bits` is not in `1..=32`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the result is in `0..=levels`"
)]
pub fn quantize(value: f64, min: f64, max: f64, bits: u32) -> Result<u32> {
    let Some(levels) = levels(min, max, bits).filter(|_| value.is_finite()) else {
        return Err(err!(
            BAD_QUANTIZATION,
            value = value,
            min = min,
            max = max,
            bits = bits
        ));
    };
    let unit = ((value - min) / (max - min)).clamp(0.0, 1.0);
    Ok((unit * levels).round() as u32)
}

/// Undoes [`quantize`].
///
/// # Errors
/// `ATL-WIRE-0007` if `index` does not fit in `bits` bits or the arguments are invalid.
pub fn dequantize(index: u32, min: f64, max: f64, bits: u32) -> Result<f64> {
    let Some(levels) = levels(min, max, bits).filter(|l| f64::from(index) <= *l) else {
        return Err(err!(
            BAD_QUANTIZATION,
            value = index,
            min = min,
            max = max,
            bits = bits
        ));
    };
    Ok(min + f64::from(index) / levels * (max - min))
}
