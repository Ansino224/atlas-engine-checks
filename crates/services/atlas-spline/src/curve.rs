//! Knots, cubic Bezier segments and the arc-length table.
//!
//! A segment joins two neighbouring knots with the control points `[a, a + out_a, b + in_b, b]`,
//! the tangents coming from each knot's mode ([`KnotMode`]). The table splits every segment into
//! pieces no longer than the interval and turning by at most 5 degrees; each piece keeps its
//! length (a 5-point Gauss-Legendre integral of the speed, exact to near rounding on a piece that
//! short and straight) and the rotation-minimising frame at its start. A distance is found by a
//! binary search over the pieces and a bracketed Newton solve inside one.

use atlas_core::{err, Result};
use atlas_math::{Ray, Real, Vec3};

use crate::errors::BAD_SPLINE;
use crate::frames::{self, Up};

/// The default sampling interval of the arc-length table, in metres.
pub const DEFAULT_INTERVAL: Real = 0.25; // fixed: the design's default bake interval (level-building section 5.1)

/// The most pieces a spline's table may hold (about 128 MB); a longer spline needs a larger
/// interval.
const MAX_PIECES: usize = 1 << 20; // fixed: the memory bound named in the hint of ATL-LEVEL-0006

/// The cosine of the largest turn of one piece (5 degrees).
pub(crate) const MAX_TURN_COS: f64 = 0.996_194_698_091_745_5; // fixed: 5 degrees keeps a piece's integral and frame step exact to near rounding

/// How many times a segment may be halved for its length or its turn.
const MAX_DEPTH: u32 = 24; // fixed: 2^24 pieces of a segment is more than the table may hold

/// The most Newton steps of the distance solve; a step that leaves the bracket bisects it instead.
const SOLVE_STEPS: u32 = 12; // fixed: quadratic convergence from the start of a short piece; it stops when the step vanishes

/// The golden-section steps of the ray search inside a piece (0.618^64 is about 4e-14).
const RAY_STEPS: u32 = 64; // fixed: shrinks the bracket below the rounding of a piece's parameter

/// The 5-point Gauss-Legendre nodes on `[-1, 1]`.
const GL_NODES: [f64; 5] = [
    -0.906_179_845_938_664,
    -0.538_469_310_105_683_1,
    0.0,
    0.538_469_310_105_683_1,
    0.906_179_845_938_664,
]; // fixed: the published nodes of the 5-point rule

/// The weights that go with [`GL_NODES`].
const GL_WEIGHTS: [f64; 5] = [
    0.236_926_885_056_189_1,
    0.478_628_670_499_366_5,
    0.568_888_888_888_888_9,
    0.478_628_670_499_366_5,
    0.236_926_885_056_189_1,
]; // fixed: the published weights of the 5-point rule

/// The inverse of the golden ratio.
const GOLDEN: f64 = 0.618_033_988_749_894_8; // fixed: the golden-section ratio

/// How a knot's tangents are chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KnotMode {
    /// Smooth tangents from the neighbouring knots: along the line from the previous to the next
    /// knot, each side a third of the distance to that neighbour, so uneven spacing does not
    /// overshoot; an open end points a third of the way to its only neighbour. The stored
    /// tangents are ignored.
    #[default]
    Auto,
    /// Free tangents: both are used as stored (a corner when they are not opposite).
    Bezier,
    /// The out tangent as stored and the in tangent its opposite.
    Mirrored,
    /// Straight towards the neighbouring knots (handles a third of the way, so the speed is
    /// even); the stored tangents are ignored.
    Linear,
}

/// One knot of a spline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knot {
    /// The position, in the spline's local space.
    pub position: Vec3,
    /// The offset from the position to the handle of the incoming segment.
    pub tangent_in: Vec3,
    /// The offset from the position to the handle of the outgoing segment.
    pub tangent_out: Vec3,
    /// The roll about the curve at this knot, in degrees, interpolated by distance between
    /// knots; a positive tilt turns up towards right.
    pub tilt: Real,
    /// How the tangents are chosen.
    pub mode: KnotMode,
}

impl Knot {
    /// A knot with automatic tangents.
    #[must_use]
    pub fn auto(position: Vec3) -> Self {
        Self {
            position,
            tangent_in: Vec3::ZERO,
            tangent_out: Vec3::ZERO,
            tilt: 0.0,
            mode: KnotMode::Auto,
        }
    }

    /// A knot with free tangents.
    #[must_use]
    pub fn bezier(position: Vec3, tangent_in: Vec3, tangent_out: Vec3) -> Self {
        Self {
            position,
            tangent_in,
            tangent_out,
            tilt: 0.0,
            mode: KnotMode::Bezier,
        }
    }

    /// A knot whose in tangent mirrors its out tangent.
    #[must_use]
    pub fn mirrored(position: Vec3, tangent_out: Vec3) -> Self {
        Self {
            position,
            tangent_in: -tangent_out,
            tangent_out,
            tilt: 0.0,
            mode: KnotMode::Mirrored,
        }
    }

    /// A knot with straight segments towards its neighbours.
    #[must_use]
    pub fn linear(position: Vec3) -> Self {
        Self {
            mode: KnotMode::Linear,
            ..Self::auto(position)
        }
    }

    /// The same knot with a tilt in degrees.
    #[must_use]
    pub fn with_tilt(self, tilt: Real) -> Self {
        Self { tilt, ..self }
    }

    fn is_finite(&self) -> bool {
        self.position.is_finite()
            && self.tangent_in.is_finite()
            && self.tangent_out.is_finite()
            && self.tilt.is_finite()
    }
}

/// How a spline is sampled and framed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplineSettings {
    /// The longest piece of the arc-length table, in metres (a finite number above zero).
    pub interval: Real,
    /// How the up vector of a frame is chosen.
    pub up: Up,
}

impl Default for SplineSettings {
    fn default() -> Self {
        Self {
            interval: DEFAULT_INTERVAL,
            up: Up::Frames,
        }
    }
}

/// The point of a spline nearest to a ray.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayNearest {
    /// The distance along the spline of the point.
    pub distance: Real,
    /// The point on the spline.
    pub point: Vec3,
    /// The distance along the ray of the ray's point nearest to it (zero or more).
    pub ray_t: Real,
    /// The distance between the two points.
    pub gap: Real,
}

/// One piece of the arc-length table: a parameter range of one segment, its distances along
/// the spline, and the point, unit tangent and rotation-minimising up vector at its start.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece {
    pub(crate) segment: usize,
    pub(crate) t0: Real,
    pub(crate) t1: Real,
    pub(crate) s0: Real,
    pub(crate) s1: Real,
    pub(crate) position: Vec3,
    pub(crate) tangent: Vec3,
    pub(crate) up: Vec3,
}

/// A spline: cubic Bezier segments through its knots, with an arc-length table and frames.
/// Immutable once built; an edit builds a new one.
#[derive(Clone, Debug)]
pub struct Spline {
    pub(crate) knots: Vec<Knot>,
    pub(crate) closed: bool,
    pub(crate) settings: SplineSettings,
    pub(crate) segments: Vec<[Vec3; 4]>,
    pub(crate) pieces: Vec<Piece>,
    pub(crate) knot_distances: Vec<Real>,
    pub(crate) length: Real,
    pub(crate) twist: Real,
}

impl Spline {
    /// Builds a spline through `knots`, joining the last knot to the first when `closed`.
    ///
    /// # Errors
    /// `ATL-LEVEL-0006` when there are fewer than two knots, a position, tangent or tilt is not
    /// finite, the interval is not a finite number above zero, the length is zero or not
    /// finite, or the table would need more than 1 048 576 pieces.
    pub fn new(knots: Vec<Knot>, closed: bool, settings: SplineSettings) -> Result<Self> {
        validate(&knots, settings)?;
        let segments = segments_of(&knots, closed);
        let (mut pieces, mut knot_distances, length) = table(&segments, settings.interval)?;
        if !closed {
            knot_distances.push(length);
        }
        frames::propagate(&segments, &mut pieces);
        let twist = if closed {
            frames::closing_twist(&segments, &pieces)
        } else {
            0.0
        };
        Ok(Self {
            knots,
            closed,
            settings,
            segments,
            pieces,
            knot_distances,
            length,
            twist,
        })
    }

    /// The knots, as given.
    #[must_use]
    pub fn knots(&self) -> &[Knot] {
        &self.knots
    }

    /// Whether the last knot joins the first.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// The settings it was built with.
    #[must_use]
    pub fn settings(&self) -> SplineSettings {
        self.settings
    }

    /// The length along the curve.
    #[must_use]
    pub fn length(&self) -> Real {
        self.length
    }

    /// The number of segments: one less than the knots when open, as many when closed.
    #[must_use]
    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }

    /// The four control points of a segment (with the tangents the modes chose).
    #[must_use]
    pub fn segment(&self, index: usize) -> Option<[Vec3; 4]> {
        self.segments.get(index).copied()
    }

    /// The number of pieces of the arc-length table.
    #[must_use]
    pub fn piece_count(&self) -> usize {
        self.pieces.len()
    }

    /// The distance along the spline of a knot (the first knot is at zero).
    #[must_use]
    pub fn knot_distance(&self, index: usize) -> Option<Real> {
        self.knot_distances.get(index).copied()
    }

    /// The point at a distance along the spline. An open spline clamps the distance to its
    /// ends, a closed one wraps it; a distance that is not finite means the start.
    #[must_use]
    pub fn position_at(&self, distance: Real) -> Vec3 {
        let (piece, t, _) = self.locate(distance);
        bezier(&self.segments[piece.segment], t)
    }

    /// The unit tangent at a distance along the spline (see [`Spline::position_at`]).
    #[must_use]
    pub fn tangent_at(&self, distance: Real) -> Vec3 {
        let (piece, t, _) = self.locate(distance);
        direction(&self.segments[piece.segment], t).unwrap_or(piece.tangent)
    }

    /// The point of the curve nearest to a ray (for picking and for inserting a knot). The
    /// nearest table point bounds the answer; a piece is searched (golden section on its
    /// parameter) only when its start, less the piece's length, could beat that bound, since no
    /// point of a piece is farther along the curve from its start than its length. The nearest
    /// wins, the first on a tie. `None` when the ray has no finite origin or direction.
    #[must_use]
    pub fn nearest_to_ray(&self, ray: &Ray) -> Option<RayNearest> {
        if !ray.origin.is_finite() {
            return None;
        }
        let dir = ray.dir.try_normalize()?;
        let gap = |p: Vec3| {
            let t = (p - ray.origin).dot(dir).max(0.0);
            (ray.origin + dir * t - p).length()
        };
        let mut ends: Vec<Real> = self.pieces.iter().map(|p| gap(p.position)).collect();
        ends.push(gap(self.end_position()));
        let bound = ends.iter().copied().fold(Real::INFINITY, Real::min);
        let mut best: Option<(Real, usize, Real)> = None;
        for (index, piece) in self.pieces.iter().enumerate() {
            if ends[index] - (piece.s1 - piece.s0) > bound {
                continue;
            }
            let p = &self.segments[piece.segment];
            let (t, g) = golden_search(piece.t0, piece.t1, |t| gap(bezier(p, t)));
            if best.is_none_or(|(bg, _, _)| g < bg) {
                best = Some((g, index, t));
            }
        }
        let (_, index, t) = best?;
        let piece = &self.pieces[index];
        let p = &self.segments[piece.segment];
        let point = bezier(p, t);
        let ray_t = (point - ray.origin).dot(dir).max(0.0);
        let distance = (piece.s0 + arc(p, piece.t0, t)).min(piece.s1);
        Some(RayNearest {
            distance,
            point,
            ray_t,
            gap: (ray.origin + dir * ray_t - point).length(),
        })
    }

    /// The last point of the curve.
    fn end_position(&self) -> Vec3 {
        self.segments.last().map_or(Vec3::ZERO, |p| p[3])
    }

    /// The distance as used: clamped on an open spline, wrapped on a closed one, zero when not
    /// finite.
    fn clamp_distance(&self, distance: Real) -> Real {
        if !distance.is_finite() {
            return 0.0;
        }
        if self.closed && !(0.0..=self.length).contains(&distance) {
            return distance.rem_euclid(self.length).min(self.length);
        }
        distance.clamp(0.0, self.length)
    }

    /// The piece holding a distance, the segment parameter there and the distance used.
    pub(crate) fn locate(&self, distance: Real) -> (&Piece, Real, Real) {
        let s = self.clamp_distance(distance);
        let index = self
            .pieces
            .partition_point(|p| p.s1 <= s)
            .min(self.pieces.len().saturating_sub(1));
        let piece = &self.pieces[index];
        (piece, solve(&self.segments[piece.segment], piece, s), s)
    }
}

/// Checks the knots and the settings.
fn validate(knots: &[Knot], settings: SplineSettings) -> Result<()> {
    if knots.len() < 2 {
        let reason = format!("it has {} knots and needs at least two", knots.len());
        return Err(err!(BAD_SPLINE, reason = reason));
    }
    if let Some(index) = knots.iter().position(|k| !k.is_finite()) {
        let reason = format!("knot {index} has a position, tangent or tilt that is not finite");
        return Err(err!(BAD_SPLINE, reason = reason));
    }
    if !settings.interval.is_finite() || settings.interval <= 0.0 {
        return Err(err!(
            BAD_SPLINE,
            reason = "the interval is not a finite number above zero"
        ));
    }
    Ok(())
}

/// The control points of every segment, with the tangents each knot's mode gives.
fn segments_of(knots: &[Knot], closed: bool) -> Vec<[Vec3; 4]> {
    let n = knots.len();
    let handles: Vec<(Vec3, Vec3)> = (0..n)
        .map(|i| {
            let prev = if i > 0 {
                Some(knots[i - 1].position)
            } else if closed {
                Some(knots[n - 1].position)
            } else {
                None
            };
            let next = if i + 1 < n {
                Some(knots[i + 1].position)
            } else if closed {
                Some(knots[0].position)
            } else {
                None
            };
            handles_of(&knots[i], prev, next)
        })
        .collect();
    let count = if closed { n } else { n - 1 };
    (0..count)
        .map(|i| {
            let j = (i + 1) % n;
            let a = knots[i].position;
            let b = knots[j].position;
            [a, a + handles[i].1, b + handles[j].0, b]
        })
        .collect()
}

/// A knot's resolved `(in, out)` tangents.
fn handles_of(knot: &Knot, prev: Option<Vec3>, next: Option<Vec3>) -> (Vec3, Vec3) {
    let p = knot.position;
    let third = |to: Option<Vec3>| to.map_or(Vec3::ZERO, |q| (q - p) / 3.0);
    match knot.mode {
        KnotMode::Bezier => (knot.tangent_in, knot.tangent_out),
        KnotMode::Mirrored => (-knot.tangent_out, knot.tangent_out),
        KnotMode::Linear => (third(prev), third(next)),
        KnotMode::Auto => match (prev, next) {
            (Some(a), Some(b)) => (b - a)
                .try_normalize()
                .map_or((Vec3::ZERO, Vec3::ZERO), |d| {
                    (-d * ((p - a).length() / 3.0), d * ((b - p).length() / 3.0))
                }),
            _ => (third(prev), third(next)),
        },
    }
}

/// Splits every segment into pieces: their parameter ranges and lengths (frames come later),
/// the distance of each segment's first knot, and the total length.
fn table(segments: &[[Vec3; 4]], interval: Real) -> Result<(Vec<Piece>, Vec<Real>, Real)> {
    let mut pieces = Vec::new();
    let mut knot_distances = Vec::with_capacity(segments.len() + 1);
    let mut s: Real = 0.0;
    for (segment, p) in segments.iter().enumerate() {
        knot_distances.push(s);
        let start = pieces.len();
        split(p, segment, 0.0, 1.0, 0, interval, &mut pieces)?;
        for piece in &mut pieces[start..] {
            piece.s0 = s;
            s += piece.s1;
            piece.s1 = s;
        }
    }
    if !s.is_finite() {
        return Err(err!(BAD_SPLINE, reason = "its length is not finite"));
    }
    if s == 0.0 {
        return Err(err!(BAD_SPLINE, reason = "its length is zero"));
    }
    Ok((pieces, knot_distances, s))
}

/// Halves a parameter range until a piece is no longer than the interval and turns by at most
/// 5 degrees, then pushes it with its length in `s1` (made cumulative by the caller).
fn split(
    p: &[Vec3; 4],
    segment: usize,
    t0: Real,
    t1: Real,
    depth: u32,
    interval: Real,
    out: &mut Vec<Piece>,
) -> Result<()> {
    let length = arc(p, t0, t1);
    let tm = (t0 + t1) * 0.5;
    if depth < MAX_DEPTH && (length > interval || turns(p, t0, tm) || turns(p, tm, t1)) {
        split(p, segment, t0, tm, depth + 1, interval, out)?;
        return split(p, segment, tm, t1, depth + 1, interval, out);
    }
    if length == 0.0 {
        return Ok(());
    }
    if out.len() >= MAX_PIECES {
        return Err(too_many());
    }
    out.push(Piece {
        segment,
        t0,
        t1,
        s0: 0.0,
        s1: length,
        position: bezier(p, t0),
        tangent: direction(p, t0).unwrap_or(Vec3::X),
        up: Vec3::Y,
    });
    Ok(())
}

fn too_many() -> atlas_core::AtlasError {
    let reason = format!("it needs more than {MAX_PIECES} samples at this interval");
    err!(BAD_SPLINE, reason = reason)
}

/// Whether the curve turns by more than 5 degrees between two parameters.
fn turns(p: &[Vec3; 4], a: Real, b: Real) -> bool {
    match (direction(p, a), direction(p, b)) {
        (Some(from), Some(to)) => from.dot(to) < MAX_TURN_COS as Real,
        _ => false,
    }
}

/// The point of a segment at parameter `t`; exactly the knots at 0 and 1.
pub(crate) fn bezier(p: &[Vec3; 4], t: Real) -> Vec3 {
    let u = 1.0 - t;
    p[0] * (u * u * u) + p[1] * (3.0 * u * u * t) + p[2] * (3.0 * u * t * t) + p[3] * (t * t * t)
}

/// The derivative of a segment at `t`.
fn velocity(p: &[Vec3; 4], t: Real) -> Vec3 {
    let u = 1.0 - t;
    ((p[1] - p[0]) * (u * u) + (p[2] - p[1]) * (2.0 * u * t) + (p[3] - p[2]) * (t * t)) * 3.0
}

/// The unit direction of travel at `t`: the velocity, or where it is zero (a cusp or a zero
/// handle) the second derivative pointing the way the curve moves, then the third. `None` only
/// for a segment that is one point.
pub(crate) fn direction(p: &[Vec3; 4], t: Real) -> Option<Vec3> {
    if let Some(d) = velocity(p, t).try_normalize() {
        return Some(d);
    }
    let u = 1.0 - t;
    // The second derivative over 6 (only its direction is used).
    let second = (p[2] - p[1] * 2.0 + p[0]) * u + (p[3] - p[2] * 2.0 + p[1]) * t;
    let second = if t >= 1.0 { -second } else { second };
    second
        .try_normalize()
        .or_else(|| (p[3] - p[2] * 3.0 + p[1] * 3.0 - p[0]).try_normalize())
}

/// The length of a segment between two parameters (5-point Gauss-Legendre).
pub(crate) fn arc(p: &[Vec3; 4], a: Real, b: Real) -> Real {
    let half = (b - a) * 0.5;
    let mid = (a + b) * 0.5;
    let mut sum: Real = 0.0;
    for (x, w) in GL_NODES.iter().zip(GL_WEIGHTS) {
        sum += w as Real * velocity(p, mid + half * *x as Real).length();
    }
    sum * half
}

/// The parameter of a piece whose distance along the spline is `s`: Newton steps from the
/// piece's start on `arc(t0, t) - target` (the speed is its derivative), each kept inside a
/// bracket that shrinks with every step and bisected when Newton would leave it.
#[expect(
    clippy::float_cmp,
    reason = "a Newton step that no longer changes `t` is the exact stop"
)]
fn solve(p: &[Vec3; 4], piece: &Piece, s: Real) -> Real {
    let target = s - piece.s0;
    if target <= 0.0 {
        return piece.t0;
    }
    if s >= piece.s1 {
        return piece.t1;
    }
    let (mut lo, mut hi) = (piece.t0, piece.t1);
    let mut t = piece.t0;
    for _ in 0..SOLVE_STEPS {
        let f = arc(p, piece.t0, t) - target;
        if f > 0.0 {
            hi = t;
        } else {
            lo = t;
        }
        let next = t - f / velocity(p, t).length();
        if next == t {
            // Converged: the step is below the rounding of `t`.
            break;
        }
        t = if next > lo && next < hi {
            next
        } else {
            (lo + hi) * 0.5
        };
    }
    t
}

/// The minimum of `cost` over `[start, end]` by golden-section search: the parameter and the
/// value. The bracket shrinks to the rounding of the parameter, so a minimum at an end is found
/// to that rounding too.
fn golden_search(start: Real, end: Real, cost: impl Fn(Real) -> Real) -> (Real, Real) {
    let ratio = GOLDEN as Real;
    let (mut lo, mut hi) = (start, end);
    let mut left = hi - (hi - lo) * ratio;
    let mut right = lo + (hi - lo) * ratio;
    let (mut cost_left, mut cost_right) = (cost(left), cost(right));
    for _ in 0..RAY_STEPS {
        if cost_left <= cost_right {
            hi = right;
            right = left;
            cost_right = cost_left;
            left = hi - (hi - lo) * ratio;
            cost_left = cost(left);
        } else {
            lo = left;
            left = right;
            cost_left = cost_right;
            right = lo + (hi - lo) * ratio;
            cost_right = cost(right);
        }
    }
    let mid = (lo + hi) * 0.5;
    (mid, cost(mid))
}
