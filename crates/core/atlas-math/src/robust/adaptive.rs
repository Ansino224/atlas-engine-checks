//! The adaptive stages of `orient2d` and `orient3d` (stages B, C and D of Shewchuk's adaptive
//! predicates, written from the paper), run when the filter of [`super::filter`] (stage A)
//! cannot decide. A nearly degenerate input then does not pay the full expansion:
//!
//! - **B** evaluates the determinant of the *rounded* coordinate differences exactly (a few
//!   components, on the stack) and accepts its sign when it exceeds a bound for the error the
//!   rounding of the differences can cause.
//! - **`BExact`**: when every difference was computed without rounding (all tails zero), B is
//!   the exact determinant and its sign is the answer.
//! - **C** adds the first-order effect of the rounding tails, in plain `f64`, and accepts the
//!   result when it exceeds a tighter bound.
//! - **D** is exact: for `orient2d` the remaining tail products are added to the expansion
//!   (at most 16 components); for `orient3d` the whole determinant is recomputed by the exact
//!   stage (at most 192 components).
//!
//! Bounds (Shewchuk 1997, Theorems 18 and 21, with `eps = 2^-53`): `orient2d` B
//! `(2 + 12 eps) eps`, C `(9 + 64 eps) eps^2`; `orient3d` B `(3 + 28 eps) eps`, C
//! `(26 + 288 eps) eps^2`; `resulterrbound` `(3 + 8 eps) eps` bounds the rounding of the
//! stage C correction itself. Every stage compares against `permanent` (the sum of the
//! absolute values of the terms of the determinant), so a bound is only ever exceeded by a
//! result whose sign is certain. A `NaN` or infinite quantity fails every comparison and the
//! stage passes the case on; the last stage answers [`Sign::Zero`] on overflow, as the exact
//! stage does.

use super::exact;
use super::expansion::Fx;
use super::{Sign, P2, P3};
use crate::precise::two_diff;

const EPS: f64 = f64::EPSILON * 0.5; // fixed: unit roundoff of IEEE double
const O2D_B: f64 = (2.0 + 12.0 * EPS) * EPS; // fixed: Shewchuk's ccwerrboundB
const O2D_C: f64 = (9.0 + 64.0 * EPS) * EPS * EPS; // fixed: Shewchuk's ccwerrboundC
const O3D_B: f64 = (3.0 + 28.0 * EPS) * EPS; // fixed: Shewchuk's o3derrboundB
const O3D_C: f64 = (26.0 + 288.0 * EPS) * EPS * EPS; // fixed: Shewchuk's o3derrboundC
const RESULT: f64 = (3.0 + 8.0 * EPS) * EPS; // fixed: Shewchuk's resulterrbound

/// Where an adaptive evaluation stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Stage B: the exact determinant of the rounded differences passed its bound.
    B,
    /// Every difference was exact, so stage B's determinant is the answer.
    BExact,
    /// Stage C: the first-order tail correction passed its bound.
    C,
    /// Stage D: the exact stage.
    D,
}

/// `det` is certain when it is at least `err` away from zero (a `NaN` or an infinite `err`
/// never is).
fn certain(det: f64, err: f64) -> bool {
    det >= err || -det >= err
}

/// The tail `x - y - fl(x - y)`, exactly.
fn tail(x: f64, y: f64) -> f64 {
    two_diff(x, y).1
}

/// `orient2d` from stage B on: the sign and the stage that decided it.
pub fn orient2d(pa: P2, pb: P2, pc: P2) -> (Sign, Stage) {
    let (acx, acy) = (pa[0] - pc[0], pa[1] - pc[1]);
    let (bcx, bcy) = (pb[0] - pc[0], pb[1] - pc[1]);
    let (detleft, detright) = (acx * bcy, acy * bcx);
    let detsum = detleft.abs() + detright.abs();

    // Stage B: the exact determinant of the rounded differences (at most 4 components).
    let b = Fx::product(acx, bcy).sub::<2, 4>(&Fx::product(acy, bcx));
    let Some(b) = b else {
        return (Sign::Zero, Stage::D);
    };
    let mut det = b.estimate();
    if certain(det, O2D_B * detsum) {
        return (Sign::of(det), Stage::B);
    }
    let (acxt, acyt) = (tail(pa[0], pc[0]), tail(pa[1], pc[1]));
    let (bcxt, bcyt) = (tail(pb[0], pc[0]), tail(pb[1], pc[1]));
    if acxt == 0.0 && acyt == 0.0 && bcxt == 0.0 && bcyt == 0.0 {
        return (sign_of(b.sign()), Stage::BExact);
    }

    // Stage C: first-order correction by the tails.
    let err = O2D_C * detsum + RESULT * det.abs();
    det += (acx * bcyt + bcy * acxt) - (acy * bcxt + bcx * acyt);
    if certain(det, err) {
        return (Sign::of(det), Stage::C);
    }

    // Stage D: add the remaining products of tails exactly (at most 16 components).
    (
        sign_of(orient2d_exact_tails(
            b,
            [acx, acy, bcx, bcy],
            [acxt, acyt, bcxt, bcyt],
        )),
        Stage::D,
    )
}

fn sign_of(s: Option<i8>) -> Sign {
    s.map_or(Sign::Zero, Sign::from_i8)
}

/// The exact determinant `(acx + acxt)(bcy + bcyt) - (acy + acyt)(bcx + bcxt)` as the sign of
/// `b` plus the three groups of tail products.
fn orient2d_exact_tails(
    b: Fx<4>,
    [acx, acy, bcx, bcy]: [f64; 4],
    [acxt, acyt, bcxt, bcyt]: [f64; 4],
) -> Option<i8> {
    let u1: Fx<4> = Fx::product(acxt, bcy).sub(&Fx::product(acyt, bcx))?;
    let c1: Fx<8> = b.add(&u1)?;
    let u2: Fx<4> = Fx::product(acx, bcyt).sub(&Fx::product(acy, bcxt))?;
    let c2: Fx<12> = c1.add(&u2)?;
    let u3: Fx<4> = Fx::product(acxt, bcyt).sub(&Fx::product(acyt, bcxt))?;
    let d: Fx<16> = c2.add(&u3)?;
    d.sign()
}

/// `orient3d` from stage B on: the sign and the stage that decided it.
pub fn orient3d(pa: P3, pb: P3, pc: P3, pd: P3) -> (Sign, Stage) {
    let (adx, ady, adz) = (pa[0] - pd[0], pa[1] - pd[1], pa[2] - pd[2]);
    let (bdx, bdy, bdz) = (pb[0] - pd[0], pb[1] - pd[1], pb[2] - pd[2]);
    let (cdx, cdy, cdz) = (pc[0] - pd[0], pc[1] - pd[1], pc[2] - pd[2]);

    let (bdxcdy, cdxbdy) = (bdx * cdy, cdx * bdy);
    let (cdxady, adxcdy) = (cdx * ady, adx * cdy);
    let (adxbdy, bdxady) = (adx * bdy, bdx * ady);
    let permanent = (bdxcdy.abs() + cdxbdy.abs()) * adz.abs()
        + (cdxady.abs() + adxcdy.abs()) * bdz.abs()
        + (adxbdy.abs() + bdxady.abs()) * cdz.abs();

    // Stage B: the exact determinant of the rounded differences (at most 24 components).
    let Some(b) = rounded_det([adx, ady, adz], [bdx, bdy, bdz], [cdx, cdy, cdz]) else {
        return (Sign::Zero, Stage::D);
    };
    let mut det = b.estimate();
    if certain(det, O3D_B * permanent) {
        return (Sign::of(det), Stage::B);
    }
    let (adxt, adyt, adzt) = (tail(pa[0], pd[0]), tail(pa[1], pd[1]), tail(pa[2], pd[2]));
    let (bdxt, bdyt, bdzt) = (tail(pb[0], pd[0]), tail(pb[1], pd[1]), tail(pb[2], pd[2]));
    let (cdxt, cdyt, cdzt) = (tail(pc[0], pd[0]), tail(pc[1], pd[1]), tail(pc[2], pd[2]));
    if [adxt, adyt, adzt, bdxt, bdyt, bdzt, cdxt, cdyt, cdzt]
        .iter()
        .all(|&t| t == 0.0)
    {
        return (sign_of(b.sign()), Stage::BExact);
    }

    // Stage C: first-order correction by the tails.
    let err = O3D_C * permanent + RESULT * det.abs();
    det += adz * ((bdx * cdyt + cdy * bdxt) - (bdy * cdxt + cdx * bdyt))
        + adzt * (bdx * cdy - bdy * cdx)
        + (bdz * ((cdx * adyt + ady * cdxt) - (cdy * adxt + adx * cdyt))
            + bdzt * (cdx * ady - cdy * adx))
        + (cdz * ((adx * bdyt + bdy * adxt) - (ady * bdxt + bdx * adyt))
            + cdzt * (adx * bdy - ady * bdx));
    if certain(det, err) {
        return (Sign::of(det), Stage::C);
    }

    // Stage D: the whole determinant, exactly.
    (exact::orient3d(pa, pb, pc, pd), Stage::D)
}

/// `adz (bdx cdy - cdx bdy) + bdz (cdx ady - adx cdy) + cdz (adx bdy - bdx ady)` for the
/// rounded differences, exactly.
fn rounded_det([adx, ady, adz]: P3, [bdx, bdy, bdz]: P3, [cdx, cdy, cdz]: P3) -> Option<Fx<24>> {
    let bc: Fx<4> = Fx::product(bdx, cdy).sub(&Fx::product(cdx, bdy))?;
    let ca: Fx<4> = Fx::product(cdx, ady).sub(&Fx::product(adx, cdy))?;
    let ab: Fx<4> = Fx::product(adx, bdy).sub(&Fx::product(bdx, ady))?;
    let adet: Fx<8> = bc.scale(adz)?;
    let bdet: Fx<8> = ca.scale(bdz)?;
    let cdet: Fx<8> = ab.scale(cdz)?;
    let abdet: Fx<16> = adet.add(&bdet)?;
    abdet.add(&cdet)
}
