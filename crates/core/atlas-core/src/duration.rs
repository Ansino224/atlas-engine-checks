//! Time as a whole count, so that adding it never drifts: a duration and a period.

use crate::{AtlasError, Result};

/// A length of simulated time, or a moment counted from the start of the run: a whole count of
/// 1/705 600 000 of a second in 64 bits, 414 years to each side.
///
/// Sums and comparisons are exact. The unit divides the usual frame and sample rates, so at
/// those a step is a whole count too ([`FixedTime::length_of`](crate::FixedTime::length_of)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SimDuration(i64);

/// The units of a literal and their counts; `ms` comes before `s`, which ends it too.
// fixed: the units of time of the script grammar
const UNITS: [(&str, u128); 4] = [
    ("ms", 705_600),
    ("min", 42_336_000_000),
    ("h", 2_540_160_000_000),
    ("s", 705_600_000),
];

const KEPT_DIGITS: usize = 25; // fixed: the most whose product with an hour fits in 128 bits

impl SimDuration {
    /// The counts of one second.
    pub const PER_SECOND: i64 = 705_600_000; // fixed: a published unit, the flick

    /// No time.
    pub const ZERO: Self = Self(0);

    /// The time of a whole number of counts.
    #[must_use]
    pub const fn from_counts(counts: i64) -> Self {
        Self(counts)
    }

    /// The whole number of counts: what a save or a hash holds.
    #[must_use]
    pub const fn counts(self) -> i64 {
        self.0
    }

    /// The nearest time to `seconds`, a half to the even count; `None` for a value that is not
    /// finite or does not fit.
    #[must_use]
    pub fn from_seconds(seconds: f64) -> Option<Self> {
        Self(Self::PER_SECOND).scaled(seconds)
    }

    /// The nearest number to this time in seconds, rounded once.
    #[must_use]
    pub fn seconds(self) -> f64 {
        let size = self.0.unsigned_abs();
        if size <= 1 << 53 {
            // Both numbers are exact, so the division is the one rounding.
            return self.0 as f64 / Self::PER_SECOND as f64;
        }
        // The quotient in whole numbers has 87 bits or more, and its last bit says whether
        // something was left, so its conversion is the one rounding.
        let unit = u128::from(Self::PER_SECOND.unsigned_abs());
        let shifted = u128::from(size) << 64;
        let quotient = (shifted / unit) | u128::from(shifted % unit != 0);
        let seconds = quotient as f64 / (1_u128 << 64) as f64;
        if self.0 < 0 {
            -seconds
        } else {
            seconds
        }
    }

    /// The sum; `None` when it does not fit.
    #[must_use]
    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self)
    }

    /// The difference; `None` when it does not fit.
    #[must_use]
    pub fn checked_sub(self, other: Self) -> Option<Self> {
        self.0.checked_sub(other.0).map(Self)
    }

    /// The nearest count to this time multiplied by `by`, a half to the even one; `None` when
    /// `by` is not finite or the result does not fit.
    #[must_use]
    pub fn scaled(self, by: f64) -> Option<Self> {
        if !by.is_finite() {
            return None;
        }
        // `by` is `digits * 2^(power - 1075)`, so the product is exact in whole numbers.
        let bits = by.to_bits();
        let fraction = bits & ((1 << 52) - 1);
        let (digits, power) = match (bits >> 52) & 0x7ff {
            0 => (fraction, 1),
            power => (fraction | (1 << 52), power),
        };
        let product = u128::from(self.0.unsigned_abs()) * u128::from(digits);
        let size = if product == 0 {
            0
        } else if power >= 1075 {
            let up = power - 1075;
            if up >= u64::from(product.leading_zeros()) {
                return None;
            }
            product << up
        } else {
            half_to_even(product, 1075 - power)
        };
        let size = i128::try_from(size).ok()?;
        let negative = (self.0 < 0) != by.is_sign_negative();
        i64::try_from(if negative { -size } else { size })
            .ok()
            .map(Self)
    }

    /// Reads a time as a script writes it (`1.5s`, `200ms`, `2min`, `0.5h`), and whether it is
    /// exact. One finer than a count (`0.0000001ms`) is the nearest count and `false`, for the
    /// caller to warn of.
    ///
    /// # Errors
    /// `InvalidArgument` naming the text when it is not digits, with at most one point between
    /// digits, and a unit; or when it does not fit.
    pub fn from_literal(text: &str) -> Result<(Self, bool)> {
        let unit = |(name, counts): &(&str, u128)| Some((text.strip_suffix(*name)?, *counts));
        let Some((number, unit)) = UNITS.iter().find_map(unit) else {
            return Err(not_a_time(text));
        };
        let (whole, fraction) = number.split_once('.').unwrap_or((number, "0"));
        if !is_digits(whole) || !is_digits(fraction) {
            return Err(not_a_time(text));
        }
        match counts_of(whole, fraction, unit) {
            Some((counts, exact)) => Ok((Self(counts), exact)),
            None => Err(AtlasError::InvalidArgument(format!(
                "`{text}` is longer than 414 years"
            ))),
        }
    }
}

/// `value / 2^down`, the nearest whole number, a half to the even one.
fn half_to_even(value: u128, down: u64) -> u128 {
    if down >= 128 {
        // A value of 116 bits at most is under a half.
        return 0;
    }
    let floor = value >> down;
    let rest = value - (floor << down);
    let half = 1_u128 << (down - 1);
    floor + u128::from(rest > half || (rest == half && floor % 2 == 1))
}

fn not_a_time(text: &str) -> AtlasError {
    AtlasError::InvalidArgument(format!(
        "`{text}` is not a time: write a number and ms, s, min or h together, as in 1.5s"
    ))
}

/// Digits, with `_` only between them.
fn is_digits(text: &str) -> bool {
    let digit = |b: Option<&u8>| b.is_some_and(u8::is_ascii_digit);
    let bytes = text.as_bytes();
    digit(bytes.first())
        && digit(bytes.last())
        && bytes.iter().all(|b| b.is_ascii_digit() || *b == b'_')
}

fn digits(text: &str) -> impl Iterator<Item = u128> + '_ {
    text.bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| u128::from(b - b'0'))
}

/// The nearest count to `whole.fraction` units of `unit` counts, a half to the even one, and
/// whether it is exact; `None` when it does not fit.
fn counts_of(whole: &str, fraction: &str, unit: u128) -> Option<(i64, bool)> {
    let mut units = 0_u128;
    for digit in digits(whole) {
        units = units.checked_mul(10)?.checked_add(digit)?;
    }
    let (mut part, mut scale, mut more) = (0_u128, 1_u128, false);
    for (at, digit) in digits(fraction).enumerate() {
        if at < KEPT_DIGITS {
            part = part * 10 + digit;
            scale *= 10;
        } else {
            more |= digit != 0;
        }
    }
    let part = part * unit;
    let floor = units.checked_mul(unit)?.checked_add(part / scale)?;
    let twice = part % scale * 2;
    let up = twice > scale || (twice == scale && (more || floor % 2 == 1));
    let counts = i64::try_from(floor.checked_add(u128::from(up))?).ok()?;
    Some((counts, twice == 0 && !more))
}

/// Something that happens again and again, at the moments `phase + n * length`.
///
/// The moments are counted, never added up, so a length that is not a whole number of steps
/// keeps its true average for ever, and nothing has to be stored for a period: two times say
/// what fell between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Period {
    length: SimDuration,
    phase: SimDuration,
}

impl Period {
    /// The period of `length` moved by `phase`. Any phase will do, for example one made from the
    /// id of an entity: only its place within one length counts.
    ///
    /// # Errors
    /// `InvalidArgument` when `length` is not above zero.
    pub fn new(length: SimDuration, phase: SimDuration) -> Result<Self> {
        if length <= SimDuration::ZERO {
            return Err(AtlasError::InvalidArgument(
                "a period must be longer than 0 s".into(),
            ));
        }
        let phase = SimDuration(phase.0.rem_euclid(length.0));
        Ok(Self { length, phase })
    }

    /// The time covered by the moments after `after`, up to and with `until`: the length times
    /// how many they are, and zero when none fell or `until` is not later. `None` when it does
    /// not fit.
    ///
    /// With the beginnings of the step of the last turn and of this one, zero says that it is
    /// not the turn yet, and any other answer is the time since the last one.
    #[must_use]
    pub fn time_between(self, after: SimDuration, until: SimDuration) -> Option<SimDuration> {
        let length = i128::from(self.length.0);
        let moments =
            |time: SimDuration| (i128::from(time.0) - i128::from(self.phase.0)).div_euclid(length);
        let fell = (moments(until) - moments(after)).max(0);
        i64::try_from(fell * length).ok().map(SimDuration)
    }
}
