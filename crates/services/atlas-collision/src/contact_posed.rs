//! Narrowphase with rotations and capsules.
//!
//! - **Ball and capsule pairs** reduce to two balls at the closest points of their cores (a
//!   point or a segment): closest point on a segment, or between two segments.
//! - **Box pairs** with the same rotation use the axis-aligned test in their shared frame; with
//!   different rotations, the separating axis test (the face normals of both boxes and, in 3D,
//!   the nine cross products of their edges) gives the axis of least overlap.
//! - **Capsule and box**: apart, the exact closest points of the segment and the box (in the
//!   box's frame); crossing, the separating axis test of the segment against the box.
//!
//! With identity rotations every pair gives exactly what [`crate::contact`] gives.

use atlas_math::Real;

use crate::contact::{ball_ball, ball_box, box_box};
use crate::geometry::{
    add_scaled, closest_between_segments, closest_on_segment, dot, segment_box_distance_sq, sub,
};
use crate::shape_posed::capsule_segment;
use crate::{Contact, Rotation, Shape};

/// Axes shorter than this (squared) are skipped: the cross product of two near-parallel edges.
// fixed: the square of 1e-6, the sine below which edge directions count as parallel
const SHORT_AXIS_SQ: Real = 1e-12;
/// The sine (squared) of the angle between the lines of two capsules up to which their common
/// perpendicular is not taken from the cross product of the two.
///
/// Each part of that product is a difference of two products of directions that are themselves a
/// few roundings off: about 8 roundings of the product of the two lengths, so its direction is off
/// by `8 * EPSILON / sine`, whatever the lengths. Taking the lines as parallel is off by the sine.
/// The two are alike where the sine squared is `8 * EPSILON`; under it the product says less.
// fixed: that value in f32 (a sine of 1e-3); in f64 it is 2e-15, and 1e-12 is safely over it
const CROSSED_SQ: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
    SHORT_AXIS_SQ
} else {
    8.0 * Real::EPSILON
};
/// Below this a projection counts as zero when looking for the feature a box shows to a
/// direction (a face or an edge instead of a corner).
// fixed: far above rounding of unit vectors, far below any visible tilt
const FLAT: Real = 1e-9;
/// Two flat cores nearer than this, as a part of their lengths, meet: the difference of their
/// closest points no longer tells the way from one to the other.
// fixed: the rounding of those points turns that way by about a millionth (a hundredth in f32)
const MEET: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
    1e-10
} else {
    1e-5
};

/// A box as `(half extents, centre, rotation)`.
pub(crate) type PlacedBox<'a, const D: usize> = (&'a [Real; D], &'a [Real; D], &'a Rotation<D>);

/// Returns the contact between shape `a` placed at `pa` with rotation `ra` and shape `b` at `pb`
/// with `rb`, or `None` if they do not overlap (merely touching does not count). The normal
/// points from `a` towards `b`: moving `b` along it by the depth separates them.
///
/// Only the difference of the two places is used; the point is rounded once, at the end.
#[must_use]
pub fn contact_posed<const D: usize>(
    a: &Shape<D>,
    pa: [Real; D],
    ra: &Rotation<D>,
    b: &Shape<D>,
    pb: [Real; D],
    rb: &Rotation<D>,
) -> Option<Contact<D>> {
    contact_between((a, ra), (b, rb), sub(&pb, &pa)).map(|c| moved(c, &pa))
}

/// The contact of [`contact_posed`] for shape `b` at `offset` from the centre of shape `a`, each
/// with its rotation. The point is told from the centre of `a`.
#[must_use]
pub fn contact_between<const D: usize>(
    (a, ra): (&Shape<D>, &Rotation<D>),
    (b, rb): (&Shape<D>, &Rotation<D>),
    offset: [Real; D],
) -> Option<Contact<D>> {
    let (pa, pb) = ([0.0; D], offset);
    match (*a, *b) {
        (Shape::Ball { radius: r1 }, Shape::Ball { radius: r2 }) => ball_ball(r1, pa, r2, pb),
        (Shape::Ball { radius }, Shape::Box { half }) => {
            ball_box_posed(radius, pa, (&half, &pb, rb))
        }
        (Shape::Box { half }, Shape::Ball { radius }) => {
            ball_box_posed(radius, pb, (&half, &pa, ra)).map(flipped)
        }
        (Shape::Box { half: ha }, Shape::Box { half: hb }) => {
            box_box_posed((&ha, &pa, ra), (&hb, &pb, rb))
        }
        (
            Shape::Capsule {
                half_height,
                radius: r1,
            },
            Shape::Ball { radius: r2 },
        ) => {
            let (start, along) = capsule_segment(half_height, &pa, ra);
            let q = add_scaled(&start, closest_on_segment(&start, &along, &pb), &along);
            ball_ball(r1, q, r2, pb)
        }
        (
            Shape::Ball { radius: r1 },
            Shape::Capsule {
                half_height,
                radius: r2,
            },
        ) => {
            let (start, along) = capsule_segment(half_height, &pb, rb);
            let q = add_scaled(&start, closest_on_segment(&start, &along, &pa), &along);
            ball_ball(r1, pa, r2, q)
        }
        (
            Shape::Capsule {
                half_height: h1,
                radius: r1,
            },
            Shape::Capsule {
                half_height: h2,
                radius: r2,
            },
        ) => {
            // One order for the pair, whichever shape comes first, so swapping the shapes gives
            // exactly the flipped normal and the same depth.
            let axis = |h: Real, r: &Rotation<D>| capsule_segment(h, &pa, r).1;
            if comes_before(&(axis(h2, rb), pb), &(axis(h1, ra), pa)) {
                let first = (r2, capsule_segment(h2, &pa, rb));
                let second = (r1, capsule_segment(h1, &sub(&pa, &pb), ra));
                capsule_capsule(first, second).map(|c| moved(flipped(c), &pb))
            } else {
                let second = (r2, capsule_segment(h2, &pb, rb));
                capsule_capsule((r1, capsule_segment(h1, &pa, ra)), second)
            }
        }
        (
            Shape::Capsule {
                half_height,
                radius,
            },
            Shape::Box { half },
        ) => capsule_box(half_height, radius, &pa, ra, (&half, &pb, rb)),
        (
            Shape::Box { half },
            Shape::Capsule {
                half_height,
                radius,
            },
        ) => capsule_box(half_height, radius, &pb, rb, (&half, &pa, ra)).map(flipped),
    }
}

/// A capsule as `(radius, (segment start, segment vector))`.
type Core<const D: usize> = (Real, ([Real; D], [Real; D]));

/// Whether capsule `a` (segment vector, centre) sorts before `b`, by total order.
fn comes_before<const D: usize>(a: &([Real; D], [Real; D]), b: &([Real; D], [Real; D])) -> bool {
    let key = |s: &([Real; D], [Real; D])| s.0.into_iter().chain(s.1);
    key(a)
        .zip(key(b))
        .map(|(x, y)| x.total_cmp(&y))
        .find(|o| o.is_ne())
        .is_some_and(std::cmp::Ordering::is_lt)
}

/// Two capsules in the plane whose cores meet or cross. The least way out is across one of the
/// cores, until the nearer end of the other is on its line, then the radii. `None` for cores that
/// are apart, and in 3D.
fn crossed_flat<const D: usize>(first: Core<D>, second: Core<D>) -> Option<Contact<D>> {
    if D != 2 {
        return None;
    }
    // The gap along the normal, the normal of the first core or the second, and the end of the
    // other that is least far along it.
    let mut best: Option<(Real, [Real; D], [Real; D], bool)> = None;
    let mut size = 0.0;
    for (base, other, is_first) in [(first.1, second.1, true), (second.1, first.1, false)] {
        let length = dot(&base.1, &base.1).sqrt();
        if length <= Real::MIN_POSITIVE {
            continue;
        }
        size += length;
        for scale in [1.0 / length, -1.0 / length] {
            let mut normal = [0.0; D];
            normal[0] = -scale * base.1[1 % D];
            normal[1 % D] = scale * base.1[0];
            let from = dot(&sub(&other.0, &base.0), &normal);
            let to = from + dot(&other.1, &normal);
            let (gap, end) = if to < from { (to, 1.0) } else { (from, 0.0) };
            if best.is_none_or(|(most, ..)| gap > most) {
                let tip = add_scaled(&other.0, end, &other.1);
                best = Some((gap, normal, tip, is_first));
            }
        }
    }
    let (gap, normal, tip, is_first) = best?;
    // A gap of zero along the normal is also that of two cores in one line, however far apart.
    if gap >= -MEET * size {
        let ((s1, d1), (s2, d2)) = (first.1, second.1);
        let (s, t) = closest_between_segments(&s1, &d1, &s2, &d2);
        let apart = sub(&add_scaled(&s2, t, &d2), &add_scaled(&s1, s, &d1));
        if dot(&apart, &apart) > (MEET * size) * (MEET * size) {
            return None;
        }
    }
    let (r_base, r_other) = if is_first {
        (first.0, second.0)
    } else {
        (second.0, first.0)
    };
    let found = Contact {
        normal,
        depth: r_base + r_other - gap,
        point: add_scaled(&tip, 0.5 * (r_base - r_other - gap), &normal),
    };
    Some(if is_first { found } else { flipped(found) })
}

/// Two capsules: two balls at the closest points of their cores. When those points are inside
/// both segments of crossed cores (3D), the normal is the common perpendicular of the axes,
/// taken from their cross product: the difference of two nearly equal closest points would
/// lose its digits as the cores meet, and has no direction at all when they do.
fn capsule_capsule<const D: usize>(
    (r1, (s1, d1)): Core<D>,
    (r2, (s2, d2)): Core<D>,
) -> Option<Contact<D>> {
    if let Some(met) = crossed_flat((r1, (s1, d1)), (r2, (s2, d2))) {
        return Some(met);
    }
    let (s, t) = closest_between_segments(&s1, &d1, &s2, &d2);
    let q1 = add_scaled(&s1, s, &d1);
    let inside = 0.0 < s && s < 1.0 && 0.0 < t && t < 1.0;
    let axis = cross(&d1, &d2);
    let len_sq = dot(&axis, &axis);
    if D != 3 || !inside || len_sq <= CROSSED_SQ * dot(&d1, &d1) * dot(&d2, &d2) {
        return ball_ball(r1, q1, r2, add_scaled(&s2, t, &d2));
    }
    let len = len_sq.sqrt();
    // The gap along the perpendicular, from the starts (no closest point, no cancellation).
    let gap = dot(&sub(&s2, &s1), &axis) / len;
    let reach = r1 + r2;
    if gap.abs() >= reach {
        return None;
    }
    let scale = if gap < 0.0 { -1.0 / len } else { 1.0 / len };
    let normal = axis.map(|x| x * scale);
    let depth = reach - gap.abs();
    Some(Contact {
        normal,
        depth,
        point: add_scaled(&q1, r1 - 0.5 * depth, &normal),
    })
}

fn flipped<const D: usize>(mut c: Contact<D>) -> Contact<D> {
    for x in &mut c.normal {
        *x = -*x;
    }
    c
}

/// A contact whose point is told from `origin`, with the point from where `origin` is told.
fn moved<const D: usize>(mut c: Contact<D>, origin: &[Real; D]) -> Contact<D> {
    c.point = add_scaled(origin, 1.0, &c.point);
    c
}

/// A contact found in the frame of `rotation` centred at `origin`, back in the world.
fn to_world<const D: usize>(
    c: Contact<D>,
    origin: &[Real; D],
    rotation: &Rotation<D>,
) -> Contact<D> {
    Contact {
        normal: rotation.apply(c.normal),
        depth: c.depth,
        point: add_scaled(origin, 1.0, &rotation.apply(c.point)),
    }
}

fn ball_box_posed<const D: usize>(
    radius: Real,
    centre: [Real; D],
    (half, pb, rb): PlacedBox<'_, D>,
) -> Option<Contact<D>> {
    if rb.is_identity() {
        return ball_box(radius, centre, *half, *pb);
    }
    let local = rb.apply_inverse(sub(&centre, pb));
    ball_box(radius, local, *half, [0.0; D]).map(|c| to_world(c, pb, rb))
}

fn box_box_posed<const D: usize>(a: PlacedBox<'_, D>, b: PlacedBox<'_, D>) -> Option<Contact<D>> {
    let ((ha, pa, ra), (hb, pb, rb)) = (a, b);
    if ra == rb {
        if ra.is_identity() {
            return box_box(*ha, *pa, *hb, *pb);
        }
        let offset = ra.apply_inverse(sub(pb, pa));
        return box_box(*ha, [0.0; D], *hb, offset).map(|c| to_world(c, pa, ra));
    }
    let (depth, normal) = box_overlap(a, b)?;
    if depth <= 0.0 {
        return None;
    }
    // One point for the pair: the middle of the two features that face each other (a face,
    // an edge or a corner of each box), kept inside both boxes.
    let deepest_a = feature_centre(a, &normal, 1.0);
    let deepest_b = feature_centre(b, &normal, -1.0);
    let mut point = [0.0; D];
    for i in 0..D {
        point[i] = 0.5 * (deepest_a[i] + deepest_b[i]);
    }
    let point = clamp_into(a, &clamp_into(b, &point));
    Some(Contact {
        normal,
        depth,
        point,
    })
}

/// The centre of the feature of a box that reaches farthest along `sign * dir`.
fn feature_centre<const D: usize>(
    (half, centre, r): PlacedBox<'_, D>,
    dir: &[Real; D],
    sign: Real,
) -> [Real; D] {
    let mut p = *centre;
    for (i, h) in half.iter().enumerate() {
        let axis = r.axis(i);
        let along = sign * dot(&axis, dir);
        if along.abs() > FLAT {
            p = add_scaled(&p, along.signum() * h, &axis);
        }
    }
    p
}

/// The point of a box nearest to `p`.
fn clamp_into<const D: usize>((half, centre, r): PlacedBox<'_, D>, p: &[Real; D]) -> [Real; D] {
    let mut local = r.apply_inverse(sub(p, centre));
    for i in 0..D {
        local[i] = local[i].clamp(-half[i], half[i]);
    }
    add_scaled(centre, 1.0, &r.apply(local))
}

/// The cross product in 3D (indices taken modulo `D`, so it compiles for every `D`; callers
/// use it only when `D == 3`).
#[expect(
    clippy::many_single_char_names,
    reason = "the textbook names of the cross product"
)]
fn cross<const D: usize>(a: &[Real; D], b: &[Real; D]) -> [Real; D] {
    let mut c = [0.0; D];
    for (k, x) in c.iter_mut().enumerate() {
        let (i, j) = ((k + 1) % D, (k + 2) % D);
        *x = a[i] * b[j] - a[j] * b[i];
    }
    c
}

/// The separating axis test of two placed boxes: `None` if some axis has a gap between them
/// (touching is not a gap), otherwise the smallest overlap and its unit axis, pointing from `a`
/// towards `b`. The axes are the face normals of `a`, then of `b`, then (3D) the cross products
/// of their edges, in that order; the first of equal overlaps wins.
pub(crate) fn box_overlap<const D: usize>(
    a: PlacedBox<'_, D>,
    b: PlacedBox<'_, D>,
) -> Option<(Real, [Real; D])> {
    let ((ha, pa, ra), (hb, pb, rb)) = (a, b);
    let offset = sub(pb, pa);
    // The local axes of both boxes in the world, taken once.
    let (axes_a, axes_b): ([[Real; D]; D], [[Real; D]; D]) = (
        std::array::from_fn(|i| ra.axis(i)),
        std::array::from_fn(|i| rb.axis(i)),
    );
    let mut best: Option<(Real, [Real; D])> = None;
    let mut consider = |axis: [Real; D]| -> bool {
        let len_sq = dot(&axis, &axis);
        if len_sq <= SHORT_AXIS_SQ {
            return true;
        }
        let len = len_sq.sqrt();
        let mut n = axis;
        for x in &mut n {
            *x /= len;
        }
        let mut reach = 0.0;
        for i in 0..D {
            reach += ha[i] * dot(&axes_a[i], &n).abs() + hb[i] * dot(&axes_b[i], &n).abs();
        }
        let distance = dot(&offset, &n);
        let overlap = reach - distance.abs();
        if overlap < 0.0 {
            return false;
        }
        if distance < 0.0 {
            for x in &mut n {
                *x = -*x;
            }
        }
        if best.is_none_or(|(least, _)| overlap < least) {
            best = Some((overlap, n));
        }
        true
    };
    for axis in axes_a.iter().chain(&axes_b) {
        if !consider(*axis) {
            return None;
        }
    }
    if D == 3 {
        for edge_a in &axes_a {
            for edge_b in &axes_b {
                if !consider(cross(edge_a, edge_b)) {
                    return None;
                }
            }
        }
    }
    best
}

/// Capsule (`half_height`, `radius`, at `pc` turned by `rc`) against a placed box; the normal
/// points from the capsule towards the box.
fn capsule_box<const D: usize>(
    half_height: Real,
    radius: Real,
    pc: &[Real; D],
    rc: &Rotation<D>,
    (half, pb, rb): PlacedBox<'_, D>,
) -> Option<Contact<D>> {
    let (start, along) = capsule_segment(half_height, pc, rc);
    // The segment in the box's frame, where the box is `[-half, half]`.
    let s0 = rb.apply_inverse(sub(&start, pb));
    let e = rb.apply_inverse(along);
    let (sq, t) = segment_box_distance_sq(&s0, &e, half);
    if sq > 0.0 {
        if sq >= radius * radius {
            return None;
        }
        let q = add_scaled(&s0, t, &e);
        let mut on_box = q;
        for i in 0..D {
            on_box[i] = q[i].clamp(-half[i], half[i]);
        }
        let dist = sq.sqrt();
        let mut n = sub(&on_box, &q);
        for x in &mut n {
            *x /= dist;
        }
        let depth = radius - dist;
        let point = add_scaled(&q, radius - 0.5 * depth, &n);
        return Some(to_world(
            Contact {
                normal: n,
                depth,
                point,
            },
            pb,
            rb,
        ));
    }
    // The segment touches or crosses the box: least overlap over the separating axes of a
    // segment and a box (the box faces; in 2D the segment's normal, in 3D its direction crossed
    // with each box edge), widened by the radius.
    let centre = add_scaled(&s0, 0.5, &e);
    let mut best: Option<(Real, [Real; D])> = None;
    let mut consider = |axis: [Real; D]| {
        let len_sq = dot(&axis, &axis);
        if len_sq <= SHORT_AXIS_SQ * dot(&e, &e).max(1.0) {
            return;
        }
        let len = len_sq.sqrt();
        let mut n = axis;
        for x in &mut n {
            *x /= len;
        }
        let mut reach = radius + 0.5 * dot(&e, &n).abs();
        for i in 0..D {
            reach += half[i] * n[i].abs();
        }
        let distance = dot(&centre, &n);
        let overlap = reach - distance.abs();
        // From the capsule towards the box, which sits at the origin.
        if distance > 0.0 {
            for x in &mut n {
                *x = -*x;
            }
        }
        if best.is_none_or(|(least, _)| overlap < least) {
            best = Some((overlap, n));
        }
    };
    for i in 0..D {
        let mut face = [0.0; D];
        face[i] = 1.0;
        consider(face);
    }
    if D == 2 {
        let mut normal = [0.0; D];
        normal[0] = -e[1 % D];
        normal[1 % D] = e[0];
        consider(normal);
    } else if D == 3 {
        for i in 0..D {
            let mut edge = [0.0; D];
            edge[i] = 1.0;
            consider(cross(&e, &edge));
        }
    }
    let (depth, n) = best?;
    if depth <= 0.0 {
        return None;
    }
    // The capsule's deepest point towards the box, then back by half the depth.
    let (a0, a1) = (dot(&s0, &n), dot(&add_scaled(&s0, 1.0, &e), &n));
    let tip = if (a0 - a1).abs() <= FLAT {
        centre
    } else if a0 > a1 {
        s0
    } else {
        add_scaled(&s0, 1.0, &e)
    };
    let point = add_scaled(&tip, radius - 0.5 * depth, &n);
    Some(to_world(
        Contact {
            normal: n,
            depth,
            point,
        },
        pb,
        rb,
    ))
}

#[cfg(test)]
#[path = "contact_posed_tests.rs"]
mod tests;
