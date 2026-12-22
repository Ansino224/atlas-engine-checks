//! The inverse MDCT of Vorbis (specification section 4.3.7) and its window slopes.
//!
//! `y[i] = sum_k X[k] cos(2 pi / n (i + 1/2 + n/4) (k + 1/2))` for `n` outputs from `n/2`
//! coefficients, without a scale factor. It is computed as a DCT-IV of size `n/2` (the MDCT's
//! output is that DCT-IV's, mirrored and negated in quarters), and the DCT-IV through a complex
//! FFT of size `n/4` with a twiddle before and after it, so a block costs `O(n log n)`.
//!
//! The twiddles and the window come from `atlas_math::det` (no platform `sin` or `cos`) and the
//! rest is IEEE `f32` arithmetic in a fixed order, so the output is the same bits on every target.

use std::f64::consts::PI;

use atlas_math::det;

/// The smallest and largest Vorbis blocks.
const MIN_BLOCK: usize = 64; // fixed: the specification (2^6)
const MAX_BLOCK: usize = 8192; // fixed: the specification (2^13)

/// An inverse MDCT of one block size.
pub(crate) struct Imdct {
    n: usize,
    /// `e^(-i pi (8k + 1) / (4n))` for `k` below `n/4`: the twiddle before and after the FFT.
    twiddle: Vec<(f32, f32)>,
    /// `e^(-2 pi i k / (n/4))` for `k` below `n/8`: the FFT's own twiddles.
    roots: Vec<(f32, f32)>,
    /// The bit-reversed order of `n/4` points.
    reversed: Vec<u32>,
    /// Scratch: the FFT's points, the DCT-IV's output.
    points: Vec<(f32, f32)>,
    dct: Vec<f32>,
}

impl Imdct {
    /// An inverse MDCT of `n` outputs; `None` unless `n` is a power of two from 64 to 8192.
    pub(crate) fn new(n: usize) -> Option<Self> {
        if !n.is_power_of_two() || !(MIN_BLOCK..=MAX_BLOCK).contains(&n) {
            return None;
        }
        let quarter = n / 4;
        let twiddle = (0..quarter)
            .map(|k| {
                let angle = PI * (8 * k + 1) as f64 / (4 * n) as f64;
                (det::cos(angle) as f32, -det::sin(angle) as f32)
            })
            .collect();
        let roots = (0..quarter / 2)
            .map(|k| {
                let angle = 2.0 * PI * k as f64 / quarter as f64;
                (det::cos(angle) as f32, -det::sin(angle) as f32)
            })
            .collect();
        let bits = quarter.trailing_zeros();
        let reversed = (0..quarter as u32)
            .map(|i| i.reverse_bits() >> (32 - bits))
            .collect();
        Some(Self {
            n,
            twiddle,
            roots,
            reversed,
            points: vec![(0.0, 0.0); quarter],
            dct: vec![0.0; n / 2],
        })
    }

    /// The `n` outputs of `input` (`n/2` coefficients) into `output`.
    pub(crate) fn inverse(&mut self, input: &[f32], output: &mut [f32]) {
        let (n, half, quarter) = (self.n, self.n / 2, self.n / 4);
        if input.len() < half || output.len() < n {
            return;
        }
        // DCT-IV of size `half`: pack pairs into complex points, twiddle, FFT, twiddle.
        for k in 0..quarter {
            let (re, im) = (input[2 * k], input[half - 1 - 2 * k]);
            let (c, s) = self.twiddle[k];
            self.points[self.reversed[k] as usize] = (re * c - im * s, re * s + im * c);
        }
        fft(&mut self.points, &self.roots);
        for j in 0..quarter {
            let (re, im) = self.points[j];
            let (c, s) = self.twiddle[j];
            self.dct[2 * j] = re * c - im * s;
            self.dct[half - 1 - 2 * j] = -(re * s + im * c);
        }
        // The MDCT's outputs are the DCT-IV's in quarters: u[i + n/4], then mirrored and
        // negated, then negated.
        output[..quarter].copy_from_slice(&self.dct[quarter..half]);
        for (o, d) in output[quarter..3 * quarter]
            .iter_mut()
            .zip(self.dct[..half].iter().rev())
        {
            *o = -d;
        }
        for (o, d) in output[3 * quarter..n].iter_mut().zip(&self.dct[..quarter]) {
            *o = -d;
        }
    }
}

/// An in-place radix-2 FFT of points already in bit-reversed order.
fn fft(points: &mut [(f32, f32)], roots: &[(f32, f32)]) {
    let len = points.len();
    let mut size = 2;
    while size <= len {
        let half = size / 2;
        let stride = len / size;
        for start in (0..len).step_by(size) {
            for k in 0..half {
                let (wr, wi) = roots[k * stride];
                let (br, bi) = points[start + k + half];
                let t = (br * wr - bi * wi, br * wi + bi * wr);
                let a = points[start + k];
                points[start + k] = (a.0 + t.0, a.1 + t.1);
                points[start + k + half] = (a.0 - t.0, a.1 - t.1);
            }
        }
        size *= 2;
    }
}

/// The rising half of a Vorbis window of `len` points:
/// `sin(pi/2 sin^2((i + 1/2) / len pi/2))` (section 4.3.1).
pub(crate) fn slope(len: usize) -> Vec<f32> {
    (0..len)
        .map(|i| {
            let s = det::sin((i as f64 + 0.5) / len as f64 * PI / 2.0);
            det::sin(PI / 2.0 * s * s) as f32
        })
        .collect()
}
