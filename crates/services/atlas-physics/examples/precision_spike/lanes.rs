//! Numbers and vectors of several contacts side by side, in either precision.

use std::ops::{Add, Div, Mul, Neg, Sub};

use atlas_math::{Real, Vec3};

pub trait Num:
    Copy
    + Default
    + PartialOrd
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
    + Neg<Output = Self>
{
    fn of(x: Real) -> Self;
    fn real(self) -> Real;
    fn root(self) -> Self;
}

macro_rules! num {
    ($real:ty) => {
        impl Num for $real {
            #[inline(always)]
            fn of(x: Real) -> Self {
                f64::from(x) as Self
            }
            #[inline(always)]
            fn real(self) -> Real {
                f64::from(self) as Real
            }
            #[inline(always)]
            fn root(self) -> Self {
                self.sqrt()
            }
        }
    };
}
num!(f32);
num!(f64);

/// One number for each of `L` contacts.
#[derive(Clone, Copy)]
pub struct Wide<S, const L: usize>(pub [S; L]);

impl<S: Num, const L: usize> Wide<S, L> {
    #[inline(always)]
    pub fn of(x: Real) -> Self {
        Self([S::of(x); L])
    }

    #[inline(always)]
    pub fn lanes(x: impl Fn(usize) -> Real) -> Self {
        Self(std::array::from_fn(|lane| S::of(x(lane))))
    }

    #[inline(always)]
    pub fn with(self, other: Self, work: impl Fn(S, S) -> S) -> Self {
        Self(std::array::from_fn(|lane| {
            work(self.0[lane], other.0[lane])
        }))
    }

    #[inline(always)]
    pub fn max(self, other: Self) -> Self {
        self.with(other, |a, b| if a > b { a } else { b })
    }

    #[inline(always)]
    pub fn min(self, other: Self) -> Self {
        self.with(other, |a, b| if a < b { a } else { b })
    }

    #[inline(always)]
    pub fn root(self) -> Self {
        self.with(self, |a, _| a.root())
    }

    /// `yes` where `self > other`, else `no`.
    #[inline(always)]
    pub fn above(self, other: Self, yes: Self, no: Self) -> Self {
        Self(std::array::from_fn(|lane| {
            if self.0[lane] > other.0[lane] {
                yes.0[lane]
            } else {
                no.0[lane]
            }
        }))
    }
}

macro_rules! lanewise {
    ($trait:ident, $method:ident) => {
        impl<S: Num, const L: usize> $trait for Wide<S, L> {
            type Output = Self;
            #[inline(always)]
            fn $method(self, other: Self) -> Self {
                self.with(other, S::$method)
            }
        }
    };
}
lanewise!(Add, add);
lanewise!(Sub, sub);
lanewise!(Mul, mul);
lanewise!(Div, div);

/// A vector for each of `L` contacts.
#[derive(Clone, Copy)]
pub struct V<S, const L: usize>(pub [Wide<S, L>; 3]);

impl<S: Num, const L: usize> V<S, L> {
    #[inline(always)]
    pub fn lanes(v: impl Fn(usize) -> Vec3) -> Self {
        Self(std::array::from_fn(|axis| {
            Wide::lanes(|lane| v(lane)[axis])
        }))
    }

    #[inline(always)]
    pub fn dot(self, o: Self) -> Wide<S, L> {
        self.0[0] * o.0[0] + self.0[1] * o.0[1] + self.0[2] * o.0[2]
    }

    #[inline(always)]
    pub fn cross(self, o: Self) -> Self {
        let ([ax, ay, az], [bx, by, bz]) = (self.0, o.0);
        Self([ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx])
    }

    #[inline(always)]
    pub fn by(self, s: Wide<S, L>) -> Self {
        Self(self.0.map(|x| x * s))
    }

    /// Two unit vectors across this one, as `glam` finds them.
    #[inline(always)]
    pub fn across(self) -> (Self, Self) {
        let [x, y, z] = self.0;
        let (zero, one) = (Wide::of(0.0), Wide::of(1.0));
        let sign = zero.above(z, zero - one, one);
        let a = (zero - one) / (sign + z);
        let b = x * y * a;
        let u = Self([one + sign * x * x * a, sign * b, zero - sign * x]);
        (u, Self([b, sign + y * y * a, zero - y]))
    }
}

impl<S: Num, const L: usize> Add for V<S, L> {
    type Output = Self;
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        Self(std::array::from_fn(|axis| self.0[axis] + o.0[axis]))
    }
}

impl<S: Num, const L: usize> Sub for V<S, L> {
    type Output = Self;
    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        Self(std::array::from_fn(|axis| self.0[axis] - o.0[axis]))
    }
}
