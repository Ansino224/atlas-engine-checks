//! Floating-point expansions (Shewchuk 1997, "Adaptive Precision Floating-Point Arithmetic and
//! Fast Robust Geometric Predicates", public domain): a real number held exactly as a sum of
//! doubles that do not overlap in their bits, smallest magnitude first, zeros removed.
//!
//! Only sums, products and differences are needed by the predicates. The algorithms are the
//! paper's `Grow-Expansion` and `Scale-Expansion` with zero elimination; the sum of two
//! expansions is the simple quadratic one (the exact stage runs rarely, so the linear-time
//! merge is not worth its extra conditions). They are exact as long as no intermediate
//! overflows or underflows (see the module documentation of [`crate::robust`]).

use crate::precise::{fast_two_sum, two_diff, two_product, two_sum};

/// A sequence of non-overlapping doubles, increasing in magnitude, without zeros; its value is
/// their exact sum. The empty sequence is zero.
#[derive(Clone, Debug, Default)]
pub struct Expansion(Vec<f64>);

impl Expansion {
    /// The exact value `x`.
    #[cfg(test)]
    pub fn from_f64(x: f64) -> Self {
        Self(if x == 0.0 { Vec::new() } else { vec![x] })
    }

    /// The exact difference `a - b` of two doubles.
    pub fn diff(a: f64, b: f64) -> Self {
        let (d, e) = two_diff(a, b);
        let mut v = Vec::with_capacity(2);
        if e != 0.0 {
            v.push(e);
        }
        if d != 0.0 {
            v.push(d);
        }
        Self(v)
    }

    /// The exact product `a * b` of two doubles.
    #[cfg(test)]
    pub fn product(a: f64, b: f64) -> Self {
        let (p, e) = two_product(a, b);
        let mut v = Vec::with_capacity(2);
        if e != 0.0 {
            v.push(e);
        }
        if p != 0.0 {
            v.push(p);
        }
        Self(v)
    }

    /// The components, smallest magnitude first.
    #[cfg(test)]
    pub fn components(&self) -> &[f64] {
        &self.0
    }

    /// The sign of the value: that of the largest component. `None` when a component is not
    /// finite (an intermediate overflowed or an input was `NaN`).
    pub fn sign(&self) -> Option<i8> {
        match self.0.last() {
            None => Some(0),
            Some(x) if !x.is_finite() => None,
            Some(x) => Some(if *x > 0.0 { 1 } else { -1 }),
        }
    }

    /// The negated value.
    pub fn neg(&self) -> Self {
        Self(self.0.iter().map(|x| -x).collect())
    }

    /// Adds one double (`Grow-Expansion`).
    fn grow(&self, b: f64) -> Vec<f64> {
        let mut out = Vec::with_capacity(self.0.len() + 1);
        let mut q = b;
        for &e in &self.0 {
            let (s, h) = two_sum(q, e);
            q = s;
            if h != 0.0 {
                out.push(h);
            }
        }
        if q != 0.0 {
            out.push(q);
        }
        out
    }

    /// The exact sum.
    pub fn add(&self, other: &Self) -> Self {
        let (long, short) = if self.0.len() >= other.0.len() {
            (self, other)
        } else {
            (other, self)
        };
        let mut acc = long.clone();
        for &x in &short.0 {
            acc = Self(acc.grow(x));
        }
        acc
    }

    /// The exact difference.
    pub fn sub(&self, other: &Self) -> Self {
        self.add(&other.neg())
    }

    /// The exact product with one double (`Scale-Expansion`).
    pub fn scale(&self, b: f64) -> Self {
        let mut out = Vec::with_capacity(2 * self.0.len());
        let Some((&first, rest)) = self.0.split_first() else {
            return Self(out);
        };
        let (mut q, hh) = two_product(first, b);
        if hh != 0.0 {
            out.push(hh);
        }
        for &e in rest {
            let (p1, p0) = two_product(e, b);
            let (sum, hh) = two_sum(q, p0);
            if hh != 0.0 {
                out.push(hh);
            }
            let (nq, hh) = fast_two_sum(p1, sum);
            q = nq;
            if hh != 0.0 {
                out.push(hh);
            }
        }
        if q != 0.0 {
            out.push(q);
        }
        Self(out)
    }

    /// The exact product.
    pub fn mul(&self, other: &Self) -> Self {
        let (long, short) = if self.0.len() >= other.0.len() {
            (self, other)
        } else {
            (other, self)
        };
        let mut acc = Self::default();
        for &x in &short.0 {
            acc = acc.add(&long.scale(x));
        }
        acc
    }
}

/// An expansion on the stack: the same value type as [`Expansion`] (nonoverlapping doubles,
/// smallest magnitude first, no zeros) in an array of `N` slots, so the exact stages of the
/// predicates do not allocate. Every operation takes the capacity of its result as a const
/// parameter and returns `None` when the result would not fit; the capacities used by the
/// predicates are the proven maximum lengths (a sum has at most `K + L` components, a product
/// with one double at most `2 K`, a product of two expansions at most `2 K L`), so `None` does
/// not happen for them, whatever the values are (a `NaN` is never dropped, so lengths follow
/// the counts, not the data).
#[derive(Clone, Copy, Debug)]
pub struct Fx<const N: usize> {
    v: [f64; N],
    n: usize,
}

impl<const N: usize> Fx<N> {
    /// Zero.
    pub const fn empty() -> Self {
        Self { v: [0.0; N], n: 0 }
    }

    /// Appends a component; `false` when full. Zeros are dropped.
    fn push(&mut self, x: f64) -> bool {
        if x == 0.0 {
            return true;
        }
        match self.v.get_mut(self.n) {
            Some(slot) => {
                *slot = x;
                self.n += 1;
                true
            }
            None => false,
        }
    }

    /// The components, smallest magnitude first.
    pub fn components(&self) -> &[f64] {
        self.v.get(..self.n).unwrap_or_default()
    }

    /// The sign of the value (that of the largest component); `None` when that component is
    /// not finite.
    pub fn sign(&self) -> Option<i8> {
        match self.components().last() {
            None => Some(0),
            Some(x) if !x.is_finite() => None,
            Some(x) => Some(if *x > 0.0 { 1 } else { -1 }),
        }
    }

    /// An approximation of the value: the components added smallest first.
    pub fn estimate(&self) -> f64 {
        self.components().iter().fold(0.0, |q, &e| q + e)
    }

    /// The negated value.
    pub fn neg(&self) -> Self {
        let mut out = *self;
        for x in &mut out.v {
            *x = -*x;
        }
        out
    }

    /// The exact sum (`Fast-Expansion-Sum` with zero elimination): the components of both are
    /// merged by magnitude and accumulated with error-free sums.
    pub fn add<const K: usize, const M: usize>(&self, other: &Fx<K>) -> Option<Fx<M>> {
        let (e, f) = (self.components(), other.components());
        let (mut i, mut j) = (0, 0);
        let mut next = || -> Option<f64> {
            let pick_e = match (e.get(i), f.get(j)) {
                (Some(x), Some(y)) => x.abs() <= y.abs(),
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => return None,
            };
            if pick_e {
                i += 1;
                e.get(i - 1).copied()
            } else {
                j += 1;
                f.get(j - 1).copied()
            }
        };
        let mut out = Fx::<M>::empty();
        let Some(mut q) = next() else {
            return Some(out);
        };
        let mut first = true;
        while let Some(x) = next() {
            // The second element of the merge is at least as large as the first, so the cheap
            // sum is exact there; every later one needs the full two-sum.
            let (sum, err) = if first {
                fast_two_sum(x, q)
            } else {
                two_sum(q, x)
            };
            first = false;
            q = sum;
            if !out.push(err) {
                return None;
            }
        }
        out.push(q).then_some(out)
    }

    /// The exact difference.
    pub fn sub<const K: usize, const M: usize>(&self, other: &Fx<K>) -> Option<Fx<M>> {
        self.add(&other.neg())
    }

    /// The exact product with one double (`Scale-Expansion` with zero elimination).
    pub fn scale<const M: usize>(&self, b: f64) -> Option<Fx<M>> {
        let mut out = Fx::<M>::empty();
        let Some((&first, rest)) = self.components().split_first() else {
            return Some(out);
        };
        let (mut q, hh) = two_product(first, b);
        if !out.push(hh) {
            return None;
        }
        for &e in rest {
            let (p1, p0) = two_product(e, b);
            let (sum, hh) = two_sum(q, p0);
            if !out.push(hh) {
                return None;
            }
            let (nq, hh) = fast_two_sum(p1, sum);
            q = nq;
            if !out.push(hh) {
                return None;
            }
        }
        out.push(q).then_some(out)
    }

    /// The exact product: one scaled copy per component of the shorter factor, summed.
    pub fn mul<const K: usize, const M: usize>(&self, other: &Fx<K>) -> Option<Fx<M>> {
        let mut acc = Fx::<M>::empty();
        if self.n >= other.n {
            for &x in other.components() {
                acc = acc.add::<M, M>(&self.scale::<M>(x)?)?;
            }
        } else {
            for &x in self.components() {
                acc = acc.add::<M, M>(&other.scale::<M>(x)?)?;
            }
        }
        Some(acc)
    }
}

impl Fx<2> {
    /// The exact difference `a - b` of two doubles.
    pub fn diff(a: f64, b: f64) -> Self {
        let (d, e) = two_diff(a, b);
        let mut out = Self::empty();
        out.push(e);
        out.push(d);
        out
    }

    /// The exact product `a * b` of two doubles.
    pub fn product(a: f64, b: f64) -> Self {
        let (p, e) = two_product(a, b);
        let mut out = Self::empty();
        out.push(e);
        out.push(p);
        out
    }
}
