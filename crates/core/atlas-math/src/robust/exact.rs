//! The exact stage: each determinant evaluated with expansions, term by term, in the same
//! structure as the naive formula (so it is easy to compare with the oracle in the tests).

use super::expansion::{Expansion as X, Fx};
use super::{Sign, P2, P3};

fn sign(x: &X) -> Sign {
    // A non-finite component means an intermediate overflowed: the documented answer is Zero.
    x.sign().map_or(Sign::Zero, Sign::from_i8)
}

/// `p - q` coordinate by coordinate, exact.
fn d2(p: P2, q: P2) -> [X; 2] {
    [X::diff(p[0], q[0]), X::diff(p[1], q[1])]
}

fn d3(p: P3, q: P3) -> [X; 3] {
    [
        X::diff(p[0], q[0]),
        X::diff(p[1], q[1]),
        X::diff(p[2], q[2]),
    ]
}

/// `x1 * y2 - x2 * y1`.
fn cross(x1: &X, y1: &X, x2: &X, y2: &X) -> X {
    x1.mul(y2).sub(&x2.mul(y1))
}

/// `x1 * y2 - x2 * y1` on the stack: each factor has at most 2 components, so a product has
/// at most 8 and the difference at most 16.
fn fx_cross(x1: &Fx<2>, y1: &Fx<2>, x2: &Fx<2>, y2: &Fx<2>) -> Option<Fx<16>> {
    let left: Fx<8> = x1.mul(y2)?;
    let right: Fx<8> = x2.mul(y1)?;
    left.sub(&right)
}

fn fx_sign<const N: usize>(x: Option<Fx<N>>) -> Sign {
    // `None` cannot happen (the capacities are the proven maxima); a non-finite component
    // means an intermediate overflowed: the documented answer is Zero.
    x.and_then(|v| v.sign()).map_or(Sign::Zero, Sign::from_i8)
}

fn fd2(p: P2, q: P2) -> [Fx<2>; 2] {
    [Fx::diff(p[0], q[0]), Fx::diff(p[1], q[1])]
}

fn fd3(p: P3, q: P3) -> [Fx<2>; 3] {
    [
        Fx::diff(p[0], q[0]),
        Fx::diff(p[1], q[1]),
        Fx::diff(p[2], q[2]),
    ]
}

fn try_orient2d(a: P2, b: P2, c: P2) -> Option<Fx<16>> {
    let (ac, bc) = (fd2(a, c), fd2(b, c));
    fx_cross(&ac[0], &ac[1], &bc[0], &bc[1])
}

/// Exact `orient2d`, no allocation (at most 16 components).
pub fn orient2d(a: P2, b: P2, c: P2) -> Sign {
    fx_sign(try_orient2d(a, b, c))
}

fn try_orient3d(a: P3, b: P3, c: P3, d: P3) -> Option<Fx<192>> {
    let (ad, bd, cd) = (fd3(a, d), fd3(b, d), fd3(c, d));
    // adz (bdx cdy - cdx bdy) + bdz (cdx ady - adx cdy) + cdz (adx bdy - bdx ady); each cross
    // has at most 16 components, each term at most 64, the sum of three at most 192.
    let t_a: Fx<64> = ad[2].mul(&fx_cross(&bd[0], &bd[1], &cd[0], &cd[1])?)?;
    let t_b: Fx<64> = bd[2].mul(&fx_cross(&cd[0], &cd[1], &ad[0], &ad[1])?)?;
    let t_c: Fx<64> = cd[2].mul(&fx_cross(&ad[0], &ad[1], &bd[0], &bd[1])?)?;
    let ab: Fx<128> = t_a.add(&t_b)?;
    ab.add(&t_c)
}

/// Exact `orient3d`, no allocation (at most 192 components, 1.5 KiB per expansion).
pub fn orient3d(a: P3, b: P3, c: P3, d: P3) -> Sign {
    fx_sign(try_orient3d(a, b, c, d))
}

fn lift2(p: &[X; 2]) -> X {
    p[0].mul(&p[0]).add(&p[1].mul(&p[1]))
}

pub fn incircle(a: P2, b: P2, c: P2, d: P2) -> Sign {
    let (ad, bd, cd) = (d2(a, d), d2(b, d), d2(c, d));
    // alift (bdx cdy - cdx bdy) + blift (cdx ady - adx cdy) + clift (adx bdy - bdx ady)
    let t_a = lift2(&ad).mul(&cross(&bd[0], &bd[1], &cd[0], &cd[1]));
    let t_b = lift2(&bd).mul(&cross(&cd[0], &cd[1], &ad[0], &ad[1]));
    let t_c = lift2(&cd).mul(&cross(&ad[0], &ad[1], &bd[0], &bd[1]));
    sign(&t_a.add(&t_b).add(&t_c))
}

fn lift3(p: &[X; 3]) -> X {
    p[0].mul(&p[0]).add(&p[1].mul(&p[1])).add(&p[2].mul(&p[2]))
}

pub fn insphere(a: P3, b: P3, c: P3, d: P3, e: P3) -> Sign {
    let (ae, be, ce, de) = (d3(a, e), d3(b, e), d3(c, e), d3(d, e));
    let pair = |p: &[X; 3], q: &[X; 3]| cross(&p[0], &p[1], &q[0], &q[1]);
    let (ab, bc, cd, da) = (
        pair(&ae, &be),
        pair(&be, &ce),
        pair(&ce, &de),
        pair(&de, &ae),
    );
    let (ac, bd) = (pair(&ae, &ce), pair(&be, &de));
    let abc = ae[2].mul(&bc).sub(&be[2].mul(&ac)).add(&ce[2].mul(&ab));
    let bcd = be[2].mul(&cd).sub(&ce[2].mul(&bd)).add(&de[2].mul(&bc));
    let cda = ce[2].mul(&da).add(&de[2].mul(&ac)).add(&ae[2].mul(&cd));
    let dab = de[2].mul(&ab).add(&ae[2].mul(&bd)).add(&be[2].mul(&da));
    let (al, bl, cl, dl) = (lift3(&ae), lift3(&be), lift3(&ce), lift3(&de));
    let det = dl
        .mul(&abc)
        .sub(&cl.mul(&dab))
        .add(&bl.mul(&cda).sub(&al.mul(&bcd)));
    sign(&det)
}
