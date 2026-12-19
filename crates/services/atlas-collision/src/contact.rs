//! Narrowphase: contacts between balls and axis-aligned boxes (rotations and capsules are in
//! [`crate::contact_posed`]).

// The loops walk the `D` dimensions of several arrays at once.

use atlas_math::Real;

use crate::{Rotation, Shape};

/// Contact between two shapes: how to separate them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact<const D: usize> {
    /// Unit direction from the first shape towards the second.
    pub normal: [Real; D],
    /// Penetration depth (always positive).
    pub depth: Real,
    /// Point in the middle of the overlapping region.
    pub point: [Real; D],
}

/// Normal used when the centers coincide and there is no natural direction: the positive
/// axis 0.
fn default_normal<const D: usize>() -> [Real; D] {
    let mut n = [0.0; D];
    n[0] = 1.0;
    n
}

pub(crate) fn ball_ball<const D: usize>(
    ra: Real,
    pa: [Real; D],
    rb: Real,
    pb: [Real; D],
) -> Option<Contact<D>> {
    let mut d = [0.0; D];
    let mut sq = 0.0;
    for i in 0..D {
        d[i] = pb[i] - pa[i];
        sq += d[i] * d[i];
    }
    let reach = ra + rb;
    if sq >= reach * reach {
        return None;
    }
    let dist = sq.sqrt();
    let normal = if dist > 0.0 {
        let mut n = d;
        for x in &mut n {
            *x /= dist;
        }
        n
    } else {
        default_normal()
    };
    let depth = reach - dist;
    let mut point = pa;
    for i in 0..D {
        point[i] += normal[i] * (ra - depth * 0.5);
    }
    Some(Contact {
        normal,
        depth,
        point,
    })
}

/// Ball `a` against box `b` (center `pb`, half extent `half`).
pub(crate) fn ball_box<const D: usize>(
    ra: Real,
    pa: [Real; D],
    half: [Real; D],
    pb: [Real; D],
) -> Option<Contact<D>> {
    let mut closest = pa;
    let mut sq = 0.0;
    for i in 0..D {
        let (lo, hi) = (pb[i] - half[i], pb[i] + half[i]);
        closest[i] = pa[i].clamp(lo, hi);
        let d = pa[i] - closest[i];
        sq += d * d;
    }
    let (normal, depth) = if sq > 0.0 {
        let dist = sq.sqrt();
        if dist >= ra {
            return None;
        }
        let mut n = [0.0; D];
        for i in 0..D {
            n[i] = (closest[i] - pa[i]) / dist;
        }
        (n, ra - dist)
    } else {
        // The center is inside the box: it exits through the nearest face.
        let mut axis = 0;
        let mut best = Real::INFINITY;
        let mut outward = 1.0;
        for i in 0..D {
            let to_low = pa[i] - (pb[i] - half[i]);
            let to_high = (pb[i] + half[i]) - pa[i];
            let nearest = to_low.min(to_high);
            if nearest < best {
                best = nearest;
                axis = i;
                outward = if to_low < to_high { -1.0 } else { 1.0 };
            }
        }
        let mut n = [0.0; D];
        n[axis] = -outward;
        (n, best + ra)
    };
    if depth <= 0.0 {
        return None;
    }
    let mut point = pa;
    for i in 0..D {
        point[i] += normal[i] * (ra - depth * 0.5);
    }
    Some(Contact {
        normal,
        depth,
        point,
    })
}

pub(crate) fn box_box<const D: usize>(
    ha: [Real; D],
    pa: [Real; D],
    hb: [Real; D],
    pb: [Real; D],
) -> Option<Contact<D>> {
    let mut axis = 0;
    let mut least = Real::INFINITY;
    let mut towards_b = true;
    let mut point = pa;
    for i in 0..D {
        // How far `b` must move in each direction to separate the intervals on this axis.
        let push_positive = (pa[i] + ha[i]) - (pb[i] - hb[i]);
        let push_negative = (pb[i] + hb[i]) - (pa[i] - ha[i]);
        if push_positive <= 0.0 || push_negative <= 0.0 {
            return None;
        }
        let (push, positive) = if push_positive <= push_negative {
            (push_positive, true)
        } else {
            (push_negative, false)
        };
        let low = (pa[i] - ha[i]).max(pb[i] - hb[i]);
        let high = (pa[i] + ha[i]).min(pb[i] + hb[i]);
        point[i] = (low + high) * 0.5;
        if push < least {
            least = push;
            axis = i;
            towards_b = positive;
        }
    }
    let mut normal = [0.0; D];
    normal[axis] = if towards_b { 1.0 } else { -1.0 };
    Some(Contact {
        normal,
        depth: least,
        point,
    })
}

/// Returns the contact between shape `a` placed at `pa` and shape `b` at `pb`, or `None` if
/// they do not overlap (merely touching at the edge does not count). The normal points from `a`
/// towards `b`: moving `b` along it by a distance equal to the depth resolves the contact.
#[must_use]
pub fn contact<const D: usize>(
    a: &Shape<D>,
    pa: [Real; D],
    b: &Shape<D>,
    pb: [Real; D],
) -> Option<Contact<D>> {
    match (a, b) {
        (Shape::Ball { radius: ra }, Shape::Ball { radius: rb }) => ball_ball(*ra, pa, *rb, pb),
        (Shape::Ball { radius }, Shape::Box { half }) => ball_box(*radius, pa, *half, pb),
        (Shape::Box { half }, Shape::Ball { radius }) => {
            ball_box(*radius, pb, *half, pa).map(|mut c| {
                for x in &mut c.normal {
                    *x = -*x;
                }
                c
            })
        }
        (Shape::Box { half: ha }, Shape::Box { half: hb }) => box_box(*ha, pa, *hb, pb),
        _ => crate::contact_posed(a, pa, &Rotation::identity(), b, pb, &Rotation::identity()),
    }
}

#[cfg(test)]
#[path = "contact_tests.rs"]
mod tests;
