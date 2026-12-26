//! Test oracle: arbitrary-precision integers, written here so the exactness tests of `precise`
//! and `robust` depend on no code under test and on no new dependency.
//!
//! A finite `f64` is `m * 2^e`; multiplied by `2^1074` it is an integer, so every polynomial in
//! doubles can be evaluated exactly in integers (a degree-`k` term carries the scale
//! `2^(1074 k)`, which the helpers account for). Only schoolbook algorithms: the tests need
//! correctness, not speed.

#![expect(
    clippy::many_single_char_names,
    clippy::needless_range_loop,
    clippy::trivially_copy_pass_by_ref,
    clippy::cast_possible_wrap,
    reason = "Test and benchmark code: short mathematical names, exact float comparisons of exactly computed values, and index loops that mirror the algorithms"
)]

use std::cmp::Ordering;

/// Scale: every finite double times `2^SCALE_BITS` is an integer.
pub const SCALE_BITS: usize = 1074; // fixed: 2^1074 makes every finite double an integer

/// Signed big integer: sign and magnitude in 32-bit limbs, least significant first, without
/// leading zero limbs; zero is never negative.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Big {
    neg: bool,
    mag: Vec<u32>,
}

fn trim(v: &mut Vec<u32>) {
    while v.last() == Some(&0) {
        v.pop();
    }
}

fn mag_cmp(a: &[u32], b: &[u32]) -> Ordering {
    if a.len() != b.len() {
        return a.len().cmp(&b.len());
    }
    for i in (0..a.len()).rev() {
        if a[i] != b[i] {
            return a[i].cmp(&b[i]);
        }
    }
    Ordering::Equal
}

fn mag_add(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (a, b) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut out = Vec::with_capacity(a.len() + 1);
    let mut carry = 0_u64;
    for i in 0..a.len() {
        let s = u64::from(a[i]) + u64::from(b.get(i).copied().unwrap_or(0)) + carry;
        out.push(s as u32);
        carry = s >> 32;
    }
    if carry > 0 {
        out.push(carry as u32);
    }
    out
}

/// `a - b` for `a >= b`.
fn mag_sub(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0_i64;
    for i in 0..a.len() {
        let mut d = i64::from(a[i]) - i64::from(b.get(i).copied().unwrap_or(0)) - borrow;
        borrow = 0;
        if d < 0 {
            d += 1 << 32;
            borrow = 1;
        }
        out.push(d as u32);
    }
    trim(&mut out);
    out
}

fn mag_mul(a: &[u32], b: &[u32]) -> Vec<u32> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0_u32; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        let mut carry = 0_u64;
        for (j, &y) in b.iter().enumerate() {
            let t = u64::from(x) * u64::from(y) + u64::from(out[i + j]) + carry;
            out[i + j] = t as u32;
            carry = t >> 32;
        }
        out[i + b.len()] = carry as u32;
    }
    trim(&mut out);
    out
}

impl Big {
    /// Zero.
    pub fn zero() -> Self {
        Self {
            neg: false,
            mag: Vec::new(),
        }
    }

    fn make(neg: bool, mag: Vec<u32>) -> Self {
        let neg = neg && !mag.is_empty();
        Self { neg, mag }
    }

    /// From a signed 128-bit integer.
    pub fn from_i128(v: i128) -> Self {
        let mut m = v.unsigned_abs();
        let mut mag = Vec::new();
        while m > 0 {
            mag.push(m as u32);
            m >>= 32;
        }
        Self::make(v < 0, mag)
    }

    /// `x * 2^1074` for a finite double (exact).
    pub fn scaled(x: f64) -> Self {
        assert!(x.is_finite(), "oracle input must be finite");
        let bits = x.to_bits();
        let biased = ((bits >> 52) & 0x7ff) as usize;
        let frac = bits & ((1 << 52) - 1);
        let (mant, shift) = if biased == 0 {
            (frac, 0)
        } else {
            (frac | (1 << 52), biased - 1)
        };
        let m = Self::from_i128(i128::from(mant)).shl(shift);
        Self::make(bits >> 63 == 1, m.mag)
    }

    /// Multiplication by `2^bits`.
    pub fn shl(&self, bits: usize) -> Self {
        let mut mag = vec![0_u32; bits / 32];
        let r = bits % 32;
        let mut carry = 0_u32;
        for &limb in &self.mag {
            if r == 0 {
                mag.push(limb);
            } else {
                mag.push((limb << r) | carry);
                carry = limb >> (32 - r);
            }
        }
        if carry > 0 {
            mag.push(carry);
        }
        trim(&mut mag);
        Self::make(self.neg, mag)
    }

    /// -1, 0 or 1.
    pub fn signum(&self) -> i32 {
        if self.mag.is_empty() {
            0
        } else if self.neg {
            -1
        } else {
            1
        }
    }

    /// `-self`.
    pub fn neg(&self) -> Self {
        Self::make(!self.neg, self.mag.clone())
    }

    /// `|self|`.
    pub fn abs(&self) -> Self {
        Self::make(false, self.mag.clone())
    }

    /// `self + o`.
    pub fn add(&self, o: &Self) -> Self {
        if self.neg == o.neg {
            return Self::make(self.neg, mag_add(&self.mag, &o.mag));
        }
        match mag_cmp(&self.mag, &o.mag) {
            Ordering::Equal => Self::zero(),
            Ordering::Greater => Self::make(self.neg, mag_sub(&self.mag, &o.mag)),
            Ordering::Less => Self::make(o.neg, mag_sub(&o.mag, &self.mag)),
        }
    }

    /// `self - o`.
    pub fn sub(&self, o: &Self) -> Self {
        self.add(&o.neg())
    }

    /// `self * o`.
    pub fn mul(&self, o: &Self) -> Self {
        Self::make(self.neg != o.neg, mag_mul(&self.mag, &o.mag))
    }

    /// Sign of `self - o`.
    pub fn cmp_sign(&self, o: &Self) -> i32 {
        self.sub(o).signum()
    }
}

/// A random double with a random sign, a random significand and an unbiased exponent drawn
/// uniformly from `emin..=emax` (stream `stream`, position `i` of the counter generator).
pub fn rand_f64(rng: &crate::CounterRng, stream: u64, i: u64, emin: i32, emax: i32) -> f64 {
    let bits = rng.u64(stream, i);
    let span = (emax - emin + 1) as u64;
    let e = emin + (rng.u32(stream + 1000, i) % span as u32) as i32;
    let biased = (1023 + e) as u64;
    f64::from_bits((bits & (1 << 63)) | (biased << 52) | (bits & ((1 << 52) - 1)))
}

/// Sign of `sum` of the doubles in `terms`, exactly (each scaled integer added).
pub fn exact_sum_sign(terms: &[f64]) -> i32 {
    let mut t = Big::zero();
    for &x in terms {
        t = t.add(&Big::scaled(x));
    }
    t.signum()
}

/// Determinant of a square matrix of big integers by Laplace expansion along the first row
/// (independent of the elimination code under test; fine up to 5 x 5).
pub fn det(m: &[Vec<Big>]) -> Big {
    let n = m.len();
    if n == 1 {
        return m[0][0].clone();
    }
    let mut total = Big::zero();
    for col in 0..n {
        let minor: Vec<Vec<Big>> = m[1..]
            .iter()
            .map(|row| {
                row.iter()
                    .enumerate()
                    .filter(|(c, _)| *c != col)
                    .map(|(_, v)| v.clone())
                    .collect()
            })
            .collect();
        let term = m[0][col].mul(&det(&minor));
        total = if col % 2 == 0 {
            total.add(&term)
        } else {
            total.sub(&term)
        };
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rand(state: &mut u64) -> i128 {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        i128::from((*state >> 33) as i32)
    }

    #[test]
    fn arithmetic_matches_i128() {
        let mut s = 7;
        for _ in 0..2000 {
            let (a, b) = (rand(&mut s) * 1_000_003, rand(&mut s) * 999_983);
            let (x, y) = (Big::from_i128(a), Big::from_i128(b));
            assert_eq!(x.add(&y), Big::from_i128(a + b));
            assert_eq!(x.sub(&y), Big::from_i128(a - b));
            assert_eq!(x.mul(&y), Big::from_i128(a * b));
            assert_eq!(x.cmp_sign(&y), (a - b).signum() as i32);
        }
    }

    #[test]
    fn shift_and_scaled_doubles() {
        assert_eq!(Big::from_i128(3).shl(100), Big::from_i128(3 << 100));
        assert_eq!(Big::scaled(1.0), Big::from_i128(1).shl(1074));
        assert_eq!(Big::scaled(-1.0), Big::from_i128(-1).shl(1074));
        assert_eq!(Big::scaled(f64::from_bits(1)), Big::from_i128(1));
        assert_eq!(Big::scaled(-0.0).signum(), 0);
        // 2^53 + 1 is not a double but is an integer here.
        let p = 9_007_199_254_740_992.0;
        let sum = Big::scaled(p).add(&Big::scaled(1.0));
        assert_eq!(sum.sub(&Big::scaled(p)), Big::scaled(1.0));
        assert_eq!(exact_sum_sign(&[p, 1.0, -p, -1.0]), 0);
        assert_eq!(exact_sum_sign(&[p, 1.0, -p]), 1);
    }

    #[test]
    fn determinant_of_small_matrices() {
        let m = |rows: &[&[i128]]| -> Vec<Vec<Big>> {
            rows.iter()
                .map(|r| r.iter().map(|&v| Big::from_i128(v)).collect())
                .collect()
        };
        assert_eq!(det(&m(&[&[3, 8], &[4, 6]])), Big::from_i128(-14));
        assert_eq!(
            det(&m(&[&[2, -3, 1], &[2, 0, -1], &[1, 4, 5]])),
            Big::from_i128(49)
        );
        assert_eq!(
            det(&m(&[
                &[1, 0, 2, -1],
                &[3, 0, 0, 5],
                &[2, 1, 4, -3],
                &[1, 0, 5, 0]
            ])),
            Big::from_i128(30)
        );
    }
}
