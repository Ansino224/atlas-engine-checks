//! Band-limited resampling (L-audio-02): a Kaiser-windowed sinc kernel read from a table, used
//! twice.
//!
//! - **At load** ([`resample`]): a clip whose rate differs from the mixer's is resampled once,
//!   with a long kernel (64 taps at a stretch of 1) and `f64` sums normalised by the sum of the
//!   weights, so a voice that plays it at pitch 1 copies frames (audio-system section 8).
//! - **Per voice** (`voice.rs`): only for a pitch other than 1 or a stream at another rate, with
//!   a short kernel (32 taps at a stretch of 1).
//!
//! The kernel is `k(t) = r sinc(r t) w(t / half)` for `|t| < half`, with `r` the roll-off (the
//! cut-off as a fraction of the Nyquist frequency) and `w` the Kaiser window
//! `I0(beta sqrt(1 - u^2)) / I0(beta)` (Kaiser, 1974; the windowed-sinc method of Smith,
//! "Digital Audio Resampling", 2002). When the rate is lowered by a factor `s` (a pitch above 1,
//! or a source faster than the output), the kernel is stretched to `k(t / s) / s` so its
//! cut-off follows the new Nyquist frequency and nothing above it folds back (aliasing).
//!
//! The table is computed with `atlas_math::det::sin`, a series for `I0` and IEEE square roots
//! only, so it is the same on every machine (ADR 0025), and read with linear interpolation
//! between its entries.

use std::f64::consts::PI;

use atlas_math::det;

use crate::clip::Clip;

/// Taps on each side of a voice's kernel at a stretch of 1.
pub(crate) const VOICE_HALF: usize = 16; // fixed: 32 taps, measured in resampler_aliasing_is_below_the_bound
/// The largest stretch of a voice's kernel; a voice that lowers the rate more is filtered as at
/// this stretch.
pub(crate) const MAX_STRETCH: usize = 4; // fixed: two octaves up at most fully filtered; the taps (and cost) grow with the stretch
/// Frames each side of the position a voice keeps (the widest kernel it uses).
pub(crate) const VOICE_REACH: usize = VOICE_HALF * MAX_STRETCH; // fixed: derived from the two above
/// Cut-off of a voice's kernel as a fraction of the Nyquist frequency.
const VOICE_ROLLOFF: f64 = 0.85; // fixed: with 32 taps the stop band starts just below the Nyquist frequency
/// Kaiser window shape of a voice's kernel.
const VOICE_BETA: f64 = 7.0; // fixed: about 70 dB of stop band
/// Table entries per unit of distance of a voice's kernel.
const VOICE_PHASES: usize = 256; // fixed: 4096 entries (16 KiB) stay in the first-level cache

/// Taps on each side of the kernel at load at a stretch of 1.
const LOAD_HALF: usize = 32; // fixed: 64 taps; at load the cost is paid once
/// Cut-off of the kernel at load as a fraction of the Nyquist frequency.
const LOAD_ROLLOFF: f64 = 0.9; // fixed: flat to about 19 kHz at 48 kHz
/// Kaiser window shape of the kernel at load.
const LOAD_BETA: f64 = 9.5; // fixed: about 95 dB of stop band
/// Table entries per unit of distance of the kernel at load.
const LOAD_PHASES: usize = 1024; // fixed: the table error stays below the stop band

/// A symmetric kernel tabulated from 0 to `half`.
pub(crate) struct Kernel {
    half: usize,
    phases: f32,
    table: Vec<f32>,
}

impl std::fmt::Debug for Kernel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kernel")
            .field("half", &self.half)
            .field("entries", &self.table.len())
            .finish_non_exhaustive()
    }
}

/// `sin(pi x) / (pi x)`, 1 at 0.
fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        return 1.0;
    }
    let px = PI * x;
    det::sin(px) / px
}

/// The modified Bessel function of the first kind of order 0, by its power series (it
/// converges for every `x`; the arguments here are at most about 10).
fn bessel_i0(x: f64) -> f64 {
    let quarter = x * x / 4.0;
    let (mut term, mut sum) = (1.0_f64, 1.0_f64);
    for k in 1..100_u32 {
        let k = f64::from(k);
        term *= quarter / (k * k);
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

impl Kernel {
    /// The short kernel of a voice.
    pub(crate) fn voice() -> Self {
        Self::new(VOICE_HALF, VOICE_PHASES, VOICE_ROLLOFF, VOICE_BETA)
    }

    /// The long kernel of the resampler at load.
    pub(crate) fn load() -> Self {
        Self::new(LOAD_HALF, LOAD_PHASES, LOAD_ROLLOFF, LOAD_BETA)
    }

    fn new(half: usize, phases: usize, rolloff: f64, beta: f64) -> Self {
        let entries = half * phases;
        let i0_beta = bessel_i0(beta);
        let mut table = Vec::with_capacity(entries + 2);
        for i in 0..=entries {
            let t = i as f64 / phases as f64;
            let u = t / half as f64;
            let window = bessel_i0(beta * (1.0 - u * u).max(0.0).sqrt()) / i0_beta;
            table.push((rolloff * sinc(rolloff * t) * window) as f32);
        }
        // 0 past the end, so the entry after the last one can always be read.
        table.push(0.0);
        Self {
            half,
            phases: phases as f32,
            table,
        }
    }

    /// Taps on each side at a stretch of 1.
    pub(crate) fn half(&self) -> usize {
        self.half
    }

    /// Fills `weights` (an even length `2 reach`) with `k(c (j - frac))` for
    /// `j = 1 - reach ..= reach`: the taps of a position `frac` after a frame, the kernel
    /// stretched by `1 / c`.
    ///
    /// The distances step through the table in fixed point (16 bits below an entry), so a tap
    /// costs an integer add and a read instead of a float-to-index conversion; the rounding of
    /// the start and the step moves a tap by less than `reach * 2^-17` of an entry.
    pub(crate) fn weights(&self, c: f32, frac: f32, weights: &mut [f32]) {
        const ONE: f32 = 65_536.0; // fixed: 16 fraction bits of a table position
        let reach = weights.len() / 2;
        let per_frame = c * self.phases * ONE;
        // Saturating casts of values that are at most about 2^24.
        let step = (per_frame + 0.5) as u64;
        let at_frac = (frac * per_frame + 0.5) as u64;
        let (left, right) = weights.split_at_mut(reach);
        // Taps at and before the frame: |t| = c (frac + m), nearest last.
        let mut pos = at_frac;
        for w in left.iter_mut().rev() {
            *w = self.entry(pos);
            pos += step;
        }
        // Taps after it: |t| = c (1 - frac + m).
        let mut pos = step.saturating_sub(at_frac);
        for w in right.iter_mut() {
            *w = self.entry(pos);
            pos += step;
        }
    }

    /// The table at fixed-point position `pos`, linear between entries; 0 beyond the end.
    fn entry(&self, pos: u64) -> f32 {
        const FRACTION: f32 = 1.0 / 65_536.0; // fixed: 16 fraction bits of a table position
        let index = usize::try_from(pos >> 16).unwrap_or(usize::MAX);
        match self.table.get(index..index.saturating_add(2)) {
            Some(&[low, high]) => low + (high - low) * ((pos & 0xffff) as f32 * FRACTION),
            _ => 0.0,
        }
    }

    /// `k(t)`: 0 from `half` on, linear between the table's entries.
    pub(crate) fn at(&self, t: f32) -> f32 {
        let scaled = t.abs() * self.phases;
        // A saturating cast: anything beyond the table reads as 0 below.
        let entry = scaled as usize;
        match self.table.get(entry..entry.saturating_add(2)) {
            Some(&[low, high]) => low + (high - low) * (scaled - entry as f32),
            _ => 0.0,
        }
    }
}

/// `clip` at `rate` through `kernel`. `periodic` joins its ends (a looping sound: the frames
/// before the first are the last ones, and the length is rounded to a whole number of frames,
/// changing the pitch by less than half a frame per loop); otherwise the sound is silent outside
/// its frames and the length is rounded up.
pub(crate) fn resample(clip: &Clip, rate: u32, periodic: bool, kernel: &Kernel) -> Clip {
    let frames = clip.frames();
    let channels = usize::from(clip.channels());
    let (src, dst) = (u64::from(clip.rate()), u64::from(rate));
    if frames == 0 || src == dst {
        return Clip::from_parts(rate, clip.channels(), clip.samples().to_vec());
    }
    // Output frame n reads the source at n * num / den.
    let (out_frames, num, den) = if periodic {
        let out = ((frames * dst + src / 2) / src).max(1);
        (out, frames, out)
    } else {
        ((frames * dst).div_ceil(src), src, dst)
    };
    let stretch = (num as f64 / den as f64).max(1.0);
    let c = 1.0 / stretch;
    let reach = (kernel.half() as f64 * stretch).ceil() as i64;
    let samples = clip.samples();
    let total = i64::try_from(frames).unwrap_or(i64::MAX);
    let sample = |index: i64, channel: usize| -> f64 {
        let index = if periodic {
            index.rem_euclid(total)
        } else if (0..total).contains(&index) {
            index
        } else {
            return 0.0;
        };
        usize::try_from(index)
            .ok()
            .and_then(|i| samples.get(i * channels + channel))
            .map_or(0.0, |s| f64::from(*s))
    };
    let capacity = usize::try_from(out_frames).unwrap_or(0) * channels;
    let mut out = Vec::with_capacity(capacity);
    let mut weights = Vec::new();
    for n in 0..out_frames {
        let at = u128::from(n) * u128::from(num);
        let base = i64::try_from(at / u128::from(den)).unwrap_or(i64::MAX);
        let frac = (at % u128::from(den)) as f64 / den as f64;
        weights.clear();
        let mut sum = 0.0;
        for j in (1 - reach)..=reach {
            let w = f64::from(kernel.at((c * (j as f64 - frac)) as f32));
            weights.push(w);
            sum += w;
        }
        for channel in 0..channels {
            let mut acc = 0.0;
            for (j, w) in ((1 - reach)..=reach).zip(&weights) {
                acc += sample(base + j, channel) * w;
            }
            out.push(if sum == 0.0 { 0.0 } else { (acc / sum) as f32 });
        }
    }
    Clip::from_parts(rate, clip.channels(), out)
}
