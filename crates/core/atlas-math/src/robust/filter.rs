//! The floating-point filters: each evaluates the determinant in plain `f64` together with the
//! "permanent" (the same expression with every sign made positive) and accepts the result when
//! it is larger than a fixed multiple of the permanent, which bounds the rounding error
//! (Shewchuk 1997, section 4.2 and the constants `ccwerrboundA`, `o3derrboundA`,
//! `iccerrboundA`, `isperrboundA`). The constants hold for IEEE round-to-nearest `f64` with no
//! fused operations, which Rust guarantees.
//!
//! A `NaN` result, or an infinite error bound, is never accepted, so overflow and `NaN` inputs
//! fall through to `None`.

use super::{Sign, LANES, P2, P3};

/// `2^-53`, the rounding unit of `f64`.
const EPS: f64 = f64::EPSILON * 0.5; // fixed: unit roundoff of IEEE double
/// Error bound factor of `orient2d`.
const O2D_BOUND: f64 = (3.0 + 16.0 * EPS) * EPS; // fixed: Shewchuk's ccwerrboundA
/// Error bound factor of `orient3d`.
const O3D_BOUND: f64 = (7.0 + 56.0 * EPS) * EPS; // fixed: Shewchuk's o3derrboundA
/// Error bound factor of a block of `orient3d`: above [`O3D_BOUND`] by far more than the
/// rounding errors of its looser permanent.
const O3D_BLOCK_BOUND: f64 = 8.0 * EPS; // fixed: seven units of the analysis and one to spare
/// Error bound factor of `incircle`.
const INC_BOUND: f64 = (10.0 + 96.0 * EPS) * EPS; // fixed: Shewchuk's iccerrboundA
/// Error bound factor of `insphere`.
const INS_BOUND: f64 = (16.0 + 224.0 * EPS) * EPS; // fixed: Shewchuk's isperrboundA

/// Absolute error allowance of the floating products, `2^-1000`. A rounded product that falls
/// below the smallest normal double is off by up to `2^-1075`, which no relative bound covers;
/// the allowance is far above that times the number of products of every predicate. It is a
/// normal number on purpose: multiplying by a subnormal constant takes the slow path of the
/// CPU (measured: 40 ns instead of 4 ns per call).
const UNDERFLOW: f64 = f64::from_bits(23 << 52); // fixed: 2^-1000 (biased exponent 1023 - 1000)

/// The sign of `det` if `|det| > bound * permanent + UNDERFLOW * weight`, else `None`. `weight`
/// is what the absolute error of a rounded product is multiplied by on its way to `det` (1 for
/// `orient2d`, the sums of the factors the products are scaled by otherwise, plus 1).
#[inline]
fn decide(det: f64, permanent: f64, bound: f64, weight: f64) -> Option<Sign> {
    let err = bound * permanent + UNDERFLOW * weight;
    // `NaN` compares false everywhere, and an infinite bound is never exceeded, so overflow
    // and `NaN` fall through to `None` without separate checks.
    if det.abs() > err {
        // `|det| > err >= 0` makes `det` nonzero; the table lookup keeps the sign branch-free.
        Some([Sign::Neg, Sign::Pos][usize::from(det > 0.0)])
    } else {
        None
    }
}

#[inline]
pub fn orient2d(pa: P2, pb: P2, pc: P2) -> Option<Sign> {
    let left = (pa[0] - pc[0]) * (pb[1] - pc[1]);
    let right = (pa[1] - pc[1]) * (pb[0] - pc[0]);
    decide(left - right, left.abs() + right.abs(), O2D_BOUND, 1.0)
}

#[inline]
pub fn orient3d(pa: P3, pb: P3, pc: P3, pd: P3) -> Option<Sign> {
    let (adx, ady, adz) = (pa[0] - pd[0], pa[1] - pd[1], pa[2] - pd[2]);
    let (bdx, bdy, bdz) = (pb[0] - pd[0], pb[1] - pd[1], pb[2] - pd[2]);
    let (cdx, cdy, cdz) = (pc[0] - pd[0], pc[1] - pd[1], pc[2] - pd[2]);

    let (bdxcdy, cdxbdy) = (bdx * cdy, cdx * bdy);
    let (cdxady, adxcdy) = (cdx * ady, adx * cdy);
    let (adxbdy, bdxady) = (adx * bdy, bdx * ady);

    let det = adz * (bdxcdy - cdxbdy) + bdz * (cdxady - adxcdy) + cdz * (adxbdy - bdxady);
    let permanent = (bdxcdy.abs() + cdxbdy.abs()) * adz.abs()
        + (cdxady.abs() + adxcdy.abs()) * bdz.abs()
        + (adxbdy.abs() + bdxady.abs()) * cdz.abs();
    let weight = 1.0 + adz.abs() + bdz.abs() + cdz.abs();
    decide(det, permanent, O3D_BOUND, weight)
}

#[inline]
pub fn incircle(pa: P2, pb: P2, pc: P2, pd: P2) -> Option<Sign> {
    let (adx, ady) = (pa[0] - pd[0], pa[1] - pd[1]);
    let (bdx, bdy) = (pb[0] - pd[0], pb[1] - pd[1]);
    let (cdx, cdy) = (pc[0] - pd[0], pc[1] - pd[1]);

    let (bdxcdy, cdxbdy) = (bdx * cdy, cdx * bdy);
    let alift = adx * adx + ady * ady;
    let (cdxady, adxcdy) = (cdx * ady, adx * cdy);
    let blift = bdx * bdx + bdy * bdy;
    let (adxbdy, bdxady) = (adx * bdy, bdx * ady);
    let clift = cdx * cdx + cdy * cdy;

    let (c1, c2, c3) = (bdxcdy - cdxbdy, cdxady - adxcdy, adxbdy - bdxady);
    let det = alift * c1 + blift * c2 + clift * c3;
    let permanent = (bdxcdy.abs() + cdxbdy.abs()) * alift
        + (cdxady.abs() + adxcdy.abs()) * blift
        + (adxbdy.abs() + bdxady.abs()) * clift;
    // Products are scaled by the lifts, and the lifts by the cross terms.
    let weight = 1.0 + alift + blift + clift + c1.abs() + c2.abs() + c3.abs();
    decide(det, permanent, INC_BOUND, weight)
}

#[inline]
pub fn insphere(pa: P3, pb: P3, pc: P3, pd: P3, pe: P3) -> Option<Sign> {
    let (aex, aey, aez) = (pa[0] - pe[0], pa[1] - pe[1], pa[2] - pe[2]);
    let (bex, bey, bez) = (pb[0] - pe[0], pb[1] - pe[1], pb[2] - pe[2]);
    let (cex, cey, cez) = (pc[0] - pe[0], pc[1] - pe[1], pc[2] - pe[2]);
    let (dex, dey, dez) = (pd[0] - pe[0], pd[1] - pe[1], pd[2] - pe[2]);

    let (aexbey, bexaey) = (aex * bey, bex * aey);
    let ab = aexbey - bexaey;
    let (bexcey, cexbey) = (bex * cey, cex * bey);
    let bc = bexcey - cexbey;
    let (cexdey, dexcey) = (cex * dey, dex * cey);
    let cd = cexdey - dexcey;
    let (dexaey, aexdey) = (dex * aey, aex * dey);
    let da = dexaey - aexdey;

    let (aexcey, cexaey) = (aex * cey, cex * aey);
    let ac = aexcey - cexaey;
    let (bexdey, dexbey) = (bex * dey, dex * bey);
    let bd = bexdey - dexbey;

    let abc = aez * bc - bez * ac + cez * ab;
    let bcd = bez * cd - cez * bd + dez * bc;
    let cda = cez * da + dez * ac + aez * cd;
    let dab = dez * ab + aez * bd + bez * da;

    let alift = aex * aex + aey * aey + aez * aez;
    let blift = bex * bex + bey * bey + bez * bez;
    let clift = cex * cex + cey * cey + cez * cez;
    let dlift = dex * dex + dey * dey + dez * dez;

    let det = (dlift * abc - clift * dab) + (blift * cda - alift * bcd);

    let (aez, bez, cez, dez) = (aez.abs(), bez.abs(), cez.abs(), dez.abs());
    let (aexbey, bexaey) = (aexbey.abs(), bexaey.abs());
    let (bexcey, cexbey) = (bexcey.abs(), cexbey.abs());
    let (cexdey, dexcey) = (cexdey.abs(), dexcey.abs());
    let (dexaey, aexdey) = (dexaey.abs(), aexdey.abs());
    let (aexcey, cexaey) = (aexcey.abs(), cexaey.abs());
    let (bexdey, dexbey) = (bexdey.abs(), dexbey.abs());
    let permanent = ((cexdey + dexcey) * bez + (dexbey + bexdey) * cez + (bexcey + cexbey) * dez)
        * alift
        + ((dexaey + aexdey) * cez + (aexcey + cexaey) * dez + (cexdey + dexcey) * aez) * blift
        + ((aexbey + bexaey) * dez + (bexdey + dexbey) * aez + (dexaey + aexdey) * bez) * clift
        + ((bexcey + cexbey) * aez + (cexaey + aexcey) * bez + (aexbey + bexaey) * cez) * dlift;
    // Products are scaled by a height and a lift, the height-times-cross terms by a lift, and
    // the lifts by the four `abc`-type sums.
    let zs = aez + bez + cez + dez; // already absolute values here
    let ls = alift + blift + clift + dlift;
    let weight = 1.0 + zs * ls + ls + abc.abs() + bcd.abs() + cda.abs() + dab.abs();
    decide(det, permanent, INS_BOUND, weight)
}

/// The determinants of a block of cases are written to `det`; the result is the least `|det|`
/// and one error bound for all of them, so the signs of a block whose least is above the bound
/// are proved. Two lanes are named at a time because that is the form the compiler turns into
/// vector code on every CPU tier.
///
/// The bound is a case's own bound with the permanent replaced by a sum over the block of
/// nonnegative terms. A rounded sum of those is never below one of them, so the bound holds for
/// every case; and it carries a `NaN` or an overflow of any case, which proves nothing.
struct Block {
    least: [f64; 2],
    sum: [f64; 2],
}

impl Block {
    const EMPTY: Self = Self {
        least: [f64::INFINITY; 2], // fixed: the least of nothing
        sum: [0.0; 2],
    };

    #[inline]
    fn add(&mut self, half: usize, det: f64, magnitude: f64) -> f64 {
        let a = det.abs();
        self.least[half] = if a < self.least[half] {
            a
        } else {
            self.least[half]
        };
        self.sum[half] += magnitude;
        det
    }

    fn least(&self) -> f64 {
        let [a, b] = self.least;
        if a < b {
            a
        } else {
            b
        }
    }
}

/// [`orient2d`] of a block, from the columns `ax, ay, bx, by, cx, cy`: see [`Block`].
#[inline]
pub fn orient2d_block(c: [&[f64; LANES]; 6], det: &mut [f64; LANES]) -> (f64, f64) {
    let [ax, ay, bx, by, cx, cy] = c;
    let mut block = Block::EMPTY;
    for (i, out) in det.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        *out = [0, 1].map(|half| {
            let l = 2 * i + half;
            let left = (ax[l] - cx[l]) * (by[l] - cy[l]);
            let right = (ay[l] - cy[l]) * (bx[l] - cx[l]);
            block.add(half, left - right, left.abs() + right.abs())
        });
    }
    let permanent = block.sum[0] + block.sum[1];
    (block.least(), O2D_BOUND * permanent + UNDERFLOW)
}

/// [`orient3d`] of a block, from the columns `ax, ay, az, bx, ..., dz`: see [`Block`].
///
/// The magnitude is the sum `m` of the nine absolute differences. Every one of the six products
/// of the permanent is a term of `m^3`, and the weight is at most `1 + m`, so the cube is a
/// looser bound at half the operations; on ordinary input it still proves every sign.
#[inline]
pub fn orient3d_block(c: [&[f64; LANES]; 12], det: &mut [f64; LANES]) -> (f64, f64) {
    let [ax, ay, az, bx, by, bz, cx, cy, cz, dx, dy, dz] = c;
    let mut block = Block::EMPTY;
    for (i, out) in det.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        *out = [0, 1].map(|half| {
            let l = 2 * i + half;
            let (dx, dy, dz) = (dx[l], dy[l], dz[l]);
            let (adx, ady, adz) = (ax[l] - dx, ay[l] - dy, az[l] - dz);
            let (bdx, bdy, bdz) = (bx[l] - dx, by[l] - dy, bz[l] - dz);
            let (cdx, cdy, cdz) = (cx[l] - dx, cy[l] - dy, cz[l] - dz);
            let d = adz * (bdx * cdy - cdx * bdy)
                + bdz * (cdx * ady - adx * cdy)
                + cdz * (adx * bdy - bdx * ady);
            let m = ((adx.abs() + bdx.abs()) + (cdx.abs() + ady.abs()))
                + ((bdy.abs() + cdy.abs()) + (adz.abs() + bdz.abs()))
                + cdz.abs();
            block.add(half, d, m)
        });
    }
    let m = block.sum[0] + block.sum[1];
    let err = O3D_BLOCK_BOUND * (m * m * m) + UNDERFLOW * (1.0 + m);
    (block.least(), err)
}
