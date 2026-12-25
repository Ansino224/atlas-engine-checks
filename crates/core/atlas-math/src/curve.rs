//! Curves of a value over time: keys, what runs between them, and key reduction. The one curve
//! model of the engine (animation, particles, audio envelopes, sequences and response curves).
//!
//! Everything here is `f64` in both precisions of [`Real`](crate::Real), so a curve gives the
//! same bits in every build and on every machine: only `+ - * /`, `sqrt` and [`det`] are used.
//!
//! The unit of time is the caller's (seconds, frames, whole ticks, a life from 0 to 1). A curve
//! is checked once, by [`Curve::new`]; after that evaluation cannot fail and is always finite.

#![expect(
    clippy::many_single_char_names,
    reason = "The names of the formulas: a, b, c for coefficients, s, u, v for parameters"
)]

use std::f64::consts::{FRAC_PI_2, LN_2, PI};

use crate::det;

/// The largest size of a time, a value or a slope. It leaves room for their products, so no
/// checked curve overflows.
pub const MAX: f64 = 1e100; // fixed: a slope times a span is at most 2e200, far below the largest double

/// The weight of a tangent that has none: a third of the segment is the plain Hermite form.
const THIRD: f64 = 1.0 / 3.0; // fixed: a property of cubic curves
/// The most steps of [`parameter_at`]; 200 000 random segments took 28 at worst.
const SOLVE_STEPS: usize = 64; // fixed: a bound for a loop that ends by itself
/// How near the time of a weighted segment is found, as a fraction of the segment.
const SOLVE_NEAR: f64 = 4.0 * f64::EPSILON; // fixed: the rounding of one evaluation

/// How far `back` goes the wrong way first: a tenth of the way.
const BACK: f64 = 1.701_58; // fixed: gives the 10 percent of the published curve
/// `2^(10 u)` as an exponential.
const TEN_DOUBLINGS: f64 = 10.0 * LN_2; // fixed: the published curve
/// The angle of one tenth of `elastic`: three tenths make a turn.
const ELASTIC_TURN: f64 = 2.0 * PI / 3.0; // fixed: the published curve
/// The arcs of `bounce` but the last: where each ends, its lowest point (both over 2.75) and
/// its height.
const BOUNCES: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [2.0, 1.5, 0.75], [2.5, 2.25, 0.937_5]]; // fixed: the published curve

/// The shape of an easing preset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EaseStyle {
    /// The straight line; the direction changes nothing.
    #[default]
    Linear,
    /// A jump: at the end (`In`), at the start (`Out`) or half way (`InOut`).
    Constant,
    /// A quarter of a sine wave.
    Sine,
    /// The second power.
    Quad,
    /// The third power.
    Cubic,
    /// The fourth power.
    Quart,
    /// The fifth power.
    Quint,
    /// Ten doublings, moved to start at exactly zero.
    Expo,
    /// A quarter of a circle.
    Circ,
    /// Goes back a little before it leaves.
    Back,
    /// Swings with a growing (`In`) or fading (`Out`) size.
    Elastic,
    /// Bounces as a ball dropped on the floor.
    Bounce,
}

/// Where an easing preset is slow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EaseDirection {
    /// At the start.
    #[default]
    In,
    /// At the end: `In` turned around.
    Out,
    /// At both: `In` at half size, then `Out` at half size.
    InOut,
}

/// An easing preset: a shape and a direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ease {
    /// The shape.
    pub style: EaseStyle,
    /// Where it is slow.
    pub direction: EaseDirection,
}

impl Ease {
    /// How much of the way is done when `u` of the time has passed: exactly 0 up to `u = 0`
    /// (and for NaN), exactly 1 from `u = 1`. `Back` and `Elastic` leave the range between.
    #[must_use]
    pub fn eval(self, u: f64) -> f64 {
        if u.is_nan() || u <= 0.0 {
            return 0.0;
        }
        if u >= 1.0 {
            return 1.0;
        }
        match (self.style, self.direction) {
            (EaseStyle::Linear, _) => u,
            (EaseStyle::Constant, EaseDirection::In) => 0.0,
            (EaseStyle::Constant, EaseDirection::Out) => 1.0,
            (EaseStyle::Constant, EaseDirection::InOut) => f64::from(u8::from(u >= 0.5)),
            (style, EaseDirection::In) => ease_in(style, u, 1.0 - u),
            (style, EaseDirection::Out) => 1.0 - ease_in(style, 1.0 - u, u),
            (style, EaseDirection::InOut) if u < 0.5 => {
                0.5 * ease_in(style, 2.0 * u, 1.0 - 2.0 * u)
            }
            (style, EaseDirection::InOut) => {
                1.0 - 0.5 * ease_in(style, 2.0 - 2.0 * u, 2.0 * u - 1.0)
            }
        }
    }
}

/// The `In` form of a preset at `u`; `rest` is `1 - u`, which the caller often has exactly.
fn ease_in(style: EaseStyle, u: f64, rest: f64) -> f64 {
    let square = u * u;
    match style {
        // The caller answers these two.
        EaseStyle::Linear | EaseStyle::Constant => u,
        EaseStyle::Sine => 1.0 - det::cos(FRAC_PI_2 * u),
        EaseStyle::Quad => square,
        EaseStyle::Cubic => square * u,
        EaseStyle::Quart => square * square,
        EaseStyle::Quint => square * square * u,
        EaseStyle::Expo => growth(u),
        // 1 - sqrt(1 - u^2) without its cancellation.
        EaseStyle::Circ => square / (1.0 + (rest * (1.0 + u)).sqrt()),
        EaseStyle::Back => square * ((BACK + 1.0) * u - BACK),
        EaseStyle::Elastic => -growth(u) * det::sin((10.0 * u - 10.75) * ELASTIC_TURN),
        EaseStyle::Bounce => 1.0 - bounce(rest),
    }
}

/// `(2^(10 u) - 1) / 1023`: from 0 to 1. The published `2^(10 u - 10)` starts at 1/1024, a step.
fn growth(u: f64) -> f64 {
    (det::exp(TEN_DOUBLINGS * u) - 1.0) / 1023.0
}

/// The `Out` form of `Bounce`.
fn bounce(u: f64) -> f64 {
    let arc = |lowest: f64, height: f64| {
        let off = u - lowest / 2.75;
        7.562_5 * off * off + height
    };
    for [end, lowest, height] in BOUNCES {
        if u < end / 2.75 {
            return arc(lowest, height);
        }
    }
    arc(2.625, 0.984_375)
}

/// What a curve does between a key and the next one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interp {
    /// Holds the key's value and jumps at the next key.
    Constant,
    /// The straight line.
    Linear,
    /// A cubic with the slopes of the two keys.
    #[default]
    Hermite,
    /// An easing preset from one value to the other.
    Ease(Ease),
}

/// Where the slopes of a key come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TangentMode {
    /// Smooth and never past the values of the keys either side: flat at a turn and at the ends
    /// (where the curve starts and stops holding), and limited beside a shallow side.
    #[default]
    Auto,
    /// The slope between the two neighbours, which may overshoot.
    Smooth,
    /// Zero.
    Flat,
    /// Each side points at its neighbour.
    Linear,
    /// One slope for both sides, [`Key::slope_out`].
    Free,
    /// A slope of its own on each side.
    Broken,
}

/// A point of a curve, and how the curve leaves it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Key {
    /// When.
    pub time: f64,
    /// The value then.
    pub value: f64,
    /// What runs from this key to the next.
    pub interp: Interp,
    /// Where the two slopes come from.
    pub tangent: TangentMode,
    /// Value per time as the curve arrives. Read in `Broken` mode only; [`Curve::new`] writes
    /// the slope it works out in every other mode.
    pub slope_in: f64,
    /// Value per time as the curve leaves. Read in `Free` and `Broken` mode; written in the
    /// others.
    pub slope_out: f64,
    /// How long the arriving and the leaving handle are, as fractions of their segments from 0
    /// to 1; `None` is a third each, the plain cubic. The longer a handle, the longer the curve
    /// follows its slope.
    pub weights: Option<[f32; 2]>,
}

impl Key {
    /// A key with the defaults: `Hermite`, `Auto`, no weights.
    #[must_use]
    pub fn new(time: f64, value: f64) -> Self {
        Self {
            time,
            value,
            ..Self::default()
        }
    }

    fn weight_in(&self) -> f64 {
        self.weights.map_or(THIRD, |w| f64::from(w[0]))
    }

    fn weight_out(&self) -> f64 {
        self.weights.map_or(THIRD, |w| f64::from(w[1]))
    }

    /// The slopes in and out of the key between its neighbours.
    fn slopes(&self, prev: Option<&Self>, next: Option<&Self>) -> [f64; 2] {
        let before = prev.map(|p| slope(p, self));
        let after = next.map(|n| slope(self, n));
        let across = match (prev, next) {
            (Some(p), Some(n)) => slope(p, n),
            _ => before.or(after).unwrap_or(0.0),
        };
        match self.tangent {
            TangentMode::Auto => {
                let (Some(before), Some(after)) = (before, after) else {
                    return [0.0; 2];
                };
                let rises = before > 0.0 && after > 0.0;
                let falls = before < 0.0 && after < 0.0;
                if !(rises || falls) {
                    return [0.0; 2];
                }
                // Within this limit each handle ends between the values of its segment, and a
                // cubic never leaves the range of its four control values.
                let limit = (before.abs() / self.weight_in()).min(after.abs() / self.weight_out());
                [across.clamp(-limit, limit); 2]
            }
            TangentMode::Smooth => [across; 2],
            TangentMode::Flat => [0.0; 2],
            TangentMode::Linear => [before.unwrap_or(across), after.unwrap_or(across)],
            TangentMode::Free => [self.slope_out; 2],
            TangentMode::Broken => [self.slope_in, self.slope_out],
        }
    }

    /// The key with its slopes as they are, whatever its neighbours become.
    fn with_own_slopes(self) -> Self {
        let tangent = match self.tangent {
            TangentMode::Auto | TangentMode::Smooth => TangentMode::Free,
            TangentMode::Linear => TangentMode::Broken,
            own => own,
        };
        Self { tangent, ..self }
    }
}

/// The slope of the line between two keys, at most [`MAX`] either way (two times may be so close
/// that the quotient is infinite; it is never NaN, because the times differ).
fn slope(from: &Key, to: &Key) -> f64 {
    ((to.value - from.value) / (to.time - from.time)).clamp(-MAX, MAX)
}

/// Why a curve was refused. `key` is the index of the key, for the caller's own error message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveError {
    /// A curve has at least one key.
    Empty,
    /// The key is not later than the one before it. A jump is a `Constant` segment, not two keys
    /// at one time.
    NotIncreasing {
        /// The later key of the pair.
        key: usize,
    },
    /// A time, a value or a slope the mode reads is not finite or is larger than [`MAX`].
    OutOfRange {
        /// The key that holds it.
        key: usize,
    },
    /// A weight is not between 0 and 1.
    BadWeight {
        /// The key that holds it.
        key: usize,
    },
    /// The error given to [`Curve::reduce`] is negative or not finite.
    BadTolerance,
}

/// Checked keys in increasing time. To change a curve, change a copy of its keys and make it
/// again.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    keys: Vec<Key>,
}

impl Curve {
    /// Checks `keys` and works out the slopes of every mode but `Free` and `Broken`.
    ///
    /// # Errors
    /// The first [`CurveError`] of the keys, in their order.
    pub fn new(mut keys: Vec<Key>) -> Result<Self, CurveError> {
        if keys.is_empty() {
            return Err(CurveError::Empty);
        }
        let mut last = f64::NEG_INFINITY;
        for (key, k) in keys.iter().enumerate() {
            let read = match k.tangent {
                TangentMode::Broken => [k.slope_in, k.slope_out],
                TangentMode::Free => [k.slope_out; 2],
                _ => [0.0; 2],
            };
            let fits = |x: &f64| x.abs() <= MAX;
            if ![k.time, k.value].iter().chain(&read).all(fits) {
                return Err(CurveError::OutOfRange { key });
            }
            if k.time <= last {
                return Err(CurveError::NotIncreasing { key });
            }
            let part = |w: &f32| (0.0..=1.0).contains(w);
            if !k.weights.iter().flatten().all(part) {
                return Err(CurveError::BadWeight { key });
            }
            last = k.time;
        }
        let mut prev: Option<Key> = None;
        let mut rest = keys.iter_mut().peekable();
        while let Some(key) = rest.next() {
            let next = rest.peek().map(|k| &**k);
            [key.slope_in, key.slope_out] = key.slopes(prev.as_ref(), next);
            prev = Some(*key);
        }
        Ok(Self { keys })
    }

    /// The keys, with their slopes.
    #[must_use]
    pub fn keys(&self) -> &[Key] {
        &self.keys
    }

    /// The value at `time`: exactly a key's value at the key, the first value before the first
    /// key (and for NaN) and the last value after the last.
    #[must_use]
    pub fn eval(&self, time: f64) -> f64 {
        let after = self.keys.partition_point(|k| k.time <= time);
        let Some(from) = self.keys.get(after.saturating_sub(1)) else {
            return 0.0; // no curve is empty
        };
        match self.keys.get(after) {
            Some(to) if time > from.time => {
                between(from, to, (time - from.time) / (to.time - from.time))
            }
            _ => from.value,
        }
    }

    /// The curve with fewer keys that stays within `max_error` of this one at every time, give
    /// or take the rounding of an evaluation. The keys it leaves are keys of this one; the ones
    /// beside a gap keep their slopes, as `Free` or `Broken`. Eased and weighted segments stay,
    /// except an eased one between equal values. Greedy, so another choice of keys may be
    /// shorter.
    ///
    /// # Errors
    /// [`CurveError::BadTolerance`].
    pub fn reduce(&self, max_error: f64) -> Result<Self, CurveError> {
        if !max_error.is_finite() || max_error < 0.0 {
            return Err(CurveError::BadTolerance);
        }
        let mut kept: Vec<Key> = self.keys.first().copied().into_iter().collect();
        let mut start = 0;
        while start + 1 < self.keys.len() {
            let end = self.reach(start, max_error);
            let Some(mut key) = self.keys.get(end).copied() else {
                break; // `reach` gives a key of the curve
            };
            if end - start > 1 {
                key = key.with_own_slopes();
                if let Some(from) = kept.last_mut() {
                    *from = from.with_own_slopes();
                }
            }
            kept.push(key);
            start = end;
        }
        Self::new(kept)
    }

    /// The key after `start` that one segment can run to: steps that double, then halving. Each
    /// try reads its whole run, so a try a key would be quadratic on a long hold.
    fn reach(&self, start: usize, max_error: f64) -> usize {
        let last = self.keys.len() - 1;
        let (mut good, mut bad, mut step) = (start + 1, last + 1, 1);
        while good < last {
            let probe = (good + step).min(last);
            if !self.one_segment_fits(start, probe, max_error) {
                bad = probe;
                break;
            }
            good = probe;
            step *= 2;
        }
        while bad - good > 1 {
            let middle = good + (bad - good) / 2;
            if self.one_segment_fits(start, middle, max_error) {
                good = middle;
            } else {
                bad = middle;
            }
        }
        good
    }

    /// Whether one segment from key `start` to key `end` stays within `max_error` of the curve.
    fn one_segment_fits(&self, start: usize, end: usize, max_error: f64) -> bool {
        let run = self.keys.get(start..=end).unwrap_or_default();
        let [first, .., last] = run else {
            return false;
        };
        let Some(whole) = cubic(&first.with_own_slopes(), &last.with_own_slopes()) else {
            return false;
        };
        let at = |k: &Key| (k.time - first.time) / (last.time - first.time);
        run.windows(2).all(|pair| {
            let [from, to] = pair else {
                return false;
            };
            let Some(part) = cubic(from, to) else {
                return false;
            };
            // The control values of the part of `whole` between the two keys.
            let (u, v) = (at(from), at(to));
            let cut = [[u, u, u], [u, u, v], [u, v, v], [v, v, v]].map(|s| blossom(&whole, s));
            let off = [
                cut[0] - part[0],
                cut[1] - part[1],
                cut[2] - part[2],
                cut[3] - part[3],
            ];
            stays_within(&off, max_error)
        })
    }
}

/// The value `u` of the way from one key to the next, for `u` from 0 to 1.
fn between(from: &Key, to: &Key, u: f64) -> f64 {
    match from.interp {
        Interp::Constant => from.value,
        Interp::Linear => mix(from.value, to.value, u),
        Interp::Hermite => {
            let s = if from.weights.is_none() && to.weights.is_none() {
                u
            } else {
                parameter_at(&[0.0, from.weight_out(), 1.0 - to.weight_in(), 1.0], u)
            };
            blossom(&handles(from, to), [s; 3])
        }
        Interp::Ease(ease) => mix(from.value, to.value, ease.eval(u)),
    }
}

/// `a` to `b` by `t`: exactly `a` at 0 and `b` at 1, and never outside them for a `t` between.
fn mix(a: f64, b: f64, t: f64) -> f64 {
    if t < 0.5 {
        a + (b - a) * t
    } else {
        b - (b - a) * (1.0 - t)
    }
}

/// The cubic with the four control values `p`, by de Casteljau with one parameter a step. Three
/// equal parameters give its value there; `[u, u, v]` and `[u, v, v]` give the inner control
/// values of its part from `u` to `v`.
fn blossom(p: &[f64; 4], [x, y, z]: [f64; 3]) -> f64 {
    let (a, b, c) = (mix(p[0], p[1], x), mix(p[1], p[2], x), mix(p[2], p[3], x));
    mix(mix(a, b, y), mix(b, c, y), z)
}

/// The control values of a Hermite segment.
fn handles(from: &Key, to: &Key) -> [f64; 4] {
    let span = to.time - from.time;
    let (lo, hi) = if from.value <= to.value {
        (from.value, to.value)
    } else {
        (to.value, from.value)
    };
    // The slope of `Auto` ends the handle inside already; this takes off its rounding.
    let end = |key: &Key, value: f64| match key.tangent {
        TangentMode::Auto => value.clamp(lo, hi),
        _ => value,
    };
    [
        from.value,
        end(from, from.value + from.slope_out * from.weight_out() * span),
        end(to, to.value - to.slope_in * to.weight_in() * span),
        to.value,
    ]
}

/// The control values of a segment that is a cubic of time; `None` for an eased or weighted one.
fn cubic(from: &Key, to: &Key) -> Option<[f64; 4]> {
    let (a, b) = (from.value, to.value);
    match from.interp {
        Interp::Constant => Some([a; 4]),
        Interp::Linear => Some([a, mix(a, b, THIRD), mix(a, b, 2.0 * THIRD), b]),
        Interp::Hermite => {
            let plain = from.weights.is_none() && to.weights.is_none();
            plain.then(|| handles(from, to))
        }
        Interp::Ease(_) => (a.to_bits() == b.to_bits()).then_some([a; 4]),
    }
}

/// The parameter at which the cubic with control values `x`, which rises from 0 to 1, is `u`:
/// Newton's steps, and halving when a step leaves the range the answer is known to be in.
fn parameter_at(x: &[f64; 4], u: f64) -> f64 {
    let d = [x[1] - x[0], x[2] - x[1], x[3] - x[2]];
    let (mut lo, mut hi, mut s) = (0.0, 1.0, u);
    for _ in 0..SOLVE_STEPS {
        let miss = blossom(x, [s; 3]) - u;
        if miss.abs() <= SOLVE_NEAR {
            break;
        }
        if miss < 0.0 {
            lo = s;
        } else {
            hi = s;
        }
        let rise = 3.0 * mix(mix(d[0], d[1], s), mix(d[1], d[2], s), s);
        let newton = s - miss / rise;
        s = if lo < newton && newton < hi {
            newton
        } else {
            0.5 * (lo + hi)
        };
    }
    s
}

/// Whether the cubic with control values `d` stays within `bound` of zero from 0 to 1.
fn stays_within(d: &[f64; 4], bound: f64) -> bool {
    // A cubic never leaves the range of its control values.
    let size = d.iter().fold(0.0, |most: f64, x| most.max(x.abs()));
    if size <= bound {
        return true;
    }
    // Its furthest points are its ends and the roots of its derivative, `a s^2 + 2 b s + c`
    // (over 3); in units of `size`, so that no square overflows. A root that does not exist is
    // NaN or infinite, and is not between 0 and 1.
    let d = d.map(|x| x / size);
    let c = d[1] - d[0];
    let b = d[2] - d[1] - c;
    let a = d[3] - d[2] - (d[2] - d[1]) - b;
    let q = -(b + (b * b - a * c).sqrt().copysign(b));
    [0.0, 1.0, q / a, c / q]
        .into_iter()
        .filter(|s| (0.0..=1.0).contains(s))
        .all(|s| blossom(&d, [s; 3]).abs() * size <= bound)
}

#[cfg(test)]
#[path = "curve_tests.rs"]
mod tests;
